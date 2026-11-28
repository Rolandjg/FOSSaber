//! The slash sound styles the player can pick (*Settings → Audio → Slash sound*):
//!
//! - **Saber** (the default): the recorded `slash.wav` in the project root. Godot imports it
//!   mono, normalised and uncompressed (see `slash.wav.import`); here it's trimmed so the hit
//!   lands the moment the blade connects, its tail cut where it fades out, and levelled to sit
//!   with the others. If it can't be loaded, Crisp stands in.
//!
//! The rest are synthesised at startup from a few layers each:
//!
//! - **Crisp**: a tight, bright "tshk": a hard click, a burst of hissing snap and a small knock
//!   underneath. Short and clean, it stays out of the music's way.
//! - **Blade**: a sword's "shing": a fast swipe of air and a short metallic ring (the partials of
//!   a struck steel bar, each a pair a few hertz apart so it shimmers).
//! - **Thock**: deep and physical, like hitting a dense rubber block: a pitched punch that drops
//!   fast, a snap and a click, driven a little.
//! - **Crystal**: a glassy "tink": high bell partials over a soft body, ringing into a small room.
//! - **Pulse**: an energy cut for a light saber: an FM zap sweeping down, a hiss and a sub thump.
//!
//! Each style has four distinct takes (including subtly EQ/rate-sculpted takes of `slash.wav`, so
//! a stream of cuts isn't a machine gun) and a lighter, shorter take for chain links. Every one
//! goes through a little saturation and a short, small room so it doesn't sound dry and digital.

use crate::audio::{envelope, finish, samples, sweep, Noise, Svf, MIX_RATE};
pub use crate::game::settings::HitStyle;

const SR: f64 = MIX_RATE as f64;
const TAU: f64 = std::f64::consts::TAU;

/// Distinct takes of each slash style.
pub const VARIANTS: u32 = 4;

/// The styles made here rather than recorded.
#[cfg(test)]
pub const SYNTHESISED: [HitStyle; 5] =
    [HitStyle::Crisp, HitStyle::Blade, HitStyle::Thock, HitStyle::Crystal, HitStyle::Pulse];

/// The recording: where it is, how loud its first 150 ms should be (like the synthesised
/// slashes), the most its peak may reach, and how long it may ring.
#[cfg_attr(test, allow(dead_code))]
const RECORDING_PATH: &str = "res://slash.wav";
const RECORDED_RMS: f64 = 0.17;
const RECORDED_PEAK: f64 = 0.98;
const RECORDED_LEN: f64 = 1.6;
/// A chain link from the recording: sped up this much, this long, this much quieter.
const RECORDED_LINK: (f64, f64, f64) = (1.25, 0.3, 0.59);

/// How many distinct takes `style` has.
pub fn variants(_style: HitStyle) -> u32 {
    VARIANTS
}

/// A good cut in `style`, take `variant`.
pub fn slash(style: HitStyle, variant: u32) -> Vec<f32> {
    let v = variant % VARIANTS;
    let take = Take::new(style, v, false);
    match style {
        HitStyle::Saber => match recording() {
            Some(r) => r.slashes[v as usize].clone(),
            None => crisp(Take::new(HitStyle::Crisp, v, false)),
        },
        HitStyle::Crisp => crisp(take),
        HitStyle::Blade => blade(take),
        HitStyle::Thock => thock(take),
        HitStyle::Crystal => crystal(take),
        HitStyle::Pulse => pulse(take),
    }
}

/// A chain link in `style`: the same character, lighter, higher and shorter.
pub fn link(style: HitStyle) -> Vec<f32> {
    let take = Take::new(style, 1, true);
    match style {
        HitStyle::Saber => match recording() {
            Some(r) => r.link.clone(),
            None => crisp(Take::new(HitStyle::Crisp, 1, true)),
        },
        HitStyle::Crisp => crisp(take),
        HitStyle::Blade => blade(take),
        HitStyle::Thock => thock(take),
        HitStyle::Crystal => crystal(take),
        HitStyle::Pulse => pulse(take),
    }
}

/// The recorded slash sculpted into `VARIANTS` subtly distinct takes, plus a chain link.
struct Recording {
    slashes: [Vec<f32>; VARIANTS as usize],
    link: Vec<f32>,
}

static RECORDING: std::sync::OnceLock<Option<Recording>> = std::sync::OnceLock::new();

/// Loaded on first use (the main thread, from Godot's import of the file).
fn recording() -> Option<&'static Recording> {
    RECORDING.get_or_init(|| load_recording().map(|(raw, rate)| Recording::new(&raw, rate))).as_ref()
}

#[cfg(not(test))]
/// The user's recorded slash sound, mono, with its sample rate.
fn load_recording() -> Option<(Vec<f32>, i32)> {
    crate::audio::load_mono(RECORDING_PATH)
}

#[cfg(test)]
/// Tests never load the recording.
fn load_recording() -> Option<(Vec<f32>, i32)> {
    None
}

impl Recording {
    /// From the raw mono recording at `rate` Hz: build 4 subtly sculpted takes (slight rate +
    /// gentle high-shelf/body tilt) so consecutive cuts never sound like a static copy-paste.
    fn new(raw: &[f32], rate: i32) -> Self {
        const PROFILES: [(f64, f64, f64); VARIANTS as usize] = [
            // (speed, high-shelf tilt around 2.6 kHz, warm low-mid boost around 500 Hz)
            (0.972, -0.10, 0.08),
            (0.996, 0.02, 0.00),
            (1.020, 0.13, -0.04),
            (1.044, 0.07, 0.05),
        ];
        let level = |buf: &[f64]| -> f64 {
            let head = &buf[..buf.len().min(samples(0.15))];
            let rms = (head.iter().map(|v| v * v).sum::<f64>() / head.len().max(1) as f64).sqrt();
            let peak = buf.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            if rms > 0.0 { (RECORDED_RMS / rms).min(RECORDED_PEAK / peak) } else { 0.0 }
        };
        let slashes = PROFILES.map(|(spd, bright, body)| {
            let mut s = trimmed(raw, rate, spd, RECORDED_LEN);
            let (mut hi_f, mut body_f) = (Svf::default(), Svf::default());
            for x in s.iter_mut() {
                let hi = hi_f.tick(*x, 2600.0, 0.7).high;
                let lo = body_f.tick(*x, 520.0, 0.85).band;
                *x += hi * bright + lo * body;
            }
            let gain = level(&s);
            s.iter().map(|v| (v * gain) as f32).collect()
        });
        let base_slash = trimmed(raw, rate, 1.0, RECORDED_LEN);
        let base_gain = level(&base_slash);
        let (speed, len, quieter) = RECORDED_LINK;
        let link = trimmed(raw, rate, speed, len);
        Self {
            slashes,
            link: link.iter().map(|v| (v * base_gain * quieter) as f32).collect(),
        }
    }
}

/// `raw` at `rate` Hz, played `speed` times faster, at the mix rate: starting just before the
/// hit (no lead-in, so it lands on the cut), ending where it has faded out or at `max_len` s,
/// with a short fade at each end so it never clicks.
fn trimmed(raw: &[f32], rate: i32, speed: f64, max_len: f64) -> Vec<f64> {
    let step = rate as f64 * speed / SR;
    let n = ((raw.len() as f64 - 1.0) / step).max(0.0) as usize;
    let r: Vec<f64> = (0..n)
        .map(|i| {
            let x = i as f64 * step;
            let (k, f) = (x as usize, x.fract());
            raw[k] as f64 * (1.0 - f) + raw[(k + 1).min(raw.len() - 1)] as f64 * f
        })
        .collect();
    let peak = r.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if peak <= 0.0 {
        return vec![0.0; samples(0.01)];
    }
    let onset = r.iter().position(|v| v.abs() > peak * 0.1).unwrap_or(0);
    let start = onset.saturating_sub(samples(0.0015));
    let quiet = r.iter().rposition(|v| v.abs() > peak * 0.002).unwrap_or(onset) + 1;
    let end = quiet.min(start + samples(max_len)).max(start + 1);
    let mut s = r[start..end].to_vec();
    let fade_in = samples(0.001).min(s.len());
    for (i, v) in s[..fade_in].iter_mut().enumerate() {
        *v *= 0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade_in as f64).cos();
    }
    let fade_out = samples(0.3).min(s.len() / 3).max(1);
    let len = s.len();
    for (i, v) in s[len - fade_out..].iter_mut().enumerate() {
        *v *= 0.5 + 0.5 * (std::f64::consts::PI * (i + 1) as f64 / fade_out as f64).cos();
    }
    s
}

/// A wrong-colour or wrong-direction cut (all styles): a muffled, damped metallic-rubber clank
/// with a falling sour tritone bump. Unmistakably "wrong", never harsh.
pub fn bad_cut() -> Vec<f32> {
    let mut rng = Noise::new(0xbad2);
    let (mut lp, mut lp2, mut bp) = (Svf::default(), Svf::default(), Svf::default());
    let (mut a, mut b) = (0.0_f64, 0.0_f64);
    let n = samples(0.32);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x_n = rng.next();
            let thud = lp.tick(x_n, sweep(t, 1350.0, 260.0, 0.065), 0.9).low * envelope(t, 0.0014, 0.052);
            let clank = bp.tick(x_n, 740.0, 5.5).band * envelope(t, 0.0008, 0.022) * 0.75;
            // Two low tones slightly detuned + sour tritone whisper, falling: a dull, unmistakable clunk.
            a += (148.0 + 76.0 * (-t / 0.022).exp()) / SR;
            b += (158.0 + 82.0 * (-t / 0.022).exp()) / SR;
            let tone = ((a * TAU).sin() + 0.9 * (b * TAU).sin()) * envelope(t, 0.002, 0.088);
            let x = 1.65 * thud + clank + 0.62 * tone;
            lp2.tick(sat(x, 1.9), 2100.0, 0.75).low
        })
        .collect();
    finish(room(&dry, 0.12, 0.55), 0.7)
}

/// Per-take random spread, and the chain-link scaling.
struct Take {
    rng: Noise,
    /// Multiplies every pitch and filter frequency.
    pitch: f64,
    /// Multiplies every decay.
    decay: f64,
    /// Final peak level.
    peak: f64,
}

impl Take {
    /// Per-take settings, seeded by style and variant; `link` makes a shorter, higher chain-link take.
    fn new(style: HitStyle, variant: u32, link: bool) -> Self {
        let mut rng = Noise::new(0x5eed + style as u32 * 104_729 + variant * 7919);
        let spread = rng.range(-1.0, 1.0);
        let (pitch, decay, peak) = if link { (1.3, 0.5, 0.5) } else { (1.0, 1.0, 0.85) };
        Self { pitch: pitch * (1.0 + 0.045 * spread), decay: decay * rng.range(0.9, 1.1), peak, rng }
    }

    /// Sample count for `seconds`, scaled by this take's decay (at least 60%).
    fn len(&self, seconds: f64) -> usize {
        samples(seconds * self.decay.max(0.6))
    }
}

/// A soft clip with `drive`, normalised so ±1 stays ±1.
fn sat(x: f64, drive: f64) -> f64 {
    (x * drive).tanh() / drive.tanh()
}

/// A hard little click: a millisecond of very bright noise.
struct Click(Svf);

impl Click {
    /// One click sample: high-passed noise `n` under a very fast envelope.
    fn tick(&mut self, n: f64, t: f64, cutoff: f64) -> f64 {
        self.0.tick(n, cutoff, 0.7).high * envelope(t, 0.00015, 0.0011)
    }
}

/// A short, small room: four damped combs and two all-passes (Freeverb's structure, scaled
/// down), fed through a high-pass so the tail stays clear. Returns the dry sound plus `wet` of
/// the room, with room enough at the end for the tail.
fn room(dry: &[f64], wet: f64, feedback: f64) -> Vec<f64> {
    const COMBS: [usize; 4] = [701, 751, 809, 863];
    const ALLPASS: [usize; 2] = [347, 113];
    let tail = samples(0.18);
    let mut combs: Vec<(Vec<f64>, usize, f64)> = COMBS.iter().map(|&n| (vec![0.0; n], 0, 0.0)).collect();
    let mut aps: Vec<(Vec<f64>, usize)> = ALLPASS.iter().map(|&n| (vec![0.0; n], 0)).collect();
    let mut hp = Svf::default();
    let damp = 0.35;
    (0..dry.len() + tail)
        .map(|i| {
            let x = dry.get(i).copied().unwrap_or(0.0);
            let input = hp.tick(x, 350.0, 0.7).high * 0.3;
            let mut sum = 0.0;
            for (buf, idx, store) in combs.iter_mut() {
                let out = buf[*idx];
                *store = out * (1.0 - damp) + *store * damp;
                buf[*idx] = input + *store * feedback;
                *idx = (*idx + 1) % buf.len();
                sum += out;
            }
            let mut y = sum * 0.25;
            for (buf, idx) in aps.iter_mut() {
                let b = buf[*idx];
                buf[*idx] = y + b * 0.5;
                y = b - y;
                *idx = (*idx + 1) % buf.len();
            }
            x + y * wet * 4.0
        })
        .collect()
}

/// A bank of decaying partials (frequency ratio, level, decay s), each doubled a few hertz
/// sharp so it beats and shimmers like real metal or glass.
struct Partials {
    phases: Vec<f64>,
}

impl Partials {
    /// Phase state for `n` partials, two detuned oscillators each.
    fn new(n: usize) -> Self {
        Self { phases: vec![0.0; n * 2] }
    }

    /// One sample of the partial cluster: (ratio, level, decay) per part, pairs detuned by `beat` Hz.
    fn tick(&mut self, t: f64, f0: f64, parts: &[(f64, f64, f64)], beat: f64, attack: f64) -> f64 {
        let mut s = 0.0;
        for (k, &(ratio, level, decay)) in parts.iter().enumerate() {
            let f = f0 * ratio;
            self.phases[2 * k] += f / SR;
            self.phases[2 * k + 1] += (f + beat * (1.0 + k as f64 * 0.7)) / SR;
            let env = envelope(t, attack, decay);
            s += ((self.phases[2 * k] * TAU).sin() + 0.7 * (self.phases[2 * k + 1] * TAU).sin()) * level * env;
        }
        s * 0.6
    }
}

/// Crisp: a bright snap over a low knock.
fn crisp(mut tk: Take) -> Vec<f32> {
    let (p, d) = (tk.pitch, tk.decay);
    let snap_hz = tk.rng.range(2900.0, 3500.0) * p;
    let knock_hz = tk.rng.range(310.0, 360.0) * p;
    let (mut click, mut bp, mut air) = (Click(Svf::default()), Svf::default(), Svf::default());
    let mut knock = 0.0_f64;
    let n = tk.len(0.16);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x = tk.rng.next();
            let c = click.tick(x, t, 7200.0);
            let snap = bp.tick(x, sweep(t, snap_hz, snap_hz * 0.58, 0.048), 1.15).band * envelope(t, 0.0004, 0.025 * d);
            let fizz = air.tick(x, 9200.0, 0.7).high * envelope(t, 0.0008, 0.036 * d);
            knock += (knock_hz * 0.58 + knock_hz * 0.52 * (-t / 0.011).exp()) / SR;
            let body = ((knock * TAU).sin() + 0.25 * (knock * 2.0 * TAU).sin()) * envelope(t, 0.0007, 0.029 * d);
            sat(1.1 * c + 2.0 * snap + 0.22 * fizz + 0.52 * body, 1.65)
        })
        .collect();
    finish(room(&dry, 0.14, 0.62), tk.peak)
}

/// Blade: a metallic inharmonic ring with a high swipe.
fn blade(mut tk: Take) -> Vec<f32> {
    let (p, d) = (tk.pitch, tk.decay);
    let f0 = tk.rng.range(2350.0, 2650.0) * p;
    let swipe_hz = tk.rng.range(7200.0, 8400.0) * p;
    // A dense, inharmonic cluster (forged steel blade modes), the higher ones dying faster.
    let parts = [(1.0, 1.0, 0.115 * d), (1.47, 0.72, 0.082 * d), (2.09, 0.52, 0.062 * d), (2.56, 0.36, 0.046 * d), (3.39, 0.24, 0.032 * d)];
    let (mut click, mut bp) = (Click(Svf::default()), Svf::default());
    let mut ring = Partials::new(parts.len());
    let mut body = 0.0_f64;
    let n = tk.len(0.30);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x = tk.rng.next();
            let c = click.tick(x, t, 6400.0);
            let swipe = bp.tick(x, sweep(t, swipe_hz, swipe_hz * 0.36, 0.048), 1.35).band * envelope(t, 0.0018, 0.032 * d);
            let metal = ring.tick(t, f0, &parts, 3.8, 0.0012);
            body += (250.0 + 135.0 * (-t / 0.01).exp()) * p / SR;
            let thump = (body * TAU).sin() * envelope(t, 0.0009, 0.03 * d);
            sat(0.75 * c + 2.1 * swipe + 0.28 * metal + 0.36 * thump, 1.35)
        })
        .collect();
    finish(room(&dry, 0.20, 0.68), tk.peak)
}

/// Thock: a woody, low-ish knock.
fn thock(mut tk: Take) -> Vec<f32> {
    let (p, d) = (tk.pitch, tk.decay);
    // Above ~150 Hz: the Quest's own speakers play little below that.
    let low = tk.rng.range(195.0, 215.0) * p;
    let snap_hz = tk.rng.range(1500.0, 1900.0) * p;
    let wood_hz = tk.rng.range(780.0, 900.0) * p;
    let (mut click, mut bp, mut tone, mut wood) = (Click(Svf::default()), Svf::default(), Svf::default(), Svf::default());
    let mut ph = 0.0_f64;
    let n = tk.len(0.22);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x = tk.rng.next();
            let c = click.tick(x, t, 5000.0);
            ph += (low + low * 2.2 * (-t / 0.01).exp()) / SR;
            let punch = ((ph * TAU).sin() + 0.3 * (2.0 * ph * TAU).sin()) * envelope(t, 0.0007, 0.05 * d);
            let snap = bp.tick(x, snap_hz, 0.9).band * envelope(t, 0.0005, 0.017 * d);
            // A hollow, woody resonance rung by the hit's first few milliseconds.
            let knock = wood.tick(x * envelope(t, 0.0002, 0.003), wood_hz, 9.0).band * envelope(t, 0.0005, 0.035 * d);
            let x = sat(0.9 * c + 0.7 * punch + 3.2 * snap + 14.0 * knock, 2.2);
            // Round the very top off: dense, not fizzy.
            tone.tick(x, 6500.0, 0.7).low
        })
        .collect();
    finish(room(&dry, 0.1, 0.55), tk.peak)
}

/// Crystal: a glassy bell.
fn crystal(mut tk: Take) -> Vec<f32> {
    let (p, d) = (tk.pitch, tk.decay);
    let f0 = tk.rng.range(1900.0, 2250.0) * p;
    let parts = [(1.0, 1.0, 0.15 * d), (2.32, 0.5, 0.085 * d), (4.25, 0.28, 0.05 * d), (6.63, 0.14, 0.03 * d)];
    let (mut click, mut bp) = (Click(Svf::default()), Svf::default());
    let mut bell = Partials::new(parts.len());
    let mut body = 0.0_f64;
    let n = tk.len(0.28);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x = tk.rng.next();
            let c = click.tick(x, t, 8000.0);
            let swish = bp.tick(x, 4500.0 * p, 1.2).band * envelope(t, 0.001, 0.018 * d);
            let glass = bell.tick(t, f0, &parts, 1.8, 0.0008);
            body += (210.0 + 70.0 * (-t / 0.01).exp()) * p / SR;
            let soft = (body * TAU).sin() * envelope(t, 0.001, 0.022 * d);
            sat(0.8 * c + 0.7 * swish + 0.5 * glass + 0.35 * soft, 1.2)
        })
        .collect();
    finish(room(&dry, 0.24, 0.7), tk.peak)
}

/// Pulse: a falling FM zap over a sub thump.
fn pulse(mut tk: Take) -> Vec<f32> {
    let (p, d) = (tk.pitch, tk.decay);
    let top = tk.rng.range(1700.0, 2100.0) * p;
    let (mut click, mut hiss, mut tone) = (Click(Svf::default()), Svf::default(), Svf::default());
    let (mut car, mut modu, mut sub) = (0.0_f64, 0.0_f64, 0.0_f64);
    let n = tk.len(0.22);
    let dry: Vec<f64> = (0..n)
        .map(|i| {
            let t = i as f64 / SR;
            let x = tk.rng.next();
            let c = click.tick(x, t, 6000.0);
            let fc = sweep(t, top, 230.0 * p, 0.07);
            car += fc / SR;
            modu += fc * 1.5 / SR;
            let index = 3.5 * (-t / 0.028).exp();
            let zap = (car * TAU + index * (modu * TAU).sin()).sin() * envelope(t, 0.0007, 0.055 * d);
            let h = hiss.tick(x, 3600.0 * p, 1.0).band * envelope(t, 0.0008, 0.016 * d);
            sub += (110.0 + 80.0 * (-t / 0.015).exp()) * p / SR;
            let thump = (sub * TAU).sin() * envelope(t, 0.001, 0.04 * d);
            let x = sat(0.6 * c + 0.75 * zap + 0.9 * h + 0.5 * thump, 1.8);
            tone.tick(x, 9000.0, 0.7).low
        })
        .collect();
    finish(room(&dry, 0.12, 0.6), tk.peak)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Peak absolute sample.
    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Root mean square level.
    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
    }

    #[test]
    fn every_style_is_clean_punchy_and_short() {
        for style in SYNTHESISED {
            for v in 0..VARIANTS {
                let s = slash(style, v);
                let name = format!("{} {v}", style.name());
                assert!(s.iter().all(|x| x.is_finite()), "{name}: NaN");
                assert!((peak(&s) - 0.85).abs() < 1e-3, "{name}: peak {}", peak(&s));
                assert!(s.len() <= samples(0.6), "{name}: {} s long", s.len() as f64 / SR);
                assert!(s.last().unwrap().abs() < 0.01, "{name}: clicks at the end");
                // Hits up front: the first 40 ms carry far more than the rest.
                let early = rms(&s[..samples(0.04)]);
                let late = rms(&s[samples(0.15)..]);
                assert!(early > late * 4.0, "{name}: early {early} late {late}");
            }
            let l = link(style);
            assert!(l.iter().all(|x| x.is_finite()) && l.last().unwrap().abs() < 0.01, "{} link", style.name());
            assert!(peak(&l) < 0.86, "{} link too loud", style.name());
        }
        let b = bad_cut();
        assert!(b.iter().all(|x| x.is_finite()) && (peak(&b) - 0.7).abs() < 1e-3);
    }

    #[test]
    fn takes_differ_but_repeat() {
        for style in SYNTHESISED {
            assert_eq!(slash(style, 2), slash(style, 2));
            let (a, b) = (slash(style, 0), slash(style, 1));
            let n = a.len().min(b.len());
            let diff: f32 = a[..n].iter().zip(&b[..n]).map(|(x, y)| (x - y).abs()).sum::<f32>() / n as f32;
            assert!(diff > 0.005, "{}: takes sound the same ({diff})", style.name());
        }
    }

    /// A stand-in recording at 48 kHz: 20 ms of faint lead-in, then a hit ringing out over 3 s.
    fn fake_recording() -> Vec<f32> {
        let rate = 48000.0;
        let mut rng = Noise::new(7);
        (0..(rate * 3.0) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let hit = if t >= 0.02 { (TAU * 900.0 * t).sin() * 0.17 * (-(t - 0.02) / 0.15).exp() } else { 0.0 };
                (hit + rng.next() * 0.003) as f32
            })
            .collect()
    }

    #[test]
    fn the_recording_lands_on_the_cut_and_sits_with_the_rest() {
        let r = Recording::new(&fake_recording(), 48000);
        for s in &r.slashes {
            assert!(s.iter().all(|x| x.is_finite()));
            // The lead-in is gone: loud within the first couple of milliseconds.
            let first = s[..samples(0.003)].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(first > peak(s) * 0.3, "late start: {first} of {}", peak(s));
            assert!(s[0].abs() < 0.01 && s.last().unwrap().abs() < 0.01, "clicks");
            assert!(s.len() <= samples(RECORDED_LEN) + 1, "{} s", s.len() as f64 / SR);
            assert!(peak(s) <= RECORDED_PEAK as f32 + 1e-3);
            let head = rms(&s[..samples(0.15)]);
            assert!(head > 0.1 && head < 0.18, "level {head}");
            assert!(r.link.len() < s.len() && peak(&r.link) < peak(s));
        }
        // Distinct takes sound genuinely different.
        let n = r.slashes[0].len().min(r.slashes[2].len());
        let diff: f32 = r.slashes[0][..n].iter().zip(&r.slashes[2][..n]).map(|(a, b)| (a - b).abs()).sum::<f32>() / n as f32;
        assert!(diff > 0.005, "recorded takes sound too similar ({diff})");
    }

    #[test]
    fn keys_round_trip() {
        for s in HitStyle::ALL {
            assert_eq!(HitStyle::from_key(s.key()), Some(s));
        }
    }

    /// Write 16-bit mono WAV at MIX_RATE, for listening to test output.
    fn write_wav(path: &str, s: &[f32]) {
        let data: Vec<u8> = s.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes()).collect();
        let mut f = Vec::new();
        f.extend_from_slice(b"RIFF");
        f.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        f.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 1 | (1 << 16), MIX_RATE as u32, MIX_RATE as u32 * 2, 2 | (16 << 16)] {
            f.extend_from_slice(&v.to_le_bytes());
        }
        f.extend_from_slice(b"data");
        f.extend_from_slice(&(data.len() as u32).to_le_bytes());
        f.extend_from_slice(&data);
        std::fs::write(path, f).unwrap();
    }

    /// `JELLO_SFX_DIR=/some/dir cargo test write_slash_styles -- --ignored`: for each style, a
    /// WAV of one cut and a short pattern of cuts (singles, a double, a fast run, chain links,
    /// a bad cut) the way they'd come in a song, to audition them side by side.
    #[test]
    #[ignore]
    fn write_slash_styles() {
        let dir = std::env::var("JELLO_SFX_DIR").expect("set JELLO_SFX_DIR");
        for (k, style) in SYNTHESISED.into_iter().enumerate() {
            let name = format!("{dir}/{}_{}", k + 1, style.key());
            write_wav(&format!("{name}_single.wav"), &slash(style, 0));
            // (time s, sound, gain, pitch)
            let beat = 60.0 / 128.0;
            let mut events: Vec<(f64, Vec<f32>, f32)> = Vec::new();
            let mut v = 0;
            let mut cut = |at: f64, gain: f32, events: &mut Vec<(f64, Vec<f32>, f32)>| {
                events.push((at, slash(style, v), gain));
                v += 1;
            };
            for b in 0..4 {
                cut(b as f64 * beat, 1.0, &mut events);
            }
            cut(4.0 * beat, 0.9, &mut events);
            cut(4.0 * beat + 0.004, 0.9, &mut events);
            for b in 0..6 {
                cut(5.0 * beat + b as f64 * beat * 0.5, 0.85, &mut events);
            }
            cut(8.5 * beat, 1.0, &mut events);
            for l in 1..5 {
                events.push((8.5 * beat + l as f64 * 0.03, link(style), 0.6));
            }
            events.push((10.0 * beat, bad_cut(), 1.0));
            cut(11.0 * beat, 1.0, &mut events);
            let len = samples(12.5 * beat);
            let mut mix = vec![0.0f32; len];
            for (at, s, gain) in events {
                let start = samples(at);
                for (i, x) in s.iter().enumerate() {
                    if let Some(m) = mix.get_mut(start + i) {
                        *m += x * gain;
                    }
                }
            }
            let p = peak(&mix).max(1.0);
            mix.iter_mut().for_each(|m| *m /= p);
            write_wav(&format!("{name}_pattern.wav"), &mix);
        }
    }
}
