use crate::library::Library;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
};
use tempfile::NamedTempFile;

pub const MAIN: &str = "notes.json";
pub const PREVIOUS: &str = "notes.previous.json";
const MAX_JSON: usize = 32 * 1024 * 1024;
pub type Bytes = Arc<[u8]>;

pub enum Opened {
    Ready(Library, Option<Bytes>),
    Recover(Recovery),
}

pub struct Recovery {
    pub reason: String,
    pub count: usize,
    damaged: Option<Bytes>,
    previous: Bytes,
}

pub fn read(path: &Path, limit: usize) -> Result<Option<Bytes>, String> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !info.is_file() {
        return Err(format!("{} is not a regular file.", path.display()));
    }
    let too_large = || format!("{} exceeds {} KiB.", path.display(), limit / 1024);
    if info.len() > limit as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(Some(bytes.into()))
}

fn decode(bytes: &[u8]) -> Result<Library, String> {
    let lib: Library = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    lib.validate()?;
    Ok(lib)
}

pub fn encode(lib: &Library) -> Result<Bytes, String> {
    lib.validate()?;
    let bytes = serde_json::to_vec(lib).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_JSON {
        return Err("Library JSON exceeds 32 MiB.".into());
    }
    Ok(bytes.into())
}

pub fn open(root: &Path) -> Result<Opened, String> {
    let main = read(&root.join(MAIN), MAX_JSON)?;
    let reason = match &main {
        Some(bytes) => match decode(bytes) {
            Ok(lib) => return Ok(Opened::Ready(lib, main)),
            Err(e) => format!("{MAIN} could not be read: {e}"),
        },
        None => format!("{MAIN} is missing."),
    };
    match read(&root.join(PREVIOUS), MAX_JSON)? {
        Some(previous) => {
            let lib = decode(&previous)
                .map_err(|e| format!("{reason}\n{PREVIOUS} is also unreadable: {e}"))?;
            Ok(Opened::Recover(Recovery {
                reason,
                count: lib.notes.len(),
                damaged: main,
                previous,
            }))
        }
        None if main.is_none() => Ok(Opened::Ready(Library::default(), None)),
        None => Err(format!("{reason}\nNo previous copy was found.")),
    }
}

fn stage(path: &Path, data: &[u8]) -> Result<NamedTempFile, String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let mut staged = NamedTempFile::new_in(parent)
        .map_err(|e| format!("Cannot create a file in {}: {e}", parent.display()))?;
    staged
        .write_all(data)
        .and_then(|_| staged.as_file().sync_all())
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    Ok(staged)
}

fn commit(staged: NamedTempFile, path: &Path, replace: bool) -> Result<(), String> {
    if replace {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    }
    .map_err(|e| {
        if e.error.kind() == io::ErrorKind::AlreadyExists {
            "That file already exists. Choose a new file name.".into()
        } else {
            format!("Cannot finish writing {}: {}", path.display(), e.error)
        }
    })?;
    Ok(())
}

pub fn write_new(path: &Path, data: &[u8]) -> Result<(), String> {
    commit(stage(path, data)?, path, false)
}

fn verify(path: &Path, expected: &Option<Bytes>) -> Result<(), String> {
    if &read(path, MAX_JSON)? != expected {
        return Err(format!(
            "{} changed on disk. Save a separate library copy before closing, then inspect the files. Nothing on disk will be replaced automatically.",
            path.display()
        ));
    }
    Ok(())
}

pub fn save(root: &Path, expected: Option<Bytes>, lib: &Library) -> Result<Bytes, String> {
    let current = root.join(MAIN);
    let previous = root.join(PREVIOUS);
    let data = encode(lib)?;
    let staged = stage(&current, &data)?;
    verify(&current, &expected)?;
    // Keep the last verified primary, not an unchecked read made during a
    // conflict. The first save also seeds recovery before publishing the file.
    if let Some(old) = &expected {
        if previous
            .symlink_metadata()
            .is_ok_and(|info| !info.is_file())
        {
            return Err(format!(
                "{} is not a regular file. Move it aside and retry.",
                previous.display()
            ));
        }
        let backup = stage(&previous, old)?;
        commit(backup, &previous, true)?;
    } else if !previous.try_exists().map_err(|e| e.to_string())? {
        write_new(&previous, &data)?;
    }
    verify(&current, &expected)?;
    commit(staged, &current, expected.is_some())?;
    Ok(data)
}

pub fn recover(root: &Path, recovery: Recovery) -> Result<Opened, String> {
    let current = root.join(MAIN);
    let lib = decode(&recovery.previous)?;
    verify(&root.join(PREVIOUS), &Some(recovery.previous.clone()))?;
    verify(&current, &recovery.damaged)?;
    if let Some(raw) = &recovery.damaged {
        let archive = root.join(format!(
            "notes-damaged-{}.json",
            chrono::Utc::now().timestamp_millis()
        ));
        write_new(&archive, raw)?;
    }
    let staged = stage(&current, &recovery.previous)?;
    verify(&current, &recovery.damaged)?;
    commit(staged, &current, recovery.damaged.is_some())?;
    Ok(Opened::Ready(lib, Some(recovery.previous)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Draft, INBOX};

    fn fixture() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("notes-fixture-")
            .tempdir_in("src")
            .unwrap()
    }

    fn populated() -> Library {
        let mut lib = Library::default();
        lib.add(
            vec![Draft {
                title: "Résumé".into(),
                body: "保存\nSecond line".into(),
            }],
            INBOX,
            "work, 2026",
            true,
            123,
        )
        .unwrap();
        lib
    }

    #[test]
    fn restarts_with_edits_and_trash_then_recovers_the_valid_previous_snapshot() {
        let folder = fixture();
        let root = folder.path();
        let mut lib = populated();
        let id = lib.notes[0].id;
        let first = save(root, None, &lib).unwrap();
        lib.trash(id, 222);
        let mut expected = save(root, Some(first), &lib).unwrap();
        let Opened::Ready(mut relaunched, disk) = open(root).unwrap() else {
            panic!()
        };
        assert_eq!(disk.as_deref(), Some(&*expected));
        assert_eq!(relaunched.notes[0].trashed, Some(222));
        relaunched.restore(id);
        expected = save(root, disk, &relaunched).unwrap();
        fs::write(root.join(MAIN), b"{broken").unwrap();
        let Opened::Recover(copy) = open(root).unwrap() else {
            panic!()
        };
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), b"{broken");
        let Opened::Ready(mut restored, raw) = recover(root, copy).unwrap() else {
            panic!()
        };
        assert_ne!(raw.as_deref(), Some(&*expected));
        assert_eq!(restored.notes[0].trashed, Some(222));
        restored.restore(id);
        assert!(restored.notes == populated().notes);
        let archive = fs::read_dir(root)
            .unwrap()
            .flatten()
            .find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("notes-damaged-")
            })
            .unwrap();
        assert_eq!(fs::read(archive.path()).unwrap(), b"{broken");
    }

    #[test]
    fn external_changes_and_io_failures_leave_the_live_and_backup_files_intact() {
        let folder = fixture();
        let root = folder.path();
        let lib = populated();
        let first = save(root, None, &lib).unwrap();
        fs::write(root.join(MAIN), "outside").unwrap();
        assert!(save(root, Some(first.clone()), &lib).is_err());
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), b"outside");
        assert_eq!(fs::read(root.join(PREVIOUS)).unwrap(), &*first);
        let Opened::Recover(copy) = open(root).unwrap() else {
            panic!()
        };
        fs::write(root.join(MAIN), "a newer version").unwrap();
        assert!(recover(root, copy).is_err());
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), b"a newer version");
        fs::write(root.join(PREVIOUS), "broken backup").unwrap();
        assert!(open(root).is_err());
        assert!(save(&root.join("absent"), None, &lib).is_err());
    }

    #[test]
    fn malformed_versions_duplicate_ids_and_orphaned_notebooks_never_open_as_empty() {
        let folder = fixture();
        let root = folder.path();
        let mut json = serde_json::to_value(populated()).unwrap();
        json["version"] = 2.into();
        fs::write(root.join(MAIN), json.to_string()).unwrap();
        assert!(open(root).is_err());
        json["version"] = 1.into();
        json["notes"][0]["id"] = 1.into();
        assert!(decode(json.to_string().as_bytes()).is_err());
        json["notes"][0]["id"] = 2.into();
        json["notes"][0]["book"] = 999.into();
        assert!(decode(json.to_string().as_bytes()).is_err());
    }

    #[test]
    fn failed_backup_rotation_preserves_primary_and_allows_retry() {
        let folder = fixture();
        let root = folder.path();
        let mut lib = populated();
        let first = save(root, None, &lib).unwrap();
        fs::remove_file(root.join(PREVIOUS)).unwrap();
        fs::create_dir(root.join(PREVIOUS)).unwrap();
        lib.notes[0].body.push('!');
        assert!(save(root, Some(first.clone()), &lib).is_err());
        assert_eq!(fs::read(root.join(MAIN)).unwrap(), &*first);
        fs::remove_dir(root.join(PREVIOUS)).unwrap();
        save(root, Some(first.clone()), &lib).unwrap();
        assert_eq!(fs::read(root.join(PREVIOUS)).unwrap(), &*first);
        let Opened::Ready(restored, _) = open(root).unwrap() else {
            panic!()
        };
        assert_eq!(restored.notes[0].body, lib.notes[0].body);
    }

    #[test]
    fn first_save_has_a_recoverable_copy_if_the_primary_disappears() {
        let folder = fixture();
        let root = folder.path();
        let lib = populated();
        let first = save(root, None, &lib).unwrap();
        fs::remove_file(root.join(MAIN)).unwrap();
        assert!(save(root, Some(first), &lib).is_err());
        let Opened::Recover(copy) = open(root).unwrap() else {
            panic!()
        };
        recover(root, copy).unwrap();
        let Opened::Ready(restored, _) = open(root).unwrap() else {
            panic!()
        };
        assert!(restored.notes == lib.notes);
    }
}
