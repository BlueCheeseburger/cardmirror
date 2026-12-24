//! "What's new" (`whats-new.ts`): the notes of the release now running, shown
//! once after an update, and drawing a release's notes, here and in the
//! updater. A new install, a failed fetch and a release without notes show
//! nothing; a failed fetch is tried again at the next launch.

use std::sync::{Arc, Mutex};

use cardmirror_core::update::{Release, RELEASES_URL, TAG_PREFIX};
use eframe::egui::{self, RichText};

use crate::chrome;

/// The version whose notes were last shown, in the app's storage beside the
/// settings, so putting those back to their defaults doesn't replay them.
pub const SEEN_KEY: &str = "whats-new-seen";

#[derive(Default)]
pub struct WhatsNew {
    pub seen: Option<String>,
    /// What a fetch brought: the notes and the release's page.
    got: Arc<Mutex<Option<Option<(String, String)>>>>,
    busy: bool,
    /// Asked for in Settings, so a failure is said.
    asked: bool,
    open: Option<(String, String)>,
}

#[derive(Debug, PartialEq)]
enum Todo {
    Nothing,
    /// A new install: these notes aren't news to it.
    Record,
    Show,
}

fn decide(seen: Option<&str>, current: &str, returning: bool) -> Todo {
    match seen {
        Some(s) if s == current => Todo::Nothing,
        None if !returning => Todo::Record,
        _ => Todo::Show,
    }
}

/// This version's notes among the releases.
fn pick(releases: &[Release], version: &str) -> Option<(String, String)> {
    let r = releases.iter().find(|r| r.tag_name.strip_prefix(TAG_PREFIX) == Some(version))?;
    let notes = without_guide(r.body.as_deref()?).trim().to_string();
    let page = if r.html_url.is_empty() { RELEASES_URL.to_string() } else { r.html_url.clone() };
    (!notes.is_empty()).then_some((notes, page))
}

/// The "which file do I download?" part is for people who don't have the app.
pub fn without_guide(md: &str) -> String {
    let mark = |s: &str, what: &str| {
        let at = s.find(&format!("download-guide:{what}"))?;
        Some((s[..at].rfind("<!--")?, at + s[at..].find("-->")? + 3))
    };
    match (mark(md, "start"), mark(md, "end")) {
        (Some(a), Some(b)) if a.0 < b.1 => format!("{}{}", &md[..a.0], &md[b.1..]),
        _ => md.to_string(),
    }
}

impl WhatsNew {
    /// At launch. `returning`: this computer has used the app before.
    pub fn start(&mut self, returning: bool, ctx: &egui::Context) {
        match decide(self.seen.as_deref(), crate::app::APP_VERSION, returning) {
            Todo::Nothing => {}
            Todo::Record => self.seen = Some(crate::app::APP_VERSION.into()),
            Todo::Show => self.fetch(ctx),
        }
    }

    fn fetch(&mut self, ctx: &egui::Context) {
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        let (got, ctx) = (self.got.clone(), ctx.clone());
        std::thread::spawn(move || {
            let notes = crate::update::releases().ok().and_then(|r| pick(&r, crate::app::APP_VERSION));
            *got.lock().unwrap() = Some(notes);
            ctx.request_repaint();
        });
    }

    /// Settings asked for them.
    pub fn show(&mut self, ctx: &egui::Context) {
        self.asked = true;
        self.fetch(ctx);
    }

    pub fn show_sample(&mut self, notes: &str) {
        self.open = Some((notes.into(), RELEASES_URL.into()));
    }

    /// The dialog; a message for the person if the notes they asked for didn't come.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<&'static str> {
        let got = self.got.lock().unwrap().take();
        if let Some(notes) = got {
            self.busy = false;
            let asked = std::mem::take(&mut self.asked);
            match notes {
                Some(n) => {
                    self.seen = Some(crate::app::APP_VERSION.into());
                    self.open = Some(n);
                }
                None if asked => return Some("Couldn\u{2019}t load the release notes. Check your connection and try again."),
                None => {}
            }
        }
        let (notes, page) = self.open.as_ref()?;
        let t = chrome::tokens(ctx);
        let max = (ctx.screen_rect().height() * 0.8).min(640.0) - 130.0;
        let closed = chrome::route_dialog(ctx, "whats-new", 576.0, |ui| {
            ui.label(chrome::bold(format!("What's new in {}", crate::app::APP_VERSION)).size(16.8).color(t.text));
            ui.add_space(2.0);
            show_notes(ui, notes, 14.0, max);
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok = chrome::primary_button(ui, "Got it", true).clicked();
                if chrome::small_button(ui, "View on GitHub", 14.0, None, 0.0).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(page));
                }
                ok || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            })
            .inner
        });
        if closed.unwrap_or(true) {
            self.open = None;
        }
        None
    }
}

/// A stretch of a note.
#[derive(Debug, Default, PartialEq, Clone)]
struct Piece {
    text: String,
    bold: bool,
    code: bool,
    link: Option<String>,
}

#[derive(Debug, PartialEq)]
enum NoteLine {
    Heading(String),
    /// Whether it is a bullet.
    Text(bool, Vec<Piece>),
}

/// Code, bold and web links; anything else as it is written.
fn pieces(text: &str) -> Vec<Piece> {
    let (mut out, mut cur): (Vec<Piece>, Piece) = (Vec::new(), Piece::default());
    let mut rest = text;
    let push = |out: &mut Vec<Piece>, p: Piece| {
        if !p.text.is_empty() {
            out.push(p);
        }
    };
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("**") && (cur.bold || rest[2..].contains("**")) {
            let bold = !cur.bold;
            push(&mut out, std::mem::replace(&mut cur, Piece { bold, ..Default::default() }));
            rest = &rest[2..];
        } else if let Some((code, after)) = rest.strip_prefix('`').and_then(|r| r.split_once('`')) {
            let bold = cur.bold;
            push(&mut out, std::mem::replace(&mut cur, Piece { bold, ..Default::default() }));
            push(&mut out, Piece { text: code.into(), bold, code: true, link: None });
            rest = after;
        } else if let Some((label, url, after)) = rest.strip_prefix('[').and_then(|r| r.split_once("](")).and_then(|(l, r)| r.split_once(')').map(|(u, a)| (l, u, a))).filter(|x| x.1.starts_with("http") && !x.0.contains('[')) {
            let bold = cur.bold;
            push(&mut out, std::mem::replace(&mut cur, Piece { bold, ..Default::default() }));
            push(&mut out, Piece { text: label.into(), bold, code: false, link: Some(url.into()) });
            rest = after;
        } else {
            cur.text.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    push(&mut out, cur);
    out
}

/// Headings, bullets (with their continued lines) and paragraphs.
fn note_lines(md: &str) -> Vec<NoteLine> {
    let mut raw: Vec<(u8, String)> = Vec::new();
    let mut open = false;
    for line in md.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with("<!--") {
            open = false;
        } else if l.starts_with('#') {
            raw.push((0, l.trim_start_matches('#').trim().into()));
            open = false;
        } else if let Some(b) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            raw.push((1, b.into()));
            open = true;
        } else if let Some(last) = raw.last_mut().filter(|_| open) {
            last.1.push(' ');
            last.1.push_str(l);
        } else {
            raw.push((2, l.into()));
            open = true;
        }
    }
    raw.into_iter()
        .map(|(k, s)| match k {
            0 => NoteLine::Heading(pieces(&s).into_iter().map(|p| p.text).collect()),
            k => NoteLine::Text(k == 1, pieces(&s)),
        })
        .collect()
}

/// A release's notes: headings as small capitals, bullets with a hanging
/// indent, a bullet's bold lead kept bold, links that open.
pub fn show_notes(ui: &mut egui::Ui, md: &str, size: f32, max_h: f32) {
    let t = chrome::tokens_ui(ui);
    egui::ScrollArea::vertical().max_height(max_h).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.set_width(ui.available_width());
        for (n, l) in note_lines(md).into_iter().enumerate() {
            let (bullet, parts) = match l {
                NoteLine::Heading(h) => {
                    ui.add_space(if n == 0 { 0.0 } else { size * 0.5 });
                    ui.label(chrome::css_job(&h.to_uppercase(), size * 0.9, chrome::bold_family(), t.text_muted, 0.5, 400.0));
                    continue;
                }
                NoteLine::Text(bullet, parts) => (bullet, parts),
            };
            let mut job = egui::text::LayoutJob::default();
            let mut links = Vec::new();
            for p in &parts {
                let family = if p.code { egui::FontFamily::Monospace } else if p.bold { chrome::bold_family() } else { egui::FontFamily::Proportional };
                let from = job.text.chars().count();
                job.append(&p.text, 0.0, egui::TextFormat {
                    font_id: egui::FontId::new(if p.code { size * 0.88 } else { size }, family),
                    color: if p.link.is_some() { t.accent } else { t.text },
                    background: if p.code { t.bg_soft } else { egui::Color32::TRANSPARENT },
                    line_height: Some((size * 1.45).round()),
                    ..Default::default()
                });
                links.extend(p.link.clone().map(|u| (from..job.text.chars().count(), u)));
            }
            ui.horizontal_top(|ui| {
                if bullet {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new("\u{2022}").size(size).color(t.text_muted).line_height(Some((size * 1.45).round())));
                }
                let sense = if links.is_empty() { egui::Sense::hover() } else { egui::Sense::click() };
                let (at, g, resp) = egui::Label::new(job).wrap().sense(sense).layout_in_ui(ui);
                ui.painter().galley(at, g.clone(), t.text);
                let on = resp.hover_pos().and_then(|p| {
                    let i = g.cursor_from_pos(p - at).index;
                    links.iter().find(|l| l.0.contains(&i))
                });
                if let Some((_, url)) = on {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_show_once_and_not_on_a_new_install() {
        assert_eq!(decide(None, "2", false), Todo::Record);
        assert_eq!(decide(None, "2", true), Todo::Show);
        assert_eq!(decide(Some("1"), "2", true), Todo::Show);
        assert_eq!(decide(Some("2"), "2", true), Todo::Nothing);
    }

    #[test]
    fn this_versions_notes_come_without_the_download_part() {
        let rel = |tag: &str, body: &str| Release { tag_name: tag.into(), name: None, body: Some(body.into()), draft: false, prerelease: true, html_url: String::new(), assets: Vec::new() };
        let list = [rel("v1.0", "electron"), rel("native-v1.0", "<!-- download-guide:start -->\nWhich file?\n<!-- download-guide:end -->\n\n### Added"), rel("native-v0.9", "")];
        assert_eq!(pick(&list, "1.0").unwrap().0, "### Added");
        assert_eq!(pick(&list, "0.9"), None, "nothing to show");
        assert_eq!(pick(&list, "2.0"), None);
    }

    #[test]
    fn release_notes_lose_their_markdown_marks() {
        let p = |text: &str| Piece { text: text.into(), ..Default::default() };
        let lines = note_lines("## New\n\n- **Faster.** Press `x`\n  twice\nplain [here](https://a.b) [not](x)");
        assert_eq!(lines[0], NoteLine::Heading("New".into()));
        assert_eq!(lines[1], NoteLine::Text(true, vec![Piece { bold: true, ..p("Faster.") }, p(" Press "), Piece { code: true, ..p("x") }, p(" twice plain "), Piece { link: Some("https://a.b".into()), ..p("here") }, p(" [not](x)")]));
        assert_eq!(pieces("2 ** 3"), [p("2 ** 3")]);
    }
}
