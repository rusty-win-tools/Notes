use crate::{
    library::{self, Draft, Library, MAX_BODY, MAX_TITLE, Note},
    store,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub const MAX_BATCH: usize = 32;
pub const TYPES: &[&str] = &["txt", "md", "markdown", "mdown", "mkd"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
        }
    }
}

fn matches(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            extensions
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

fn import_one(path: &Path) -> Result<Draft, String> {
    if !matches(path, TYPES) {
        return Err("Choose .txt or Markdown files.".into());
    }
    let bytes = store::read(path, MAX_BODY)?.ok_or("File not found.")?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| "Not valid UTF-8. Convert the file to UTF-8 first.")?;
    let body = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    library::check_body(&body)?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .trim()
        .to_owned();
    if title.chars().count() > MAX_TITLE || title.contains(char::is_control) {
        return Err("Use a file name of at most 160 characters.".into());
    }
    Ok(Draft { title, body })
}

pub fn import(paths: &[PathBuf], cancelled: &AtomicBool) -> Result<Vec<Draft>, String> {
    if paths.is_empty() || paths.len() > MAX_BATCH {
        return Err("Choose between 1 and 32 text or Markdown files.".into());
    }
    let mut drafts = Vec::with_capacity(paths.len());
    for path in paths {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Import cancelled.".into());
        }
        drafts.push(
            import_one(path)
                .map_err(|e| format!("{}:\n{e}\n\nNo notes were imported.", path.display()))?,
        );
    }
    Ok(drafts)
}

pub fn suggest(title: &str, format: Format) -> String {
    let stem: String = title
        .chars()
        .take(96)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = stem.trim().trim_end_matches([' ', '.']);
    let reserved = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let prefix = if name.is_empty() {
        "Note"
    } else if matches!(reserved.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            reserved
                .strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        })
    {
        "Note - "
    } else {
        ""
    };
    format!("{prefix}{name}.{}", format.extension())
}

pub fn export(path: &Path, note: &Note, format: Format, include_title: bool) -> Result<(), String> {
    if !matches(path, &[format.extension()]) {
        return Err(format!("Choose a new .{} file.", format.extension()));
    }
    let mut text = String::new();
    if include_title && !note.title.trim().is_empty() {
        if format == Format::Markdown {
            text.push_str("# ");
        }
        text.push_str(&note.title);
        text.push_str("\n\n");
    }
    text.push_str(&note.body);
    if text.len() > MAX_BODY {
        return Err("Including the title would exceed 256 KiB. Export the body alone.".into());
    }
    store::write_new(path, text.as_bytes())
}

pub fn backup(root: &Path, path: &Path, library: &Library) -> Result<(), String> {
    if !matches(path, &["json"]) {
        return Err("Choose a new .json file.".into());
    }
    let parent = path
        .parent()
        .ok_or("Choose a folder for the library copy.")?;
    let destination = parent.canonicalize().map_err(|e| e.to_string())?;
    if parent == root || root.canonicalize().is_ok_and(|path| path == destination) {
        return Err("Choose a folder outside the live library.".into());
    }
    store::write_new(path, &store::encode(library)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::INBOX;
    use std::fs;

    #[test]
    fn imports_bom_and_windows_lines_exports_markdown_and_text_without_clobber() {
        let folder = tempfile::Builder::new()
            .prefix("notes-transfer-")
            .tempdir_in("src")
            .unwrap();
        let path = folder.path().join("Topic.MD");
        fs::write(&path, "\u{feff}# Café\r\n\r\n- Entry\r\n").unwrap();
        let drafts = import(std::slice::from_ref(&path), &AtomicBool::new(false)).unwrap();
        let mut lib = Library::default();
        lib.add(drafts, INBOX, "", false, 1).unwrap();
        let note = &lib.notes[0];
        assert_eq!(note.title, "Topic");
        assert_eq!(note.body, "# Café\n\n- Entry\n");
        let text = folder.path().join("out.txt");
        export(&text, note, Format::Text, false).unwrap();
        assert_eq!(import_one(&text).unwrap().body, note.body);
        let md = folder.path().join("out.md");
        export(&md, note, Format::Markdown, true).unwrap();
        assert_eq!(
            fs::read_to_string(&md).unwrap(),
            "# Topic\n\n# Café\n\n- Entry\n"
        );
        assert!(export(&path, note, Format::Markdown, false).is_err());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "\u{feff}# Café\r\n\r\n- Entry\r\n"
        );
        assert_eq!(suggest("aux.", Format::Text), "Note - aux.txt");
        assert_eq!(
            suggest("Review: path\\a?b", Format::Markdown),
            "Review_ path_a_b.md"
        );
    }

    #[test]
    fn cancelled_invalid_binary_and_oversized_batches_fail_as_a_unit() {
        let folder = tempfile::Builder::new()
            .prefix("notes-transfer-")
            .tempdir_in("src")
            .unwrap();
        let a = folder.path().join("A.txt");
        let b = folder.path().join("B.md");
        fs::write(&a, "ok").unwrap();
        assert!(import(std::slice::from_ref(&a), &AtomicBool::new(true)).is_err());
        assert!(import(&vec![a.clone(); MAX_BATCH + 1], &AtomicBool::new(false)).is_err());
        for data in [b"a\0b".to_vec(), vec![0xFF], vec![b'a'; MAX_BODY + 1]] {
            fs::write(&b, data).unwrap();
            assert!(import(&[a.clone(), b.clone()], &AtomicBool::new(false)).is_err());
        }
    }

    #[test]
    fn standalone_copy_can_restore_notebook_and_trash_metadata() {
        let folder = tempfile::Builder::new()
            .prefix("notes-transfer-")
            .tempdir_in("src")
            .unwrap();
        let live = folder.path().join("live");
        fs::create_dir(&live).unwrap();
        let mut lib = Library::default();
        let book = lib.name_book(None, "Local").unwrap();
        let id = lib
            .add(vec![Draft::default()], book, "tag", true, 1)
            .unwrap();
        lib.trash(id, 2);
        assert!(backup(&live, &live.join(store::MAIN), &lib).is_err());
        backup(
            &folder.path().join("unavailable"),
            &folder.path().join("emergency.json"),
            &lib,
        )
        .unwrap();
        backup(&live, &folder.path().join(store::MAIN), &lib).unwrap();
        let store::Opened::Ready(copy, _) = store::open(folder.path()).unwrap() else {
            panic!()
        };
        assert_eq!(copy.books[1].name, "Local");
        assert!(copy.notes == lib.notes);
    }
}
