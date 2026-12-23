//! The everyday pop-ups: hyperlinks, New and Select Speech Document, Add
//! Quick Card, an open footnote, and drafts left by a crash.

use cardmirror_core::parse_native;
use eframe::egui::{self, pos2, vec2, Color32, Key, RichText, Sense, Stroke};

use super::{linked, App, Format, Tab};
use crate::chrome::{self, Tokens};
use crate::editor::Editor;

/// Add Quick Card, while it is open.
pub(super) struct QcAdd {
    pub(super) name: String,
    pub(super) tags: Vec<String>,
    /// The tag being typed.
    pub(super) typing: String,
    pub(super) paras: Vec<cardmirror_core::Para>,
    pub(super) error: Option<String>,
    fresh: bool,
}

impl QcAdd {
    pub(super) fn new(name: String, paras: Vec<cardmirror_core::Para>) -> Self {
        QcAdd { name, tags: Vec::new(), typing: String::new(), paras, error: None, fresh: true }
    }

    /// Take the typed tag, unless it is there already.
    pub(super) fn commit(&mut self, raw: &str) {
        let tag = raw.trim().trim_end_matches(',').trim();
        if !tag.is_empty() && !self.tags.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
            self.tags.push(tag.to_string());
        }
        self.typing.clear();
    }

    /// Tags in use that match what is typed and aren't on this card.
    fn suggestions(&self, all: &[String]) -> Vec<String> {
        let q = self.typing.trim().to_lowercase();
        all.iter().filter(|t| !self.tags.iter().any(|x| x.to_lowercase() == t.to_lowercase()) && t.to_lowercase().contains(&q)).take(12).cloned().collect()
    }
}

/// A panel's round tag (`.pmd-qc-add-chip`). True when its × is clicked.
fn chip(ui: &mut egui::Ui, tk: &Tokens, text: &str) -> bool {
    egui::Frame::new().fill(tk.surface).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(10).inner_margin(egui::Margin { left: 8, right: 3, top: 1, bottom: 1 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(RichText::new(text).size(12.8).color(tk.text));
        let (at, r) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::click());
        chrome::paint_icon(ui, at.center(), 12.0, "close", if r.hovered() { tk.text } else { tk.text_muted });
        r.on_hover_text(format!("Remove tag {text}")).clicked()
    }).inner
}

impl App {
    /// Ctrl+K on text with no link asks for the text to show and the address;
    /// Edit Link… for the address alone.
    pub(super) fn link_dialog_ui(&mut self, ctx: &egui::Context) {
        let fresh = self.link_dialog.is_none();
        if fresh {
            if let Some(req) = self.tabs[self.active].editor.link_request.take() {
                let (t, h) = (req.text.clone(), req.href.clone());
                self.link_dialog = Some((self.active, req, t, h));
            }
        }
        let Some((_, req, text, href)) = self.link_dialog.as_mut() else { return };
        let done = if req.edit {
            chrome::prompt(ctx, "edit-link", "Edit link URL", href, "https://…", "Save")
        } else {
            let tk = chrome::tokens(ctx);
            let answer = chrome::route_dialog(ctx, "add-link", 420.0, |ui| {
                let label = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).size(13.6).color(tk.text_muted));
                chrome::route_header(ui, "Add a hyperlink");
                ui.add_space(4.0);
                label(ui, "Text to display");
                ui.add_space(8.0);
                chrome::prompt_field(ui, text, "");
                ui.add_space(6.0);
                label(ui, "Link to");
                ui.add_space(8.0);
                let r = chrome::prompt_field(ui, href, "https://…");
                if fresh {
                    r.request_focus();
                    chrome::select_all(ui.ctx(), r.id, href);
                }
                let ok = chrome::route_buttons(ui, "Add Link", "Cancel");
                if ok == Some(true) && href.trim().is_empty() {
                    // Nowhere to go yet.
                    r.request_focus();
                    return None;
                }
                ok
            });
            answer.unwrap_or(Some(false))
        };
        let Some(ok) = done else { return };
        let (tab, req, text, href) = self.link_dialog.take().unwrap();
        let Some(t) = self.tabs.get_mut(tab) else { return };
        if ok && req.edit {
            if href.trim() != req.href {
                t.editor.set_link(req.from, req.to, &href);
            }
        } else if ok {
            t.editor.apply_link(&req, &text, &href);
        }
        t.editor.request_focus = true;
    }

    pub(super) fn speech_windows(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.speech_prompt.as_mut() {
            let go = chrome::prompt(ctx, "new-speech", "Which speech? (e.g. 1NC, 2AC Round 3 vs Hogwarts)", text, "1NC", "Create");
            if go.is_some() {
                let t = self.speech_prompt.take().unwrap_or_default().trim().to_string();
                if go == Some(true) && !t.is_empty() {
                    // Three panes: the speech doc side (`newSpeechDocInSpeechSlot`),
                    // else ask which slot.
                    if self.settings.workspace && self.settings.prefs.new_speech_in_slot {
                        let side = if self.settings.arrange_speech_left { 0 } else { 2 };
                        self.place(linked::SlotAsk::Speech(t), Some(side), ctx);
                    } else if self.settings.workspace && self.tabs.iter().any(|t| t.path.is_some() || t.editor.dirty) {
                        self.slot_ask = Some(linked::SlotAsk::Speech(t));
                    } else {
                        self.create_speech_doc(&t, ctx);
                    }
                }
            }
        }
        if self.speech_pick {
            let tk = chrome::tokens(ctx);
            // The speech document first, then this window's, then the rest.
            let mut rows: Vec<(bool, bool, u64, String, u64, String)> = Vec::new();
            let mut list = |other: bool, id: u64, name: Option<&str>, active: usize, tabs: &[Tab]| {
                // A window without a name goes by the document it shows.
                let window = name.map_or_else(|| tabs.get(active).map(|t| t.label()).unwrap_or_default(), str::to_string);
                rows.extend(tabs.iter().map(|t| (self.speech != Some(t.uid), other, id, t.label(), t.uid, window.clone())));
            };
            list(false, self.win_id, self.win_name.as_deref(), self.active, &self.tabs);
            for w in &self.others {
                list(true, w.id, w.name.as_deref(), w.active, &w.tabs);
            }
            rows.sort();
            let has = self.speech.is_some_and(|s| rows.iter().any(|r| r.4 == s));
            let width = (ctx.screen_rect().width() * 0.9).min(560.0);
            let frame = egui::Frame::new().fill(tk.bg).corner_radius(8).shadow(egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(90) });
            let mut chosen: Option<Option<u64>> = None;
            let shown = egui::Modal::new(egui::Id::new("select-speech")).backdrop_color(Color32::from_black_alpha(90)).frame(frame).show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut close = false;
                egui::Frame::new().fill(tk.speech_bg).corner_radius(egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }).inner_margin(egui::Margin::symmetric(16, 13)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(chrome::bold("Select Speech Document").size(16.0).color(tk.speech_text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (at, r) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                            chrome::paint_icon(ui, at.center(), 18.0, "close", tk.speech_text.gamma_multiply(if r.hovered() { 0.7 } else { 1.0 }));
                            close = r.on_hover_text("Close").clicked();
                        });
                    });
                });
                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, tk.speech_border));
                egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 12, bottom: 4 }).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new("Pick a doc to receive content sent via the speech commands. Click the current speech doc to unset it.").size(13.6).color(tk.text_muted)).wrap());
                });
                egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() * 0.8 - 150.0).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 4, bottom: 12 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (not, other, _, name, uid, window) in &rows {
                            let two = window != name;
                            let (at, r) = ui.allocate_exact_size(vec2(ui.available_width(), if two { 51.0 } else { 37.0 }), Sense::click());
                            if r.hovered() {
                                ui.painter().rect_filled(at, 6.0, tk.hover);
                            }
                            let (mut x, mut right) = (at.min.x + 10.4, at.max.x - 10.4);
                            let line = at.min.y + 18.5;
                            if !other {
                                let g = ui.painter().layout_no_wrap("This window".into(), egui::FontId::new(11.2, chrome::bold_family()), tk.text_secondary);
                                let pill = egui::Rect::from_min_size(pos2(right - g.size().x - 14.0, at.center().y - 9.0), vec2(g.size().x + 14.0, 18.0));
                                ui.painter().rect(pill, 9.0, tk.surface, Stroke::new(1.0_f32, tk.border_soft), egui::StrokeKind::Inside);
                                ui.painter().galley(pos2(pill.min.x + 7.0, pill.center().y - g.size().y / 2.0), g, tk.text);
                                right = pill.min.x - 8.0;
                            }
                            let write = |x: f32, y: f32, t: &str, size: f32, c: Color32| {
                                let mut j = egui::text::LayoutJob::simple_singleline(t.to_string(), egui::FontId::proportional(size), c);
                                j.wrap = egui::text::TextWrapping::truncate_at_width(right - x);
                                let g = ui.painter().layout_job(j);
                                ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, c);
                            };
                            if two {
                                write(x, at.min.y + 35.5, window, 12.5, tk.text_muted);
                            }
                            if !not {
                                chrome::paint_icon(ui, pos2(x + 7.0, line), 14.4, "mic", tk.speech_text);
                                x += 20.0;
                            }
                            write(x, line, name, 16.0, if *not { tk.text } else { tk.speech_text });
                            if r.clicked() {
                                chosen = Some(not.then_some(*uid));
                            }
                        }
                    });
                });
                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, tk.divider));
                egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 9, bottom: 13 }).show(ui, |ui| {
                    ui.spacing_mut().button_padding = vec2(12.8, 6.4);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.add_enabled_ui(has, |ui| {
                            if chrome::small_button(ui, if has { "Clear speech doc designation" } else { "No speech doc designated" }, 13.6, None, 0.0).clicked() {
                                chosen = Some(None);
                            }
                        });
                    });
                });
                close
            });
            if let Some(c) = chosen {
                self.speech = c;
            }
            if chosen.is_some() || shown.inner || shown.should_close() {
                self.speech_pick = false;
                self.tabs[self.active].editor.request_focus = true;
            }
        }
    }

    /// Add Quick Card (`quick-card-add-ui.ts`). True to save.
    pub(super) fn qc_add_ui(&mut self, ctx: &egui::Context) -> bool {
        let all = crate::quick_cards::distinct_tags(&self.qc.cards);
        let Some(add) = self.qc_add.as_mut() else { return false };
        let tk = chrome::tokens(ctx);
        let answer = chrome::route_dialog(ctx, "add-quick-card", 440.0, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let label = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).size(13.6).color(tk.text_secondary));
            ui.label(chrome::bold("Add Quick Card").size(16.8).color(tk.text));
            let y = ui.cursor().min.y + 4.0;
            ui.painter().hline(ui.max_rect().expand2(vec2(20.0, 0.0)).x_range(), y, Stroke::new(1.0_f32, tk.divider));
            ui.add_space(20.0);
            label(ui, "Name");
            let name = chrome::prompt_field(ui, &mut add.name, "");
            if std::mem::take(&mut add.fresh) {
                name.request_focus();
                chrome::select_all(ui.ctx(), name.id, &add.name);
            }
            ui.add_space(8.0);
            label(ui, "Tags");
            if !add.tags.is_empty() {
                let mut gone = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.8, 4.8);
                    for (i, t) in add.tags.iter().enumerate() {
                        if chip(ui, &tk, t) {
                            gone = Some(i);
                        }
                    }
                });
                if let Some(i) = gone {
                    add.tags.remove(i);
                }
            }
            let was_empty = add.typing.is_empty();
            let tag = chrome::prompt_field(ui, &mut add.typing, "Add a tag…");
            let enter = tag.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            // Enter with a tag typed takes the tag; with none it saves.
            let took = enter && !add.typing.trim().is_empty();
            if took || add.typing.contains(',') {
                for t in std::mem::take(&mut add.typing).split(',') {
                    add.commit(t);
                }
                tag.request_focus();
            }
            if tag.has_focus() && was_empty && ui.input(|i| i.key_pressed(Key::Backspace)) {
                add.tags.pop();
            }
            ui.label(RichText::new("Press Enter or comma to add each tag.").size(11.5).color(tk.text_muted));
            let more = add.suggestions(&all);
            if !more.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.8, 4.8);
                    ui.spacing_mut().button_padding = vec2(8.0, 2.0);
                    for t in more {
                        if crate::chrome::fill_btn(ui, true, egui::Button::new(RichText::new(&t).size(12.5).color(tk.text_muted)).stroke(Stroke::new(1.0_f32, tk.border)).corner_radius(10), Color32::TRANSPARENT).clicked() {
                            add.commit(&t);
                            tag.request_focus();
                        }
                    }
                });
            }
            if let Some(e) = &add.error {
                ui.add(egui::Label::new(RichText::new(e).size(13.1).color(tk.danger)).wrap());
            }
            ui.add_space(16.0);
            let done = chrome::route_buttons(ui, "Save", "Cancel");
            if took { None } else { done }
        });
        match answer {
            Some(None) => false,
            Some(Some(true)) => true,
            _ => {
                self.qc_add = None;
                self.qc_add_link = None;
                false
            }
        }
    }

    /// A clicked footnote or endnote, by its number (`footnote-popover.ts`):
    /// read it, change it, or delete it.
    pub(super) fn note_editor(&mut self, ctx: &egui::Context) {
        let e = &mut self.tabs[self.active].editor;
        let Some(mut n) = e.open_note.take() else { return };
        let Some(at) = n.at else {
            // Not drawn yet.
            e.open_note = Some(n);
            return;
        };
        let Some(note) = e.note_at(n.pos) else { return };
        let locked = e.locked();
        let tk = chrome::tokens(ctx);
        let id = egui::Id::new("open-note");
        let screen = ctx.screen_rect();
        let tall = ctx.memory(|m| m.area_rect(id)).map_or(0.0, |r| r.height());
        let y = if at.max.y + tall + 8.0 > screen.max.y { (at.min.y - tall - 4.0).max(8.0) } else { at.max.y + 4.0 };
        let (mut save, mut delete) = (false, false);
        let fresh = std::mem::take(&mut n.fresh);
        let shown = egui::Area::new(id).order(egui::Order::Foreground).constrain_to(screen.shrink(8.0)).fixed_pos(pos2(at.min.x, y)).show(ctx, |ui| {
            egui::Frame::new().fill(tk.surface).stroke(Stroke::new(1.0_f32, tk.border)).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).shadow(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(60) }).show(ui, |ui| {
                ui.set_max_width(358.0);
                ui.set_min_width(120.0);
                ui.spacing_mut().item_spacing = vec2(5.6, 5.0);
                ui.label(chrome::bold(if n.endnote { "ENDNOTE" } else { "FOOTNOTE" }).size(11.2).color(tk.text_muted));
                egui::ScrollArea::vertical().max_height(screen.height() * 0.4).show(ui, |ui| {
                    if n.editing {
                        let r = ui.add(egui::TextEdit::multiline(&mut n.text).desired_rows(4).desired_width(330.0).font(egui::FontId::proportional(13.6)));
                        if fresh {
                            r.request_focus();
                        }
                    } else if note.content.iter().all(|p| p.is_empty()) {
                        ui.label(RichText::new("(empty note)").size(13.6).italics().color(tk.text_muted));
                    } else {
                        for p in &note.content {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for r in p {
                                    let mut t = if r.bold { chrome::bold(&r.text) } else { RichText::new(&r.text) }.size(13.6);
                                    if r.italic {
                                        t = t.italics();
                                    }
                                    if r.underline {
                                        t = t.underline();
                                    }
                                    match &r.link {
                                        Some(url) => drop(ui.hyperlink_to(t, url)),
                                        None => drop(ui.label(t.color(tk.text))),
                                    }
                                }
                            });
                        }
                    }
                });
                if !locked {
                    let width = ui.min_rect().width();
                    ui.allocate_ui_with_layout(vec2(width, 20.0), egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        ui.spacing_mut().button_padding = vec2(9.6, 2.4);
                        if n.editing {
                            save = chrome::small_button(ui, "Save", 12.5, None, 0.0).clicked();
                        } else {
                            delete = chrome::small_button(ui, "Delete", 12.5, Some(tk.danger), 0.0).clicked();
                            if chrome::small_button(ui, "Edit", 12.5, None, 0.0).clicked() {
                                n.editing = true;
                                n.fresh = true;
                            }
                        }
                    });
                }
            });
        });
        // Clicking away puts it away.
        let away = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p)));
        let e = &mut self.tabs[self.active].editor;
        if delete {
            e.delete_note(n.pos);
            e.request_focus = true;
        } else if save || (away && n.editing && n.text != note.plain_text()) {
            // What was typed is kept, however the box is put away.
            e.set_note_text(n.pos, &n.text);
            e.request_focus |= save;
        } else if !away && !ctx.input(|i| i.key_pressed(Key::Escape)) {
            e.open_note = Some(n);
        } else {
            e.request_focus |= !away;
        }
    }

    /// Drafts a crash left behind (`recovery-ui.ts`), in a strip beside the
    /// outline: save, open or discard each; the ones left alone come back at
    /// the next start.
    pub(super) fn recovery_panel(&mut self, ctx: &egui::Context) {
        if self.recoverable.is_empty() {
            return;
        }
        #[derive(PartialEq)]
        enum Do {
            Save,
            Open,
            Discard,
        }
        let tk = chrome::tokens(ctx);
        let (mut act, mut close) = (None, false);
        egui::SidePanel::left("recovery").exact_width(280.0).resizable(false).frame(egui::Frame::new().fill(tk.bg)).show(ctx, |ui| {
            let rule = |ui: &egui::Ui| ui.painter().hline(ui.max_rect().x_range(), ui.cursor().min.y, Stroke::new(1.0_f32, tk.divider));
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(chrome::bold("Recover drafts").size(15.2).color(tk.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (at, r) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                        chrome::paint_icon(ui, at.center(), 16.0, "close", if r.hovered() { tk.text } else { tk.text_muted });
                        close = r.on_hover_text("Close — drafts left here will reappear next time you launch CardMirror").clicked();
                    });
                });
            });
            rule(ui);
            egui::TopBottomPanel::bottom("recovery-close").frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 9))).show_inside(ui, |ui| {
                ui.spacing_mut().button_padding = vec2(13.6, 5.6);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| close |= chrome::small_button(ui, "Close", 13.1, None, 0.0).clicked());
            });
            egui::Frame::new().inner_margin(egui::Margin { left: 14, right: 14, top: 8, bottom: 6 }).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("These drafts weren't saved last time. Save writes the draft to disk without opening it; Open loads it into the editor for inspection; Discard deletes it. Drafts you skip will reappear next launch.").size(12.5).color(tk.text_muted)).wrap());
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 9, right: 9, top: 5, bottom: 8 }).show(ui, |ui| {
                    for (i, d) in self.recoverable.iter().enumerate() {
                        egui::Frame::new().stroke(Stroke::new(1.0_f32, tk.divider)).corner_radius(6).inner_margin(egui::Margin::symmetric(11, 9)).show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(5.6, 3.2);
                            ui.set_width(ui.available_width());
                            let name = ui.add(egui::Label::new(RichText::new(&d.title).size(14.4).color(tk.text)).truncate());
                            if let Some(p) = &d.original {
                                name.on_hover_text(p.display().to_string());
                            }
                            let ago = std::fs::metadata(&d.cmir).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or_else(String::new, |e| crate::disk::relative_time(e.as_secs_f64()));
                            let ext = d.original.as_ref().and_then(|p| p.extension()).map_or("docx".to_string(), |x| x.to_string_lossy().to_lowercase());
                            ui.label(RichText::new(if ago.is_empty() { ext } else { format!("{ago} · {ext}") }).size(11.5).color(tk.text_muted));
                            ui.add_space(4.0);
                            let w = (ui.available_width() - 11.2) / 3.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().button_padding = vec2(4.0, 4.8);
                                for (label, what, tip) in [
                                    ("Save", Do::Save, if d.original.is_some() { "Write this draft back to its original location and remove it from the recovery list." } else { "Pick a location to write this draft to. Removes it from the recovery list on success." }),
                                    ("Open", Do::Open, "Load this draft into the editor so you can see it. Save it to keep it."),
                                    ("Discard", Do::Discard, "Delete this draft. You can't undo this."),
                                ] {
                                    if chrome::small_button(ui, label, 12.5, None, w).on_hover_text(tip).clicked() {
                                        act = Some((i, what));
                                    }
                                }
                            });
                        });
                        ui.add_space(6.4);
                    }
                });
            });
        });
        if close {
            self.recoverable.clear();
        }
        let Some((i, what)) = act else { return };
        if what == Do::Discard {
            crate::persist::discard_recovered(&self.recoverable.remove(i));
            return;
        }
        let d = self.recoverable[i].clone();
        let doc = std::fs::read(&d.cmir).map_err(|e| e.to_string()).and_then(|b| parse_native(&b).map_err(|e| e.to_string()));
        let doc = match doc {
            Ok(f) => f.doc,
            Err(e) => return self.say(format!("Couldn't read this draft: {e}"), ctx),
        };
        let (id, uid, was) = (self.fresh_id(), self.next_id, self.active);
        let mut ed = Editor::new(doc, id);
        ed.dirty = true;
        let format = d.original.as_deref().map(Format::of).unwrap_or(Format::Docx);
        self.tabs.push(Tab::new(ed, d.original.clone(), format, format!("{} (recovered)", d.title.trim_end_matches(" (recovered)")), uid, false));
        let at = self.tabs.len() - 1;
        if let (Do::Save, Some(path)) = (&what, d.original.clone()) {
            let saved = self.save_to(at, path, ctx) && !self.tabs[at].editor.dirty;
            if saved {
                self.tabs.remove(at);
                self.active = was;
                crate::persist::discard_recovered(&self.recoverable.remove(i));
                return;
            }
        }
        // A copy of its own, before the old one goes.
        let t = &mut self.tabs[at];
        t.recovery_changes = t.editor.changes;
        self.jobs.recovery(t.uid, t.editor.changes, t.editor.doc.clone(), t.path.clone(), t.title.clone());
        self.home_open = false;
        self.active = at;
        if what == Do::Save {
            self.request_save(at, true, ctx);
        }
        crate::persist::discard_recovered(&self.recoverable.remove(i));
        // The blank document the app started with.
        let blank = |t: &Tab| t.path.is_none() && !t.editor.dirty && t.editor.doc.plain_text().is_empty();
        self.tabs.retain(|t| !blank(t));
        self.active = self.tabs.iter().position(|t| t.uid == uid).unwrap_or(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_cards_tags_are_taken_once_and_suggested() {
        let mut a = QcAdd::new("Card".into(), vec![]);
        a.commit(" Heg, ");
        a.commit("heg");
        a.commit(" ");
        assert_eq!(a.tags, ["Heg"]);
        let all = ["heg".to_string(), "Impacts".into(), "Topicality".into()];
        assert_eq!(a.suggestions(&all), ["Impacts", "Topicality"]);
        a.typing = "top".into();
        assert_eq!(a.suggestions(&all), ["Topicality"]);
    }
}
