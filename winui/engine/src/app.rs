use anyhow::{Context, Result, bail, ensure};
use rusty_notes_engine::{
    library::{self, Draft, Filter, Index, Library, Note, Order},
    store::{self, Opened},
    transfer::{self, Format},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::PathBuf, sync::atomic::AtomicBool};

#[derive(Default)]
pub struct Engine {
    root: Option<PathBuf>,
    open: Option<Opened>,
    import: Option<Vec<Draft>>,
}

#[derive(Deserialize)]
struct Edit {
    id: u64,
    title: String,
    tags: String,
    body: String,
    book: u64,
    pinned: bool,
}

fn checked<T>(result: Result<T, String>) -> Result<T> {
    result.map_err(anyhow::Error::msg)
}

fn position(lib: &Library, id: u64) -> Result<usize> {
    lib.note_index(id)
        .context("This note is no longer available.")
}

fn apply(lib: &mut Library, edit: Edit, now: i64) -> Result<()> {
    let i = position(lib, edit.id)?;
    let note = Note {
        body: edit.body.replace("\r\n", "\n").replace('\r', "\n"),
        title: edit.title,
        tags: edit.tags,
        book: edit.book,
        pinned: edit.pinned,
        ..lib.notes[i].clone()
    };
    checked(lib.edit(i, note, now))
}

fn visible(lib: &Library, request: &Value) -> (Vec<usize>, Vec<String>) {
    let page = match request["scope"].as_str() {
        Some("pinned") => library::PINNED,
        Some("trash") => library::TRASH,
        _ => library::ALL,
    };
    let filter = Filter {
        books: request["books"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .chain(request["book"].as_u64())
            .collect(),
        tag: request["tag"].as_str().map(str::to_owned),
        query: request["query"].as_str().unwrap_or_default().to_owned(),
        order: match request["sort"].as_str() {
            Some("title") => Order::Title,
            Some("created") => Order::Created,
            _ => Order::Recent,
        },
    };
    let index = Index::build(lib);
    (index.select(lib, page, &filter), index.tags(lib, page))
}

fn list(lib: &Library, request: &Value) -> Value {
    let (indices, tags) = visible(lib, request);
    let notes: Vec<_> = indices
        .into_iter()
        .map(|i| {
            let n = &lib.notes[i];
            let snippet: String = n.body.trim().chars().take(96).collect();
            json!({"id": n.id, "title": n.label(), "book": lib.book_name(n.book),
               "snippet": snippet.replace(['\n', '\r', '\t'], " "), "pinned": n.pinned,
               "time": n.trashed.unwrap_or(n.updated)})
        })
        .collect();
    json!({"notes": notes, "books": lib.books, "tags": tags,
           "total": lib.notes.len(), "bytes": lib.bytes()})
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = request["op"].as_str().context("Missing command.")?;
        if self.root.is_none() {
            self.root = Some(crate::data_dir()?);
        }
        let root = self
            .root
            .as_ref()
            .context("Cannot open the Notes profile.")?;
        if op == "profile" {
            return Ok(
                json!({"file":root.join(store::MAIN),"previous":root.join(store::PREVIOUS),
                "ready":matches!(self.open,Some(Opened::Ready(..)))}),
            );
        }
        let reload = op == "list" && request["reload"] == true;
        if reload {
            ensure!(request["confirmed"] == true, "Confirm the reload first.");
        }
        if self.open.is_none() || reload {
            ensure!(op == "list", "Reopen the library before editing it.");
            self.open = Some(checked(store::open(root))?);
            self.import = None;
        }
        if op == "recover" {
            ensure!(request["confirmed"] == true, "Confirm recovery first.");
            ensure!(
                matches!(self.open, Some(Opened::Recover(_))),
                "No recovery pending."
            );
            if let Some(Opened::Recover(recovery)) = self.open.take() {
                self.open = Some(checked(store::recover(root, recovery))?);
            }
            return Ok(Value::Null);
        }
        let (lib, expected) = match self.open.as_mut().context("Library not open.")? {
            Opened::Ready(lib, expected) => (lib, expected),
            Opened::Recover(copy) if op == "list" => {
                return Ok(json!({"recovery": copy.reason, "count": copy.count}));
            }
            Opened::Recover(_) => bail!("Restore the previous copy before editing."),
        };
        let id = || request["id"].as_u64().context("Choose a note or notebook.");
        let path = || {
            let path = request["path"]
                .as_str()
                .map(PathBuf::from)
                .context("Choose a file.")?;
            ensure!(
                crate::store::local(&path),
                "Choose a file on a local drive."
            );
            Ok::<_, anyhow::Error>(path)
        };
        if op == "list" {
            return Ok(list(lib, request));
        }
        if op == "get" {
            return Ok(json!(lib.notes[position(lib, id()?)?]));
        }
        if op == "reviewImport" {
            self.import = None;
            let paths: Vec<PathBuf> = serde_json::from_value(request["paths"].clone())?;
            ensure!(
                paths.iter().all(|p| crate::store::local(p)),
                "Choose files on local drives."
            );
            let drafts = checked(transfer::import(&paths, &AtomicBool::new(false)))?;
            let rows: Vec<_> = drafts
                .iter()
                .map(|draft| {
                    let sample: String = draft.body.trim().chars().take(100).collect();
                    json!({"title":draft.title,"bytes":draft.body.len(),"sample":sample.replace(['\n','\t'], " ")})
                })
                .collect();
            self.import = Some(drafts);
            return Ok(json!({"rows":rows,"books":lib.books}));
        }
        if op == "cancelImport" {
            self.import = None;
            return Ok(json!(true));
        }
        let format = if request["markdown"] == true {
            Format::Markdown
        } else {
            Format::Text
        };
        if op == "suggest" {
            let title = request["title"].as_str().unwrap_or_default();
            return Ok(json!(transfer::suggest(title, format)));
        }

        // Stage changes in memory. A conflict or a failed write leaves the editor's
        // original snapshot intact, so the user can retry or export a separate copy.
        let mut next = lib.clone();
        let now = chrono::Utc::now().timestamp_millis();
        let mut result = Value::Null;
        match op {
            "new" | "import" => {
                let drafts = if op == "new" {
                    vec![Draft::default()]
                } else {
                    ensure!(request["confirmed"] == true, "Review the files first.");
                    let batch = self.import.as_ref().context("Choose files to import.")?;
                    let selected: BTreeSet<usize> =
                        serde_json::from_value(request["indices"].clone())?;
                    ensure!(
                        !selected.is_empty() && selected.iter().all(|i| *i < batch.len()),
                        "Select files from this import."
                    );
                    // Commit the exact content that was reviewed, not a fresh read of each file.
                    selected
                        .into_iter()
                        .map(|i| Draft {
                            title: batch[i].title.clone(),
                            body: batch[i].body.clone(),
                        })
                        .collect()
                };
                let book = request["book"].as_u64().unwrap_or(library::INBOX);
                let tags = request["tag"].as_str().unwrap_or_default();
                let pinned = request["scope"] == "pinned";
                let count = drafts.len();
                let added = checked(next.add(drafts, book, tags, pinned, now))?;
                result = json!({"id":added,"count":count});
            }
            "save" => {
                let edit: Edit = serde_json::from_value(request["edit"].clone())?;
                let id = edit.id;
                apply(&mut next, edit, now)?;
                if request["view"].is_object() {
                    let (indices, tags) = visible(&next, &request["view"]);
                    result = json!({"tags":tags,"time":now,"count":indices.len(),
                        "position":indices.iter().position(|&i|next.notes[i].id==id)});
                }
            }
            "trash" | "restore" | "purge" => {
                let id = id()?;
                let trashed = next.notes[position(&next, id)?].trashed.is_some();
                match op {
                    "trash" if !trashed => next.trash(id, now),
                    "restore" if trashed => next.restore(id),
                    "purge" if trashed && request["confirmed"] == true => next.purge(id),
                    _ => bail!("Check the note's status and confirm permanent deletion."),
                }
            }
            "notebook" => {
                let name = request["name"].as_str().context("Enter a name.")?;
                let id = checked(next.name_book(request["id"].as_u64(), name))?;
                result = json!({"id":id});
            }
            "removeNotebook" => {
                ensure!(request["confirmed"] == true, "Confirm removal first.");
                checked(next.remove_book(id()?))?;
            }
            "backup" | "export" => {
                if !request["edit"].is_null() {
                    apply(
                        &mut next,
                        serde_json::from_value(request["edit"].clone())?,
                        now,
                    )?;
                }
                if op == "backup" {
                    checked(transfer::backup(root, &path()?, &next))?;
                } else {
                    let note = &next.notes[position(&next, id()?)?];
                    checked(transfer::export(
                        &path()?,
                        note,
                        format,
                        request["heading"] == true,
                    ))?;
                }
                return Ok(Value::Null);
            }
            _ => bail!("Unknown Notes command."),
        }
        *expected = Some(checked(store::save(root, expected.clone(), &next))?);
        *lib = next;
        if op == "import" {
            self.import = None;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn engine(dir: &tempfile::TempDir) -> Engine {
        Engine {
            root: Some(dir.path().to_owned()),
            ..Default::default()
        }
    }

    #[test]
    fn imports_reviewed_bytes_into_the_chosen_book_or_nothing() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = engine(&dir);
        app.handle(&json!({"op":"list"}))?;
        let book = app.handle(&json!({"op":"notebook","name":"Projects"}))?["id"].clone();
        let a = std::path::absolute(dir.path().join("First.md"))?;
        let b = a.with_file_name("Other.txt");
        fs::write(&a, "Review me")?;
        fs::write(&b, [0xff])?;
        let review = json!({"op":"reviewImport","paths":[a,b]});
        let accept = json!({"op":"import","indices":[0],"book":book,"confirmed":true});
        assert!(app.handle(&review).is_err());
        assert!(app.handle(&accept).is_err());
        fs::write(&b, "Unselected")?;
        assert_eq!(app.handle(&review)?["rows"][0]["sample"], "Review me");
        assert!(app.handle(&json!({"op":"import","indices":[0]})).is_err());
        fs::write(&a, "Changed outside Notes")?;
        app.handle(&accept)?;
        assert!(app.handle(&accept).is_err());
        let result = app.handle(&json!({"op":"list","books":[1,book]}))?;
        assert_eq!(result["total"], 1);
        assert_eq!(result["notes"][0]["snippet"], "Review me");
        assert_eq!(result["notes"][0]["book"], "Projects");
        assert!(
            app.handle(&json!({"op":"list","books":[1]}))?["notes"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn notebook_and_pin_survive_trash_restore_and_restart() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = engine(&dir);
        app.handle(&json!({"op":"list"}))?;
        let book = app.handle(&json!({"op":"notebook","name":"Ideas"}))?["id"].clone();
        let id = app.handle(&json!({"op":"new","book":book}))?["id"].clone();
        let edit = json!({"id":id,"book":book,"title":"Café", "tags":"#team", "pinned":true, "body":"hello\rworld"});
        app.handle(&json!({"op":"save","edit":edit}))?;
        assert!(
            app.handle(&json!({"op":"purge","id":id,"confirmed":true}))
                .is_err()
        );
        app.handle(&json!({"op":"trash","id":id}))?;
        assert!(app.handle(&json!({"op":"save","edit":edit})).is_err());
        assert!(app.handle(&json!({"op":"purge","id":id})).is_err());
        let mut app = engine(&dir);
        assert_eq!(app.handle(&json!({"op":"list"}))?["notes"], json!([]));
        app.handle(&json!({"op":"restore","id":id}))?;
        let list =
            app.handle(&json!({"op":"list","query":"world café","tag":"team","scope":"pinned"}))?;
        assert_eq!(list["notes"][0]["book"], "Ideas");
        assert_eq!(
            app.handle(&json!({"op":"get","id":id}))?["body"],
            "hello\nworld"
        );
        Ok(())
    }

    #[test]
    fn saved_changes_update_tag_choices_and_pin_order_without_losing_an_outside_note() -> Result<()>
    {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = engine(&dir);
        app.handle(&json!({"op":"list"}))?;
        let id = app.handle(&json!({"op":"new"}))?["id"].clone();
        app.handle(&json!({"op":"new"}))?;
        let mut edit =
            json!({"id":id,"book":1,"title":"Zebra","body":"One","pinned":true,"tags":"#Work"});
        let saved = app.handle(&json!({"op":"save","edit":edit,"view":{"sort":"title"}}))?;
        assert_eq!(saved["position"], 0);
        assert_eq!(saved["tags"], json!(["Work"]));
        edit["tags"] = json!("Later");
        let saved = app.handle(&json!({"op":"save","edit":edit,"view":{"tag":"Work"}}))?;
        assert_eq!(saved["count"], 0);
        assert!(saved["position"].is_null());
        assert_eq!(app.handle(&json!({"op":"get","id":id}))?["tags"], "Later");
        Ok(())
    }

    #[test]
    fn conflict_preserves_both_external_change_and_exportable_draft() -> Result<()> {
        let dir = tempfile::tempdir_in("src")?;
        let mut app = engine(&dir);
        app.handle(&json!({"op":"list"}))?;
        let id = app.handle(&json!({"op":"new"}))?["id"].clone();
        let edit =
            json!({"id":id,"book":1,"title":"Draft", "tags":"", "pinned":false, "body":"pending"});
        let main = dir.path().join(store::MAIN);
        fs::write(&main, "external")?;
        assert!(app.handle(&json!({"op":"save","edit":edit})).is_err());
        let file = std::path::absolute(dir.path().join("copy.txt"))?;
        app.handle(&json!({"op":"export","id":id,"edit":edit,"path":file}))?;
        assert_eq!(fs::read_to_string(file)?, "pending");
        assert_eq!(fs::read_to_string(main)?, "external");
        assert_eq!(app.handle(&json!({"op":"get","id":id}))?["body"], "");
        assert!(app.handle(&json!({"op":"list","reload":true})).is_err());
        let reload = app.handle(&json!({"op":"list","reload":true,"confirmed":true}))?;
        assert!(reload["recovery"].is_string());
        assert!(
            !app.handle(&json!({"op":"profile"}))?["ready"]
                .as_bool()
                .unwrap()
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(store::MAIN))?,
            "external"
        );
        Ok(())
    }
}
