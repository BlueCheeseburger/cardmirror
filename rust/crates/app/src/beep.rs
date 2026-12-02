//! Timer beeps (`timer-audio.ts`): a short A5 at each alert point and a
//! double B5 at 0:00, synthesized as the desktop's Web Audio does (sine,
//! 15 ms attack, held to 120 ms, faded out by 180 ms; volume squared
//! times 0.35). One audio thread owns the output stream and mixes queued
//! tones; when no output device opens, beeps are silently skipped. Voice
//! control's earcons play through the same thread.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

use cardmirror_core::timer::Timer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Threshold,
    End,
}

/// The tone pulses of a beep: (start offset s, frequency Hz).
fn pulses(kind: Kind) -> Vec<(f32, f32)> {
    match kind {
        Kind::Threshold => vec![(0.0, 880.0)],
        Kind::End => vec![(0.0, 988.0), (0.22, 988.0)],
    }
}

/// Envelope at `t` seconds into a pulse.
fn envelope(t: f32, peak: f32) -> f32 {
    if t < 0.0 || t >= 0.2 {
        0.0
    } else if t < 0.015 {
        peak * t / 0.015
    } else if t < 0.12 {
        peak
    } else {
        // exponentialRampToValueAtTime(0.0001, +0.18)
        let k = ((t - 0.12) / 0.06).min(1.0);
        peak * (0.0001f32 / peak.max(1e-6)).powf(k)
    }
}

/// One sample of a beep `t` seconds after it starts.
pub fn sample(kind: Kind, volume: f32, t: f32) -> f32 {
    let peak = (volume / 100.0).clamp(0.0, 1.0).powi(2) * 0.35;
    pulses(kind).iter().map(|&(off, f)| envelope(t - off, peak) * (std::f32::consts::TAU * f * (t - off)).sin()).sum()
}

/// What the audio thread plays: a timer beep, or a voice earcon
/// (`ui.ts` `beep`: frequency, length in ms, square wave, delay in ms).
#[derive(Clone, Copy, Debug)]
enum Sound {
    Timer(Kind, f32),
    Earcon { freq: f32, ms: f32, square: bool, delay_ms: f32 },
}

impl Sound {
    fn sample(self, t: f32) -> f32 {
        match self {
            Sound::Timer(kind, volume) => sample(kind, volume, t),
            Sound::Earcon { freq, ms, square, delay_ms } => earcon_sample(freq, ms, square, t - delay_ms / 1000.0),
        }
    }
}

/// One sample of a voice earcon `t` seconds in: gain 0.04 ramped
/// exponentially to 0.001 over its length, as the desktop's Web Audio does.
pub fn earcon_sample(freq: f32, ms: f32, square: bool, t: f32) -> f32 {
    let dur = ms / 1000.0;
    if t < 0.0 || t >= dur {
        return 0.0;
    }
    let gain = 0.04 * (0.001f32 / 0.04).powf(t / dur);
    let phase = (std::f32::consts::TAU * freq * t).sin();
    gain * if square { phase.signum() } else { phase }
}

struct Tone {
    sound: Sound,
    at: u64,
}

fn sender() -> Option<&'static Sender<Sound>> {
    static TX: OnceLock<Option<Sender<Sound>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Sound>();
        std::thread::Builder::new()
            .name("timer-audio".into())
            .spawn(move || {
                use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
                let Some(dev) = cpal::default_host().default_output_device() else { return };
                let Ok(cfg) = dev.default_output_config() else { return };
                let rate = cfg.sample_rate().0 as f32;
                let channels = cfg.channels() as usize;
                let tones: Arc<Mutex<Vec<Tone>>> = Arc::new(Mutex::new(Vec::new()));
                let clock = Arc::new(Mutex::new(0u64));
                let (t2, c2) = (tones.clone(), clock.clone());
                let stream = dev.build_output_stream(
                    &cfg.config(),
                    move |out: &mut [f32], _| {
                        let mut tones = t2.lock().unwrap();
                        let mut now = c2.lock().unwrap();
                        for frame in out.chunks_mut(channels) {
                            let v: f32 = tones.iter().map(|t| t.sound.sample((*now - t.at) as f32 / rate)).sum();
                            frame.iter_mut().for_each(|s| *s = v);
                            *now += 1;
                        }
                        let n = *now;
                        tones.retain(|t| (n - t.at) as f32 / rate < 0.5);
                    },
                    |_| {},
                    None,
                );
                let Ok(stream) = stream else { return };
                if stream.play().is_err() {
                    return;
                }
                while let Ok(sound) = rx.recv() {
                    let at = *clock.lock().unwrap();
                    tones.lock().unwrap().push(Tone { sound, at });
                }
                drop(stream);
            })
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

pub fn play(kind: Kind, volume: f32) {
    if let Some(tx) = sender() {
        let _ = tx.send(Sound::Timer(kind, volume));
    }
}

/// A voice earcon (silently skipped with no output device).
pub fn earcon(freq: f32, ms: f32, square: bool, delay_ms: f32) {
    if let Some(tx) = sender() {
        let _ = tx.send(Sound::Earcon { freq, ms, square, delay_ms });
    }
}

/// Crossing detection (`computeBeepSchedule`'s points, checked each frame):
/// a beep when the running countdown passes an alert point, a double beep
/// at 0:00. The stopwatch never beeps.
#[derive(Default)]
pub struct Beeper {
    last: Option<(u8, i64)>,
}

impl Beeper {
    /// What to play now, given the timer and the alert points (seconds).
    pub fn tick(&mut self, t: &Timer, now: i64, alerts: &[u32]) -> Option<Kind> {
        let mode = t.mode as u8;
        let cur = t.visible_ms(now);
        let prev = self.last.replace((mode, cur));
        if !t.running || t.is_stopwatch() {
            return None;
        }
        let (pm, pv) = prev?;
        if pm != mode || pv <= cur {
            return None;
        }
        if pv > 0 && cur <= 0 {
            return Some(Kind::End);
        }
        alerts.iter().any(|&s| {
            let ms = s as i64 * 1000;
            ms > 0 && pv > ms && cur <= ms
        })
        .then_some(Kind::Threshold)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_shape_matches_the_desktop() {
        let rate = 48_000.0;
        let wave = |k: Kind| (0..(rate * 0.5) as usize).map(|i| sample(k, 100.0, i as f32 / rate)).collect::<Vec<_>>();
        let a = wave(Kind::Threshold);
        // About 880 Hz: zero crossings over the held part (15-120 ms).
        let held = &a[(0.02 * rate) as usize..(0.12 * rate) as usize];
        let crossings = held.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32;
        let hz = crossings / 2.0 / 0.10;
        assert!((hz - 880.0).abs() < 15.0, "{hz}");
        // Peak 0.35 at full volume, silent after 200 ms.
        let peak = a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.35).abs() < 0.01, "{peak}");
        assert!(a[(0.21 * rate) as usize..].iter().all(|v| *v == 0.0));
        // The end beep pulses twice.
        let e = wave(Kind::End);
        let loud = |from: f32, to: f32| e[(from * rate) as usize..(to * rate) as usize].iter().any(|v| v.abs() > 0.2);
        assert!(loud(0.02, 0.12) && !loud(0.205, 0.215) && loud(0.24, 0.34));
        // Volume is squared: half volume is a quarter as loud.
        let half = (0..2400).map(|i| sample(Kind::Threshold, 50.0, 0.05 + i as f32 / rate).abs()).fold(0.0f32, f32::max);
        assert!((half - 0.35 / 4.0).abs() < 0.005, "{half}");
    }

    #[test]
    fn beeps_at_alert_points_and_zero_only() {
        let mut t = Timer::default();
        t.set_active_ms(7_000);
        t.toggle(0);
        let mut b = Beeper::default();
        let mut got = Vec::new();
        let mut now = 0;
        while now <= 8_000 {
            if let Some(k) = b.tick(&t, now, &[5, 3, 1]) {
                got.push((now, k));
            }
            now += 100;
        }
        let times: Vec<i64> = got.iter().map(|g| g.0).collect();
        assert_eq!(times, vec![2_000, 4_000, 6_000, 7_000], "{got:?}");
        assert_eq!(got.last().unwrap().1, Kind::End);
        assert!(got[..3].iter().all(|g| g.1 == Kind::Threshold));
    }
}
