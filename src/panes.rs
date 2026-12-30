use crate::{
    Action, BODY, BOOKS, NAV, SEARCH, TAGS, TITLE, TRASH, Workspace,
    library::{self, INBOX, Library, Note, Order},
    now,
};
use pulse_ui::{
    Palette, Shell, bold,
    egui::{
        self, Align, Button, ComboBox, Context, FontId, Frame, Key, Label, Layout, Margin,
        Modifiers, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, WidgetInfo, WidgetType,
        text::{CCursorRange, LayoutJob, TextFormat},
        vec2,
    },
    glyph_button, primary, small,
};

fn date(time: i64, compact: bool) -> String {
    chrono::DateTime::from_timestamp_millis(time).map_or_else(
        || "Unknown date".into(),
        |dt| {
            let format = if compact { "%b %e" } else { "%b %e, %Y  %H:%M" };
            dt.with_timezone(&chrono::Local).format(format).to_string()
        },
    )
}

fn book_color(t: Palette, id: u64) -> egui::Color32 {
    t.series[id as usize % t.series.len()]
}

pub fn book_picker(ui: &mut Ui, lib: &Library, id: &mut u64, width: f32) {
    let current = lib.book_name(*id);
    ComboBox::from_id_salt("destination")
        .width(width)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            ui.set_width(245.);
            for book in &lib.books {
                ui.selectable_value(id, book.id, &book.name);
            }
        })
        .response
        .on_hover_text(format!("Notebook: {current}"));
}

fn time_label(ui: &mut Ui, t: Palette, note: &Note) {
    let when = if let Some(time) = note.trashed {
        format!("Trashed {}", date(time, false))
    } else {
        format!("Edited {}", date(note.updated, false))
    };
    ui.add(Label::new(small(t, when)).truncate())
        .on_hover_text(format!("Created {}", date(note.created, false)));
}

fn note_row(ui: &mut Ui, t: Palette, note: &Note, book: &str, selected: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 80.), Sense::click());
    r.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            note.label(),
        )
    });
    let bg = if selected {
        t.hover
    } else if r.hovered() || r.has_focus() {
        t.surface
    } else {
        t.panel
    };
    ui.painter().rect_filled(rect, 9, bg);
    if selected || r.has_focus() {
        let stripe = Rect::from_min_size(rect.min + vec2(1., 10.), vec2(3., 60.));
        ui.painter().rect_filled(stripe, 2, t.accent);
    }
    let line = |y: f32, left: f32, right: f32| {
        Rect::from_min_size(
            rect.min + vec2(left, y),
            vec2((rect.width() - left - right).max(1.), 21.),
        )
    };
    if note.pinned {
        pulse_ui::text(
            ui,
            line(6., 12., 8.),
            "\u{e718}",
            pulse_ui::symbol(14.),
            t.accent,
            Align::Max,
        );
    }
    pulse_ui::text(
        ui,
        line(6., 12., if note.pinned { 32. } else { 8. }),
        note.label(),
        bold(16.),
        if selected { t.accent } else { t.ink },
        Align::Min,
    );
    let snippet: String = note
        .body
        .trim_start()
        .chars()
        .take(100)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let preview = if snippet.is_empty() {
        "No text yet"
    } else {
        &snippet
    };
    pulse_ui::text(
        ui,
        line(28., 12., 8.),
        preview,
        FontId::proportional(14.),
        t.sub,
        Align::Min,
    );
    let color = book_color(t, note.book);
    ui.painter()
        .circle_filled(rect.min + vec2(16., 62.), 3.5, color);
    pulse_ui::text(ui, line(51., 26., 70.), book, bold(12.), color, Align::Min);
    pulse_ui::text(
        ui,
        line(51., 10., 9.),
        &date(note.trashed.unwrap_or(note.updated), true),
        FontId::proportional(12.),
        t.sub,
        Align::Max,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Workspace {
    fn error_bar(&self, ui: &mut Ui, t: Palette, action: &mut Option<Action>) {
        if let Some(error) = &self.saves.error {
            Frame::NONE
                .fill(t.panel)
                .stroke(egui::Stroke::new(1_f32, t.danger))
                .corner_radius(9)
                .inner_margin(6)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.colored_label(t.danger, "Changes not saved");
                        if ui.button("Details").on_hover_text(error).clicked() {
                            *action = Some(Action::SaveError);
                        }
                        if ui.button("Retry save").clicked() {
                            *action = Some(Action::Save);
                        }
                        if ui.button("Save separate copy…").clicked() {
                            *action = Some(Action::Backup);
                        }
                    });
                });
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, t: Palette, enabled: bool, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            if primary(ui, t, "+ New note")
                .on_hover_text("Ctrl+N")
                .clicked()
            {
                *action = Some(Action::New);
            }
            let width = (ui.available_width() - 250.).max(100.);
            let mut search = TextEdit::singleline(&mut self.filter.query)
                .id(SEARCH.into())
                .desired_width(width)
                .min_size(vec2(0., 36.))
                .margin(Margin::symmetric(10, 8))
                .char_limit(160)
                .hint_text("Search notes  ·  Ctrl+F")
                .interactive(enabled)
                .show(ui);
            if self.focus == Some(SEARCH) && enabled {
                search.response.request_focus();
                search
                    .state
                    .cursor
                    .set_char_range(Some(CCursorRange::select_all(&search.galley)));
                search.state.store(ui.ctx(), search.response.id);
                self.focus = None;
            }
            let escape = enabled
                && (search.response.has_focus() || search.response.lost_focus())
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            if escape || glyph_button(ui, "\u{e711}", "Clear search").clicked() {
                self.filter.query.clear();
                self.refresh(false);
            } else if search.response.changed() {
                self.refresh(false);
            }
            if ui
                .button("Import…")
                .on_hover_text("Import text or Markdown  (Ctrl+I)")
                .clicked()
            {
                *action = Some(Action::Import);
            }
            if ui
                .button("Library")
                .on_hover_text("Storage, backup and notebook tools")
                .clicked()
            {
                *action = Some(Action::Library);
            }
        });
    }

    fn filters(&mut self, ui: &mut Ui, t: Palette, action: &mut Option<Action>) {
        let mut changed = false;
        ui.horizontal(|ui| {
            let width = ui.available_width();
            let books = &mut self.filter.books;
            let label = match books.len() {
                0 => "All notebooks".to_owned(),
                1 => self.library.book_name(*books.first().unwrap()).to_owned(),
                n => format!("{n} notebooks"),
            };
            ComboBox::from_id_salt("filter-notebooks")
                .width((width * 0.29).clamp(160., 280.))
                .truncate()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.set_width(255.);
                    if ui
                        .selectable_label(books.is_empty(), "All notebooks")
                        .clicked()
                    {
                        books.clear();
                        changed = true;
                    }
                    ui.separator();
                    for book in &self.library.books {
                        let mut checked = books.contains(&book.id);
                        if ui.checkbox(&mut checked, &book.name).changed() {
                            if checked {
                                books.insert(book.id);
                            } else {
                                books.remove(&book.id);
                            }
                            changed = true;
                        }
                    }
                    ui.separator();
                    if ui.button("+ New notebook").clicked() {
                        *action = Some(Action::Book(None));
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Choose one or more notebooks");
            ComboBox::from_id_salt("filter-tag")
                .width((width * 0.25).clamp(130., 230.))
                .height(280.)
                .truncate()
                .selected_text(self.filter.tag.as_deref().unwrap_or("All tags"))
                .show_ui(ui, |ui| {
                    ui.set_width(235.);
                    changed |= ui
                        .selectable_value(&mut self.filter.tag, None, "All tags")
                        .changed();
                    let tags = self.index.tags(&self.library, self.page);
                    if tags.is_empty() {
                        ui.label(small(
                            t,
                            "Add comma-separated tags to a note to filter here.",
                        ));
                    } else {
                        ScrollArea::vertical()
                            .id_salt("tag-choices")
                            .max_height(195.)
                            .show_rows(ui, 30., tags.len(), |ui, rows| {
                                ui.spacing_mut().interact_size.y = 30.;
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                                for i in rows {
                                    changed |= ui
                                        .selectable_value(
                                            &mut self.filter.tag,
                                            Some(tags[i].clone()),
                                            &tags[i],
                                        )
                                        .changed();
                                }
                            });
                    }
                });
            if ui
                .add_enabled(self.filter.active(), Button::new("Reset"))
                .on_hover_text("Clear all filters")
                .clicked()
            {
                self.filter.clear();
                changed = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = if self.saves.error.is_some() {
                    t.danger
                } else if self.saves.dirty() {
                    t.warning
                } else {
                    t.series[0]
                };
                if ui
                    .add(
                        Button::new(
                            RichText::new(self.saves.label())
                                .font(bold(13.))
                                .color(color),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Library and autosave details  ·  Ctrl+S saves now")
                    .clicked()
                {
                    *action = Some(if self.saves.error.is_some() {
                        Action::SaveError
                    } else {
                        Action::Library
                    });
                }
            });
        });
        if changed {
            self.refresh(false);
        }
    }

    fn list(&mut self, ui: &mut Ui, t: Palette) {
        let count = self.visible.len();
        let mut order = self.filter.order;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  {count}", NAV[self.page].1)).font(bold(15.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = match order {
                    Order::Recent => "Recent",
                    Order::Title => "Title",
                    Order::Created => "Created",
                };
                ui.spacing_mut().button_padding.x = 6.;
                ui.menu_button(format!("{name} ▾"), |ui| {
                    for (value, text) in [
                        (Order::Recent, "Recently edited"),
                        (Order::Title, "Title A–Z"),
                        (Order::Created, "Newest created"),
                    ] {
                        if ui.selectable_value(&mut order, value, text).clicked() {
                            ui.close();
                        }
                    }
                });
            });
        });
        if order != self.filter.order {
            self.filter.order = order;
            self.refresh(false);
        }
        ui.separator();
        if count == 0 {
            ui.label(small(
                t,
                if self.filter.active() {
                    "No matches for these filters."
                } else {
                    "No notes in this view."
                },
            ));
            return;
        }
        ui.spacing_mut().item_spacing.y = 4.;
        let mut area = ScrollArea::vertical()
            .id_salt("note-list")
            .auto_shrink([false; 2]);
        if std::mem::take(&mut self.reveal) {
            let row = self
                .active()
                .and_then(|a| self.visible.iter().position(|&i| i == a))
                .unwrap_or(0);
            let offset = (row as f32 * 84. - ui.available_height() * 0.35).max(0.);
            area = area.vertical_scroll_offset(offset);
        }
        area.show_rows(ui, 80., count, |ui, rows| {
            for row in rows {
                let n = &self.library.notes[self.visible[row]];
                let response = ui
                    .push_id(n.id, |ui| {
                        note_row(
                            ui,
                            t,
                            n,
                            self.library.book_name(n.book),
                            self.selected == Some(n.id),
                        )
                    })
                    .inner;
                if response.clicked() {
                    self.selected = Some(n.id);
                }
            }
        });
    }

    fn empty(&self, ui: &mut Ui, t: Palette, action: &mut Option<Action>) {
        let filtered = self.filter.active();
        let empty_book = self.filter.books.len() == 1
            && self.filter.tag.is_none()
            && self.filter.query.trim().is_empty()
            && self.page == library::ALL;
        let (title, detail) = if empty_book {
            (
                "This notebook is empty",
                "Create a note here, or use Import to bring in text and Markdown files.",
            )
        } else if filtered {
            (
                "No matching notes",
                "Try another search, change the selected notebooks or reset the filters.",
            )
        } else if self.page == TRASH {
            (
                "Trash is empty",
                "Notes you move to Trash stay here until you restore or permanently delete them.",
            )
        } else if self.page == library::PINNED {
            (
                "Nothing pinned yet",
                "Pin an important note in All notes, or start a pinned note here.",
            )
        } else {
            (
                "Your first note",
                "Write a quick thought or drop .txt and .md files here. Changes save automatically on this PC.",
            )
        };
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.17).clamp(8., 95.));
            ui.label(
                RichText::new(NAV[self.page].0)
                    .font(pulse_ui::symbol(34.))
                    .color(t.accent),
            );
            ui.label(pulse_ui::section(title));
            ui.add(Label::new(small(t, detail)).wrap());
            if filtered && ui.button("Clear filters").clicked() {
                *action = Some(Action::Clear);
            }
            if self.page != TRASH && primary(ui, t, "New note").clicked() {
                *action = Some(Action::New);
            }
        });
    }

    fn trashed_note(&self, ui: &mut Ui, t: Palette, n: &Note, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            if primary(ui, t, "Restore").clicked() {
                *action = Some(Action::Restore);
            }
            if ui.button("Export…").clicked() {
                *action = Some(Action::Export);
            }
            if ui
                .button(RichText::new("Delete forever…").color(t.danger))
                .clicked()
            {
                *action = Some(Action::Purge);
            }
        });
        time_label(ui, t, n);
        ui.separator();
        ScrollArea::vertical()
            .id_salt(("trash-note", n.id))
            .show(ui, |ui| {
                ui.label(RichText::new(n.label()).font(bold(23.)));
                ui.label(small(
                    t,
                    format!("{}   {}", self.library.book_name(n.book), n.tags),
                ));
                ui.add(Label::new(&n.body).wrap().selectable(true));
            });
    }

    fn editor(
        &mut self,
        ui: &mut Ui,
        shell: &mut Shell,
        enabled: bool,
        action: &mut Option<Action>,
    ) {
        let t = shell.t;
        let Some(index) = self.active() else {
            self.editor_id = None;
            self.empty(ui, t, action);
            return;
        };
        let current = &self.library.notes[index];
        if current.trashed.is_some() {
            self.trashed_note(ui, t, current, action);
            return;
        }
        let switched = self.editor_id != self.selected;
        if switched {
            // The same three fields are reused, but undo must never cross notes.
            for id in [TITLE, TAGS, BODY] {
                TextEdit::store_state(ui.ctx(), id.into(), Default::default());
            }
            self.editor_id = self.selected;
        }
        let mut note = current.clone();
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 235.).clamp(100., 300.);
            book_picker(ui, &self.library, &mut note.book, width);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glyph_button(ui, "\u{e74d}", "Move to Trash").clicked() {
                    *action = Some(Action::Trash);
                }
                if ui.button("Export…").on_hover_text("Ctrl+E").clicked() {
                    *action = Some(Action::Export);
                }
                if ui
                    .selectable_label(note.pinned, if note.pinned { "Unpin" } else { "Pin" })
                    .on_hover_text("Ctrl+P")
                    .clicked()
                {
                    *action = Some(Action::Pin);
                }
            });
        });
        let title = ui.add(
            TextEdit::singleline(&mut note.title)
                .id(TITLE.into())
                .interactive(enabled)
                .font(bold(24.))
                .hint_text("Untitled note")
                .frame(false)
                .desired_width(f32::INFINITY)
                .char_limit(library::MAX_TITLE + 1),
        );
        if enabled
            && (self.focus == Some(TITLE)
                || (title.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))))
        {
            if self.focus == Some(TITLE) {
                title.request_focus();
                self.focus = None;
            } else {
                self.focus = Some(BODY);
            }
        }
        ui.horizontal(|ui| {
            ui.label(small(t, "Tags"));
            ui.add(
                TextEdit::singleline(&mut note.tags)
                    .id(TAGS.into())
                    .interactive(enabled)
                    .hint_text("Separate with commas")
                    .desired_width(f32::INFINITY)
                    .char_limit(library::MAX_TAGS + 1),
            );
        });
        ui.separator();
        let height = (ui.available_height() - 32.).max(70.);
        let mut scroll = ScrollArea::vertical()
            .id_salt("writing")
            .max_height(height)
            .auto_shrink([false; 2]);
        if switched {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show(ui, |ui| {
            let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width| {
                let mut job = LayoutJob::default();
                job.wrap.max_width = width;
                job.append(
                    text.as_str(),
                    0.,
                    TextFormat {
                        font_id: FontId::proportional(17.),
                        line_height: Some(24.),
                        color: t.ink,
                        ..Default::default()
                    },
                );
                ui.painter().layout_job(job)
            };
            let body = ui.add(
                TextEdit::multiline(&mut note.body)
                    .id(BODY.into())
                    .interactive(enabled)
                    .desired_width(f32::INFINITY)
                    .desired_rows(1)
                    .min_size(vec2(0., height))
                    .frame(false)
                    .char_limit(library::MAX_BODY + 1)
                    .hint_text("Write a note…")
                    .layouter(&mut layout),
            );
            if enabled && self.focus == Some(BODY) {
                body.request_focus();
                self.focus = None;
            }
        });
        ui.spacing_mut().interact_size.y = 23.;
        ui.horizontal(|ui| {
            if !self.visible.contains(&index) {
                if ui.small_button("Outside filters · Show all").clicked() {
                    *action = Some(Action::Clear);
                }
            } else {
                ui.label(small(
                    t,
                    format!("{} words", note.body.split_whitespace().count()),
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    time_label(ui, t, &note)
                });
            }
        });
        if enabled && &note != current {
            match self.library.edit(index, note, now()) {
                Ok(()) => {
                    self.index.update(&self.library, index);
                    self.saves.changed();
                    self.refresh(true);
                }
                Err(message) => shell.notice(format!("Edit not applied. {message}")),
            }
            ui.ctx().request_repaint();
        }
    }

    fn books(&self, ui: &mut Ui, t: Palette, action: &mut Option<Action>) {
        pulse_ui::header(ui, "Notebooks", |ui| {
            if primary(ui, t, "+ New notebook")
                .on_hover_text("Ctrl+Shift+N")
                .clicked()
            {
                *action = Some(Action::Book(None));
            }
            if ui.button("Library").clicked() {
                *action = Some(Action::Library);
            }
        });
        ui.label(small(t, "Open a notebook to work inside it. Use the notebook picker in All notes to show several at once."));
        ScrollArea::vertical().id_salt("book-list").show(ui, |ui| {
            for book in &self.library.books {
                let mut count = 0;
                let mut trash = 0;
                for n in self.library.notes.iter().filter(|n| n.book == book.id) {
                    if n.trashed.is_some() { trash += 1; } else { count += 1; }
                }
                pulse_ui::card(t).inner_margin(10).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("\u{e82d}").font(pulse_ui::symbol(23.)).color(book_color(t, book.id)));
                        let width = (ui.available_width() - 250.).max(130.);
                        ui.allocate_ui_with_layout(vec2(width, 50.), Layout::top_down(Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.add(Label::new(pulse_ui::section(&book.name)).truncate());
                            ui.label(small(t, format!("{count} notes  ·  {trash} in Trash")));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Open").clicked() { *action = Some(Action::OpenBook(book.id)); }
                            if book.id != INBOX {
                                if ui.button("Rename").clicked() { *action = Some(Action::Book(Some(book.id))); }
                                if ui.add_enabled(count + trash == 0, Button::new("Remove"))
                                    .on_disabled_hover_text("Move all notes out, including Trash, before removing this notebook.").clicked() {
                                    *action = Some(Action::RemoveBook(book.id));
                                }
                            }
                        });
                    });
                });
            }
        });
    }

    pub fn canvas(
        &mut self,
        ctx: &Context,
        shell: &mut Shell,
        enabled: bool,
        action: &mut Option<Action>,
    ) {
        let t = shell.t;
        let margin = if ctx.content_rect().width() < 970. {
            12
        } else {
            18
        };
        let canvas = Frame::NONE.fill(t.base).inner_margin(Margin::same(margin));
        egui::CentralPanel::default().frame(canvas).show(ctx, |ui| {
            if !enabled {
                ui.disable();
            }
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            self.error_bar(ui, t, action);
            if self.page == BOOKS {
                self.books(ui, t, action);
                return;
            }
            self.toolbar(ui, t, enabled, action);
            self.filters(ui, t, action);
            let width = (ui.available_width() * 0.34).clamp(224., 330.);
            let height = ui.available_height();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(width, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        pulse_ui::card(t).inner_margin(8).show(ui, |ui| {
                            ui.take_available_space();
                            self.list(ui, t);
                        });
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        pulse_ui::card(t)
                            .inner_margin(Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.take_available_space();
                                self.editor(ui, shell, enabled, action);
                            });
                    },
                );
            });
        });
    }
}
