//! Image AI (`image-ai.ts`, `image-context-menu-plugin.ts`): right-click a
//! picture to edit its alt text, have the model write it, or read a table
//! off it. The picture is leased while the model works, so the result lands
//! at it even if the document shifts.

use cardmirror_core::aiimage as ai;
use cardmirror_core::llm::{Block, LlmError, Message, Reply, Request};
use cardmirror_core::model::{Kind, Para};
use cardmirror_core::Pos;
use eframe::egui;

use super::aiui::Work;
use super::App;
use crate::editor::ImageAct;

#[derive(Default)]
pub struct ImageState {
    /// Edit alt text: (tab uid, picture, text).
    edit: Option<(u64, Pos, String)>,
    /// The picture already has alt text: keep it or regenerate: (tab uid, picture, existing).
    choose: Option<(u64, Pos, String)>,
    /// The first table reply, kept while the repair pass runs.
    first_reply: Option<String>,
}

const VISION: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

impl App {
    /// Per frame: take what the picture menu asked for, and draw its dialogs.
    pub fn image_frame(&mut self, ctx: &egui::Context) {
        if let Some((act, at)) = self.tabs[self.active].editor.image_request.take() {
            let uid = self.tabs[self.active].uid;
            let Some(im) = self.tabs[self.active].editor.image_at(at) else { return };
            match act {
                ImageAct::EditAlt => self.ai.image.edit = Some((uid, at, im.alt.clone())),
                ImageAct::AltAi if !im.alt.trim().is_empty() => self.ai.image.choose = Some((uid, at, im.alt.clone())),
                ImageAct::AltAi => self.image_alt_ai(at, ctx),
                ImageAct::TableAi => self.image_table_ai(at, ctx),
            }
        }
        if let Some((uid, at, text)) = self.ai.image.edit.as_mut() {
            let (uid, at) = (*uid, *at);
            let mut done = None;
            egui::Window::new("Alt text").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_TOP, [0.0, 90.0]).show(ctx, |ui| {
                ui.label("Describe the picture for screen readers.");
                let r = ui.add(egui::TextEdit::multiline(text).desired_rows(3).desired_width(380.0));
                if !r.has_focus() && text.is_empty() {
                    r.request_focus();
                }
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
            if let Some(save) = done {
                let t = self.ai.image.edit.take().map(|e| e.2).unwrap_or_default();
                if save {
                    if let Some(tab) = self.tabs.iter_mut().find(|x| x.uid == uid) {
                        tab.editor.set_image_alt(at, t.trim());
                    }
                }
            }
        }
        if let Some((_, at, existing)) = self.ai.image.choose.clone() {
            let mut pick = None;
            egui::Window::new("Alt text").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_TOP, [0.0, 90.0]).show(ctx, |ui| {
                ui.label("This image already has alt text.");
                ui.label(egui::RichText::new(&existing).italics());
                ui.horizontal(|ui| {
                    if ui.button("Keep current").clicked() {
                        pick = Some(true);
                    }
                    if ui.button("Regenerate with AI").clicked() {
                        pick = Some(false);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        pick = None;
                        self.ai.image.choose = None;
                    }
                });
            });
            match pick {
                // Keep: copy it into a visible bracket under the picture (the attribute is right already).
                Some(true) => {
                    self.ai.image.choose = None;
                    let open = self.alt_open();
                    let label = ai::alt_label(&existing, &open);
                    self.tabs[self.active].editor.ai_write(|d| d.paras.insert((at.para + 1).min(d.paras.len()), Para::text_para(Kind::Normal, &label)));
                }
                Some(false) => {
                    self.ai.image.choose = None;
                    self.image_alt_ai(at, ctx);
                }
                None => {}
            }
        }
    }

    /// The omission bracket the alt-text line is written in (the Condense-with-warning one).
    fn alt_open(&self) -> String {
        let d = self.settings.warning_delim.as_str();
        if d.is_empty() || d == "custom" { "[".into() } else { d.to_string() }
    }

    fn image_blocks(&self, at: Pos, instruction: &str, context: &str) -> Option<Vec<Block>> {
        let im = self.tabs[self.active].editor.image_at(at)?;
        let mut v = Vec::new();
        if !context.is_empty() {
            v.push(Block::Text(context.to_string()));
        }
        use base64::Engine as _;
        v.push(Block::Image { media_type: im.content_type.clone(), data: base64::engine::general_purpose::STANDARD.encode(&im.data) });
        v.push(Block::Text(instruction.to_string()));
        Some(v)
    }

    fn image_ready(&mut self, at: Pos, ctx: &egui::Context) -> Option<()> {
        if !self.ai_gate(ctx) {
            return None;
        }
        let im = self.tabs[self.active].editor.image_at(at)?;
        if !VISION.contains(&im.content_type.as_str()) || im.data.is_empty() {
            let t = if im.content_type.is_empty() { "unknown" } else { im.content_type.as_str() };
            self.say(format!("AI vision doesn't support {t}. Try PNG / JPEG / GIF / WebP."), ctx);
            return None;
        }
        Some(())
    }

    fn image_alt_ai(&mut self, at: Pos, ctx: &egui::Context) {
        if self.image_ready(at, ctx).is_none() {
            return;
        }
        let context = ai::image_context(&self.tabs[self.active].editor.doc, at.para);
        let Some(content) = self.image_blocks(at, "Write the alt text for this image.", &context) else { return };
        let Some(lease) = self.ai_claim(self.active, at, Pos::new(at.para, at.offset + 1), "image-alt", ctx) else { return };
        let req = Request { system: Some(ai::ALT_TEXT_SYSTEM_PROMPT.to_string()), messages: vec![Message { assistant: false, content }], ..Default::default() };
        self.ai_start(self.active, Work::Alt, lease, "Writing alt text", req, None, ctx);
    }

    fn image_table_ai(&mut self, at: Pos, ctx: &egui::Context) {
        if self.image_ready(at, ctx).is_none() {
            return;
        }
        let Some(content) = self.image_blocks(at, "Extract the table from this image.", "") else { return };
        let Some(lease) = self.ai_claim(self.active, at, Pos::new(at.para, at.offset + 1), "image-table", ctx) else { return };
        self.ai.image.first_reply = None;
        let req = Request { system: Some(ai::table_system_prompt()), messages: vec![Message { assistant: false, content }], max_tokens: Some(ai::TABLE_MAX_TOKENS), ..Default::default() };
        self.ai_start(self.active, Work::Table { repair: false }, lease, "Reading the table", req, None, ctx);
    }

    /// The picture's tab and where it is now; releases the lease.
    fn image_land(&mut self, lease: u64) -> Option<(usize, Pos)> {
        let ti = self.tabs.iter().position(|t| t.leases.co.region(lease).is_some())?;
        let (a, _) = self.tabs[ti].leases.co.region(lease)?;
        self.tabs[ti].leases.co.release(lease);
        Some((ti, a))
    }

    pub(super) fn alt_done(&mut self, res: Result<Reply, LlmError>, lease: u64, ctx: &egui::Context) {
        let reply = match res {
            Ok(r) => r,
            Err(e) => return self.ai_fail("Alt text", lease, e),
        };
        let alt = ai::clean_alt(&reply.text);
        if alt.is_empty() {
            self.ai_release(lease);
            return self.say("AI returned an empty response.", ctx);
        }
        let open = self.alt_open();
        let Some((ti, at)) = self.image_land(lease) else {
            return self.say("Image moved while generating \u{2014} alt text not applied.", ctx);
        };
        let label = ai::alt_label(&alt, &open);
        let ed = &mut self.tabs[ti].editor;
        if ed.image_at(at).is_none() {
            return self.say("Image moved while generating \u{2014} alt text not applied.", ctx);
        }
        // The attribute and the visible bracket under the picture's paragraph, as one undo step.
        ed.ai_write(|d| d.paras.insert((at.para + 1).min(d.paras.len()), Para::text_para(Kind::Normal, &label)));
        ed.set_alt_unchecked(at, &alt);
    }

    pub(super) fn table_done(&mut self, res: Result<Reply, LlmError>, repair: bool, lease: u64, ctx: &egui::Context) {
        let reply = match res {
            Ok(r) => r,
            Err(e) => return self.ai_fail("Image to table", lease, e),
        };
        let mut spec = ai::parse_table_spec(&reply.text);
        if spec.is_none() && !repair {
            if reply.stop_reason.as_deref() == Some("max_tokens") {
                // The JSON is cut off, so the data is incomplete; a repair can't recover missing rows.
                self.ai_release(lease);
                return self.say("That table is too large for the AI to extract in one go.", ctx);
            }
            // Malformed, not truncated: hand it to a text-only pass that reformats it.
            self.ai.image.first_reply = Some(reply.text.clone());
            let Some(ti) = self.tabs.iter().position(|t| t.leases.co.region(lease).is_some()) else { return };
            let req = Request { system: Some(ai::table_repair_prompt()), messages: vec![Message::user(format!("Previous output that failed validation:\n\n{}", reply.text))], max_tokens: Some(ai::TABLE_MAX_TOKENS), ..Default::default() };
            self.ai_start(ti, Work::Table { repair: true }, lease, "Reading the table", req, None, ctx);
            return;
        }
        if repair {
            spec = ai::parse_table_spec(&reply.text);
        }
        let Some(rows) = spec else {
            self.ai_release(lease);
            return self.say("AI response wasn't a valid table description.", ctx);
        };
        let grid = ai::build_grid(&rows);
        let Some((ti, at)) = self.image_land(lease) else {
            return self.say("Image moved while extracting \u{2014} table not inserted.", ctx);
        };
        self.ai.image.first_reply = None;
        self.tabs[ti].editor.ai_write(|d| {
            let mut t = Para::table(None, None, grid.text.clone());
            t.set_table_grid(grid);
            let idx = (at.para + 1).min(d.paras.len());
            d.paras.insert(idx, t);
            // Somewhere to type after it.
            if idx + 1 >= d.paras.len() {
                d.paras.push(Para::new(Kind::Normal, Vec::new()));
            }
        });
    }
}
