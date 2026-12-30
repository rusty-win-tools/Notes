use crate::{
    Action, BOOKS, SEARCH, Workspace,
    library::{self, Draft, Index},
    panes::book_picker,
    transfer::{self, Format},
};
use pulse_ui::{
    Shell, eframe,
    egui::{self, Context, Key, Label, RichText, ScrollArea, TextEdit, ViewportCommand},
    primary, small,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub enum Dialog {
    Name {
        id: Option<u64>,
        value: String,
        error: String,
        focus: bool,
    },
    Remove(u64),
    Purge(u64),
    Import {
        paths: Vec<PathBuf>,
        book: u64,
    },
    Export {
        id: u64,
        format: Format,
        include_title: bool,
    },
    Library,
    Error(String),
}

enum Output {
    Notes(Vec<Draft>, u64),
    File(PathBuf),
}

pub struct Transfer {
    name: &'static str,
    worker: thread::JoinHandle<Result<Output, String>>,
    cancel: Option<Arc<AtomicBool>>,
}

impl Workspace {
    fn task(
        &mut self,
        name: &'static str,
        cancel: Option<Arc<AtomicBool>>,
        task: impl FnOnce() -> Result<Output, String> + Send + 'static,
    ) {
        match thread::Builder::new().name(name.into()).spawn(task) {
            Ok(worker) => {
                self.transfer = Some(Transfer {
                    name,
                    worker,
                    cancel,
                })
            }
            Err(e) => {
                self.dialog = Some(Dialog::Error(format!("Couldn’t start file operation: {e}")))
            }
        }
    }

    pub fn poll_transfer(&mut self, ctx: &Context, shell: &mut Shell) {
        if !self
            .transfer
            .as_ref()
            .is_some_and(|t| t.worker.is_finished())
        {
            return;
        }
        let task = self.transfer.take().unwrap();
        let result = task
            .worker
            .join()
            .unwrap_or_else(|_| Err("File operation stopped unexpectedly.".into()));
        if task.cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            shell.notice("Import cancelled. No notes were added.");
        } else {
            let result = match result {
                Ok(Output::Notes(drafts, destination)) => {
                    let count = drafts.len();
                    self.add_import(drafts, destination).map(|_| {
                        shell.notice(format!(
                            "Imported {count} into {}",
                            self.library.book_name(destination)
                        ));
                    })
                }
                Ok(Output::File(path)) => {
                    shell.notice(format!("Wrote {}", path.display()));
                    Ok(())
                }
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                self.closing = false;
                self.dialog = Some(Dialog::Error(e));
            }
        }
        ctx.request_repaint();
    }

    pub fn choose_import(&mut self, paths: Vec<PathBuf>) {
        self.dialog = Some(if paths.is_empty() || paths.len() > transfer::MAX_BATCH {
            Dialog::Error("Choose between 1 and 32 text or Markdown files.".into())
        } else {
            Dialog::Import {
                paths,
                book: self.filter.destination(),
            }
        });
    }

    fn backup(&mut self, frame: &eframe::Frame, shell: &Shell) {
        let filename = format!(
            "Rusty Notes {}.json",
            chrono::Local::now().format("%Y-%m-%d %H%M%S")
        );
        let Some(mut path) = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Create a new library copy outside the live folder")
            .add_filter("Rusty Notes library", &["json"])
            .set_file_name(filename)
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension("json");
        }
        let root = shell.dir.clone();
        let library = self.library.clone();
        self.task("Saving library copy", None, move || {
            transfer::backup(&root, &path, &library)?;
            Ok(Output::File(path))
        });
    }

    fn export(&mut self, frame: &eframe::Frame, id: u64, format: Format, include_title: bool) {
        let Some(i) = self.library.note_index(id) else {
            return;
        };
        let note = self.library.notes[i].clone();
        let ext = format.extension();
        let Some(mut path) = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Export note to a new file")
            .add_filter(
                if format == Format::Text {
                    "Plain text"
                } else {
                    "Markdown"
                },
                &[ext],
            )
            .set_file_name(transfer::suggest(note.label(), format))
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        self.task("Exporting note", None, move || {
            transfer::export(&path, &note, format, include_title)?;
            Ok(Output::File(path))
        });
    }

    pub fn act(&mut self, ctx: &Context, frame: &eframe::Frame, shell: &mut Shell, action: Action) {
        match action {
            Action::New => {
                if let Err(e) = self.create() {
                    self.dialog = Some(Dialog::Error(e));
                }
            }
            Action::Find => {
                if self.page == BOOKS {
                    self.page = library::ALL;
                    self.filter.clear();
                    self.refresh(false);
                }
                self.focus = Some(SEARCH);
            }
            Action::Clear => {
                self.filter.clear();
                self.refresh(false);
            }
            Action::Next(back) => {
                if self.page != BOOKS {
                    self.next(back);
                }
            }
            Action::Pin => {
                if self.page != BOOKS {
                    self.toggle_pin();
                }
            }
            Action::Trash => {
                self.trash();
                shell.notice("Moved to Trash. Restore it there at any time.");
            }
            Action::Restore => {
                self.restore();
                shell.notice("Note restored");
            }
            Action::Purge => {
                if let Some(id) = self.selected {
                    self.dialog = Some(Dialog::Purge(id));
                }
            }
            Action::Book(id) => {
                TextEdit::store_state(ctx, "book-name".into(), Default::default());
                let value = id
                    .map(|id| self.library.book_name(id).to_owned())
                    .unwrap_or_default();
                self.dialog = Some(Dialog::Name {
                    id,
                    value,
                    error: String::new(),
                    focus: true,
                });
            }
            Action::OpenBook(id) => self.open_book(id),
            Action::RemoveBook(id) => self.dialog = Some(Dialog::Remove(id)),
            Action::Import => {
                self.saves.tick(ctx, &shell.dir, &self.library, true);
                if let Some(paths) = rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_title("Import text or Markdown notes")
                    .add_filter("Text or Markdown", transfer::TYPES)
                    .pick_files()
                {
                    self.choose_import(paths);
                }
            }
            Action::Export => {
                if let Some(i) = self.active()
                    && self.page != BOOKS
                {
                    let note = &self.library.notes[i];
                    self.dialog = Some(Dialog::Export {
                        id: note.id,
                        format: Format::Text,
                        include_title: note.body.is_empty() && !note.title.trim().is_empty(),
                    });
                } else {
                    shell.notice("Choose a note to export");
                }
            }
            Action::Save => {
                if self.saves.dirty() {
                    self.saves.flush();
                } else {
                    shell.notice("No unsaved edits");
                }
            }
            Action::Library => self.dialog = Some(Dialog::Library),
            Action::Backup => self.backup(frame, shell),
            Action::SaveError => {
                if let Some(message) = &self.saves.error {
                    self.dialog = Some(Dialog::Error(format!(
                        "{message}\n\nKeep Notes open until you can retry. You can also save a separate JSON copy containing all changes."
                    )));
                }
            }
        }
    }

    fn close_dialog(&mut self, ctx: &Context, frame: &eframe::Frame, shell: &Shell) {
        let t = shell.t;
        let mut backup = false;
        let mut retry = false;
        let mut discard = false;
        if !self.saves.dirty() {
            self.exiting = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if let Some(message) = &self.saves.error {
            let close = pulse_ui::dialog(ctx, t, "Unsaved changes", |ui| {
                ScrollArea::vertical().max_height(145.).show(ui, |ui| {
                    ui.add(Label::new(message).wrap().selectable(true));
                });
                ui.label("Closing without saving will lose your in-memory changes. A separate copy includes all notes, notebooks and Trash.");
                let stay = ui
                    .horizontal(|ui| {
                        let stay = primary(ui, t, "Keep open").clicked();
                        retry = ui.button("Retry save").clicked();
                        backup = ui.button("Save separate copy…").clicked();
                        stay
                    })
                    .inner;
                discard = ui
                    .button(RichText::new("Discard unsaved edits and close").color(t.danger))
                    .clicked();
                stay || backup || discard
            });
            if close {
                self.closing = false;
            }
            if retry {
                self.saves.flush();
            }
            if backup {
                self.backup(frame, shell);
            }
            if discard {
                self.exiting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if close || retry {
                ctx.request_repaint();
            }
        } else {
            egui::Modal::new("saving-before-close".into())
                .frame(pulse_ui::card(t))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Saving before closing…");
                        if ui.button("Keep open").clicked() {
                            self.closing = false;
                        }
                    });
                });
        }
    }

    pub fn modals(&mut self, ctx: &Context, frame: &eframe::Frame, shell: &mut Shell) {
        let t = shell.t;
        if let Some(task) = &self.transfer {
            ctx.request_repaint_after(Duration::from_millis(30));
            egui::Modal::new("file-transfer".into())
                .frame(pulse_ui::card(t))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(task.name);
                        if let Some(cancel) = &task.cancel
                            && ui.button("Cancel").clicked()
                        {
                            cancel.store(true, Ordering::Relaxed);
                        }
                        if self.closing && ui.button("Keep open").clicked() {
                            self.closing = false;
                        }
                    });
                });
            return;
        }
        if self.closing {
            self.close_dialog(ctx, frame, shell);
            return;
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let title = match &dialog {
            Dialog::Name { id: None, .. } => "New notebook",
            Dialog::Name { .. } => "Rename notebook",
            Dialog::Remove(_) => "Remove empty notebook?",
            Dialog::Purge(_) => "Delete this note permanently?",
            Dialog::Import { .. } => "Import notes",
            Dialog::Export { .. } => "Export note",
            Dialog::Library => "Library & backup",
            Dialog::Error(_) => "Couldn’t finish that action",
        };
        let mut accept = false;
        let mut action = None;
        let close = pulse_ui::dialog(ctx, t, title, |ui| {
            let mut cancel = false;
            match &mut dialog {
                Dialog::Name {
                    value,
                    error,
                    focus,
                    ..
                } => {
                    let mut field = TextEdit::singleline(value)
                        .id("book-name".into())
                        .hint_text("Notebook name")
                        .desired_width(f32::INFINITY)
                        .char_limit(library::MAX_NAME + 1)
                        .show(ui);
                    if std::mem::take(focus) {
                        field.response.request_focus();
                        field.state.cursor.set_char_range(Some(
                            egui::text::CCursorRange::select_all(&field.galley),
                        ));
                        field.state.store(ctx, field.response.id);
                    }
                    if !error.is_empty() {
                        ui.colored_label(t.danger, &*error);
                    }
                    accept = field.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.horizontal(|ui| {
                        accept |= primary(ui, t, "Save notebook").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                }
                Dialog::Remove(id) => {
                    ui.label(format!(
                        "“{}” is empty. This removes the notebook itself.",
                        self.library.book_name(*id)
                    ));
                    ui.horizontal(|ui| {
                        cancel = ui.button("Cancel").clicked();
                        accept = ui.button("Remove notebook").clicked();
                    });
                }
                Dialog::Purge(id) => {
                    if let Some(i) = self.library.note_index(*id) {
                        ui.label(format!("“{}” will no longer be recoverable from Trash. Older backups may still contain it.", self.library.notes[i].label()));
                        ui.horizontal(|ui| {
                            cancel = primary(ui, t, "Cancel").clicked();
                            accept = ui
                                .button(RichText::new("Delete forever").color(t.danger))
                                .clicked();
                        });
                    }
                }
                Dialog::Import { paths, book } => {
                    ui.label(format!(
                        "Create {} new notes. Original files stay unchanged.",
                        paths.len()
                    ));
                    ScrollArea::vertical().max_height(105.).show(ui, |ui| {
                        for path in paths.iter() {
                            ui.add(Label::new(small(t, path.display().to_string())).truncate());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Notebook");
                        book_picker(ui, &self.library, book, 295.);
                    });
                    ui.label(small(t, "UTF-8 text or Markdown, up to 256 KiB per file. The file name becomes the title; the full file goes into the body."));
                    ui.horizontal(|ui| {
                        accept = primary(ui, t, "Import").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                }
                Dialog::Export {
                    id,
                    format,
                    include_title,
                } => {
                    if let Some(i) = self.library.note_index(*id) {
                        let note = &self.library.notes[i];
                        ui.add(Label::new(note.label()).truncate());
                        ui.horizontal(|ui| {
                            ui.selectable_value(format, Format::Text, "Plain text (.txt)");
                            ui.selectable_value(format, Format::Markdown, "Markdown (.md)");
                        });
                        ui.add_enabled_ui(!note.title.trim().is_empty(), |ui| {
                            ui.checkbox(include_title, "Include title above the body");
                        });
                        ui.label(small(t, "Create a new UTF-8 file. The body is exported as written; tags and notebook stay in Notes. Existing files won’t be overwritten."));
                        ui.horizontal(|ui| {
                            accept = primary(ui, t, "Choose file…").clicked();
                            cancel = ui.button("Cancel").clicked();
                        });
                    }
                }
                Dialog::Library => {
                    let trash = self
                        .library
                        .notes
                        .iter()
                        .filter(|n| n.trashed.is_some())
                        .count();
                    ui.label(format!(
                        "{} notes   ·   {} in Trash   ·   {} notebooks",
                        self.library.notes.len() - trash,
                        trash,
                        self.library.books.len()
                    ));
                    let used = self.library.bytes();
                    pulse_ui::meter(ui, t, used as f32 / library::MAX_TOTAL as f32, t.accent);
                    ui.label(small(
                        t,
                        format!(
                            "{} of 12 MiB of note text   ·   {}",
                            pulse_ui::bytes(used as u64),
                            self.saves.label()
                        ),
                    ));
                    ui.add(
                        Label::new(shell.dir.display().to_string())
                            .selectable(true)
                            .wrap(),
                    );
                    ui.label(small(t, "The library and previous copy are unencrypted JSON on this PC. Save a separate copy to keep all notes, tags, notebooks and Trash, including pending edits."));
                    ui.horizontal(|ui| {
                        if primary(ui, t, "Save separate copy…").clicked() {
                            action = Some(Action::Backup);
                        }
                        if ui.button("Save now").clicked() {
                            action = Some(Action::Save);
                        }
                        cancel = ui.button("Done").clicked();
                    });
                    if ui.button("+ New notebook").clicked() {
                        action = Some(Action::Book(None));
                    }
                }
                Dialog::Error(error) => {
                    ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        ui.add(Label::new(&*error).wrap().selectable(true));
                    });
                    cancel = ui.button("Back to Notes").clicked();
                }
            }
            accept || cancel || action.is_some()
        });
        if !close {
            self.dialog = Some(dialog);
            return;
        }
        if let Some(action) = action {
            self.act(ctx, frame, shell, action);
        } else if accept {
            match dialog {
                Dialog::Name { id, value, .. } => match self.library.name_book(id, &value) {
                    Ok(book) => {
                        self.saves.changed();
                        if id.is_some() {
                            self.index = Index::build(&self.library);
                            self.refresh(false);
                        } else {
                            self.open_book(book);
                        }
                    }
                    Err(error) => {
                        self.dialog = Some(Dialog::Name {
                            id,
                            value,
                            error,
                            focus: true,
                        })
                    }
                },
                Dialog::Remove(id) => match self.library.remove_book(id) {
                    Ok(()) => {
                        self.filter.books.remove(&id);
                        self.saves.changed();
                    }
                    Err(e) => self.dialog = Some(Dialog::Error(e)),
                },
                Dialog::Purge(id) => {
                    self.library.purge(id);
                    self.index = Index::build(&self.library);
                    self.saves.changed();
                    self.refresh(false);
                }
                Dialog::Import { paths, book } => {
                    let flag = Arc::new(AtomicBool::new(false));
                    self.task("Importing notes", Some(flag.clone()), move || {
                        transfer::import(&paths, &flag).map(|drafts| Output::Notes(drafts, book))
                    });
                }
                Dialog::Export {
                    id,
                    format,
                    include_title,
                } => self.export(frame, id, format, include_title),
                _ => {}
            }
        }
        ctx.request_repaint();
    }
}
