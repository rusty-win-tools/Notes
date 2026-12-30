use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub const INBOX: u64 = 1;
pub const MAX_NOTES: usize = 2_000;
pub const MAX_BOOKS: usize = 64;
pub const MAX_NAME: usize = 48;
pub const MAX_TITLE: usize = 160;
pub const MAX_TAGS: usize = 256;
pub const MAX_BODY: usize = 256 * 1024;
pub const MAX_TOTAL: usize = 12 * 1024 * 1024;
pub const ALL: usize = 0;
pub const PINNED: usize = 1;
pub const BOOKS: usize = 2;
pub const TRASH: usize = 3;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notebook {
    pub id: u64,
    pub name: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub id: u64,
    pub book: u64,
    pub title: String,
    pub body: String,
    pub tags: String,
    pub pinned: bool,
    pub created: i64,
    pub updated: i64,
    pub trashed: Option<i64>,
}

impl Note {
    pub fn label(&self) -> &str {
        if self.title.trim().is_empty() {
            "Untitled note"
        } else {
            self.title.trim()
        }
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags
            .split(',')
            .map(|tag| tag.trim().trim_start_matches('#').trim())
            .filter(|tag| !tag.is_empty())
    }

    pub fn bytes(&self) -> usize {
        self.title.len() + self.body.len() + self.tags.len()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.title.chars().count() > MAX_TITLE || self.title.contains(char::is_control) {
            return Err("Use a single-line title of at most 160 characters.".into());
        }
        if self.tags.chars().count() > MAX_TAGS || self.tags.contains(char::is_control) {
            return Err("Use at most 256 characters for comma-separated tags.".into());
        }
        check_body(&self.body)
    }
}

pub fn check_body(text: &str) -> Result<(), String> {
    if text.len() > MAX_BODY {
        return Err("Note text exceeds the 256 KiB limit.".into());
    }
    if text
        .bytes()
        .any(|b| b < b' ' && !matches!(b, b'\n' | b'\t' | b'\r'))
    {
        return Err("Binary data or unsupported control characters. Use UTF-8 text.".into());
    }
    Ok(())
}

#[derive(Default)]
pub struct Draft {
    pub title: String,
    pub body: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    version: u32,
    next_id: u64,
    pub books: Vec<Notebook>,
    pub notes: Vec<Note>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            next_id: INBOX + 1,
            books: vec![Notebook {
                id: INBOX,
                name: "Inbox".into(),
            }],
            notes: Vec::new(),
        }
    }
}

fn check_name(s: &str) -> Result<(), String> {
    if s.trim().is_empty()
        || s.trim() != s
        || s.chars().count() > MAX_NAME
        || s.contains(char::is_control)
    {
        return Err("Use a notebook name between 1 and 48 characters.".into());
    }
    Ok(())
}

fn check_total(bytes: usize) -> Result<(), String> {
    if bytes > MAX_TOTAL {
        Err("The library holds up to 12 MiB of text, including Trash. Export or shorten a note to free space.".into())
    } else {
        Ok(())
    }
}

impl Library {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "Unsupported library version {}. Try a newer Rusty Notes.",
                self.version
            ));
        }
        if self.books.len() > MAX_BOOKS || self.notes.len() > MAX_NOTES {
            return Err("This library has too many notebooks or notes.".into());
        }
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for book in &self.books {
            check_name(&book.name)?;
            if !ids.insert(book.id) || !names.insert(book.name.to_lowercase()) {
                return Err("Duplicate notebook name or identifier.".into());
            }
        }
        if !ids.contains(&INBOX) {
            return Err("Inbox is missing.".into());
        }
        for note in &self.notes {
            if !ids.insert(note.id) || self.book(note.book).is_none() {
                return Err("Duplicate note identifier or missing notebook.".into());
            }
            note.validate()?;
        }
        if ids.iter().any(|&id| id == 0 || id >= self.next_id) {
            return Err("Invalid library identifiers.".into());
        }
        check_total(self.bytes())
    }

    pub fn book(&self, id: u64) -> Option<&Notebook> {
        self.books.iter().find(|book| book.id == id)
    }

    pub fn book_name(&self, id: u64) -> &str {
        self.book(id).map_or("Inbox", |b| b.name.as_str())
    }

    pub fn note_index(&self, id: u64) -> Option<usize> {
        self.notes.iter().position(|note| note.id == id)
    }

    pub fn bytes(&self) -> usize {
        self.notes.iter().map(Note::bytes).sum()
    }

    pub fn name_book(&mut self, id: Option<u64>, name: &str) -> Result<u64, String> {
        let name = name.trim();
        check_name(name)?;
        if self
            .books
            .iter()
            .any(|b| Some(b.id) != id && b.name.to_lowercase() == name.to_lowercase())
        {
            return Err("A notebook with this name already exists.".into());
        }
        if let Some(id) = id {
            if id == INBOX {
                return Err("Inbox is the default notebook.".into());
            }
            let book = self
                .books
                .iter_mut()
                .find(|b| b.id == id)
                .ok_or("Notebook not found.")?;
            book.name = name.to_owned();
            Ok(id)
        } else {
            if self.books.len() == MAX_BOOKS {
                return Err("The library already has 64 notebooks.".into());
            }
            let id = self.next_id;
            self.next_id = id.checked_add(1).ok_or("No notebook IDs left.")?;
            self.books.push(Notebook {
                id,
                name: name.to_owned(),
            });
            Ok(id)
        }
    }

    pub fn remove_book(&mut self, id: u64) -> Result<(), String> {
        if id == INBOX || self.book(id).is_none() {
            return Err("This notebook cannot be removed.".into());
        }
        if self.notes.iter().any(|n| n.book == id) {
            return Err("Move this notebook’s notes first, including any in Trash.".into());
        }
        self.books.retain(|b| b.id != id);
        Ok(())
    }

    // Validate the entire batch before assigning IDs or changing the live library.
    pub fn add(
        &mut self,
        drafts: Vec<Draft>,
        book: u64,
        tags: &str,
        pinned: bool,
        now: i64,
    ) -> Result<u64, String> {
        if self.book(book).is_none() || drafts.is_empty() {
            return Err("Choose notes and a destination notebook.".into());
        }
        if self.notes.len() + drafts.len() > MAX_NOTES {
            return Err("The library holds up to 2,000 notes, including Trash.".into());
        }
        let first = self.next_id;
        let next = first
            .checked_add(drafts.len() as u64)
            .ok_or("No note IDs left.")?;
        let mut batch = Vec::with_capacity(drafts.len());
        let mut total = self.bytes();
        for (i, draft) in drafts.into_iter().enumerate() {
            let note = Note {
                id: first + i as u64,
                book,
                title: draft.title,
                body: draft.body,
                tags: tags.to_owned(),
                pinned,
                created: now,
                updated: now,
                trashed: None,
            };
            note.validate()?;
            total += note.bytes();
            check_total(total)?;
            batch.push(note);
        }
        self.next_id = next;
        self.notes.extend(batch);
        Ok(first)
    }

    pub fn edit(&mut self, index: usize, mut note: Note, now: i64) -> Result<(), String> {
        let old = &self.notes[index];
        if old.trashed.is_some() || note.id != old.id || self.book(note.book).is_none() {
            return Err("Restore this note and choose an existing notebook first.".into());
        }
        note.validate()?;
        check_total(self.bytes() - old.bytes() + note.bytes())?;
        note.updated = now;
        self.notes[index] = note;
        Ok(())
    }

    pub fn trash(&mut self, id: u64, now: i64) {
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.trashed = Some(now);
        }
    }

    pub fn restore(&mut self, id: u64) {
        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
            n.trashed = None;
        }
    }

    pub fn purge(&mut self, id: u64) {
        self.notes
            .retain(|note| note.id != id || note.trashed.is_none());
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    #[default]
    Recent,
    Title,
    Created,
}

#[derive(Default)]
pub struct Filter {
    pub query: String,
    pub books: BTreeSet<u64>,
    pub tag: Option<String>,
    pub order: Order,
}

impl Filter {
    pub fn active(&self) -> bool {
        !self.query.trim().is_empty() || !self.books.is_empty() || self.tag.is_some()
    }

    pub fn clear(&mut self) {
        self.query.clear();
        self.books.clear();
        self.tag = None;
    }

    pub fn destination(&self) -> u64 {
        if self.books.len() == 1 {
            self.books.iter().next().copied().unwrap()
        } else {
            INBOX
        }
    }
}

struct Entry {
    text: String,
    title: String,
    tags: Vec<String>,
}

impl Entry {
    fn new(library: &Library, note: &Note) -> Self {
        let title = note.label().to_lowercase();
        let book = library.book_name(note.book);
        Self {
            text: format!("{}\n{}\n{}\n{}", note.title, note.body, note.tags, book).to_lowercase(),
            title,
            tags: note.tags().map(str::to_lowercase).collect(),
        }
    }
}

pub struct Index(Vec<Entry>);

impl Index {
    pub fn build(lib: &Library) -> Self {
        Self(lib.notes.iter().map(|n| Entry::new(lib, n)).collect())
    }

    pub fn update(&mut self, lib: &Library, index: usize) {
        self.0[index] = Entry::new(lib, &lib.notes[index]);
    }

    pub fn extend(&mut self, lib: &Library) {
        self.0
            .extend(lib.notes[self.0.len()..].iter().map(|n| Entry::new(lib, n)));
    }

    pub fn tags(&self, lib: &Library, page: usize) -> Vec<String> {
        let mut tags = BTreeMap::new();
        for (note, entry) in lib.notes.iter().zip(&self.0) {
            if note.trashed.is_some() == (page == TRASH) {
                for (tag, key) in note.tags().zip(&entry.tags) {
                    tags.entry(key).or_insert(tag);
                }
            }
        }
        tags.into_values().map(str::to_owned).collect()
    }

    pub fn select(&self, lib: &Library, page: usize, filter: &Filter) -> Vec<usize> {
        let query = filter.query.to_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        let tag = filter.tag.as_deref().map(str::to_lowercase);
        let mut indices: Vec<_> = lib
            .notes
            .iter()
            .zip(&self.0)
            .enumerate()
            .filter(|(_, (n, e))| {
                n.trashed.is_some() == (page == TRASH)
                    && (page != PINNED || n.pinned)
                    && (filter.books.is_empty() || filter.books.contains(&n.book))
                    && tag.as_ref().is_none_or(|t| e.tags.contains(t))
                    && terms.iter().all(|&term| e.text.contains(term))
            })
            .map(|(i, _)| i)
            .collect();
        indices.sort_unstable_by(|&i, &j| {
            let (a, b) = (&lib.notes[i], &lib.notes[j]);
            let pins = if page == TRASH {
                std::cmp::Ordering::Equal
            } else {
                b.pinned.cmp(&a.pinned)
            };
            pins.then_with(|| match filter.order {
                Order::Recent => b
                    .trashed
                    .unwrap_or(b.updated)
                    .cmp(&a.trashed.unwrap_or(a.updated)),
                Order::Created => b.created.cmp(&a.created),
                Order::Title => self.0[i].title.cmp(&self.0[j].title),
            })
            .then_with(|| b.id.cmp(&a.id))
        });
        indices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(lib: &mut Library, title: &str, book: u64, tags: &str, pinned: bool, time: i64) -> u64 {
        lib.add(
            vec![Draft {
                title: title.into(),
                body: "Yearly report".into(),
            }],
            book,
            tags,
            pinned,
            time,
        )
        .unwrap()
    }

    #[test]
    fn combines_multiple_notebooks_exact_tags_pin_order_and_unicode_search() {
        let mut lib = Library::default();
        let work = lib.name_book(None, "Work").unwrap();
        let home = lib.name_book(None, "Home").unwrap();
        add(&mut lib, "Café", work, "  #Été, Cost ", true, 1);
        add(&mut lib, "Café", INBOX, "Été-long", false, 2);
        add(&mut lib, "Café", home, "Été", false, 3);
        let mut index = Index::build(&lib);
        let mut f = Filter {
            books: [work, home].into_iter().collect(),
            ..Default::default()
        };
        assert_eq!(index.select(&lib, ALL, &f), [0, 2]);
        assert_eq!(index.select(&lib, PINNED, &f), [0]);
        f.books.clear();
        f.tag = Some("été".into());
        f.query = "CAFÉ report".into();
        assert_eq!(index.select(&lib, ALL, &f), [0, 2]);
        f.query = "work report cost".into();
        assert_eq!(index.select(&lib, ALL, &f), [0]);
        let mut edit = lib.notes[0].clone();
        edit.book = home;
        lib.edit(0, edit, 4).unwrap();
        index.update(&lib, 0);
        assert!(index.select(&lib, ALL, &f).is_empty());
    }

    #[test]
    fn trash_retains_organization_and_blocks_accidental_purge_and_book_delete() {
        let mut lib = Library::default();
        let book = lib.name_book(None, "Ideas").unwrap();
        let id = add(&mut lib, "Sketch", book, "draft", true, 1);
        let original = lib.notes[0].clone();
        lib.purge(id);
        lib.trash(id, 2);
        let index = Index::build(&lib);
        assert!(index.select(&lib, ALL, &Filter::default()).is_empty());
        assert_eq!(index.select(&lib, TRASH, &Filter::default()), [0]);
        assert!(lib.edit(0, original.clone(), 3).is_err());
        assert!(lib.remove_book(book).is_err());
        lib.restore(id);
        assert!(lib.notes[0] == original);
        lib.trash(id, 4);
        lib.purge(id);
        lib.remove_book(book).unwrap();
        assert!(lib.notes.is_empty());
        assert!(lib.remove_book(INBOX).is_err());
    }

    #[test]
    fn checks_limits_before_mutating_notes_or_partial_imports() {
        let mut lib = Library::default();
        let book = lib.name_book(None, " Research ").unwrap();
        assert!(lib.name_book(None, "research").is_err());
        let bad = Draft {
            body: "é".repeat(MAX_BODY / 2 + 1),
            ..Draft::default()
        };
        assert!(
            lib.add(vec![Draft::default(), bad], book, "", false, 0)
                .is_err()
        );
        assert!(lib.notes.is_empty());
        add(&mut lib, "Keep", book, "", false, 0);
        let mut changed = lib.notes[0].clone();
        changed.title = "a".repeat(MAX_TITLE + 1);
        assert!(lib.edit(0, changed, 1).is_err());
        assert_eq!(lib.notes[0].title, "Keep");
        let many: Vec<_> = (0..(MAX_TOTAL / MAX_BODY))
            .map(|_| Draft {
                body: "a".repeat(MAX_BODY),
                ..Draft::default()
            })
            .collect();
        assert!(lib.add(many, book, "", false, 0).is_err());
        assert_eq!(lib.notes.len(), 1);
    }
}
