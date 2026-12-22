//! Voice control (desktop `voice/ipc.ts`, `engine.ts`, and the renderer's
//! `controller.ts`, `ui.ts`, `calibrate.ts`, `capture.ts`): the microphone
//! through cpal, the recognizer (sherpa-onnx: Parakeet TDT 0.6B v2 and
//! Silero VAD) on a worker thread running `cardmirror_core::voice::Service`,
//! the floating status card, calibration, and the one-time model download.
//! The models live in the desktop's `voice-models` folder, so a model
//! either app downloaded serves both. What the verbs do to the document
//! is in app.rs (`voice_command`, `voice_dictation`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cardmirror_core::voice::{self as v, Engine, Event, Mode, Profile, Vad};
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

use crate::chrome::{self, bold};
use crate::dlg;

pub const MODEL_DIR_NAME: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
const MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2";
const VAD_FILE: &str = "silero_vad.onnx";
const VAD_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx";
pub const MODEL_DOWNLOAD_MB: u32 = 640;
const MODEL_FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
const TAKES_PER_WORD: usize = 2;

/// Settings → Accessibility → Voice control.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct VoiceSettings {
    /// Microphone by name; empty = the system default (`voiceInputDeviceId`).
    pub input_device: String,
    pub auto_sleep_s: f64,
    pub dash_style: String,
    pub dictate_key: String,
    pub dictate_toggle: bool,
    pub dictate_silence_s: f64,
    /// Learned spellings per microphone ('' = default).
    pub profiles: BTreeMap<String, Profile>,
    /// Where the status card sits (None = the right edge).
    pub card_pos: Option<[f32; 2]>,
    /// Clean up dictation with your AI key before it lands (`voiceCleanupEnabled`).
    pub cleanup: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        VoiceSettings {
            input_device: String::new(),
            auto_sleep_s: 60.0,
            dash_style: "em".into(),
            dictate_key: "Alt-Shift-Space".into(),
            dictate_toggle: false,
            dictate_silence_s: 6.0,
            profiles: BTreeMap::new(),
            card_pos: None,
            cleanup: true,
        }
    }
}

impl VoiceSettings {
    /// `profileForDevice`: this microphone's profile, else the default's.
    pub fn profile(&self) -> Option<Profile> {
        self.profiles.get(&self.input_device).or_else(|| self.profiles.get("")).cloned()
    }
}

pub const DASH_STYLES: [(&str, &str); 10] = [
    ("em", "— em dash (default)"),
    ("em-spaced", " — em dash, spaced"),
    ("en", "– en dash"),
    ("en-spaced", " – en dash, spaced"),
    ("hyphen", "- hyphen"),
    ("hyphen-spaced", " - hyphen, spaced"),
    ("double", "-- double dash"),
    ("double-spaced", " -- double dash, spaced"),
    ("triple", "--- triple dash"),
    ("triple-spaced", " --- triple dash, spaced"),
];

// ---------- the models ----------

/// `CARDMIRROR_VOICE_DIR`, else the desktop's `userData/voice-models`.
pub fn models_root() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CARDMIRROR_VOICE_DIR") {
        return Some(PathBuf::from(d));
    }
    crate::shared::electron_dir().map(|d| d.join("voice-models"))
}

pub fn model_present() -> bool {
    models_root().is_some_and(|r| MODEL_FILES.iter().all(|f| r.join(MODEL_DIR_NAME).join(f).exists()) && r.join(VAD_FILE).exists())
}

pub fn delete_model() {
    if let Some(r) = models_root() {
        let _ = std::fs::remove_dir_all(r.join(MODEL_DIR_NAME));
        let _ = std::fs::remove_file(r.join(VAD_FILE));
    }
}

#[derive(Default)]
pub struct Download {
    pub stage: &'static str,
    pub pct: f32,
    pub extracting: bool,
    pub done: Option<Result<(), String>>,
}

fn fetch(agent: &ureq::Agent, url: &str, dest: &std::path::Path, st: &Mutex<Download>, stage: &'static str) -> Result<(), String> {
    use std::io::{Read, Write};
    let resp = agent.get(url).call().map_err(|e| e.to_string())?;
    let total: f32 = resp.header("content-length").and_then(|l| l.parse().ok()).unwrap_or(0.0);
    let part = dest.with_extension("part");
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut body = resp.into_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut got = 0f32;
    loop {
        let n = body.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as f32;
        let mut s = st.lock().unwrap();
        s.stage = stage;
        s.pct = if total > 0.0 { (got / total * 100.0).min(100.0) } else { 0.0 };
    }
    drop(out);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())
}

/// VAD first, then the model archive, unpacked with the system `tar`
/// (bsdtar on macOS and Windows 10+, GNU tar on Linux) as the desktop does.
fn download(st: Arc<Mutex<Download>>) {
    let run = || -> Result<(), String> {
        let root = models_root().ok_or("no data folder")?;
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new().try_proxy_from_env(true).build();
        fetch(&agent, VAD_URL, &root.join(VAD_FILE), &st, "vad")?;
        let archive = root.join(format!("{MODEL_DIR_NAME}.tar.bz2"));
        let r = fetch(&agent, MODEL_URL, &archive, &st, "model").and_then(|_| {
            st.lock().unwrap().extracting = true;
            let ok = std::process::Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&root).status().map_err(|e| e.to_string())?.success();
            if ok { Ok(()) } else { Err("extract-failed".into()) }
        });
        let _ = std::fs::remove_file(&archive);
        r?;
        if model_present() { Ok(()) } else { Err("extract-failed".into()) }
    };
    let r = run();
    st.lock().unwrap().done = Some(r);
}

// ---------- the engine ----------

struct Sherpa {
    rec: sherpa_onnx::OfflineRecognizer,
    vad: sherpa_onnx::VadModelConfig,
}

struct SherpaVad(sherpa_onnx::VoiceActivityDetector);

impl Vad for SherpaVad {
    fn accept(&mut self, w: &[f32]) {
        self.0.accept_waveform(w);
    }
    fn detected(&self) -> bool {
        self.0.detected()
    }
    fn pop(&mut self) -> Option<(usize, Vec<f32>)> {
        if self.0.is_empty() {
            return None;
        }
        let seg = self.0.front();
        self.0.pop();
        seg.map(|s| (s.start().max(0) as usize, s.samples().to_vec()))
    }
    fn flush(&mut self) {
        self.0.flush();
    }
    fn reset(&mut self) {
        self.0.reset();
    }
}

/// A detector that never hears speech (when Silero fails to load).
struct Deaf;
impl Vad for Deaf {
    fn accept(&mut self, _: &[f32]) {}
    fn detected(&self) -> bool {
        false
    }
    fn pop(&mut self) -> Option<(usize, Vec<f32>)> {
        None
    }
    fn flush(&mut self) {}
    fn reset(&mut self) {}
}

impl Engine for Sherpa {
    fn decode(&mut self, samples: &[f32]) -> String {
        let stream = self.rec.create_stream();
        stream.accept_waveform(v::SAMPLE_RATE as i32, samples);
        self.rec.decode(&stream);
        stream.get_result().map(|r| r.text).unwrap_or_default()
    }
    fn create_vad(&mut self) -> Box<dyn Vad> {
        match sherpa_onnx::VoiceActivityDetector::create(&self.vad, 30.0) {
            Some(d) => Box::new(SherpaVad(d)),
            None => Box::new(Deaf),
        }
    }
}

/// `loadEngine`: the recognizer and VAD settings `engine.ts` uses.
fn load_engine() -> Result<Sherpa, String> {
    let root = models_root().ok_or("voice-model-missing")?;
    let dir = root.join(MODEL_DIR_NAME);
    let p = |f: &str| Some(dir.join(f).to_string_lossy().into_owned());
    let mut cfg = sherpa_onnx::OfflineRecognizerConfig::default();
    cfg.model_config.transducer = sherpa_onnx::OfflineTransducerModelConfig { encoder: p("encoder.int8.onnx"), decoder: p("decoder.int8.onnx"), joiner: p("joiner.int8.onnx") };
    cfg.model_config.tokens = p("tokens.txt");
    cfg.model_config.num_threads = 4;
    cfg.model_config.provider = Some("cpu".into());
    cfg.model_config.model_type = Some("nemo_transducer".into());
    cfg.decoding_method = Some("greedy_search".into());
    let rec = sherpa_onnx::OfflineRecognizer::create(&cfg).ok_or("the recognition model failed to load")?;
    let mut vad = sherpa_onnx::VadModelConfig::default();
    vad.silero_vad.model = Some(root.join(VAD_FILE).to_string_lossy().into_owned());
    vad.silero_vad.threshold = 0.35;
    vad.silero_vad.min_silence_duration = 0.2;
    vad.silero_vad.min_speech_duration = 0.1;
    vad.silero_vad.window_size = v::VAD_WINDOW as i32;
    vad.silero_vad.max_speech_duration = 10.0;
    vad.sample_rate = v::SAMPLE_RATE as i32;
    vad.num_threads = 1;
    let mut e = Sherpa { rec, vad };
    // Warm the graph so the first real utterance doesn't pay for it.
    e.decode(&vec![0.0; v::SAMPLE_RATE / 2]);
    Ok(e)
}

enum ToWorker {
    Audio(Vec<f32>),
    Dictation(bool, Option<f64>),
    Calibrating(bool),
    Asleep(bool),
    Profile(Option<Profile>),
}

enum FromWorker {
    Started,
    Failed(String),
    Event(Event),
}

fn worker(profile: Option<Profile>, auto_sleep_s: f64, rx: Receiver<ToWorker>, tx: Sender<FromWorker>, ctx: egui::Context) {
    let mut engine = match load_engine() {
        Ok(e) => e,
        Err(e) => {
            let _ = tx.send(FromWorker::Failed(e));
            ctx.request_repaint();
            return;
        }
    };
    let t0 = Instant::now();
    let now = || t0.elapsed().as_secs_f64() * 1000.0;
    let mut svc = v::Service::new(profile, auto_sleep_s);
    svc.start(&mut engine, now());
    let _ = tx.send(FromWorker::Started);
    ctx.request_repaint();
    let mut out = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ToWorker::Audio(s)) => svc.push(&s, &mut engine, now(), &mut out),
            Ok(ToWorker::Dictation(on, ms)) => svc.set_dictation(on, ms, &mut engine, now(), &mut out),
            Ok(ToWorker::Calibrating(on)) => svc.set_calibrating(on, now(), &mut out),
            Ok(ToWorker::Asleep(a)) => svc.set_asleep(a, now(), &mut out),
            Ok(ToWorker::Profile(p)) => svc.profile = p,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !out.is_empty() {
            for e in out.drain(..) {
                if tx.send(FromWorker::Event(e)).is_err() {
                    return;
                }
            }
            ctx.request_repaint();
        }
    }
}

// ---------- the microphone ----------

pub fn input_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// `capture.ts` `downsample`: box-average down to 16 kHz, carrying the
/// leftover samples to the next buffer.
struct Downsampler {
    ratio: f64,
    carry: Vec<f32>,
}

impl Downsampler {
    fn push(&mut self, input: &[f32]) -> Vec<f32> {
        self.carry.extend_from_slice(input);
        if self.ratio <= 1.0 {
            return std::mem::take(&mut self.carry);
        }
        let n = (self.carry.len() as f64 / self.ratio).floor() as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let a = (i as f64 * self.ratio).floor() as usize;
            let b = (((i + 1) as f64 * self.ratio).floor() as usize).min(self.carry.len());
            let span = &self.carry[a..b.max(a + 1).min(self.carry.len())];
            out.push(span.iter().sum::<f32>() / span.len().max(1) as f32);
        }
        let used = ((n as f64) * self.ratio).floor() as usize;
        self.carry.drain(..used.min(self.carry.len()));
        out
    }
}

fn open_mic(device: &str, tx: Sender<ToWorker>) -> Result<cpal::Stream, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = if device.is_empty() {
        host.default_input_device()
    } else {
        host.input_devices().ok().and_then(|mut d| d.find(|d| d.name().is_ok_and(|n| n == device)))
    }
    .ok_or_else(|| "no microphone found".to_string())?;
    let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
    let channels = cfg.channels() as usize;
    let mut ds = Downsampler { ratio: cfg.sample_rate().0 as f64 / v::SAMPLE_RATE as f64, carry: Vec::new() };
    let mut feed = move |mono: Vec<f32>| {
        let out = ds.push(&mono);
        if !out.is_empty() {
            let _ = tx.send(ToWorker::Audio(out));
        }
    };
    let err = |e| eprintln!("voice: microphone error: {e}");
    let sc = cfg.config();
    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => dev.build_input_stream(&sc, move |d: &[f32], _| feed(d.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect()), err, None),
        cpal::SampleFormat::I16 => dev.build_input_stream(&sc, move |d: &[i16], _| feed(d.chunks(channels).map(|f| f.iter().map(|s| *s as f32 / 32768.0).sum::<f32>() / channels as f32).collect()), err, None),
        cpal::SampleFormat::U16 => dev.build_input_stream(&sc, move |d: &[u16], _| feed(d.chunks(channels).map(|f| f.iter().map(|s| (*s as f32 - 32768.0) / 32768.0).sum::<f32>() / channels as f32).collect()), err, None),
        cpal::SampleFormat::I32 => dev.build_input_stream(&sc, move |d: &[i32], _| feed(d.chunks(channels).map(|f| f.iter().map(|s| *s as f32 / 2147483648.0).sum::<f32>() / channels as f32).collect()), err, None),
        f => return Err(format!("unsupported sample format {f:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

// ---------- the session and its card ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pen {
    Underline,
    Highlight,
    Emphasis,
}

impl Pen {
    pub fn name(self) -> &'static str {
        match self {
            Pen::Underline => "underline",
            Pen::Highlight => "highlight",
            Pen::Emphasis => "emphasis",
        }
    }
}

/// What the app does with a heard utterance.
pub enum Action {
    Command { raw: String, verb: &'static str },
    Dictation(String),
    Toast(String),
}

struct Session {
    tx: Sender<ToWorker>,
    rx: Receiver<FromWorker>,
    mic: Option<cpal::Stream>,
    started: bool,
    device: String,
}

#[derive(Default)]
struct Calibration {
    whisper: bool,
    steps: Vec<(&'static str, bool)>,
    at: usize,
    takes: Vec<String>,
    heard: BTreeMap<&'static str, Vec<String>>,
    started: bool,
    advance_at: Option<f64>,
    last: String,
    done: Option<(String, Vec<String>)>,
}

#[derive(Default)]
pub struct Voice {
    session: Option<Session>,
    pub mode: Option<Mode>,
    pub pen: Option<Pen>,
    echo: (String, bool),
    level: f64,
    speech: bool,
    drowsy: Option<f64>,
    holding: bool,
    menu: bool,
    devices: Vec<String>,
    download: Option<Arc<Mutex<Download>>>,
    offer: bool,
    notice: Option<String>,
    calib: Option<Calibration>,
    calibrate_on_start: bool,
}

fn earcon_accept() {
    crate::beep::earcon(880.0, 70.0, false, 0.0);
}
fn earcon_reject() {
    crate::beep::earcon(220.0, 130.0, true, 0.0);
}
fn earcon_mode(to: Mode) {
    match to {
        Mode::Asleep => {
            crate::beep::earcon(520.0, 80.0, false, 0.0);
            crate::beep::earcon(330.0, 110.0, false, 90.0);
        }
        Mode::Dictation => crate::beep::earcon(440.0, 60.0, false, 0.0),
        Mode::Command => {
            crate::beep::earcon(330.0, 80.0, false, 0.0);
            crate::beep::earcon(660.0, 90.0, false, 90.0);
        }
    }
}

impl Voice {
    pub fn active(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.started)
    }

    fn send(&self, m: ToWorker) {
        if let Some(s) = &self.session {
            let _ = s.tx.send(m);
        }
    }

    /// Echo the parse in the card, with its earcon.
    pub fn echo(&mut self, text: impl Into<String>, ok: bool) {
        self.echo = (text.into(), ok);
        if ok { earcon_accept() } else { earcon_reject() }
    }

    /// Voice on or off (`toggleVoice`).
    pub fn toggle(&mut self, s: &VoiceSettings, ctx: &egui::Context) -> Option<String> {
        if self.session.is_some() {
            self.stop();
            return None;
        }
        if !model_present() {
            if self.download.is_some() {
                return Some("Voice model is already downloading — you’ll be notified when it’s ready".into());
            }
            self.offer = true;
            return None;
        }
        let (tx, wrx) = channel();
        let (wtx, rx) = channel();
        let (profile, sleep, c) = (s.profile(), s.auto_sleep_s, ctx.clone());
        if std::thread::Builder::new().name("voice".into()).spawn(move || worker(profile, sleep, wrx, wtx, c)).is_err() {
            return Some("Voice failed to start".into());
        }
        self.session = Some(Session { tx, rx, mic: None, started: false, device: s.input_device.clone() });
        self.mode = Some(Mode::Command);
        self.echo = ("loading model…".into(), true);
        None
    }

    pub fn stop(&mut self) {
        self.session = None;
        self.mode = None;
        self.holding = false;
        self.menu = false;
        self.echo = (String::new(), true);
        self.drowsy = None;
        if let Some(c) = &mut self.calib {
            c.done.get_or_insert(("Voice control stopped".into(), Vec::new()));
        }
    }

    /// Open the calibration dialog, starting voice first if needed.
    pub fn calibrate(&mut self, s: &VoiceSettings, ctx: &egui::Context) -> Option<String> {
        if self.session.is_none() {
            let msg = self.toggle(s, ctx);
            if self.session.is_none() {
                return msg;
            }
            self.calibrate_on_start = true;
        }
        if self.calib.is_none() {
            self.calib = Some(Calibration { whisper: false, steps: Vec::new(), at: 0, takes: Vec::new(), heard: BTreeMap::new(), started: false, advance_at: None, last: String::new(), done: None });
        }
        if self.active() {
            self.send(ToWorker::Calibrating(true));
        }
        None
    }

    fn calibrating(&self) -> bool {
        self.calib.as_ref().is_some_and(|c| c.done.is_none())
    }

    /// Push the (possibly just calibrated) profile to the live session.
    pub fn reload_profile(&self, s: &VoiceSettings) {
        self.send(ToWorker::Profile(s.profile()));
    }

    /// The dictation key, before the key table sees the frame's keys.
    /// While voice is off it does nothing, so a shared chord still reaches
    /// its command.
    pub fn keys(&mut self, ctx: &egui::Context, s: &VoiceSettings) {
        if !self.active() {
            return;
        }
        let Some(combo) = crate::keymap::parse(&s.dictate_key) else { return };
        let (mut pressed, mut released) = (false, false);
        ctx.input_mut(|i| {
            let mut fresh = false;
            i.events.retain(|e| match e {
                egui::Event::Key { key, pressed: true, repeat, modifiers, .. } if *key == combo.key && crate::keymap::combo_of(*key, *modifiers) == combo => {
                    fresh |= !repeat;
                    false
                }
                egui::Event::Key { key, pressed: false, .. } if *key == combo.key && self.holding => {
                    released = true;
                    false
                }
                _ => true,
            });
            pressed = fresh;
            // The chord's own character must not type.
            if pressed || self.holding {
                if let Some(t) = key_text(combo.key) {
                    i.events.retain(|e| !matches!(e, egui::Event::Text(x) if x == t));
                }
            }
        });
        if pressed {
            if s.dictate_toggle && self.holding {
                self.end_dictation();
            } else if !self.holding {
                self.holding = true;
                let limit = s.dictate_toggle.then_some(s.dictate_silence_s * 1000.0);
                self.send(ToWorker::Dictation(true, limit));
            }
        } else if released && !s.dictate_toggle {
            self.end_dictation();
        }
    }

    fn end_dictation(&mut self) {
        if self.holding {
            self.holding = false;
            self.send(ToWorker::Dictation(false, None));
        }
    }

    /// Each frame: the worker's news, the download, and the windows.
    pub fn tick(&mut self, ctx: &egui::Context, s: &mut VoiceSettings) -> Vec<Action> {
        let mut out = Vec::new();
        self.drain(ctx, s, &mut out);
        self.download_ui(ctx, &mut out);
        self.calibration_ui(ctx, s, &mut out);
        if self.session.is_some() {
            self.card(ctx, s, &mut out);
        }
        out
    }

    fn drain(&mut self, ctx: &egui::Context, s: &VoiceSettings, out: &mut Vec<Action>) {
        let Some(sess) = &self.session else { return };
        let msgs: Vec<FromWorker> = sess.rx.try_iter().collect();
        let gone = msgs.is_empty() && matches!(sess.rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
        for m in msgs {
            match m {
                FromWorker::Failed(e) => {
                    self.stop();
                    out.push(Action::Toast(format!("Voice failed to start: {e}")));
                    return;
                }
                FromWorker::Started => {
                    let tx = self.session.as_ref().unwrap().tx.clone();
                    let mic = match open_mic(&s.input_device, tx.clone()) {
                        Ok(m) => m,
                        Err(_) if !s.input_device.is_empty() => match open_mic("", tx) {
                            Ok(m) => {
                                out.push(Action::Toast("Saved microphone not found — using system default".into()));
                                m
                            }
                            Err(e) => {
                                self.stop();
                                out.push(Action::Toast(format!("Microphone unavailable: {e}")));
                                return;
                            }
                        },
                        Err(e) => {
                            self.stop();
                            out.push(Action::Toast(format!("Microphone unavailable: {e}")));
                            return;
                        }
                    };
                    let sess = self.session.as_mut().unwrap();
                    sess.mic = Some(mic);
                    sess.started = true;
                    self.mode = Some(Mode::Command);
                    self.echo = ("listening".into(), true);
                    earcon_mode(Mode::Command);
                    if self.calibrate_on_start || self.calibrating() {
                        self.calibrate_on_start = false;
                        self.send(ToWorker::Calibrating(true));
                    }
                }
                FromWorker::Event(e) => self.route(e, out),
            }
        }
        if gone && self.session.is_some() {
            self.stop();
            out.push(Action::Toast("Voice stopped: the recognizer quit".into()));
        }
        // A microphone change mid-session swaps the stream and the profile.
        if let Some(sess) = self.session.as_mut().filter(|x| x.started && x.device != s.input_device) {
            sess.device = s.input_device.clone();
            match open_mic(&s.input_device, sess.tx.clone()) {
                Ok(m) => sess.mic = Some(m),
                Err(e) => out.push(Action::Toast(format!("Microphone switch failed: {e}"))),
            }
            self.reload_profile(s);
        }
        if self.session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn route(&mut self, e: Event, out: &mut Vec<Action>) {
        let cal = self.calibrating();
        match e {
            Event::Command { raw, verb, .. } => {
                if cal {
                    self.hear(&raw, Some(verb));
                    self.echo = (raw, true);
                } else {
                    out.push(Action::Command { raw, verb });
                }
            }
            Event::Rejection { raw, too_long, .. } => {
                if cal {
                    self.hear(&raw, None);
                    self.echo = (raw, false);
                } else if !too_long {
                    self.echo(format!("(not a command) \"{raw}\""), false);
                }
            }
            Event::Dictation { text, .. } => {
                if cal {
                } else if text.trim().is_empty() {
                    self.echo = ("(nothing heard)".into(), false);
                } else {
                    self.echo(text.clone(), true);
                    out.push(Action::Dictation(text));
                }
            }
            Event::Mode { from, to, trigger } => {
                if from == Mode::Dictation && self.holding && trigger == "silence" {
                    self.holding = false;
                    self.echo = ("dictation stopped — silence".into(), false);
                } else {
                    self.echo = (
                        match to {
                            Mode::Asleep => "say \"wake\" to resume",
                            Mode::Dictation => "release the key to land it",
                            Mode::Command => "",
                        }
                        .into(),
                        true,
                    );
                }
                self.mode = Some(to);
                earcon_mode(to);
            }
            Event::Level { rms, speech, sleep_in_ms } => {
                self.level = rms;
                self.speech = speech;
                self.drowsy = sleep_in_ms;
            }
        }
    }

    // ---------- the card (`ui.ts` VoicePill) ----------

    fn card(&mut self, ctx: &egui::Context, s: &mut VoiceSettings, out: &mut Vec<Action>) {
        let screen = ctx.screen_rect();
        let w = 190.0;
        let pos = s.card_pos.map_or(egui::pos2(screen.right() - w - 16.0, screen.bottom() - 160.0), |p| egui::pos2(p[0], p[1]));
        let pos = egui::pos2(pos.x.clamp(0.0, (screen.right() - w).max(0.0)), pos.y.clamp(0.0, (screen.bottom() - 90.0).max(0.0)));
        let mode = self.mode.unwrap_or(Mode::Command);
        let (dot, label) = match (self.active(), mode) {
            (false, _) => (Color32::GRAY, "starting"),
            (_, Mode::Command) => (Color32::from_rgb(46, 160, 67), "command"),
            (_, Mode::Dictation) => (Color32::from_rgb(220, 120, 30), "dictating"),
            (_, Mode::Asleep) => (Color32::from_rgb(120, 120, 140), "asleep"),
        };
        let fade = self.drowsy.map_or(1.0, |ms| (ms / 10_000.0).max(0.35) as f32);
        let mut stop = false;
        let mut calibrate = false;
        let mut sleep_toggle: Option<bool> = None;
        let area = egui::Area::new(egui::Id::new("voice-card")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            ui.set_opacity(fade);
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(w);
                let head = ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    let speaking = self.speech && mode != Mode::Asleep;
                    ui.painter().circle_filled(r.center(), if speaking { 5.0 } else { 4.0 }, dot);
                    ui.label(RichText::new(label).strong());
                    if let Some(p) = self.pen {
                        ui.label(RichText::new(format!("pen: {}", p.name())).small());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("...").on_hover_text("Voice session menu").clicked() {
                            self.menu = !self.menu;
                            if self.menu {
                                self.devices = input_devices();
                            }
                        }
                    });
                });
                let (text, ok) = &self.echo;
                if !text.is_empty() {
                    let c = if *ok { ui.visuals().text_color() } else { Color32::from_rgb(200, 60, 60) };
                    ui.label(RichText::new(text).color(c).small());
                }
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 4.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, ui.visuals().faint_bg_color);
                let pct = (self.level / 6000.0).min(1.0) as f32;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(w * pct, 4.0)), 2.0, dot);
                if self.menu {
                    ui.separator();
                    ui.label(RichText::new("Microphone").small().strong());
                    ui.radio_value(&mut s.input_device, String::new(), "System default");
                    for d in self.devices.clone() {
                        ui.radio_value(&mut s.input_device, d.clone(), d);
                    }
                    if mode == Mode::Asleep {
                        if ui.button("Wake").clicked() {
                            sleep_toggle = Some(false);
                        }
                    } else if mode == Mode::Command && ui.button("Sleep").clicked() {
                        sleep_toggle = Some(true);
                    }
                    if ui.button("Calibrate to my voice…").clicked() {
                        calibrate = true;
                    }
                    if s.card_pos.is_some() && ui.button("Reset card position").clicked() {
                        s.card_pos = None;
                        self.menu = false;
                    }
                    if ui.button("Stop voice control").clicked() {
                        stop = true;
                    }
                }
                head.response
            })
            .inner
        });
        // Drag by the header; the spot is remembered.
        let drag = ui_drag(ctx, area.inner.rect);
        if drag != egui::Vec2::ZERO {
            s.card_pos = Some([pos.x + drag.x, pos.y + drag.y]);
        }
        if let Some(a) = sleep_toggle {
            self.send(ToWorker::Asleep(a));
            self.menu = false;
        }
        if calibrate {
            self.menu = false;
            if let Some(m) = self.calibrate(s, ctx) {
                out.push(Action::Toast(m));
            }
        }
        if stop {
            self.stop();
        }
    }

    /// For the test driver: one of the windows, filled in.
    pub fn show_sample(&mut self, what: &str) {
        match what {
            "voice-offer" => self.offer = true,
            "voice-notice" => self.notice = Some("Voice model downloaded. Press the voice key (or the ribbon button) to start voice control.".into()),
            _ => {
                let started = what == "voice-calib2";
                let steps = v::VOICE_COMMANDS.iter().map(|&w| (w, false)).collect();
                self.calib = Some(Calibration { steps: if started { steps } else { Vec::new() }, started, ..Default::default() });
            }
        }
    }

    // ---------- the model download ----------

    fn download_ui(&mut self, ctx: &egui::Context, out: &mut Vec<Action>) {
        if self.offer {
            let said = chrome::confirm(ctx, "voice-download", "Voice control", &format!("Voice control needs a one-time download of its recognition model (about {MODEL_DOWNLOAD_MB} MB). This can take a few minutes; you can keep working and you’ll be notified when it’s ready. Download now?"), "Download", "Cancel");
            let go = said == Some(true);
            if said == Some(false) {
                self.offer = false;
            }
            if go {
                self.offer = false;
                self.start_download();
                out.push(Action::Toast("Downloading voice model in the background…".into()));
            }
        }
        if let Some(st) = &self.download {
            let done = st.lock().unwrap().done.take();
            match done {
                Some(Ok(())) => {
                    self.download = None;
                    self.notice = Some("Voice model downloaded. Press the voice key (or the ribbon button) to start voice control.".into());
                }
                Some(Err(e)) => {
                    self.download = None;
                    out.push(Action::Toast(format!("Voice model download failed: {e}")));
                }
                None => ctx.request_repaint_after(Duration::from_millis(500)),
            }
        }
        if let Some(n) = self.notice.clone() {
            let (ok, open) = dlg::bulk(ctx, "voice-ready", "Voice control", 420.0, |ui| {
                dlg::text(ui, &n);
                dlg::footer(ui, |ui| dlg::primary(ui, "OK", true, false).clicked())
            });
            if ok || !open || ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.notice = None;
            }
        }
    }

    pub fn start_download(&mut self) {
        if self.download.is_some() {
            return;
        }
        let st = Arc::new(Mutex::new(Download::default()));
        let st2 = st.clone();
        if std::thread::Builder::new().name("voice-download".into()).spawn(move || download(st2)).is_ok() {
            self.download = Some(st);
        }
    }

    /// "Downloading model: 40%" while a download runs.
    pub fn download_status(&self) -> Option<String> {
        let st = self.download.as_ref()?.lock().unwrap();
        Some(if st.extracting {
            "Unpacking the model…".into()
        } else if st.stage == "model" {
            format!("Downloading the model: {:.0}%", st.pct)
        } else {
            "Downloading the voice detector…".into()
        })
    }

    // ---------- calibration (`calibrate.ts`) ----------

    fn hear(&mut self, raw: &str, verb: Option<&'static str>) {
        let Some(c) = self.calib.as_mut().filter(|c| c.started && c.done.is_none()) else { return };
        let Some(&(want, _)) = c.steps.get(c.at) else { return };
        let t = raw.trim();
        if t.is_empty() || c.advance_at.is_some() {
            return;
        }
        c.takes.push(t.to_string());
        c.last = if verb == Some(want) { format!("heard \"{t}\" (recognized)") } else { format!("heard \"{t}\"") };
        if c.takes.len() >= TAKES_PER_WORD {
            c.advance_at = Some(0.0); // set to a time by the next frame
        }
    }

    fn calibration_ui(&mut self, ctx: &egui::Context, s: &mut VoiceSettings, out: &mut Vec<Action>) {
        let Some(c) = self.calib.as_mut() else { return };
        let now = ctx.input(|i| i.time);
        if c.advance_at == Some(0.0) {
            c.advance_at = Some(now + 0.35);
        }
        let mut advance = c.advance_at.is_some_and(|t| now >= t);
        if c.advance_at.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let (esc, space, enter) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::Escape), i.consume_key(egui::Modifiers::NONE, egui::Key::Space), i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)));
        let mut close = esc;
        let mut start = enter && !c.started;
        if space && c.started && c.done.is_none() {
            advance = true;
        }
        let t = chrome::tokens(ctx);
        let ((), open) = dlg::form(ctx, "voice-calibrate", "Calibrate voice control", 520.0, |ui| {
            dlg::blurb(ui, "Say each word when it appears, at your normal speaking volume, then again. What the recognizer hears becomes your own spelling of the word. Space skips a word; Esc cancels.");
            if !c.started {
                dlg::tick(ui, &mut c.whisper, "Also run a whispered pass (for quiet rooms)");
            }
            if let Some((title, report)) = &c.done {
                ui.label(bold("Done").size(16.0).color(t.text));
                dlg::text(ui, title);
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for line in report {
                        dlg::blurb(ui, line);
                    }
                });
            } else if let Some(&(verb, whisper)) = c.steps.get(c.at) {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.add_space(12.0);
                    ui.label(bold(verb).size(38.4).color(t.text));
                    ui.label(RichText::new(format!("{}{}", if whisper { "whisper: " } else { "say: " }, v::command_label(verb))).size(13.6).color(t.text_muted));
                    ui.label(RichText::new(format!("{} of {} · {}/{TAKES_PER_WORD} heard", c.at + 1, c.steps.len(), c.takes.len())).size(12.5).color(t.text_faint));
                    ui.label(RichText::new(if c.last.is_empty() { " " } else { &c.last }).size(14.4).color(t.text));
                    ui.add_space(12.0);
                });
            }
            dlg::footer(ui, |ui| {
                if !c.started && dlg::primary(ui, "Start", true, false).clicked() {
                    start = true;
                }
                if c.started && c.done.is_none() && dlg::primary(ui, "Skip word", true, false).clicked() {
                    advance = true;
                }
                if dlg::btn(ui, if c.done.is_some() { "Close" } else { "Cancel" }).clicked() {
                    close = true;
                }
            });
        });
        if start && !c.started {
            c.steps = v::VOICE_COMMANDS.iter().map(|&w| (w, false)).collect();
            if c.whisper {
                c.steps.extend(v::VOICE_COMMANDS.iter().map(|&w| (w, true)));
            }
            c.started = true;
            c.at = 0;
            c.takes.clear();
        }
        if advance && c.started && c.done.is_none() {
            if let Some(&(verb, _)) = c.steps.get(c.at) {
                c.heard.entry(verb).or_default().append(&mut c.takes);
            }
            c.takes.clear();
            c.last.clear();
            c.advance_at = None;
            c.at += 1;
            if c.at >= c.steps.len() {
                let (title, report) = finish_calibration(&c.heard, s);
                c.done = Some((title, report));
                self.send(ToWorker::Calibrating(false));
                self.reload_profile(s);
                out.push(Action::Toast("Voice calibration saved".into()));
            }
        }
        if close || !open {
            self.calib = None;
            self.send(ToWorker::Calibrating(false));
        }
    }
}

/// The text a key types, so a dictation chord's character can be dropped.
fn key_text(k: egui::Key) -> Option<&'static str> {
    match k {
        egui::Key::Space => Some(" "),
        _ => None,
    }
}

/// A drag on the card's header this frame.
fn ui_drag(ctx: &egui::Context, header: egui::Rect) -> egui::Vec2 {
    let id = egui::Id::new("voice-card-drag");
    // Read the pointer first: egui's context lock can't be taken again
    // inside `input`.
    let (down, pressed, pos, delta) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.interact_pos(), i.pointer.delta()));
    let mut dragging = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if pressed {
        dragging = pos.is_some_and(|p| header.contains(p));
    }
    if !down {
        dragging = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, dragging));
    if dragging { delta } else { egui::Vec2::ZERO }
}

/// `finish` in `calibrate.ts`: learn this microphone's spellings and report
/// collisions and words never recognized.
fn finish_calibration(heard: &BTreeMap<&'static str, Vec<String>>, s: &mut VoiceSettings) -> (String, Vec<String>) {
    let device = s.input_device.clone();
    let mut aliases: Profile = s.profiles.get(&device).cloned().unwrap_or_default();
    let mut report = Vec::new();
    let mut learned = 0;
    for verb in v::VOICE_COMMANDS {
        let Some(transcripts) = heard.get(verb).filter(|t| !t.is_empty()) else { continue };
        let (got, collisions) = v::learn_aliases(verb, transcripts, Some(&aliases));
        if !got.is_empty() {
            let list = aliases.entry(verb.to_string()).or_default();
            for a in &got {
                if !list.contains(a) {
                    list.push(a.clone());
                }
            }
            learned += got.len();
        }
        for (t, with) in &collisions {
            report.push(format!("\"{verb}\" was heard as \"{t}\", which is how \"{with}\" sounds — say them a little differently."));
        }
        if got.is_empty() && !collisions.is_empty() {
            report.push(format!("\"{verb}\" was not recognized in any take."));
        }
    }
    s.profiles.insert(device, aliases);
    let title = if learned > 0 { format!("{learned} new spelling{} learned for this microphone.", if learned == 1 { "" } else { "s" }) } else { "Every word was recognized as itself — nothing to learn.".into() };
    (title, report)
}

/// `landDictation`: spoken punctuation, paragraph breaks, sentence
/// capitals and a joining space, typed through the typing aids with the
/// armed pen on.
pub fn land(e: &mut crate::editor::Editor, text: &str, dash_style: &str, pen: Option<Pen>) {
    use cardmirror_core::Evidence;
    let segments = v::split_breaks(&v::transform_dictation(text, dash_style));
    if segments.iter().all(|s| s.is_empty()) {
        return;
    }
    let color = e.highlight_pen.clone().unwrap_or_else(|| "yellow".into());
    let context = e.text_before_cursor(40);
    for (i, raw) in segments.iter().enumerate() {
        if i > 0 {
            e.enter(false);
        }
        let t = v::capitalize_for_context(raw, if i == 0 { &context } else { "" });
        if t.is_empty() {
            continue;
        }
        if i == 0 {
            let needs_space = context.chars().last().is_some_and(|c| !c.is_whitespace() && !"([{«“\"'—–-".contains(c));
            if needs_space {
                e.type_text(" ");
            }
        }
        for ch in t.chars() {
            match pen {
                Some(Pen::Underline) => e.arm_typing(|m| m.evidence = Some(Evidence::Underline)),
                Some(Pen::Emphasis) => e.arm_typing(|m| m.evidence = Some(Evidence::Emphasis)),
                Some(Pen::Highlight) => e.arm_typing(|m| m.highlight = Some(color.clone())),
                None => {}
            }
            e.type_text(ch.encode_utf8(&mut [0; 4]));
        }
    }
}

/// Settings → Accessibility → Voice control (experimental).
pub fn settings_ui(ui: &mut egui::Ui, s: &mut VoiceSettings, voice: &mut Voice, ctx: &egui::Context) -> Option<String> {
    let mut say = None;
    crate::chrome::setting_below(ui, "Voice control microphone", Some("Which microphone the voice session (Alt-Shift-V) listens to. \"System default\" follows the OS setting. Device names appear after the first voice session grants microphone access. Desktop only."), |ui| {
        egui::ComboBox::from_id_salt("voice-mic").selected_text(if s.input_device.is_empty() { "System default" } else { s.input_device.as_str() }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.input_device, String::new(), "System default");
            for d in input_devices() {
                ui.selectable_value(&mut s.input_device, d.clone(), d);
            }
        });
    });
    crate::chrome::setting_row(ui, "Voice auto-sleep (seconds)", Some("How long the voice session can sit idle before it parks itself asleep, so a forgotten mic doesn't eat a conversation. The status pill dims during the last ten seconds. Say \"wake\" to resume. 0 disables auto-sleep."), |ui| {
        ui.add(egui::DragValue::new(&mut s.auto_sleep_s).range(0.0..=3600.0));
    });
    crate::chrome::setting_below(ui, "Spoken \"dash\" inserts", Some("The glyph dictated by the bare word \"dash\". Explicit names always work regardless of this setting: \"hyphen\", \"n dash\", \"m dash\", \"double dash\", \"triple dash\", each optionally followed by \"spaced\"."), |ui| {
        egui::ComboBox::from_id_salt("voice-dash").selected_text(DASH_STYLES.iter().find(|d| d.0 == s.dash_style).map_or("— em dash (default)", |d| d.1)).show_ui(ui, |ui| {
            for (k, l) in DASH_STYLES {
                ui.selectable_value(&mut s.dash_style, k.to_string(), l);
            }
        });
    });
    crate::chrome::setting_below(ui, "Voice recognition model", Some("Voice control runs entirely on this computer. Its recognition model is a one-time download (about 640 MB) — the first voice start fetches it, or download it here ahead of a trip with no connection. Delete it to reclaim the space."), |ui| {
        if let Some(st) = voice.download_status() {
            ui.label(st);
        } else if model_present() {
            ui.label("Downloaded");
            if ui.button("Delete").clicked() {
                if voice.session.is_some() {
                    voice.stop();
                }
                delete_model();
                say = Some("Voice model deleted".to_string());
            }
        } else if ui.button(format!("Download (about {MODEL_DOWNLOAD_MB} MB)")).clicked() {
            voice.start_download();
        }
    });
    crate::chrome::setting_below(ui, "Dictation key", Some("Hold it, speak, release: the words land at the cursor — or, with the next setting on, press it once to start and again to stop. Commands need no key — they listen whenever voice is on. A foot pedal that acts as a keyboard key works here too. Default Alt-Shift-Space (Option-Shift-Space on a Mac). While voice is off the key does nothing, so a chord shared with another command still reaches that command."), |ui| {
        let ok = crate::keymap::parse(&s.dictate_key).is_some();
        ui.add(egui::TextEdit::singleline(&mut s.dictate_key).desired_width(140.0).text_color_opt((!ok).then_some(Color32::from_rgb(200, 60, 60))));
    });
    crate::chrome::setting_check(ui, &mut s.dictate_toggle, "Press to start and stop dictation", Some("Instead of holding the dictation key, press it once to start and again to stop — for a mouse macro that can only send a keystroke, or when holding a key is not an option. A run of silence (next setting) also stops it, so a forgotten session never transcribes the room. Dictated text lands at each pause either way."));
    crate::chrome::setting_row(ui, "Stop dictation after silence (seconds)", Some("With press-to-start-and-stop on, this many seconds without speech ends dictation and the mic goes back to listening for commands. Long enough to think; short enough that a forgotten session does not sit open. Default 6."), |ui| {
        ui.add(egui::DragValue::new(&mut s.dictate_silence_s).range(2.0..=600.0));
    });
    crate::chrome::setting_check(ui, &mut s.cleanup, "Clean up dictation with AI", Some("Before dictated words land, a short AI pass fixes mid-sentence self-corrections, drops fillers, adds punctuation, and spells names to match the document — on your own AI key (Settings → Comments & AI). Only the transcript and nearby text are sent, never audio. Turned off, the raw transcript lands; spoken punctuation (\"period\", \"comma\") still works either way."))
        .on_hover_text("Fillers, self-corrections and punctuation are fixed by your AI provider before the text lands. Needs AI features on and a key; if the model takes longer than 2.5 s or fails, what you said lands as heard.");
    let (t, d) = crate::settings_meta::meta("voiceProfiles");
    crate::chrome::setting_below(ui, t, (!d.is_empty()).then_some(d), |ui| {
        if ui.button("Calibrate\u{2026}").clicked() {
            say = voice.calibrate(s, ctx);
        }
    });
    say
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsampling_boxes_to_16k() {
        let mut d = Downsampler { ratio: 3.0, carry: Vec::new() };
        assert_eq!(d.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]), vec![2.0, 5.0]);
        assert_eq!(d.push(&[8.0, 9.0]), vec![8.0], "the carried sample joins the next box");
        let mut e = Downsampler { ratio: 48_000.0 / 16_000.0, carry: Vec::new() };
        assert_eq!(e.push(&vec![0.5; 4800]).len(), 1600);
    }

    #[test]
    fn calibration_learns_and_reports() {
        let mut s = VoiceSettings::default();
        let mut heard = BTreeMap::new();
        heard.insert("glow", vec!["glove".to_string(), "glove".to_string()]);
        heard.insert("cite", vec!["glue".to_string()]);
        heard.insert("line", vec!["line".to_string(), "line".to_string()]);
        let (title, report) = finish_calibration(&heard, &mut s);
        assert_eq!(title, "1 new spelling learned for this microphone.");
        assert_eq!(s.profiles[""]["glow"], vec!["glove".to_string()]);
        assert!(report.iter().any(|r| r.contains("which is how \"glow\" sounds")), "{report:?}");
        assert!(report.iter().any(|r| r == "\"cite\" was not recognized in any take."));
        assert_eq!(s.profile().unwrap()["glow"], vec!["glove".to_string()]);
    }

    #[test]
    fn dictation_lands_with_punctuation_breaks_and_pen() {
        use cardmirror_core::{Doc, Evidence, Kind, Para, Pos, Selection};
        let mut e = crate::editor::Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "Warming is real.")]), egui::Id::new("t"));
        e.sel = Selection::caret(Pos::new(0, 16));
        land(&mut e, "it causes war comma i think new paragraph second point", "em", None);
        assert_eq!(e.doc.paras[0].text(), "Warming is real. It causes war, I think");
        assert_eq!(e.doc.paras[1].text(), "Second point");
        // Mid-sentence, a joining space and no capital; the pen marks the words.
        land(&mut e, "underlined words", "em", Some(Pen::Underline));
        let p = &e.doc.paras[1];
        assert_eq!(p.text(), "Second point underlined words");
        let marked: String = p.runs.iter().filter(|r| r.marks.evidence == Some(Evidence::Underline)).map(|r| r.text.as_str()).collect();
        assert_eq!(marked, "underlined words");
        // A bare dash follows the setting (a "spaced" after it is dropped, as on the desktop).
        land(&mut e, "dash spaced out", "en-spaced", None);
        assert!(e.doc.paras[1].text().ends_with("words – out"), "{}", e.doc.paras[1].text());
    }

    /// The real recognizer on the model's own sample recording, fed the way
    /// the microphone feeds it (48 kHz through the downsampler, 32 ms at a
    /// time). Needs the models: `CARDMIRROR_VOICE_DIR=<voice-models> cargo
    /// test -p cardmirror -- --ignored real_engine --nocapture`.
    #[test]
    #[ignore]
    fn real_engine_dictates_the_sample() {
        let root = models_root().unwrap();
        let wav = sherpa_onnx::Wave::read(&root.join(MODEL_DIR_NAME).join("test_wavs").join("0.wav").to_string_lossy()).expect("the sample recording");
        assert_eq!(wav.sample_rate(), 16_000);
        let mut engine = load_engine().expect("the models load");
        let direct = engine.decode(wav.samples()).trim().to_string();
        println!("direct decode: {direct}");
        assert!(direct.split_whitespace().count() > 5, "{direct}");
        // As the microphone delivers it: 48 kHz, downsampled back.
        let mut ds = Downsampler { ratio: 3.0, carry: Vec::new() };
        let mic: Vec<f32> = wav.samples().iter().flat_map(|s| [*s; 3]).collect();
        let mut svc = v::Service::new(None, 60.0);
        svc.start(&mut engine, 0.0);
        let mut out = Vec::new();
        svc.set_dictation(true, None, &mut engine, 0.0, &mut out);
        let mut t = 0.0;
        for chunk in mic.chunks(1536).chain(std::iter::repeat_n(&[0.0f32; 1536][..], 40)) {
            let s = ds.push(chunk);
            svc.push(&s, &mut engine, t, &mut out);
            t += 32.0;
        }
        svc.set_dictation(false, None, &mut engine, t, &mut out);
        let landed: Vec<String> = out.iter().filter_map(|e| if let Event::Dictation { text, .. } = e { Some(text.clone()) } else { None }).collect();
        println!("dictation landed: {landed:?}");
        let words = |s: &str| s.to_lowercase().split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).collect::<Vec<_>>();
        let want = words(&direct);
        let got = words(&landed.join(" "));
        let hit = want.iter().filter(|w| got.contains(w)).count();
        assert!(hit * 10 >= want.len() * 8, "{hit}/{}: {got:?}", want.len());
        // Command listening on the same recording: a long sentence is
        // never a command.
        let mut svc = v::Service::new(None, 60.0);
        svc.start(&mut engine, 0.0);
        let mut out = Vec::new();
        let mut t = 0.0;
        for chunk in wav.samples().chunks(512).chain(std::iter::repeat_n(&[0.0f32; 512][..], 40)) {
            svc.push(chunk, &mut engine, t, &mut out);
            t += 32.0;
        }
        let heard: Vec<&Event> = out.iter().filter(|e| !matches!(e, Event::Level { .. })).collect();
        println!("command mode: {heard:?}");
        assert!(heard.iter().all(|e| !matches!(e, Event::Command { .. })), "{heard:?}");
    }

    /// Spoken commands through the real recognizer: each file in
    /// `CARDMIRROR_VOICE_SAMPLES` is named `NN_<what it says>.wav` (any
    /// rate, mono); they're played in order with a second of silence
    /// between, and the events are printed. Sleep and wake phrases change
    /// the mode; a word said while asleep is ignored.
    #[test]
    #[ignore]
    fn real_engine_hears_commands() {
        let Some(dir) = std::env::var_os("CARDMIRROR_VOICE_SAMPLES") else { return };
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "wav")).collect();
        files.sort();
        let mut engine = load_engine().expect("the models load");
        let mut svc = v::Service::new(None, 60.0);
        svc.start(&mut engine, 0.0);
        let (mut out, mut t) = (Vec::new(), 0.0);
        for f in &files {
            let wav = sherpa_onnx::Wave::read(&f.to_string_lossy()).unwrap();
            let mut ds = Downsampler { ratio: wav.sample_rate() as f64 / 16_000.0, carry: Vec::new() };
            let mut s = ds.push(wav.samples());
            s.extend(std::iter::repeat_n(0.0, 16_000));
            let before = out.len();
            for chunk in s.chunks(512) {
                svc.push(chunk, &mut engine, t, &mut out);
                t += 32.0;
            }
            let said = f.file_stem().unwrap().to_string_lossy().split_once('_').unwrap().1.to_string();
            let got: Vec<&Event> = out[before..].iter().filter(|e| !matches!(e, Event::Level { .. })).collect();
            println!("{said:>12}: {got:?}");
        }
    }

    #[test]
    fn earcons_are_short_and_quiet() {
        let peak = (0..4800).map(|i| crate::beep::earcon_sample(880.0, 70.0, false, i as f32 / 48_000.0).abs()).fold(0.0f32, f32::max);
        assert!(peak <= 0.04 && peak > 0.03, "{peak}");
        assert_eq!(crate::beep::earcon_sample(880.0, 70.0, false, 0.08), 0.0);
        assert_eq!(crate::beep::earcon_sample(220.0, 130.0, true, 0.001).abs(), 0.04 * (0.001f32 / 0.04).powf(0.001 / 0.13));
    }
}

#[cfg(test)]
mod key_tests {
    #[test]
    fn voice_keys_parse() {
        use eframe::egui::{Key, Modifiers};
        let m = Modifiers { alt: true, shift: true, ..Default::default() };
        assert_eq!(crate::keymap::parse("Alt-Shift-v"), Some(crate::keymap::combo_of(Key::V, m)));
        assert_eq!(crate::keymap::parse("Alt-Shift-Space"), Some(crate::keymap::combo_of(Key::Space, m)));
    }
}
