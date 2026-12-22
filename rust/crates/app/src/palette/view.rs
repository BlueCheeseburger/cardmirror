//! Search Everything's bar (`.pmd-qcs`): a 540 px card near the bottom of the
//! window with the results above the box and the keys below it, drawn with
//! the desktop's sizes and colors.

use cardmirror_core::authorsearch::Role;
use cardmirror_core::{logos, Para};
use eframe::egui::{self, pos2, vec2, Align2, Color32, Key, Rect, Stroke};

use super::*;
use crate::chrome::{self, css_job, css_line, css_put, mix, Tokens};

/// How a row's badge is colored (`.pmd-qcs-badge-*`).
#[derive(Clone, Copy, PartialEq)]
enum Badge {
    Plain,
    Accent,
    Drop,
    Warn,
    Second,
    Dashed,
    Aff,
    Neg,
}

/// What a row shows.
struct Look {
    badge: (String, Badge),
    name: String,
    side: String,
    /// The gray line under the name.
    sub: Option<String>,
    chips: Vec<String>,
    /// Outline depth, and whether it folds (and is folded).
    indent: Option<(u8, Option<bool>)>,
    heading: bool,
    faded: bool,
    star: Option<bool>,
}

impl Look {
    fn new(badge: &str, kind: Badge, name: impl Into<String>, side: impl Into<String>) -> Look {
        Look { badge: (badge.into(), kind), name: name.into(), side: side.into(), sub: None, chips: Vec::new(), indent: None, heading: false, faded: false, star: None }
    }
}

fn also(name: &str, n: usize) -> String {
    if n > 0 { format!("{name} +{n}") } else { name.to_string() }
}

fn key_of(id: &str, src: &Sources) -> String {
    crate::keymap::keys_for(id, src.key_overrides).first().map(|k| crate::keymap::display(k)).unwrap_or_default()
}

impl Palette {
    fn look(&self, row: &Row, src: &Sources) -> Look {
        use Badge::*;
        match row {
            Row::Quick(i, snippet) => {
                let c = &src.quick[*i];
                Look { sub: snippet.clone(), ..Look::new("QUICK", Plain, &c.name, c.tags.join(", ")) }
            }
            Row::FileCard(r, faded) => Look { sub: (!r.cite.is_empty()).then(|| r.cite.clone()), faded: *faded, ..Look::new("CARD", Plain, &r.text, also(&r.name, r.also_in)) },
            Row::Dropzone(id) => Look::new("DZ", Drop, src.dropzone.and_then(|d| d.items.iter().find(|i| i.id == *id)).map(|i| i.label.clone()).unwrap_or_default(), ""),
            Row::Command(c) => {
                let (label, id) = match COMMANDS.iter().find(|x| x.0 == *c) {
                    Some(x) => (x.1, x.2),
                    None => match c {
                        Cmd::Run(id) => crate::keymap::commands().find(|k| k.0 == *id).map(|k| (k.1, k.0)).unwrap_or((id, id)),
                        _ => ("", ""),
                    },
                };
                Look::new("CMD", Plain, label, key_of(id, src))
            }
            Row::Style(id) => {
                let name = src.custom_styles.iter().find(|x| x.id == *id).map(|x| x.name.clone()).unwrap_or_default();
                Look::new("CMD", Plain, format!("Style: {name}"), key_of(&format!("{}{id}", cardmirror_core::custom_styles::COMMAND_PREFIX), src))
            }
            Row::Plugin(id) => {
                let c = src.plugin_commands.iter().find(|c| c.id == *id);
                let keys = match src.key_overrides.get(id) {
                    Some(v) => v.first().cloned(),
                    None => c.and_then(|c| c.default_keys.first().cloned()),
                };
                Look::new("CMD", Plain, c.map(|c| c.label.clone()).unwrap_or_default(), keys.map(|k| crate::keymap::display(&k)).unwrap_or_default())
            }
            Row::SettingsTab(name, side, _) => Look::new("SET", Accent, name, side),
            Row::Setting(key) | Row::Flip(key) => {
                let m = SEARCH.iter().find(|m| m.0 == *key).unwrap_or(&SEARCH[0]);
                let s = src.settings.iter().find(|s| s.0 == *key);
                let tab = s.map_or("", |s| (src.tab_of)(s.1));
                match (row, s.map(|s| &s.2)) {
                    (Row::Setting(_), _) | (_, None | Some(Probed::Other)) => Look::new("SET", Accent, m.1, tab),
                    (_, Some(Probed::Toggle(on))) => Look::new("TOG", Plain, m.2, format!("{tab} \u{b7} {}", if *on { "On" } else { "Off" })),
                    (_, Some(Probed::Choice(now, next))) => Look::new("CYC", Plain, m.2, format!("{tab} \u{b7} {now} \u{2192} {next}")),
                }
            }
            Row::File(f, pinned, faded) => {
                let ext = f.path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
                Look { star: Some(*pinned), faded: *faded, ..Look::new(&ext, Accent, &f.name, dir_name(&f.rel_path)) }
            }
            Row::Flow(f) => Look::new(if f.cardmirror { "FLOW" } else { "XLSX" }, Plain, &f.file.name, dir_name(&f.file.rel_path)),
            Row::Folder(p, sub) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string());
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if matches!(ext.as_str(), "docx" | "cmir") {
                    let stem = name[..name.len() - 5].to_string();
                    return Look::new(&ext.to_uppercase(), Accent, stem, sub);
                }
                Look::new(if self.browse_dir.is_none() && p.parent().is_some_and(|d| d.display().to_string() == *sub) { "ROOT" } else { "DIR" }, Warn, name, sub)
            }
            Row::ExcludedToggle(cards, n) => {
                let what = format!("{n} {}{}", if *cards { "card" } else { "result" }, if *n == 1 { "" } else { "s" });
                let open = self.excluded_open[usize::from(*cards)];
                Look::new("EXCLUDED", Dashed, if open { format!("\u{25be} Hide {what} from excluded folders") } else { format!("\u{25b8} Show {what} from excluded folders") }, "")
            }
            Row::Window(id) => match src.windows.iter().find(|w| w.id == *id) {
                Some(w) => Look::new("WIN", Plain, &w.label, [if w.speech { "Speech doc" } else { "" }, if w.minimized { "Minimized" } else { "" }].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" \u{b7} ")),
                None => Look::new("WIN", Plain, "", ""),
            },
            Row::Logos(r) => {
                let (badge, kind) = match r.side.as_deref() {
                    Some("A") => ("AFF", Aff),
                    Some("N") => ("NEG", Neg),
                    _ => ("LOGOS", Plain),
                };
                let cite = r.cite.trim();
                let name = if r.tag.trim().is_empty() { cite } else { r.tag.trim() };
                Look { sub: (!cite.is_empty()).then(|| logos::short_cite(cite)), ..Look::new(badge, kind, name, logos::row_meta(r)) }
            }
            Row::LogosSearch(name, side, ..) => Look::new("LOGOS", Dashed, name, *side),
            Row::Author(r, who) => {
                let up = who.to_uppercase();
                let file = also(&r.name, r.also_in);
                if r.role == Role::By {
                    let side = [r.cite.as_str(), &file].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" \u{b7} ");
                    return Look { sub: Some(format!("card by {who}")), ..Look::new(&up, Plain, &r.text, side) };
                }
                let level = ["Pocket", "Hat", "Block", "Tag"].get(r.level.saturating_sub(1) as usize).copied().unwrap_or("Heading");
                let inserts = if r.level <= 3 { format!("inserts the whole {}", level.to_lowercase()) } else { "inserts the card".into() };
                Look { sub: Some(format!("{level} in {file} \u{b7} {inserts}")), chips: r.matched.clone(), ..Look::new(&format!("RESPONSE TO {up}"), Warn, &r.text, "") }
            }
            Row::AuthorGroup(g, name, n, side) => Look { heading: true, ..Look::new("", Plain, format!("{} {name} \u{b7} {n}", if self.closed.contains(g) { '\u{25b8}' } else { '\u{25be}' }), *side) },
            Row::Outline(i, foldable, folded) => {
                let Some(e) = self.in_file.as_ref().and_then(|f| f.outline.get(*i)) else { return Look::new("", Plain, "", "") };
                let cite = self.in_file.as_ref().and_then(|f| f.objects.iter().find(|o| o.outline == *i && o.kind != "cite")).map(|o| o.cite.clone()).unwrap_or_default();
                Look { indent: Some((e.level, foldable.then_some(*folded))), ..Look::new(kind_badge(e.kind), Second, if e.label.is_empty() { "(untitled)" } else { &e.label }, cite) }
            }
            Row::Object(i) => match self.in_file.as_ref().and_then(|f| f.objects.get(*i)) {
                Some(o) => Look::new(kind_badge(o.kind), Second, &o.label, &o.cite),
                None => Look::new("", Plain, "", ""),
            },
        }
    }

    /// The keys that work on the selected row (`renderHints`).
    fn hints(&self, row: Option<&Row>, any: bool) -> Vec<String> {
        let mac = cfg!(target_os = "macos");
        let mut v: Vec<String> = Vec::new();
        if any {
            v.push("\u{2191}\u{2193} navigate".into());
        }
        let inside = self.in_file.is_some();
        if let Some(r) = row {
            let file = matches!(r, Row::File(..) | Row::FileCard(..)) || matches!(r, Row::Folder(p, _) if !p.is_dir());
            let verb = if self.pick.is_some() && !inside && file {
                "search inside"
            } else if self.pick.is_some() && inside {
                "choose"
            } else {
                match r {
                    Row::Command(_) | Row::Style(_) | Row::Plugin(_) => "run",
                    Row::Flip(k) => if SEARCH.iter().any(|m| m.0 == *k && m.2.starts_with("Cycle")) { "cycle" } else { "toggle" },
                    Row::Folder(p, _) if p.is_dir() => "enter",
                    Row::SettingsTab(..) | Row::Setting(_) | Row::File(..) | Row::Flow(_) | Row::Folder(..) => "open",
                    Row::Window(_) => "switch to",
                    Row::ExcludedToggle(c, _) => if self.excluded_open[usize::from(*c)] { "hide" } else { "show" },
                    Row::AuthorGroup(g, ..) => if self.closed.contains(g) { "show" } else { "hide" },
                    Row::LogosSearch(..) => "search Logos",
                    _ => "insert",
                }
            };
            v.push(format!("\u{21b5} {verb}"));
            if verb == "insert" {
                v.push(if mac { "\u{2325}\u{21b5} at end" } else { "Alt+\u{21b5} at end" }.into());
                if !inside {
                    v.push("right-click: preview".into());
                }
            }
            if !inside && self.pick.is_none() {
                if matches!(r, Row::Folder(p, _) if p.is_dir()) {
                    v.push("\u{21e5} enter folder".into());
                } else if file {
                    v.push("\u{21e5} search inside".into());
                }
            }
            if let Row::File(_, pinned, _) = r {
                v.push(if *pinned { "alt+p unpin" } else { "alt+p pin" }.into());
            }
            if inside && self.query.trim().is_empty() {
                v.push("right-click: expand/collapse".into());
            }
        }
        v.push(if inside { "esc back to files" } else if self.browsing() && self.browse_dir.is_some() { "esc folder up" } else { "esc close" }.into());
        v
    }

    pub fn ui(&mut self, ctx: &egui::Context, src: &Sources, display: &Display) -> Action {
        if !self.open {
            return Action::None;
        }
        if let Some(a) = self.preview_ui(ctx, display) {
            return a;
        }
        if let Some((path, name)) = self.excluding.clone() {
            let msg = "It will stop appearing in file search results everywhere. To undo, remove it under Settings \u{2192} Files \u{2192} File search: exclusions.";
            return match chrome::confirm(ctx, "exclude-file", &format!("Exclude \u{201C}{name}\u{201D} from file search?"), msg, "Exclude", "Cancel") {
                None => Action::None,
                Some(yes) => {
                    self.excluding = None;
                    self.focus = true;
                    if yes { Action::Exclude(path) } else { Action::None }
                }
            };
        }
        let now = ctx.input(|i| i.time);
        let opened = *self.opened_at.get_or_insert(now);
        // `/c` starts in the document's folder; typing anything else forgets where it was.
        let (prefix, _) = self.prefix();
        if prefix == "/c" && self.browse_dir.is_none() && !self.last_query.to_lowercase().starts_with("/c ") {
            self.browse_dir = src.doc_dir.clone();
        } else if !matches!(prefix, "/" | "/c" | "pending") {
            self.browse_dir = None;
        }
        if self.last_query != self.query {
            self.last_query = self.query.clone();
            self.excluded_open = [false; 2];
            self.closed.clear();
            self.author_logos = false;
            self.selected = 0;
            self.shown = PAGE;
            self.scroll = 0.0;
            self.found_for = 0;
        }
        let wanted = self.logos_query();
        self.logos.want(wanted.as_deref(), ctx);
        let key = self.search_key(src);
        if key != self.found_for {
            let fresh = self.found_for == 0;
            self.found = self.search(src);
            self.found_for = key;
            if fresh {
                // An author search opens on its first response, not on the heading above it.
                let r = &self.found.items;
                self.selected = usize::from(matches!(r.first().map(|i| &i.row), Some(Row::AuthorGroup(..))) && r.get(1).is_some_and(|i| !matches!(i.row, Row::AuthorGroup(..) | Row::LogosSearch(..))));
            }
            self.selected = self.selected.min(self.found.items.len().saturating_sub(1));
        }
        let n = self.found.items.len();
        let (down, up, enter, alt, tab, esc, pin) = ctx.input_mut(|i| {
            let alt = i.modifiers.alt;
            let pin = i.consume_key(egui::Modifiers::ALT, Key::P);
            if pin {
                // Option+P also types a letter on a Mac.
                i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            }
            (i.key_pressed(Key::ArrowDown), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::Enter), alt, i.key_pressed(Key::Tab), i.key_pressed(Key::Escape), pin)
        });
        if esc {
            self.focus = true;
            if let Some(f) = self.in_file.take() {
                self.last_query = f.saved_query.clone();
                self.query = f.saved_query;
                self.selected = 0;
                return Action::None;
            }
            if self.browsing() && self.browse_dir.is_some() {
                // Up a folder, and out to the search folders at the top.
                let dir = self.browse_dir.take().unwrap();
                let roots: Vec<PathBuf> = src.index.data.lock().map(|d| d.scope.roots.iter().map(PathBuf::from).collect()).unwrap_or_default();
                self.browse_dir = dir.parent().filter(|p| roots.iter().any(|r| p.starts_with(r))).map(Path::to_path_buf);
                self.query = if self.browse_dir.is_none() { "/ ".into() } else { self.query.split_whitespace().next().unwrap_or("/").to_string() + " " };
                self.selected = 0;
                return Action::None;
            }
            self.open = false;
            return Action::Close;
        }
        let step = std::mem::take(&mut self.step_by);
        if step != 0 && n > 0 {
            self.selected = (self.selected as i32 + step).rem_euclid(n as i32) as usize;
            self.reveal = true;
        }
        if down && self.selected + 1 < n {
            self.selected += 1;
            self.reveal = true;
        }
        if up && self.selected > 0 {
            self.selected -= 1;
            self.reveal = true;
        }
        if self.selected >= self.shown {
            self.shown += PAGE;
        }

        let out = self.draw(ctx, src, now - opened);
        // Enter on a pasted file path opens that file.
        if enter && self.in_file.is_none() && self.pick.is_none() {
            let text = cardmirror_core::pastedpath::bar_text(&self.query).to_string();
            if cardmirror_core::pastedpath::looks_like_path(&text) {
                if let Some(p) = (src.pasted)(&text) {
                    self.open = false;
                    return Action::OpenFile(p);
                }
                if n == 0 || prefix == "pending" || self.query.starts_with('/') {
                    self.focus = true;
                    let t = cardmirror_core::pastedpath::unquote(&text);
                    return Action::Toast(format!("Couldn\u{2019}t find \"{}\".", cardmirror_core::pastedpath::file_name(t)));
                }
            }
        }
        if out.close {
            self.open = false;
            return Action::Close;
        }
        let selected = (n > 0).then(|| self.selected.min(n - 1));
        if let Some((path, name)) = out.exclude {
            self.excluding = Some((path, name));
            return Action::None;
        }
        if let Some(k) = out.pin.or(selected.filter(|_| pin)) {
            if let Row::File(f, ..) = &self.found.items[k].row {
                return Action::TogglePin(f.path.clone());
            }
        }
        if let Some((t, sub, res)) = self.logos.take_preview() {
            let paras = res.unwrap_or_else(|m| vec![Para::text_para(cardmirror_core::Kind::Normal, &format!("Couldn't load the card from Logos: {m}"))]);
            self.open_preview(t, sub, paras);
        }
        if let Some(k) = out.preview {
            self.selected = k;
            let row = self.found.items[k].row.clone();
            match &row {
                _ if self.in_file.is_some() => self.toggle_or_reveal(&row),
                Row::Logos(r) => {
                    let title = if r.tag.trim().is_empty() { r.cite.clone() } else { r.tag.clone() };
                    self.logos.start_preview(&r.id, &title, &logos::preview_meta(r), &display.highlight, ctx);
                }
                Row::File(f, ..) => self.dive(f.path.clone(), f.name.clone(), src),
                Row::Folder(..) => self.enter_folder(&row, src),
                _ => {
                    if let Some((title, paras)) = card_paras(&row, src) {
                        self.open_preview(title, String::new(), paras);
                    }
                }
            }
            return Action::None;
        }
        if tab {
            self.focus = true;
            if let Some(k) = selected.filter(|_| self.in_file.is_none()) {
                let row = self.found.items[k].row.clone();
                match &row {
                    Row::FileCard(TaglineRow { path, name, .. }, _) | Row::Author(AuthorRow { path, name, .. }, _) => self.dive(path.clone(), name.clone(), src),
                    Row::File(f, ..) => self.dive(f.path.clone(), f.name.clone(), src),
                    Row::Folder(..) => self.enter_folder(&row, src),
                    _ => {}
                }
            }
            return Action::None;
        }
        match out.picked.map(|k| (k, false)).or(selected.filter(|_| enter).map(|k| (k, alt))) {
            Some((k, at_end)) => {
                // This Enter is spent: a question it raises must not take it too.
                ctx.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, .. })));
                self.selected = k;
                let row = self.found.items[k].row.clone();
                self.activate(row, at_end, src)
            }
            None => Action::None,
        }
    }

    fn open_preview(&mut self, title: String, sub: String, paras: Vec<Para>) {
        let mut e = Editor::new(Doc::new(paras.clone()), egui::Id::new("palette-preview"));
        e.read_only = true;
        e.request_focus = false;
        self.preview = Some((title, sub, e, paras));
    }

    fn enter_folder(&mut self, row: &Row, src: &Sources) {
        let Row::Folder(p, _) = row else { return };
        self.focus = true;
        if p.is_dir() {
            self.browse_dir = Some(p.clone());
            self.query = "/ ".into();
            self.last_query = self.query.clone();
            self.selected = 0;
            self.shown = PAGE;
            self.scroll = 0.0;
        } else {
            let name = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.dive(p.clone(), name, src);
        }
    }

    /// Enter (or a click) on a row.
    fn activate(&mut self, row: Row, at_end: bool, src: &Sources) -> Action {
        // Cards go in and the bar stays open (and typing-ready) for the next one.
        self.focus = true;
        if self.pick.is_some() && self.in_file.is_none() {
            match &row {
                Row::File(f, ..) => self.dive(f.path.clone(), f.name.clone(), src),
                Row::Folder(..) => self.enter_folder(&row, src),
                Row::ExcludedToggle(..) => self.excluded_open[0] = !self.excluded_open[0],
                _ => {}
            }
            return Action::None;
        }
        let close = |s: &mut Self, a: Action| {
            s.open = false;
            a
        };
        match row {
            Row::Quick(i, _) => Action::Quick(i, at_end),
            Row::Dropzone(_) | Row::FileCard(..) | Row::Author(..) => match card_paras(&row, src) {
                Some((_, paras)) => Action::Insert { paras, at_end },
                None => Action::Toast("That card is no longer in its file.".into()),
            },
            Row::Command(c) => close(self, Action::Run(c)),
            Row::Style(id) => close(self, Action::RunStyle(id)),
            Row::Plugin(id) => close(self, Action::RunPlugin(id)),
            Row::SettingsTab(_, _, at) => close(self, Action::OpenSettings(at)),
            Row::Setting(key) => {
                let section = src.settings.iter().find(|s| s.0 == key).map_or("", |s| s.1);
                close(self, Action::OpenSetting(section, crate::settings_meta::meta(key).0))
            }
            Row::Flip(key) => close(self, Action::FlipSetting(key)),
            Row::File(f, ..) => close(self, Action::OpenFile(f.path)),
            Row::Flow(f) => close(self, Action::OpenFlow(f.file.path)),
            Row::Folder(ref p, _) => {
                if p.is_dir() {
                    self.enter_folder(&row, src);
                    return Action::None;
                }
                close(self, Action::OpenFile(p.clone()))
            }
            Row::ExcludedToggle(cards, _) => {
                let o = &mut self.excluded_open[usize::from(cards)];
                *o = !*o;
                Action::None
            }
            Row::AuthorGroup(g, ..) => {
                match self.closed.iter().position(|x| *x == g) {
                    Some(i) => drop(self.closed.remove(i)),
                    None => self.closed.push(g),
                }
                Action::None
            }
            Row::LogosSearch(_, _, q, own) => {
                if own {
                    if self.author_logos {
                        self.logos.retry();
                    }
                    self.author_logos = true;
                } else {
                    self.query = format!("e g {q}");
                }
                Action::None
            }
            Row::Window(id) => close(self, Action::FocusWindow(id)),
            Row::Logos(r) => Action::Logos(r.id, at_end),
            Row::Outline(..) | Row::Object(_) => {
                let Some(f) = self.in_file.as_ref() else { return Action::None };
                let range = match row {
                    Row::Outline(i, ..) => f.outline.get(i).map(|e| e.range.clone()),
                    Row::Object(i) => f.objects.get(i).map(|o| o.range.clone()),
                    _ => None,
                };
                let Some(range) = range else { return Action::None };
                if let Some(pick) = self.pick {
                    let a = Action::Picked(pick, f.path.clone(), range.start);
                    return close(self, a);
                }
                Action::Insert { paras: f.doc.paras[range].to_vec(), at_end }
            }
        }
    }

    fn draw(&mut self, ctx: &egui::Context, src: &Sources, age: f64) -> Drawn {
        let t = chrome::tokens(ctx);
        let dark = ctx.style().visuals.dark_mode;
        let c = Colors::new(&t, dark);
        let screen = ctx.screen_rect();
        let width = (screen.width() - 24.0).min(540.0).max(240.0).round();
        let mut out = Drawn::default();
        let items = std::mem::take(&mut self.found.items);
        let empty = std::mem::take(&mut self.found.empty);
        let n = items.len();
        let shown = n.min(self.shown);

        // Heights first: the card hangs from its bottom edge.
        let inner = width - 2.0;
        let hints = self.hints(items.get(self.selected).map(|i| &i.row), n > 0);
        let hint_gs: Vec<_> = hints.iter().map(|h| ctx.fonts(|f| f.layout_job(css_job(h, 11.52, egui::FontFamily::Proportional, t.text_muted, 0.0, f32::INFINITY)))).collect();
        let mut hint_at = Vec::new();
        let (mut hx, mut hy) = (0.0, 0.0);
        for g in &hint_gs {
            if hx > 0.0 && hx + g.size().x > inner - 24.0 {
                (hx, hy) = (0.0, hy + 13.0 + 4.8);
            }
            hint_at.push(vec2(hx, hy));
            hx += g.size().x + 13.6;
        }
        let hints_h = 1.0 + 4.8 + hy + 13.0 + 4.8;
        const INPUT_H: f32 = 37.2;

        enum Part<'a> {
            Section(&'a str),
            Row(usize, Box<Look>),
            More,
        }
        let mut parts: Vec<(f32, Part)> = Vec::new();
        for (k, it) in items.iter().enumerate().take(shown) {
            if let Some(s) = &it.section {
                parts.push((6.4 + 13.0 + 2.4, Part::Section(s)));
            }
            let l = Box::new(self.look(&it.row, src));
            let h = if l.heading { 12.8 + 13.0 } else { 12.8 + 17.0 } + if l.sub.is_some() { 15.0 } else { 0.0 };
            parts.push((h, Part::Row(k, l)));
        }
        if n > shown {
            parts.push((7.2 * 2.0 + 15.0, Part::More));
        }
        let hint = empty.starts_with("Type to search everything") && !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("palette-hint-seen"))).unwrap_or(false);
        if n > 0 && !self.prefix().1.is_empty() {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("palette-hint-seen"), true));
        }
        let legend = empty_galleys(ctx, &empty, hint, inner - 8.0 - 16.0, &t);
        let content: f32 = if n > 0 { parts.iter().map(|p| p.0).sum() } else { legend.iter().map(|g| g.1).sum() };
        let results_h = (content + 8.0 + 1.0).min(320.0);
        let browse_h = if self.browsing() { 7.2 + 15.0 + 5.6 + 1.0 } else { 0.0 };
        let total = 2.0 + browse_h + results_h + INPUT_H + hints_h;
        let rect = Rect::from_min_size(pos2((screen.center().x - width / 2.0).round(), screen.max.y - 96.0 - total), vec2(width, total));

        let area = egui::Area::new(egui::Id::new("search-everything")).order(egui::Order::Foreground).fixed_pos(rect.min).constrain(false).fade_in(false).show(ctx, |ui| {
            let p = ui.painter().clone();
            p.add(egui::Shadow { offset: [0, 8], blur: 32, spread: 0, color: Color32::from_black_alpha(if dark { 204 } else { 64 }) }.as_shape(rect, 10.0));
            // A blue ring flashes as it opens.
            let k = (age / 0.52).min(1.0) as f32;
            if k < 1.0 {
                let e = 1.0 - (1.0 - k).powi(2);
                p.rect_stroke(rect, 10.0, Stroke::new(3.0 * (1.0 - e), t.accent.gamma_multiply(1.0 - e)), egui::StrokeKind::Outside);
                ctx.request_repaint();
            }
            p.rect(rect, 10.0, t.bg, Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
            ui.allocate_rect(rect, egui::Sense::click());
            let x0 = rect.min.x + 1.0;
            let mut y = rect.min.y + 1.0;
            let rule = |y: f32| p.rect_filled(Rect::from_min_size(pos2(x0, y), vec2(inner, 1.0)), 0.0, t.divider_faint);
            if self.browsing() {
                let (left, right) = self.browse_title(src);
                let g = p.layout_job(css_job(&right, 12.48, egui::FontFamily::Proportional, t.text_muted, 0.0, inner * 0.6));
                let w = g.size().x;
                css_put(&p, pos2(x0 + inner - 12.0 - w, y + 7.2), g, 12.48);
                css_put(&p, pos2(x0 + 12.0, y + 7.2), p.layout_job(css_job(&left, 12.48, chrome::bold_family(), t.text_secondary, 0.0, inner - 36.0 - w)), 12.48);
                y += browse_h;
                rule(y - 1.0);
            }
            // Results.
            let view = Rect::from_min_size(pos2(x0, y), vec2(inner, results_h - 1.0));
            let list = view.shrink2(vec2(4.0, 0.0));
            let bar = content + 8.0 > view.height() + 0.5;
            if bar {
                if ui.rect_contains_pointer(view) {
                    self.scroll -= ctx.input(|i| i.smooth_scroll_delta.y);
                }
            } else {
                self.scroll = 0.0;
            }
            if std::mem::take(&mut self.reveal) && bar {
                let mut at = 4.0;
                for (h, part) in &parts {
                    if matches!(part, Part::Row(k, _) if *k == self.selected) {
                        self.scroll = self.scroll.min(at).max(at + h - view.height());
                        if self.selected == 0 {
                            self.scroll = 0.0;
                        }
                    }
                    at += h;
                }
            }
            self.scroll = self.scroll.clamp(0.0, (content + 8.0 - view.height()).max(0.0));
            let clip = p.with_clip_rect(view);
            let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
            let mut at = y + 4.0 - self.scroll;
            if n == 0 {
                for (g, h, size, dy) in legend {
                    css_put(&clip, pos2(list.min.x + 8.0, at + dy), g, size);
                    at += h;
                }
            }
            for (h, part) in parts {
                let r = Rect::from_min_size(pos2(list.min.x, at), vec2(list.width(), h));
                at += h;
                if r.max.y < view.min.y || r.min.y > view.max.y {
                    continue;
                }
                match part {
                    Part::Section(s) => css_put(&clip, r.min + vec2(8.0, 6.4), p.layout_job(css_job(s, 10.88, chrome::heavy_family(), t.text_muted, 0.65, r.width() - 16.0)), 10.88),
                    Part::More => {
                        let resp = ui.interact(r.intersect(view), ui.id().with("more"), egui::Sense::click());
                        let col = if resp.hovered() { t.text } else { t.text_muted };
                        let g = p.layout_job(css_job(&format!("Showing {shown} of {n} \u{2014} show more"), 12.8, egui::FontFamily::Proportional, col, 0.0, r.width()));
                        css_put(&clip, pos2(r.center().x - g.size().x / 2.0, r.min.y + 7.2), g, 12.8);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.shown += PAGE;
                        }
                    }
                    Part::Row(k, l) => {
                        let resp = ui.interact(r.intersect(view), ui.id().with(("row", k)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if moved && resp.contains_pointer() {
                            self.selected = k;
                        }
                        if k == self.selected {
                            clip.rect_filled(r, 5.0, t.accent_soft);
                        }
                        let hit = draw_row(ui, &clip, r, &l, &t, &c, view);
                        match hit {
                            Some(Hit::Star) => out.pin = Some(k),
                            Some(Hit::Exclude) => {
                                if let Row::File(f, ..) = &items[k].row {
                                    out.exclude = Some((f.path.clone(), f.name.clone()));
                                }
                            }
                            Some(Hit::Fold) => out.preview = Some(k),
                            None if resp.clicked() => out.picked = Some(k),
                            None => {}
                        }
                        if resp.secondary_clicked() {
                            out.preview = Some(k);
                        }
                    }
                }
            }
            if bar {
                let track = view.height() - 4.0;
                let thumb = (track * view.height() / (content + 8.0)).max(24.0);
                let top = view.min.y + 2.0 + (track - thumb) * self.scroll / (content + 8.0 - view.height()).max(1.0);
                let tr = Rect::from_min_size(pos2(view.max.x - 9.0, top), vec2(7.0, thumb));
                let resp = ui.interact(tr.expand(2.0), ui.id().with("bar"), egui::Sense::drag());
                if resp.dragged() {
                    self.scroll += resp.drag_delta().y * (content + 8.0 - view.height()) / (track - thumb).max(1.0);
                }
                clip.rect_filled(tr, 3.5, Color32::from_gray(if dark { 110 } else { 170 }).gamma_multiply(if resp.hovered() || resp.dragged() { 1.0 } else { 0.7 }));
            }
            y += results_h;
            rule(y - 1.0);
            // The box.
            let font = egui::FontId::proportional(16.0);
            let hint = if self.pick.is_some() { PICK_PLACEHOLDER } else { PLACEHOLDER };
            let edit = Rect::from_min_size(pos2(x0 + 12.0, y + 9.6), vec2(inner - 24.0, 18.0));
            if self.query.is_empty() {
                css_put(&p, edit.min, p.layout_job(css_job(hint, 16.0, egui::FontFamily::Proportional, c.placeholder, 0.0, edit.width())), 16.0);
            }
            let r = ui.put(edit, egui::TextEdit::singleline(&mut self.query).id(egui::Id::new("palette-query")).font(font).frame(false).margin(0).text_color(t.text).lock_focus(true).desired_width(edit.width()));
            if std::mem::take(&mut self.focus) || !r.has_focus() {
                r.request_focus();
                if let Some(mut s) = egui::text_edit::TextEditState::load(ctx, r.id) {
                    if s.cursor.char_range().is_none_or(|c| c.primary.index > self.query.chars().count()) || self.last_query != self.query {
                        s.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(self.query.chars().count()))));
                        s.store(ctx, r.id);
                    }
                }
            }
            y += INPUT_H;
            rule(y);
            for (g, d) in hint_gs.into_iter().zip(hint_at) {
                css_put(&p, pos2(x0 + 12.0, y + 5.8) + d, g, 11.52);
            }
        });
        let _ = area;
        self.found.items = items;
        self.found.empty = empty;
        // A click anywhere else closes it.
        if age > 0.0 && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))) {
            out.close = true;
        }
        out
    }

    /// The line above the results while browsing folders.
    fn browse_title(&self, src: &Sources) -> (String, String) {
        let Some(dir) = &self.browse_dir else {
            return ("Browse folders".into(), "/c  starts in the current document\u{2019}s folder".into());
        };
        let roots: Vec<PathBuf> = src.index.data.lock().map(|d| d.scope.roots.iter().map(PathBuf::from).collect()).unwrap_or_default();
        let root = roots.iter().filter(|r| dir.starts_with(r)).max_by_key(|r| r.components().count());
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let below: Vec<String> = root.and_then(|r| dir.strip_prefix(r).ok()).map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        let parts = if below.len() >= 2 {
            [vec!["\u{2026}".to_string()], below[below.len() - 2..].to_vec()].concat()
        } else {
            [vec![root.map_or_else(|| name(dir), |r| name(r))], below].concat()
        };
        (parts.join(" / "), if self.prefix().1.is_empty() { "type to search this folder" } else { "searching this folder and below" }.into())
    }
}

/// What a frame of the bar reported.
#[derive(Default)]
struct Drawn {
    picked: Option<usize>,
    preview: Option<usize>,
    pin: Option<usize>,
    exclude: Option<(PathBuf, String)>,
    close: bool,
}

enum Hit {
    Star,
    Exclude,
    Fold,
}

struct Colors {
    soft: Color32,
    drop: Color32,
    placeholder: Color32,
    aff: [Color32; 3],
    neg: [Color32; 3],
    chip: [Color32; 2],
}

impl Colors {
    fn new(t: &Tokens, dark: bool) -> Colors {
        let pill = |c: Color32| [mix(c, t.text, 0.7), c.gamma_multiply(0.4), c.gamma_multiply(0.12)];
        Colors {
            soft: if dark { Color32::from_rgb(0x1f, 0x1f, 0x1f) } else { Color32::from_rgb(0xfa, 0xfa, 0xfa) },
            drop: if dark { Color32::from_rgb(0x6b, 0x8f, 0xee) } else { Color32::from_rgb(0x28, 0x67, 0xd8) },
            placeholder: if dark { Color32::from_rgb(0x75, 0x75, 0x75) } else { Color32::from_rgb(0x75, 0x75, 0x75) },
            aff: pill(Color32::from_rgb(0x3b, 0x82, 0xf6)),
            neg: pill(Color32::from_rgb(0xef, 0x5b, 0x4b)),
            chip: [t.danger.gamma_multiply(0.45), t.danger.gamma_multiply(0.1)],
        }
    }
}

fn kind_badge(kind: &str) -> &'static str {
    match kind {
        "pocket" => "POC",
        "hat" => "HAT",
        "block" => "BLK",
        "tag" => "TAG",
        "cite" => "CITE",
        _ => "ANL",
    }
}

/// The text shown when nothing is listed: laid-out lines, each with its
/// height, size and how far down its box the text starts.
type EmptyLine = (std::sync::Arc<egui::Galley>, f32, f32, f32);

fn empty_galleys(ctx: &egui::Context, text: &str, hint: bool, width: f32, t: &Tokens) -> Vec<EmptyLine> {
    let mut v = Vec::new();
    let mut push = |job: egui::text::LayoutJob, size: f32, lh: f32, top: f32, bottom: f32| {
        let mut job = job;
        job.wrap.max_width = width;
        for s in &mut job.sections {
            s.format.line_height = Some(lh);
        }
        let g = ctx.fonts(|f| f.layout_job(job));
        let h = g.rows.len() as f32 * lh + top + bottom;
        // The line box is taller than the font's own when `lh` is set.
        let extra = ((lh - css_line(size).0) / 2.0).floor().max(0.0);
        v.push((g, h, size, top + extra));
    };
    let fmt = |size: f32, fam: egui::FontFamily, color: Color32| egui::TextFormat { font_id: egui::FontId::new(size, fam), color, ..Default::default() };
    // " · " is drawn bold between the parts of a legend.
    let legend = |s: &str| {
        let mut j = egui::text::LayoutJob::default();
        for (i, part) in s.split(" \u{b7} ").enumerate() {
            if i > 0 {
                j.append(" \u{b7} ", 0.0, fmt(13.12, chrome::heavy_family(), t.text_secondary));
            }
            j.append(part, 0.0, fmt(13.12, egui::FontFamily::Proportional, t.text_muted));
        }
        j
    };
    let plain = |s: &str, size: f32, fam: egui::FontFamily, c: Color32| {
        let mut j = egui::text::LayoutJob::default();
        j.append(s, 0.0, fmt(size, fam, c));
        j
    };
    if let Some((head, rest)) = text.split_once('\n') {
        push(plain(head, 13.12, chrome::heavy_family(), t.text), 13.12, 16.0, 9.6, 4.0);
        push(legend(rest), 13.12, 16.0, 0.0, 9.6);
    } else if text.starts_with("Type to search everything") {
        push(legend(text), 13.12, 16.0, 9.6, 9.6);
    } else {
        push(plain(text, 13.12, egui::FontFamily::Proportional, t.text_muted), 13.12, 16.0, 9.6, 9.6);
    }
    if hint {
        let mut j = egui::text::LayoutJob::default();
        for (s, code) in [("Type the letter first, then a space, then what you want \u{2014} e.g. ", false), ("f heg bad", true), (" searches your files, ", false), ("c bold", true), (" finds commands.", false)] {
            // The examples sit on a gray chip with 4.8 px either side.
            let s = if code { format!("\u{a0}{s}\u{a0}") } else { s.to_string() };
            let s = s.as_str();
            j.append(s, 0.0, if code { egui::TextFormat { background: t.surface_alt, ..fmt(12.48, chrome::heavy_family(), t.text_secondary) } } else { fmt(12.48, egui::FontFamily::Proportional, t.text_muted) });
        }
        push(j, 12.48, 17.47, 0.0, 9.6);
    }
    v
}

fn draw_badge(p: &egui::Painter, left: f32, center: f32, text: &str, colors: [Color32; 3], dashed: bool, spacing: f32) -> f32 {
    let g = p.layout_job(css_job(text, 9.6, chrome::bold_family(), colors[0], spacing, f32::INFINITY));
    let r = Rect::from_min_size(pos2(left, center - 7.3), vec2(g.size().x + 11.6, 14.6));
    p.rect_filled(r, 3.0, colors[2]);
    if dashed {
        let b = r.shrink(0.5);
        p.extend(egui::Shape::dashed_line(&[b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()], Stroke::new(1.0_f32, colors[1]), 3.0, 2.0));
    } else {
        p.rect_stroke(r, 3.0, Stroke::new(1.0_f32, colors[1]), egui::StrokeKind::Inside);
    }
    css_put(p, r.min + vec2(5.8, 1.8), g, 9.6);
    r.width()
}

/// Draw one result row; what was clicked on it other than the row itself.
fn draw_row(ui: &egui::Ui, p: &egui::Painter, r: Rect, l: &Look, t: &Tokens, c: &Colors, view: Rect) -> Option<Hit> {
    const GAP: f32 = 8.0;
    let fade = |x: Color32| if l.faded { x.gamma_multiply(0.6) } else { x };
    let mut hit = None;
    let mut x = r.min.x + 8.0;
    let top = r.min.y + 6.4;
    let mut right = r.max.x - 8.0;
    let name_h = if l.heading { 13.0 } else { 17.0 };
    let mid = top + name_h / 2.0;
    // A small thing to click at the row's right end or left edge.
    let press = |at: Rect, what: Hit, hit: &mut Option<Hit>| -> bool {
        let over = ui.rect_contains_pointer(at.intersect(view));
        if over && ui.input(|i| i.pointer.primary_clicked()) {
            *hit = Some(what);
        }
        over
    };
    if let Some((level, fold)) = l.indent {
        x += (level.saturating_sub(1)) as f32 * 16.0;
        let tw = Rect::from_min_size(pos2(x, top), vec2(10.6, 17.0));
        if let Some(folded) = fold {
            let over = press(tw, Hit::Fold, &mut hit);
            chrome::paint_icon(ui, tw.center(), 11.2, if folded { "chevron-right" } else { "chevron-down" }, if over { t.text } else { t.text_muted });
        }
        x += 10.6 + GAP;
    }
    let badge = |x: f32| -> f32 {
        let (text, kind) = &l.badge;
        let col = match kind {
            Badge::Plain => [t.text_muted, t.border_soft, c.soft],
            Badge::Accent => [t.accent, t.accent, c.soft],
            Badge::Drop => [c.drop, c.drop, c.soft],
            Badge::Warn => [t.warning, t.warning, c.soft],
            Badge::Second => [t.text_secondary, t.text_secondary, c.soft],
            Badge::Dashed => [t.text_muted, t.text_muted, c.soft],
            Badge::Aff => c.aff,
            Badge::Neg => c.neg,
        };
        draw_badge(p, x, mid, text, col.map(fade), *kind == Badge::Dashed, 0.384)
    };
    // A Logos card's Aff / Neg pill follows its tagline.
    let after = matches!(l.badge.1, Badge::Aff | Badge::Neg) || (l.badge.0 == "LOGOS" && l.badge.1 == Badge::Plain);
    if !l.badge.0.is_empty() && !after {
        x += badge(x) + GAP;
    }
    if let Some(on) = l.star {
        let mut glyph = |text: &str, what: Hit, on: bool, margin: f32| {
            let g = p.layout_job(css_job(text, 12.8, egui::FontFamily::Proportional, Color32::PLACEHOLDER, 0.0, 40.0));
            let at = Rect::from_min_size(pos2(right - g.size().x, top + 2.0), vec2(g.size().x, 13.0));
            let over = press(at.expand(2.0), what, &mut hit);
            let col = if on { t.accent } else if over { t.text_secondary } else { t.border };
            p.galley_with_override_text_color(pos2(at.min.x, at.center().y - g.size().y / 2.0), g, col);
            right = at.min.x - GAP - margin;
        };
        if !l.faded {
            glyph("\u{2298}", Hit::Exclude, false, 4.8);
        }
        glyph("\u{2605}", Hit::Star, on, 6.4);
    }
    if !l.side.is_empty() {
        let size = if l.heading { 10.88 } else { 11.84 };
        let g = p.layout_job(css_job(&l.side, size, egui::FontFamily::Proportional, fade(t.text_muted), 0.0, (r.width() - 16.0) * 0.45));
        // On the name's baseline.
        let base = css_line(if l.heading { 11.52 } else { 14.72 }).1 - css_line(size).1;
        let w = g.size().x;
        css_put(p, pos2(right - w, top + base), g, size);
        right -= w + GAP;
    }
    let chips: Vec<f32> = l.chips.iter().map(|w| p.layout_job(css_job(w, 9.6, chrome::bold_family(), t.danger, 0.0, f32::INFINITY)).size().x + 11.6 + 3.2 + GAP).collect();
    let tail: f32 = chips.iter().sum::<f32>() + if after { p.layout_job(css_job(&l.badge.0, 9.6, chrome::bold_family(), t.text, 0.384, f32::INFINITY)).size().x + 11.6 + GAP } else { 0.0 };
    let room = (right - x - tail).max(20.0);
    let g = if l.heading {
        p.layout_job(css_job(&l.name.to_uppercase(), 11.52, chrome::heavy_family(), t.text_muted, 0.69, room))
    } else {
        let col = if l.badge.0 == "EXCLUDED" { t.text_secondary } else { t.text };
        p.layout_job(css_job(&l.name, 14.72, egui::FontFamily::Name(crate::fonts::UI_MEDIUM.into()), fade(col), 0.0, room))
    };
    let cut = g.elided;
    css_put(p, pos2(x, top), g, if l.heading { 11.52 } else { 14.72 });
    if cut && ui.rect_contains_pointer(Rect::from_min_size(pos2(x, top), vec2(room, name_h)).intersect(view)) {
        egui::show_tooltip_text(ui.ctx(), ui.layer_id(), egui::Id::new("palette-full-name"), &l.name);
    }
    // The name takes the free room, so what follows it sits at the right.
    let mut x = x + room + GAP;
    if after {
        x += badge(x) + GAP;
    }
    for (w, cw) in l.chips.iter().zip(chips) {
        draw_badge(p, x + 3.2, mid, w, [t.danger, c.chip[0], c.chip[1]], false, 0.0);
        x += cw;
    }
    if let Some(s) = &l.sub {
        css_put(p, pos2(r.min.x + 8.0, top + name_h), p.layout_job(css_job(s, 12.16, egui::FontFamily::Proportional, fade(t.text_muted), 0.0, r.width() - 16.0)), 12.16);
    }
    let _ = Align2::LEFT_TOP;
    hit
}
