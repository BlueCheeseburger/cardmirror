//! A scripted run, for screenshot comparisons with the Electron app:
//! `CARDMIRROR_SCRIPT=<file>` plays the file's lines as input, one per frame,
//! then quits without saving settings. Run it with `HOME` set to an empty
//! folder to keep it away from your own data. Lines:
//!
//! ```text
//! size 1400 900        resize the window
//! wait 30              let frames pass
//! move 100 200         the pointer (points, from the window's top left)
//! click 100 200        also: dblclick, rclick, down, up
//! text Hello           typed text (\n for Enter's character)
//! key cmd+shift+U      a key (egui's names), with cmd ctrl alt shift
//! paste some text      a paste (\t and \n work)
//! html page.html       HTML for the next paste to find
//! picture a.png        a picture for the next paste to find
//! drop a.png           a file dropped where the pointer is
//! keydown A            a key pressed and not let go (keyup lets go)
//! wheel -1             the wheel, in notches (up is minus); wheel 30 px in points
//! hold alt+shift       keys held from here on (hold alone lets go)
//! zoom 1.2             a pinch
//! copy                 copy, or cut; kept inside the app
//! shot out.png         save the window as a picture
//! hovers out.txt       put the pointer on each clickable thing and note how much of it changes
//! set theme light      a setting: theme light|dark, panes on|off, dropzone on|off; run <command id>
//! stay                 stop playing and leave the app running as usual
//! ```

use eframe::egui::{self, pos2, Event, Key, Modifiers, PointerButton, Pos2};

#[derive(Default)]
pub struct TestDrive {
    lines: std::collections::VecDeque<String>,
    wait: u32,
    at: Pos2,
    shot: Option<String>,
    hunt: Option<Hunt>,
    quiet: bool,
    on: bool,
    held: Modifiers,
    /// A `set` or `run` line, for the app to do.
    pub ask: Option<(String, String)>,
}

/// A script is running: the system clipboard is left alone, so testing
/// neither reads nor replaces what the person at the computer copied.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CARDMIRROR_SCRIPT").is_some())
}

static HTML: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// What an `html` line put on the pretend clipboard for the next paste.
pub fn take_html() -> Option<String> {
    HTML.lock().ok()?.take()
}

static PICTURE: std::sync::Mutex<Option<Vec<u8>>> = std::sync::Mutex::new(None);

pub fn take_picture() -> Option<Vec<u8>> {
    PICTURE.lock().ok()?.take()
}

fn mods(names: &str) -> Modifiers {
    let mut m = Modifiers::NONE;
    for part in names.split('+') {
        match part {
            "cmd" => m |= if cfg!(target_os = "macos") { Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE } } else { Modifiers { ctrl: true, command: true, ..Modifiers::NONE } },
            "ctrl" => m.ctrl = true,
            "alt" => m.alt = true,
            "shift" => m.shift = true,
            _ => {}
        }
    }
    m
}

/// A `hovers` line at work: what's left to point at, and how it looked before.
struct Hunt {
    out: String,
    todo: Vec<(egui::Rect, String)>,
    now: Option<(egui::Rect, String)>,
    before: Option<std::sync::Arc<egui::ColorImage>>,
    frames: u32,
    found: String,
}

impl Hunt {
    fn new(ctx: &egui::Context, out: &str) -> Self {
        let screen = ctx.screen_rect();
        let all: Vec<(egui::LayerId, egui::Rect, String)> = ctx.viewport(|v| {
            let w = &v.prev_pass.widgets;
            let all = w.layers().flat_map(|(_, l)| l.iter()).filter(|r| r.sense.senses_click() && r.enabled && screen.contains(r.interact_rect.center()) && r.interact_rect.area() < 0.2 * screen.area() && r.interact_rect.is_positive());
            all.map(|r| (r.layer_id, r.interact_rect, w.info(r.id).map(|i| format!("{:?} {}", i.typ, i.label.as_deref().unwrap_or(""))).unwrap_or_default())).collect()
        });
        // Not what lies under a dialog.
        let todo = all.into_iter().filter(|(l, r, _)| ctx.layer_id_at(r.center()).is_none_or(|top| top == *l)).map(|(_, r, n)| (r, n)).collect();
        Hunt { out: out.into(), todo, now: None, before: None, frames: 0, found: String::new() }
    }

    /// The share of the thing's own pixels that changed when pointed at.
    fn compare(&mut self, ctx: &egui::Context, image: std::sync::Arc<egui::ColorImage>) {
        let (Some(before), Some((r, name))) = (&self.before, self.now.take()) else {
            self.before = Some(image);
            return;
        };
        let (p, [w, h]) = (ctx.pixels_per_point(), image.size);
        let (mut n, mut hit) = (0, 0);
        for y in (r.min.y * p) as usize..((r.max.y * p) as usize).min(h) {
            for x in (r.min.x * p) as usize..((r.max.x * p) as usize).min(w) {
                n += 1;
                hit += usize::from(before.pixels[y * w + x] != image.pixels[y * w + x]);
            }
        }
        self.found += &format!("{:.1}%\t{:.0},{:.0} {:.0}x{:.0}\t{name}\n", 100.0 * hit as f32 / n.max(1) as f32, r.min.x, r.min.y, r.width(), r.height());
    }

    /// One frame: true when every thing was pointed at.
    fn step(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) -> bool {
        self.frames += 1;
        match self.frames {
            1 if self.before.is_none() => raw.events.push(Event::PointerGone),
            1 => {
                let Some(next) = self.todo.pop() else {
                    let _ = std::fs::write(&self.out, &self.found);
                    return true;
                };
                raw.events.push(Event::PointerMoved(next.0.center()));
                self.now = Some(next);
            }
            4 => ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default())),
            _ => {}
        }
        false
    }
}

impl TestDrive {
    pub fn from_env() -> Self {
        let Some(text) = std::env::var_os("CARDMIRROR_SCRIPT").and_then(|p| std::fs::read_to_string(p).ok()) else { return Self::default() };
        TestDrive { lines: text.lines().map(str::to_string).filter(|l| !l.trim().is_empty()).collect(), on: true, ..Default::default() }
    }

    /// Before each frame: add the next line's input.
    pub fn feed(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if !self.on {
            return;
        }
        raw.focused = true;
        raw.modifiers = self.held;
        // The real pointer stays out of it.
        raw.events.retain(|e| matches!(e, Event::Screenshot { .. }));
        for e in &raw.events {
            if let (Event::Screenshot { image, .. }, Some(path)) = (e, self.shot.take()) {
                let [w, h] = image.size;
                let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                let _ = image::save_buffer(path, &bytes, w as u32, h as u32, image::ColorType::Rgba8);
            }
        }
        ctx.request_repaint();
        if let Some(mut hunt) = self.hunt.take() {
            for e in &raw.events {
                if let Event::Screenshot { image, .. } = e {
                    hunt.compare(ctx, image.clone());
                    hunt.frames = 0;
                }
            }
            if !hunt.step(ctx, raw) {
                self.hunt = Some(hunt);
            }
            return;
        }
        if self.shot.is_some() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(line) = self.lines.pop_front() else { std::process::exit(0) };
        self.wait = 2;
        let (verb, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let nums: Vec<f32> = rest.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        let text = || rest.replace("\\n", "\n").replace("\\t", "\t");
        let (at, held) = (self.at, self.held);
        let press = |raw: &mut egui::RawInput, button: PointerButton, pressed: bool| raw.events.push(Event::PointerButton { pos: at, button, pressed, modifiers: held });
        match verb {
            "size" => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(nums[0], nums[1]))),
            "wait" => self.wait = nums[0] as u32,
            "move" | "click" | "dblclick" | "rclick" | "down" | "up" => {
                if let [x, y] = nums[..] {
                    self.at = pos2(x, y);
                }
                // A hover frame first, so what's there is known before the press.
                raw.events.push(Event::PointerMoved(self.at));
                let mut later = Vec::new();
                match verb {
                    "click" => later.extend(["_down", "_up"]),
                    "dblclick" => later.extend(["_down", "_up", "_down", "_up"]),
                    "rclick" => later.extend(["_rdown", "_rup"]),
                    "down" => later.push("_down"),
                    "up" => later.push("_up"),
                    _ => {}
                }
                for l in later.into_iter().rev() {
                    self.lines.push_front(l.to_string());
                }
                self.wait = 0;
            }
            "_down" => (press(raw, PointerButton::Primary, true), self.wait = 0).0,
            "_up" => (press(raw, PointerButton::Primary, false), self.wait = 0).0,
            "_rdown" => press(raw, PointerButton::Secondary, true),
            "_rup" => press(raw, PointerButton::Secondary, false),
            "text" => raw.events.push(Event::Text(text())),
            "paste" => raw.events.push(Event::Paste(text())),
            "html" => *HTML.lock().unwrap() = std::fs::read_to_string(rest).ok(),
            "picture" => *PICTURE.lock().unwrap() = std::fs::read(rest).ok(),
            "drop" => raw.dropped_files.push(egui::DroppedFile { path: Some(rest.into()), ..Default::default() }),
            "hold" => self.held = mods(rest),
            "zoom" => raw.events.push(Event::Zoom(nums[0])),
            "copy" => raw.events.push(Event::Copy),
            "cut" => raw.events.push(Event::Cut),
            "wheel" => raw.events.push(Event::MouseWheel {
                unit: if rest.ends_with("px") { egui::MouseWheelUnit::Point } else { egui::MouseWheelUnit::Line },
                delta: egui::vec2(0.0, -nums[0]),
                modifiers: held,
            }),
            "key" | "keydown" | "keyup" => {
                let m = mods(rest);
                let key = rest.rsplit('+').next().and_then(Key::from_name);
                let Some(key) = key else { return eprintln!("no such key: {rest}") };
                raw.modifiers = m;
                for pressed in [true, false].into_iter().filter(|p| verb != if *p { "keyup" } else { "keydown" }) {
                    raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m });
                }
            }
            // Words that can be selected would count as clickable.
            "hovers" if !std::mem::replace(&mut self.quiet, true) => {
                ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
                self.lines.push_front(line.clone());
                self.wait = 4;
            }
            "hovers" => self.hunt = Some(Hunt::new(ctx, rest)),
            "shot" => {
                self.shot = Some(rest.to_string());
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            "stay" => self.on = false,
            "set" | "run" => self.ask = Some((verb.to_string(), rest.to_string())),
            _ => eprintln!("unknown script line: {line}"),
        }
    }
}
