#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autosave;
mod dialogs;
mod library;
mod panes;
mod store;
mod transfer;

use autosave::Autosave;
use dialogs::{Dialog, Transfer};
use library::{ALL, BOOKS, Draft, Filter, Index, Library, PINNED, TRASH};
use pulse_ui::{
    Shell, eframe,
    egui::{self, Context, Key, Modifiers, ViewportCommand},
};
use std::{path::PathBuf, thread, time::Duration};

const NAV: &[(&str, &str)] = &[
    ("\u{e8a5}", "All notes"),
    ("\u{e718}", "Pinned"),
    ("\u{e82d}", "Notebooks"),
    ("\u{e74d}", "Trash"),
];
const SEARCH: &str = "note-search";
const TITLE: &str = "note-title";
const TAGS: &str = "note-tags";
const BODY: &str = "note-body";

fn main() {
    pulse_ui::run("Notes", |_, shell| Notes {
        state: State::open(shell.dir.clone(), None),
        shell,
    });
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct Notes {
    shell: Shell,
    state: State,
}

enum State {
    Opening {
        job: thread::JoinHandle<State>,
        restoring: bool,
    },
    Failed(String),
    Recovery(store::Recovery),
    Ready(Box<Workspace>),
}

impl State {
    fn open(root: PathBuf, recovery: Option<store::Recovery>) -> Self {
        let restoring = recovery.is_some();
        let job = thread::Builder::new()
            .name("Library".into())
            .spawn(move || {
                let result = match recovery {
                    Some(copy) => store::recover(&root, copy),
                    None => store::open(&root),
                };
                match result {
                    Ok(store::Opened::Ready(library, bytes)) => {
                        Self::Ready(Box::new(Workspace::new(library, bytes)))
                    }
                    Ok(store::Opened::Recover(copy)) => Self::Recovery(copy),
                    Err(message) => Self::Failed(message),
                }
            });
        match job {
            Ok(job) => Self::Opening { job, restoring },
            Err(e) => Self::Failed(format!("Cannot start library reader: {e}")),
        }
    }
}

impl Notes {
    fn startup(&mut self, ctx: &Context) {
        self.shell.nav(ctx, &mut 0, &[], "");
        let t = self.shell.t;
        let mut retry = false;
        let mut restore = false;
        pulse_ui::body(t).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Local library");
                ui.add_space(8.);
                pulse_ui::panel(ui, t, |ui| {
                    match &self.state {
                        State::Opening { restoring, .. } => {
                            if *restoring && ctx.input(|i| i.viewport().close_requested()) {
                                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                            }
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(if *restoring { "Restoring the previous copy…" } else { "Opening notes…" });
                            });
                            ctx.request_repaint_after(Duration::from_millis(30));
                            return;
                        }
                        State::Recovery(copy) => {
                            ui.label(pulse_ui::section("A previous copy is available"));
                            ui.colored_label(t.warning, &copy.reason);
                            ui.label(format!("The last valid copy contains {} notes, including Trash. It may not include your latest edits. Restoring first archives any damaged file alongside the library.", copy.count));
                            if pulse_ui::primary(ui, t, "Restore previous copy").clicked() { restore = true; }
                        }
                        State::Failed(message) => {
                            ui.label(pulse_ui::section("Couldn’t open the library"));
                            ui.colored_label(t.danger, message);
                            ui.label("No new library was created. Check folder access or close Notes and make a safe copy of the files. To restore a library backup, place it here as notes.json. Move unreadable files out of this folder before retrying.");
                        }
                        State::Ready(_) => unreachable!(),
                    }
                    ui.separator();
                    let path = self.shell.dir.display().to_string();
                    ui.add(egui::Label::new(&path).selectable(true).wrap());
                    ui.horizontal(|ui| {
                        retry = ui.button("Retry").clicked();
                        if ui.button("Copy folder path").clicked() {
                            ctx.copy_text(path);
                            self.shell.notice("Folder path copied");
                        }
                    });
                });
            });
        });
        if restore
            && let State::Recovery(copy) =
                std::mem::replace(&mut self.state, State::Failed(String::new()))
        {
            self.state = State::open(self.shell.dir.clone(), Some(copy));
        } else if retry {
            self.state = State::open(self.shell.dir.clone(), None);
        }
    }
}

impl eframe::App for Notes {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        if matches!(&self.state, State::Opening { job, .. } if job.is_finished())
            && let State::Opening { job, restoring } =
                std::mem::replace(&mut self.state, State::Failed(String::new()))
        {
            self.state = job
                .join()
                .unwrap_or_else(|_| State::Failed("Library reader stopped unexpectedly.".into()));
            if restoring && matches!(self.state, State::Ready(_)) {
                self.shell.notice("Restored the previous library copy");
            }
        }
        if let State::Ready(workspace) = &mut self.state {
            workspace.update(ctx, frame, &mut self.shell);
        } else {
            self.startup(ctx);
        }
        self.shell.finish(ctx);
    }
}

enum Action {
    New,
    Find,
    Next(bool),
    Pin,
    Trash,
    Restore,
    Purge,
    Book(Option<u64>),
    RemoveBook(u64),
    OpenBook(u64),
    Import,
    Export,
    Save,
    Backup,
    Library,
    SaveError,
    Clear,
}

struct Workspace {
    library: Library,
    index: Index,
    saves: Autosave,
    page: usize,
    filter: Filter,
    visible: Vec<usize>,
    selected: Option<u64>,
    editor_id: Option<u64>,
    focus: Option<&'static str>,
    reveal: bool,
    dialog: Option<Dialog>,
    transfer: Option<Transfer>,
    closing: bool,
    exiting: bool,
}

impl Workspace {
    fn new(library: Library, disk: Option<store::Bytes>) -> Self {
        let index = Index::build(&library);
        let filter = Filter::default();
        let visible = index.select(&library, ALL, &filter);
        let selected = visible.first().map(|&i| library.notes[i].id);
        Self {
            library,
            index,
            saves: Autosave::new(disk),
            page: ALL,
            filter,
            visible,
            selected,
            editor_id: None,
            focus: None,
            reveal: false,
            dialog: None,
            transfer: None,
            closing: false,
            exiting: false,
        }
    }

    fn active(&self) -> Option<usize> {
        self.selected.and_then(|id| self.library.note_index(id))
    }

    fn refresh(&mut self, keep_editing: bool) {
        self.visible = self.index.select(&self.library, self.page, &self.filter);
        if !self
            .active()
            .is_some_and(|i| keep_editing || self.visible.contains(&i))
        {
            self.selected = self.visible.first().map(|&i| self.library.notes[i].id);
        }
        if !keep_editing {
            self.reveal = true;
        }
    }

    fn open_book(&mut self, id: u64) {
        self.page = ALL;
        self.filter.clear();
        self.filter.books.insert(id);
        self.selected = None;
        self.refresh(false);
    }

    fn create(&mut self) -> Result<(), String> {
        let book = self.filter.destination();
        let tag = if self.page == TRASH {
            ""
        } else {
            self.filter.tag.as_deref().unwrap_or("")
        };
        let id = self.library.add(
            vec![Draft::default()],
            book,
            tag,
            self.page == PINNED,
            now(),
        )?;
        self.index.extend(&self.library);
        self.saves.changed();
        if matches!(self.page, BOOKS | TRASH) {
            self.page = ALL;
            self.filter.clear();
        }
        if self.filter.books.len() > 1 {
            self.filter.books.clear();
        }
        self.filter.query.clear();
        self.selected = Some(id);
        self.focus = Some(TITLE);
        self.refresh(false);
        Ok(())
    }

    fn add_import(&mut self, drafts: Vec<Draft>, book: u64) -> Result<(), String> {
        let first = self.library.add(drafts, book, "", false, now())?;
        self.index.extend(&self.library);
        self.saves.changed();
        self.open_book(book);
        self.selected = Some(first);
        Ok(())
    }

    fn toggle_pin(&mut self) {
        if let Some(i) = self.active()
            && self.library.notes[i].trashed.is_none()
        {
            let n = &mut self.library.notes[i];
            n.pinned = !n.pinned;
            self.saves.changed();
            self.refresh(false);
        }
    }

    fn trash(&mut self) {
        if let Some(id) = self.selected {
            self.library.trash(id, now());
            self.saves.changed();
            self.refresh(false);
        }
    }

    fn restore(&mut self) {
        if let Some(id) = self.selected {
            self.library.restore(id);
            self.page = ALL;
            self.filter.clear();
            self.saves.changed();
            self.refresh(false);
        }
    }

    fn next(&mut self, back: bool) {
        if self.visible.is_empty() {
            return;
        }
        let current = self
            .active()
            .and_then(|i| self.visible.iter().position(|&j| i == j));
        let len = self.visible.len();
        let next = current.map_or(0, |i| (i + if back { len - 1 } else { 1 }) % len);
        self.selected = Some(self.library.notes[self.visible[next]].id);
        self.reveal = true;
    }

    fn shortcut(&self, ctx: &Context) -> Option<Action> {
        let ctrl = Modifiers::CTRL;
        for (mods, key, command) in [
            (ctrl | Modifiers::SHIFT, Key::N, Action::Book(None)),
            (ctrl, Key::N, Action::New),
            (ctrl, Key::F, Action::Find),
            (ctrl, Key::I, Action::Import),
            (ctrl, Key::S, Action::Save),
            (ctrl, Key::E, Action::Export),
            (ctrl, Key::P, Action::Pin),
            (ctrl, Key::PageDown, Action::Next(false)),
            (ctrl, Key::PageUp, Action::Next(true)),
        ] {
            if ctx.input_mut(|i| i.modifiers.matches_exact(mods) && i.consume_key(mods, key)) {
                return Some(command);
            }
        }
        None
    }

    fn update(&mut self, ctx: &Context, frame: &eframe::Frame, shell: &mut Shell) {
        self.poll_transfer(ctx, shell);
        if self.exiting {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.saves.dirty() && self.transfer.is_none() {
                self.exiting = true;
                return;
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = None;
            self.closing = true;
        }

        let old_page = self.page;
        shell.nav(
            ctx,
            &mut self.page,
            NAV,
            "Ctrl+N   New note\nCtrl+F   Search\nCtrl+I   Import\nCtrl+E   Export",
        );
        if self.page != old_page {
            self.filter.clear();
            self.refresh(false);
        }
        let enabled = self.dialog.is_none() && self.transfer.is_none() && !self.closing;
        let mut action = if enabled { self.shortcut(ctx) } else { None };
        ctx.input_mut(|i| {
            for event in &mut i.events {
                if let egui::Event::Paste(s) = event
                    && s.contains('\r')
                {
                    *s = s.replace("\r\n", "\n").replace('\r', "\n");
                }
            }
        });
        self.canvas(ctx, shell, enabled, &mut action);
        if enabled && self.dialog.is_none() {
            let paths = pulse_ui::dropped(ctx);
            if !paths.is_empty() {
                self.choose_import(paths);
            } else if let Some(action) = action {
                self.act(ctx, frame, shell, action);
                ctx.request_repaint();
            }
        }
        let flush = self.closing || !ctx.input(|i| i.focused);
        self.saves.tick(ctx, &shell.dir, &self.library, flush);
        self.modals(ctx, frame, shell);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_inside_a_filter_and_restores_the_same_note_after_trash() {
        let mut w = Workspace::new(Library::default(), None);
        let id = w.library.name_book(None, "Work").unwrap();
        w.open_book(id);
        w.page = PINNED;
        w.filter.tag = Some("travel".into());
        w.filter.query = "not yet typed".into();
        w.create().unwrap();
        let selected = w.selected;
        let note = &w.library.notes[w.active().unwrap()];
        assert!(note.pinned);
        assert_eq!(note.tags, "travel");
        assert_eq!(note.book, id);
        assert!(w.saves.dirty());
        w.trash();
        assert!(w.visible.is_empty());
        w.page = TRASH;
        w.refresh(false);
        w.restore();
        assert_eq!(w.selected, selected);
        assert_eq!(w.page, ALL);
        assert_eq!(w.visible.len(), 1);
    }

    #[test]
    fn filtered_edits_do_not_switch_notes_mid_sentence() {
        let mut w = Workspace::new(Library::default(), None);
        w.add_import(
            vec![
                Draft {
                    title: "A".into(),
                    body: "match".into(),
                },
                Draft {
                    title: "B".into(),
                    body: "match".into(),
                },
            ],
            library::INBOX,
        )
        .unwrap();
        w.filter.query = "match".into();
        w.refresh(false);
        let before = w.selected;
        let i = w.active().unwrap();
        w.library.notes[i].body = "changed".into();
        w.index.update(&w.library, i);
        w.refresh(true);
        assert_eq!(w.selected, before);
        assert_eq!(w.visible.len(), 1);
        w.refresh(false);
        assert_ne!(w.selected, before);
    }
}
