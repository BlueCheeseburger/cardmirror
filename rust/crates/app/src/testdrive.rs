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
//! hold alt+shift       keys held from here on (hold alone lets go)
//! zoom 1.2             a pinch
//! copy                 copy, or cut; kept inside the app
//! shot out.png         save the window as a picture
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
            "key" => {
                let m = mods(rest);
                let key = rest.rsplit('+').next().and_then(Key::from_name);
                let Some(key) = key else { return eprintln!("no such key: {rest}") };
                raw.modifiers = m;
                for pressed in [true, false] {
                    raw.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: m });
                }
            }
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
