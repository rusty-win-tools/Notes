use crate::{
    library::Library,
    store::{self, Bytes},
};
use pulse_ui::egui::Context;
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_millis(350);
const INTERVAL: Duration = Duration::from_secs(2);

struct Write {
    revision: u64,
    worker: thread::JoinHandle<Result<Bytes, String>>,
}

pub struct Autosave {
    expected: Option<Bytes>,
    revision: u64,
    saved: u64,
    first: Option<Instant>,
    due: Option<Instant>,
    write: Option<Write>,
    pub error: Option<String>,
}

impl Autosave {
    pub fn new(expected: Option<Bytes>) -> Self {
        Self {
            expected,
            revision: 0,
            saved: 0,
            first: None,
            due: None,
            write: None,
            error: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.revision != self.saved
    }

    pub fn label(&self) -> &'static str {
        if self.error.is_some() {
            "Not saved"
        } else if self.write.is_some() {
            "Saving…"
        } else if self.dirty() {
            "Pending"
        } else if self.expected.is_none() {
            "Autosave on"
        } else {
            "Saved locally"
        }
    }

    pub fn changed(&mut self) {
        self.schedule(Instant::now());
    }

    fn schedule(&mut self, now: Instant) {
        self.revision += 1;
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + IDLE).min(first + INTERVAL));
    }

    pub fn flush(&mut self) {
        self.error = None;
        self.due = Some(Instant::now());
    }

    fn completed(&mut self, revision: u64, result: Result<Bytes, String>) {
        match result {
            Ok(bytes) => {
                self.expected = Some(bytes);
                // Changes made after this immutable snapshot still need a save.
                self.saved = revision;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn tick(&mut self, ctx: &Context, root: &Path, library: &Library, force: bool) {
        if self.write.as_ref().is_some_and(|w| w.worker.is_finished()) {
            let w = self.write.take().unwrap();
            let result = w.worker.join().unwrap_or_else(|_| {
                Err("Autosave stopped unexpectedly. Your changes are still in memory.".into())
            });
            self.completed(w.revision, result);
            ctx.request_repaint();
        }
        if self.write.is_none() && self.dirty() && self.error.is_none() {
            if !force
                && let Some(wait) = self
                    .due
                    .and_then(|due| due.checked_duration_since(Instant::now()))
            {
                ctx.request_repaint_after(wait);
                return;
            }
            self.first = None;
            self.due = None;
            let root = root.to_path_buf();
            let snapshot = library.clone();
            let expected = self.expected.clone();
            match thread::Builder::new()
                .name("Autosave".into())
                .spawn(move || store::save(&root, expected, &snapshot))
            {
                Ok(worker) => {
                    self.write = Some(Write {
                        revision: self.revision,
                        worker,
                    })
                }
                Err(e) => self.error = Some(format!("Could not start autosave: {e}")),
            }
            ctx.request_repaint();
        }
        if self.write.is_some() {
            ctx.request_repaint_after(Duration::from_millis(35));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Draft, INBOX};

    #[test]
    fn typing_has_a_deadline_and_old_acknowledgements_never_mark_new_edits_saved() {
        let start = Instant::now();
        let mut saves = Autosave::new(None);
        saves.schedule(start);
        assert_eq!(saves.due, Some(start + IDLE));
        for step in 1..20 {
            saves.schedule(start + Duration::from_millis(step * 100));
        }
        assert_eq!(saves.due, Some(start + INTERVAL));
        saves.completed(1, Ok(Vec::new().into()));
        assert!(saves.dirty());
        saves.completed(20, Err("disk full".into()));
        assert!(saves.error.is_some() && saves.dirty());
        saves.flush();
        assert!(saves.error.is_none() && saves.dirty());
        saves.completed(20, Ok(Vec::new().into()));
        assert!(!saves.dirty());
    }

    #[test]
    fn close_flushes_the_latest_edit_while_a_previous_snapshot_is_in_flight() {
        let folder = tempfile::Builder::new()
            .prefix("notes-save-")
            .tempdir_in("src")
            .unwrap();
        let root = folder.path();
        let ctx = Context::default();
        let mut lib = Library::default();
        lib.add(vec![Draft::default()], INBOX, "", false, 1)
            .unwrap();
        let mut saves = Autosave::new(None);
        saves.changed();
        saves.flush();
        saves.tick(&ctx, root, &lib, false);
        lib.notes[0].body = "final edits".into();
        saves.changed();
        let deadline = Instant::now() + Duration::from_secs(8);
        while saves.dirty() {
            assert!(
                Instant::now() < deadline && saves.error.is_none(),
                "{:?}",
                saves.error
            );
            saves.tick(&ctx, root, &lib, true);
            thread::sleep(Duration::from_millis(2));
        }
        let store::Opened::Ready(restored, _) = store::open(root).unwrap() else {
            panic!()
        };
        assert_eq!(restored.notes[0].body, "final edits");
    }
}
