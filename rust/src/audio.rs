//! Audio buses and generated sounds (M6, polished sound design).
//!
//! Buses: `Master` (with a transparent hard limiter so dense cuts + music never clip) ←
//! `Music` (the song), `SFX` (hit sounds, spatial cues — with a tight
//! cathedral early-reflection reverb so effects sit inside the hall), `UI` → `SFX` (menu chimes,
//! countdowns, clear/fail stings — through a lush open-hall reverb), and `Ambience` → `SFX`
//! (the hall's quiet atmospheric drone while idle in the menus). Volumes come from the settings.
//!
//! The `Music` bus carries, in order: a spectrum analyser (the arena reads the song's energy from
//! it), a pitch shifter (the Pitch modifier, on only when the pitch differs from the speed), and
//! a low-pass filter plus a gain (muffled and quiet, as if under water, while the head is inside
//! a wall).

use godot::classes::audio_effect_pitch_shift::FftSize;
use godot::classes::audio_effect_spectrum_analyzer_instance::MagnitudeMode;
use godot::classes::audio_stream_wav::{Format, LoopMode};
use godot::classes::{
    AudioEffectAmplify, AudioEffectHardLimiter, AudioEffectLowPassFilter, AudioEffectPitchShift, AudioEffectReverb,
    AudioEffectSpectrumAnalyzer, AudioEffectSpectrumAnalyzerInstance, AudioServer, AudioStreamWav,
};
use godot::prelude::*;

use crate::game::settings::{volume_db, Settings};

pub const MUSIC_BUS: &str = "Music";
pub const SFX_BUS: &str = "SFX";
pub const UI_BUS: &str = "UI";
pub const AMBIENCE_BUS: &str = "Ambience";
pub(crate) const MIX_RATE: i32 = 44100;

/// The `Music` bus's effects, by index.
const FX_SPECTRUM: i32 = 0;
const FX_PITCH: i32 = 1;
const FX_LOWPASS: i32 = 2;
const FX_GAIN: i32 = 3;
const PITCH_FFT: i32 = 1024;
const PITCH_OVERSAMPLING: i32 = 4;
/// Under water: the low-pass cutoff (Hz) and how much quieter (dB), all the way in.
const UNDERWATER_CUTOFF: f32 = 380.0;
const UNDERWATER_DB: f32 = -18.0;
const OPEN_CUTOFF: f32 = 20000.0;

/// Create the buses and their effects if they aren't there yet.
pub fn ensure_buses() {
    let mut audio = AudioServer::singleton();
    // Transparent safety limiter on Master so dense streams + bombs + music never clip.
    let master = audio.get_bus_index("Master");
    if master >= 0 && audio.get_bus_effect_count(master) == 0 {
        let mut limiter = AudioEffectHardLimiter::new_gd();
        limiter.set_ceiling_db(-0.3);
        limiter.set_pre_gain_db(0.0);
        limiter.set_release(0.08);
        audio.add_bus_effect(master, &limiter);
    }
    for (name, send) in [
        (MUSIC_BUS, "Master"),
        (SFX_BUS, "Master"),
        (UI_BUS, SFX_BUS),
        (AMBIENCE_BUS, SFX_BUS),
    ] {
        if audio.get_bus_index(name) < 0 {
            let at = audio.get_bus_count();
            audio.add_bus();
            audio.set_bus_name(at, name);
            audio.set_bus_send(at, send);
        }
    }
    let music = audio.get_bus_index(MUSIC_BUS);
    if audio.get_bus_effect_count(music) == 0 {
        let mut spectrum = AudioEffectSpectrumAnalyzer::new_gd();
        spectrum.set_buffer_length(0.5);
        audio.add_bus_effect(music, &spectrum);
        let mut pitch = AudioEffectPitchShift::new_gd();
        pitch.set_fft_size(FftSize::SIZE_1024);
        pitch.set_oversampling(PITCH_OVERSAMPLING);
        audio.add_bus_effect(music, &pitch);
        let mut lowpass = AudioEffectLowPassFilter::new_gd();
        lowpass.set_cutoff(OPEN_CUTOFF);
        lowpass.set_resonance(0.6);
        audio.add_bus_effect(music, &lowpass);
        audio.add_bus_effect(music, &AudioEffectAmplify::new_gd());
        for fx in [FX_PITCH, FX_LOWPASS, FX_GAIN] {
            audio.set_bus_effect_enabled(music, fx, false);
        }
    }
    // Subtle, short high-passed hall ambience on SFX so hits and swings live in the room
    // without muddying fast Expert+ streams.
    let sfx = audio.get_bus_index(SFX_BUS);
    if audio.get_bus_effect_count(sfx) == 0 {
        let mut room = AudioEffectReverb::new_gd();
        room.set_room_size(0.42);
        room.set_damping(0.55);
        room.set_spread(0.85);
        room.set_predelay_msec(18.0);
        room.set_predelay_feedback(0.12);
        room.set_hpf(0.35);
        room.set_dry(1.0);
        room.set_wet(0.13);
        audio.add_bus_effect(sfx, &room);
    }
    let ui = audio.get_bus_index(UI_BUS);
    if audio.get_bus_effect_count(ui) == 0 {
        let mut reverb = AudioEffectReverb::new_gd();
        reverb.set_room_size(0.94);
        reverb.set_damping(0.42);
        reverb.set_spread(1.0);
        reverb.set_predelay_msec(55.0);
        reverb.set_predelay_feedback(0.32);
        reverb.set_hpf(0.15);
        reverb.set_dry(0.78);
        reverb.set_wet(0.65);
        audio.add_bus_effect(ui, &reverb);
    }
    let amb = audio.get_bus_index(AMBIENCE_BUS);
    if audio.get_bus_effect_count(amb) == 0 {
        let mut hall = AudioEffectReverb::new_gd();
        hall.set_room_size(0.92);
        hall.set_damping(0.5);
        hall.set_spread(1.0);
        hall.set_predelay_msec(40.0);
        hall.set_predelay_feedback(0.25);
        hall.set_hpf(0.12);
        hall.set_dry(0.82);
        hall.set_wet(0.48);
        audio.add_bus_effect(amb, &hall);
    }
}

/// The song's pitch relative to the playback rate (1 = no shift; the shifter is off then).
pub fn set_music_pitch_shift(ratio: f32) {
    let mut audio = AudioServer::singleton();
    let music = audio.get_bus_index(MUSIC_BUS);
    if music < 0 {
        return;
    }
    let on = (ratio - 1.0).abs() > 0.002;
    if on {
        if let Some(mut fx) = audio.get_bus_effect(music, FX_PITCH).and_then(|e| e.try_cast::<AudioEffectPitchShift>().ok()) {
            fx.set_pitch_scale(ratio.clamp(0.02, 16.0));
        }
    }
    if audio.is_bus_effect_enabled(music, FX_PITCH) != on {
        audio.set_bus_effect_enabled(music, FX_PITCH, on);
    }
}

/// How late the pitch shifter makes the music (s), while it's on.
pub fn pitch_shift_latency() -> f64 {
    let rate = AudioServer::singleton().get_mix_rate().max(1.0) as f64;
    (PITCH_FFT - PITCH_FFT / PITCH_OVERSAMPLING) as f64 / rate
}

/// Muffle the music, 0 (clear) to 1 (all the way under water).
pub fn set_underwater(k: f32) {
    let mut audio = AudioServer::singleton();
    let music = audio.get_bus_index(MUSIC_BUS);
    if music < 0 {
        return;
    }
    let k = k.clamp(0.0, 1.0);
    let on = k > 0.002;
    if on {
        if let Some(mut lp) = audio.get_bus_effect(music, FX_LOWPASS).and_then(|e| e.try_cast::<AudioEffectLowPassFilter>().ok()) {
            lp.set_cutoff(OPEN_CUTOFF * (UNDERWATER_CUTOFF / OPEN_CUTOFF).powf(k.sqrt()));
        }
        if let Some(mut gain) = audio.get_bus_effect(music, FX_GAIN).and_then(|e| e.try_cast::<AudioEffectAmplify>().ok()) {
            gain.set_volume_db(UNDERWATER_DB * k);
        }
    }
    for fx in [FX_LOWPASS, FX_GAIN] {
        if audio.is_bus_effect_enabled(music, fx) != on {
            audio.set_bus_effect_enabled(music, fx, on);
        }
    }
}

/// The music's level in bands: [lows, mids, highs] (linear magnitude, both channels).
pub fn music_bands() -> Option<[f32; 3]> {
    let audio = AudioServer::singleton();
    let music = audio.get_bus_index(MUSIC_BUS);
    if music < 0 || audio.get_bus_effect_count(music) == 0 {
        return None;
    }
    let fx = audio.get_bus_effect_instance(music, FX_SPECTRUM)?.try_cast::<AudioEffectSpectrumAnalyzerInstance>().ok()?;
    let band = |lo: f32, hi: f32| {
        let m = fx.get_magnitude_for_frequency_range_ex(lo, hi).mode(MagnitudeMode::AVERAGE).done();
        (m.x + m.y) * 0.5
    };
    Some([band(30.0, 250.0), band(250.0, 3000.0), band(5000.0, 16000.0)])
}

/// Push the settings' master/music/effects volumes onto the buses (0 mutes).
pub fn apply_volumes(s: &Settings) {
    ensure_buses();
    let mut audio = AudioServer::singleton();
    for (name, v) in [("Master", s.master_volume), (MUSIC_BUS, s.music_volume), (SFX_BUS, s.sfx_volume)] {
        let i = audio.get_bus_index(name);
        if i >= 0 {
            audio.set_bus_volume_db(i, volume_db(v));
            audio.set_bus_mute(i, v <= 0.001);
        }
    }
}

/// 16-bit mono PCM of a short decaying tone (`freq` Hz) at `at` seconds into a buffer of `len` s.
fn tone_into(samples: &mut [i16], at: f64, freq: f64, length: f64, gain: f64) {
    let start = (at * MIX_RATE as f64) as usize;
    let n = (length * MIX_RATE as f64) as usize;
    for k in 0..n {
        let Some(s) = samples.get_mut(start + k) else { break };
        let t = k as f64 / MIX_RATE as f64;
        let env = (-t * 60.0).exp() * (1.0 - (-t * 2000.0).exp());
        let v = (t * freq * std::f64::consts::TAU).sin() * env * gain;
        *s = (*s as f64 + v * i16::MAX as f64).clamp(i16::MIN as f64, i16::MAX as f64) as i16;
    }
}

/// Mono 16-bit WAV at `MIX_RATE` from PCM samples, optionally looping over the whole buffer.
fn wav(samples: &[i16], looping: bool) -> Gd<AudioStreamWav> {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut w = AudioStreamWav::new_gd();
    w.set_format(Format::FORMAT_16_BITS);
    w.set_mix_rate(MIX_RATE);
    w.set_stereo(false);
    w.set_data(&PackedByteArray::from(bytes.as_slice()));
    if looping {
        w.set_loop_mode(LoopMode::FORWARD);
        w.set_loop_begin(0);
        w.set_loop_end(samples.len() as i32);
    }
    w
}

/// A looping metronome: one click every `period` seconds, the first of every 4 higher.
pub fn metronome(period: f64) -> Gd<AudioStreamWav> {
    let len = (period * 4.0 * MIX_RATE as f64).round() as usize;
    let mut samples = vec![0i16; len];
    for beat in 0..4 {
        let freq = if beat == 0 { 1760.0 } else { 1320.0 };
        tone_into(&mut samples, beat as f64 * period, freq, 0.08, 0.6);
    }
    wav(&samples, true)
}

/// A soft mallet note: a rounded sine `freq` Hz with a faint, quickly fading overtone (a
/// marimba's fourth partial), a gentle attack and a `decay` s tail. No sharp click at the
/// start: it's meant to bloom in the UI bus's reverb.
fn mallet(freq: f64, decay: f64, overtone: f64, gain: f64, length: f64) -> Vec<f32> {
    let n = samples(length);
    let (mut p1, mut p2) = (0.0_f64, 0.0_f64);
    let out = (0..n)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            p1 += freq / MIX_RATE as f64;
            p2 += freq * 3.98 / MIX_RATE as f64;
            let body = (p1 * std::f64::consts::TAU).sin() * envelope(t, 0.004, decay);
            let ring = (p2 * std::f64::consts::TAU).sin() * envelope(t, 0.002, decay * 0.18) * overtone;
            body + ring
        })
        .collect();
    finish(out, gain)
}

/// A WAV the project imports (uncompressed), as mono samples and its rate; `None` with a warning
/// if it's missing or compressed.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn load_mono(path: &str) -> Option<(Vec<f32>, i32)> {
    let w = try_load::<AudioStreamWav>(path).map_err(|e| godot_warn!("{path}: {e}")).ok()?;
    let data = w.get_data();
    let bytes = data.as_slice();
    let frames: Vec<f32> = match w.get_format() {
        Format::FORMAT_8_BITS => bytes.iter().map(|&b| b as i8 as f32 / 128.0).collect(),
        Format::FORMAT_16_BITS => bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(),
        f => {
            godot_warn!("{path}: {f:?} can't be read back; import it uncompressed (compress/mode = PCM)");
            return None;
        }
    };
    let ch = if w.is_stereo() { 2 } else { 1 };
    let mono: Vec<f32> = frames.chunks_exact(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
    (!mono.is_empty()).then_some((mono, w.get_mix_rate()))
}

/// One-shot mono 16-bit WAV from float samples (clamped to [-1, 1]).
pub(crate) fn wav_f32(s: &[f32]) -> Gd<AudioStreamWav> {
    let pcm: Vec<i16> = s.iter().map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect();
    wav(&pcm, false)
}

/// Looping mono 16-bit WAV from float samples.
pub(crate) fn wav_loop_f32(s: &[f32]) -> Gd<AudioStreamWav> {
    let pcm: Vec<i16> = s.iter().map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect();
    wav(&pcm, true)
}

/// Stereo 16-bit WAV from interleaved `(left, right)` samples.
pub(crate) fn wav_stereo_f32(s: &[(f32, f32)], looping: bool) -> Gd<AudioStreamWav> {
    let mut bytes = Vec::with_capacity(s.len() * 4);
    for &(l, r) in s {
        let li = (l.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        let ri = (r.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        bytes.extend_from_slice(&li.to_le_bytes());
        bytes.extend_from_slice(&ri.to_le_bytes());
    }
    let mut w = AudioStreamWav::new_gd();
    w.set_format(Format::FORMAT_16_BITS);
    w.set_mix_rate(MIX_RATE);
    w.set_stereo(true);
    w.set_data(&PackedByteArray::from(bytes.as_slice()));
    if looping {
        w.set_loop_mode(LoopMode::FORWARD);
        w.set_loop_begin(0);
        w.set_loop_end(s.len() as i32);
    }
    w
}

/// Fold the last `xfade` samples of `raw` over the first `xfade` with an equal-power cosine
/// crossfade so the returned `raw.len() - xfade` buffer loops seamlessly with zero click.
fn seamless_loop(raw: &[f64], xfade: usize) -> Vec<f64> {
    let n = raw.len().saturating_sub(xfade);
    let mut out = raw[..n].to_vec();
    for i in 0..xfade.min(n) {
        let k = i as f64 / xfade as f64;
        let fade_in = (k * std::f64::consts::FRAC_PI_2).sin();
        let fade_out = (k * std::f64::consts::FRAC_PI_2).cos();
        out[i] = out[i] * fade_in + raw[n + i] * fade_out;
    }
    out
}

/// Scale stereo samples to `peak` and fade the tail cleanly.
fn finish_stereo(mut s: Vec<(f64, f64)>, peak: f64, looping: bool) -> Vec<(f32, f32)> {
    let max = s.iter().fold(0.0_f64, |m, &(l, r)| m.max(l.abs()).max(r.abs()));
    let gain = if max > 0.0 { peak / max } else { 0.0 };
    let fade = if looping { 0 } else { (0.008 * MIX_RATE as f64) as usize };
    let n = s.len();
    for (i, (l, r)) in s.iter_mut().enumerate() {
        let mut g = gain;
        if fade > 0 && i + fade > n {
            g *= (n - i) as f64 / fade as f64;
        }
        *l *= g;
        *r *= g;
    }
    s.into_iter().map(|(l, r)| (l as f32, r as f32)).collect()
}

/// Soft saturation with `drive`, normalized so ±1 maps to ±1.
fn soft_clip(x: f64, drive: f64) -> f64 {
    (x * drive).tanh() / drive.tanh()
}

/// A lightweight 4-comb, 2-allpass early-reflection room diffuser for stereo buffers.
fn diffuse_stereo(dry: &[(f64, f64)], wet: f64, feedback: f64, tail_sec: f64) -> Vec<(f64, f64)> {
    const COMBS_L: [usize; 4] = [1117, 1301, 1499, 1693];
    const COMBS_R: [usize; 4] = [1151, 1327, 1523, 1721];
    const AP_L: [usize; 2] = [347, 113];
    const AP_R: [usize; 2] = [367, 127];
    let tail = samples(tail_sec);
    let mut cl: Vec<(Vec<f64>, usize, f64)> = COMBS_L.iter().map(|&n| (vec![0.0; n], 0, 0.0)).collect();
    let mut cr: Vec<(Vec<f64>, usize, f64)> = COMBS_R.iter().map(|&n| (vec![0.0; n], 0, 0.0)).collect();
    let mut apl: Vec<(Vec<f64>, usize)> = AP_L.iter().map(|&n| (vec![0.0; n], 0)).collect();
    let mut apr: Vec<(Vec<f64>, usize)> = AP_R.iter().map(|&n| (vec![0.0; n], 0)).collect();
    let (mut hpl, mut hpr) = (Svf::default(), Svf::default());
    let damp = 0.38;
    let total = dry.len() + tail;
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let (xl, xr) = dry.get(i).copied().unwrap_or((0.0, 0.0));
        let in_l = hpl.tick(xl * 0.8 + xr * 0.2, 220.0, 0.7).high * 0.28;
        let in_r = hpr.tick(xr * 0.8 + xl * 0.2, 220.0, 0.7).high * 0.28;
        let mut sl = 0.0;
        for (buf, idx, st) in cl.iter_mut() {
            let o = buf[*idx];
            *st = o * (1.0 - damp) + *st * damp;
            buf[*idx] = in_l + *st * feedback;
            *idx = (*idx + 1) % buf.len();
            sl += o;
        }
        let mut sr = 0.0;
        for (buf, idx, st) in cr.iter_mut() {
            let o = buf[*idx];
            *st = o * (1.0 - damp) + *st * damp;
            buf[*idx] = in_r + *st * feedback;
            *idx = (*idx + 1) % buf.len();
            sr += o;
        }
        let (mut yl, mut yr) = (sl * 0.25, sr * 0.25);
        for (buf, idx) in apl.iter_mut() {
            let b = buf[*idx];
            buf[*idx] = yl + b * 0.5;
            yl = b - yl;
            *idx = (*idx + 1) % buf.len();
        }
        for (buf, idx) in apr.iter_mut() {
            let b = buf[*idx];
            buf[*idx] = yr + b * 0.5;
            yr = b - yr;
            *idx = (*idx + 1) % buf.len();
        }
        out.push((xl + yl * wet * 3.2, xr + yr * wet * 3.2));
    }
    out
}

/// A soft obsidian-glass pluck: a rounded sine fundamental with a gently chorused shimmer pair,
/// delicate crystal bell harmonics and a smooth velvety attack (no harsh click) so it blooms
/// cleanly in the UI hall reverb.
fn glass_pluck(freq: f64, decay: f64, shimmer: f64, gain: f64, length: f64) -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut rng = Noise::new((freq as u32).wrapping_mul(2654435761) ^ 0x61a5);
    let mut bp = Svf::default();
    let out = (0..samples(length))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let body = ((t * freq * tau).sin() + 0.28 * (t * freq * 1.003 * tau).sin()) * envelope(t, 0.005, decay);
            let oct = (t * freq * 2.0 * tau).sin() * envelope(t, 0.004, decay * 0.44) * shimmer;
            let fifth = (t * freq * 3.005 * tau).sin() * envelope(t, 0.0035, decay * 0.24) * shimmer * 0.48;
            let bell = (t * freq * 5.04 * tau).sin() * envelope(t, 0.003, decay * 0.12) * shimmer * 0.22;
            // Delicate brushed-glass air breath on touch (soft attack keeps onset silky).
            let air = bp.tick(rng.next(), freq * 4.5, 2.2).band * envelope(t, 0.004, 0.012) * 0.14;
            body + oct + fifth + bell + air
        })
        .collect();
    finish(out, gain)
}

/// Play: a lush rising D4 → F#4 → A4 → D5 crystal harp bloom with warm sub-anchor that feels
/// like stepping onto the concert stage.
pub fn ui_confirm_samples() -> Vec<f32> {
    let notes = [
        (146.83, 0.000, 0.32, 0.12, 0.55), // D3 warm anchor
        (293.66, 0.000, 0.24, 0.24, 0.92), // D4
        (369.99, 0.032, 0.24, 0.26, 0.72), // F#4
        (440.00, 0.064, 0.26, 0.28, 0.80), // A4
        (587.33, 0.100, 0.30, 0.32, 0.68), // D5
    ];
    let mut out = vec![0.0_f64; samples(0.85)];
    for (freq, at, decay, overtone, weight) in notes {
        let s = mallet(freq, decay, overtone, 1.0, 0.68);
        let delay = samples(at);
        for (i, &v) in s.iter().enumerate() {
            if let Some(o) = out.get_mut(i + delay) {
                *o += v as f64 * weight;
            }
        }
    }
    finish(out, 0.32)
}

/// Any normal button press: a crisp, warm obsidian-glass crystalline pluck.
pub fn ui_click_samples() -> Vec<f32> {
    let a = glass_pluck(392.0, 0.072, 0.26, 1.0, 0.36);
    let b = glass_pluck(587.33, 0.052, 0.18, 0.42, 0.30);
    let out: Vec<f64> = (0..a.len())
        .map(|i| a[i] as f64 + b.get(i).copied().unwrap_or(0.0) as f64)
        .collect();
    finish(out, 0.24)
}

/// The pointer coming onto a button: a delicate, airy crystalline hover whisper.
pub fn ui_hover_samples() -> Vec<f32> {
    glass_pluck(783.99, 0.024, 0.20, 0.08, 0.18)
}

/// Back / cancel / close: a soft, warm descending fifth (A4 → D4) with gentle warmth.
pub fn ui_back_samples() -> Vec<f32> {
    let a = mallet(440.0, 0.11, 0.16, 1.0, 0.35);
    let b = mallet(293.66, 0.16, 0.14, 0.88, 0.44);
    let delay = samples(0.048);
    let mut out = vec![0.0_f64; samples(0.50)];
    for (i, &v) in a.iter().enumerate() {
        if let Some(o) = out.get_mut(i) {
            *o += v as f64;
        }
    }
    for (i, &v) in b.iter().enumerate() {
        if let Some(o) = out.get_mut(i + delay) {
            *o += v as f64 * 0.82;
        }
    }
    finish(out, 0.22)
}

/// Switching tabs or toggling a setting: an airy ascending fifth crystal shimmer.
pub fn ui_tab_samples() -> Vec<f32> {
    let a = glass_pluck(440.0, 0.055, 0.22, 1.0, 0.24);
    let b = glass_pluck(659.25, 0.075, 0.28, 0.78, 0.30);
    let delay = samples(0.028);
    let mut out = vec![0.0_f64; samples(0.34)];
    for (i, &v) in a.iter().enumerate() {
        if let Some(o) = out.get_mut(i) {
            *o += v as f64;
        }
    }
    for (i, &v) in b.iter().enumerate() {
        if let Some(o) = out.get_mut(i + delay) {
            *o += v as f64 * 0.75;
        }
    }
    finish(out, 0.2)
}

/// A key on the on-screen keyboard: short and light (pitch varied per press by the player).
pub fn ui_key_samples() -> Vec<f32> {
    mallet(392.0, 0.06, 0.3, 0.2, 0.25)
}

/// One note of a keyboard-hover melody (MIDI note `midi`): a soft mallet, a little longer than a
/// key tap so the tune carries.
pub fn ui_note_samples(midi: u8) -> Vec<f32> {
    let freq = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
    mallet(freq, 0.11, 0.25, 0.14, 0.45)
}

/// Song start / arena wake-up & saber ignition swell (stereo): plays cleanly during the lead-in
/// as the cathedral swells from lounge glow into full concert intensity.
pub fn song_start_samples() -> Vec<(f32, f32)> {
    let tau = std::f64::consts::TAU;
    let n = samples(0.95);
    let mut rng = Noise::new(0x57a7);
    let (mut bp_l, mut bp_r, mut lp) = (Svf::default(), Svf::default(), Svf::default());
    let (mut p_sub, mut p_ign_l, mut p_ign_r) = (0.0_f64, 0.0_f64, 0.0_f64);
    let dry: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            // Warm sub swell rising into the concert stage.
            let f_sub = sweep(t, 68.0, 146.83, 0.38);
            p_sub += f_sub / MIX_RATE as f64;
            let sub = (p_sub * tau).sin() * envelope(t, 0.06, 0.28) * 0.65;
            // Dual-blade stereo plasma ignition snap & resonant formant rise.
            let f_ign = sweep(t, 140.0, 440.0, 0.22);
            p_ign_l += f_ign / MIX_RATE as f64;
            p_ign_r += (f_ign * 1.018) / MIX_RATE as f64;
            let ign_env = envelope(t, 0.015, 0.16);
            let ign_l = soft_clip((p_ign_l * tau).sin() + 0.5 * (p_ign_l * 2.0 * tau).sin(), 2.0) * ign_env * 0.42;
            let ign_r = soft_clip((p_ign_r * tau).sin() + 0.5 * (p_ign_r * 2.0 * tau).sin(), 2.0) * ign_env * 0.42;
            let n1 = rng.next();
            let n2 = rng.next();
            let cut = sweep(t, 420.0, 3800.0, 0.26);
            let rush_l = bp_l.tick(n1, cut, 1.8).band * envelope(t, 0.02, 0.14) * 0.55;
            let rush_r = bp_r.tick(n2, cut * 1.06, 1.8).band * envelope(t, 0.02, 0.14) * 0.55;
            // Shimmering D-major harmonic bloom opening at t = 0.08 s.
            let tc = (t - 0.07).max(0.0);
            let c_env = if t > 0.07 { envelope(tc, 0.025, 0.26) } else { 0.0 };
            let chime_l = ((tc * 587.33 * tau).sin() * 0.38 + (tc * 880.0 * tau).sin() * 0.22) * c_env;
            let chime_r = ((tc * 739.99 * tau).sin() * 0.32 + (tc * 1174.66 * tau).sin() * 0.18) * c_env;
            let low = lp.tick(sub, 420.0, 0.8).low;
            (low + ign_l + rush_l + chime_l, low + ign_r + rush_r + chime_r)
        })
        .collect();
    let wet = diffuse_stereo(&dry, 0.22, 0.62, 0.25);
    finish_stereo(wet, 0.42, false)
}

/// Sleek time-freeze power-down whoosh when pausing a song.
pub fn pause_samples() -> Vec<(f32, f32)> {
    let tau = std::f64::consts::TAU;
    let n = samples(0.38);
    let mut rng = Noise::new(0x0a05);
    let (mut lp_l, mut lp_r) = (Svf::default(), Svf::default());
    let (mut p1, mut p2) = (0.0_f64, 0.0_f64);
    let dry: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let f = sweep(t, 440.0, 146.83, 0.24);
            p1 += f / MIX_RATE as f64;
            p2 += (f * 1.008) / MIX_RATE as f64;
            let env = envelope(t, 0.008, 0.11);
            let cut = sweep(t, 2800.0, 320.0, 0.22);
            let air_l = lp_l.tick(rng.next(), cut, 1.3).low * envelope(t, 0.006, 0.08) * 0.45;
            let air_r = lp_r.tick(rng.next(), cut * 0.94, 1.3).low * envelope(t, 0.006, 0.08) * 0.45;
            let t_l = ((p1 * tau).sin() + 0.3 * (p1 * 2.0 * tau).sin()) * env * 0.65;
            let t_r = ((p2 * tau).sin() + 0.3 * (p2 * 2.0 * tau).sin()) * env * 0.65;
            (t_l + air_l, t_r + air_r)
        })
        .collect();
    finish_stereo(dry, 0.32, false)
}

/// Resume countdown tick: resonant tubular crystal chime on 3-2-1 (pitch-stepped by the caller),
/// bright ascending harmonic chord bloom on GO!
pub fn countdown_tick_samples(final_go: bool) -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    if !final_go {
        let out = (0..samples(0.38))
            .map(|i| {
                let t = i as f64 / MIX_RATE as f64;
                let f = 587.33; // D5
                let body = ((t * f * tau).sin() + 0.25 * (t * f * 1.003 * tau).sin()) * envelope(t, 0.0025, 0.085);
                let oct = (t * f * 2.0 * tau).sin() * envelope(t, 0.0018, 0.038) * 0.32;
                let bell = (t * f * 3.004 * tau).sin() * envelope(t, 0.0015, 0.02) * 0.16;
                let warm = (t * f * 0.5 * tau).sin() * envelope(t, 0.003, 0.055) * 0.26;
                body + oct + bell + warm
            })
            .collect();
        finish(out, 0.38)
    } else {
        let out = (0..samples(0.62))
            .map(|i| {
                let t = i as f64 / MIX_RATE as f64;
                let sub = (t * 293.66 * tau).sin() * envelope(t, 0.004, 0.14) * 0.38;
                let f1 = 587.33;  // D5
                let f2 = 880.00;  // A5
                let f3 = 1174.66; // D6
                let a = (t * f1 * tau).sin() * envelope(t, 0.003, 0.16) * 0.8;
                let b = (t * f2 * tau).sin() * envelope(t, 0.004, 0.18) * 0.82;
                let c = ((t * f3 * tau).sin() + 0.3 * (t * f3 * 1.004 * tau).sin()) * envelope(t, 0.005, 0.20) * 0.65;
                let spark = (t * f2 * 2.0 * tau).sin() * envelope(t, 0.002, 0.075) * 0.24;
                sub + a + b + c + spark
            })
            .collect();
        finish(out, 0.46)
    }
}

/// Level Cleared fanfare (stereo): lush reverberant Dmaj9 synth-pad swell + cascading stereo
/// crystal-harp arpeggio, with sparkling upper harmonics for a Full Combo or New Best.
pub fn level_clear_samples(full_combo: bool, new_best: bool) -> Vec<(f32, f32)> {
    let tau = std::f64::consts::TAU;
    let n = samples(2.35);
    let mut pad_lp_l = Svf::default();
    let mut pad_lp_r = Svf::default();
    // Lush warm synth-brass / chorused string bed in Dmaj9.
    let mut dry = vec![(0.0_f64, 0.0_f64); n];
    for i in 0..n {
        let t = i as f64 / MIX_RATE as f64;
        let pad_env = envelope(t, 0.14, 0.85);
        let cut = 320.0 + 1450.0 * (1.0 - (-t * 2.4).exp()) * (-t * 0.55).exp();
        let saw = |f: f64| -> f64 {
            let p = (t * f).fract();
            (2.0 * p - 1.0) * 0.55 + (t * f * tau).sin() * 0.45
        };
        let pl = (saw(146.83) * 0.48 + saw(293.66 * 0.997) * 0.35 + saw(369.99 * 1.002) * 0.28 + saw(440.0) * 0.26) * pad_env;
        let pr = (saw(146.83) * 0.48 + saw(293.66 * 1.003) * 0.35 + saw(369.99 * 0.998) * 0.28 + saw(554.37) * 0.24) * pad_env;
        dry[i].0 += pad_lp_l.tick(pl, cut, 0.9).low * 0.52;
        dry[i].1 += pad_lp_r.tick(pr, cut * 1.05, 0.9).low * 0.52;
    }
    // Cascading stereo crystal-harp arpeggio: (freq Hz, start s, decay s, pan -1..1, weight)
    let mut voices: Vec<(f64, f64, f64, f64, f64)> = vec![
        (293.66, 0.00, 0.68, -0.40, 0.85), // D4
        (369.99, 0.065, 0.65, 0.35, 0.80), // F#4
        (440.00, 0.130, 0.65, -0.48, 0.85), // A4
        (554.37, 0.195, 0.64, 0.45, 0.68), // C#5
        (659.25, 0.265, 0.68, -0.20, 0.62), // E5
        (880.00, 0.340, 0.72, 0.25, 0.56), // A5
    ];
    if full_combo || new_best {
        voices.push((1174.66, 0.415, 0.74, -0.35, 0.56)); // D6 sparkle
        voices.push((1479.98, 0.490, 0.78, 0.35, 0.44));  // F#6 crown
    }
    for (freq, at, decay, pan, weight) in voices {
        let start = samples(at);
        let l_gain = ((1.0 - pan) * 0.5).sqrt() * weight;
        let r_gain = ((1.0 + pan) * 0.5).sqrt() * weight;
        for i in start..n {
            let t = (i - start) as f64 / MIX_RATE as f64;
            let env = envelope(t, 0.007, decay);
            let shimmer = (t * freq * 2.002 * tau).sin() * envelope(t, 0.005, decay * 0.42) * 0.26
                + (t * freq * 3.005 * tau).sin() * envelope(t, 0.004, decay * 0.20) * 0.12;
            let body = (t * freq * tau).sin() * env + (t * (freq * 0.998) * tau).sin() * env * 0.38 + shimmer;
            dry[i].0 += body * l_gain;
            dry[i].1 += body * r_gain;
        }
    }
    let wet = diffuse_stereo(&dry, 0.28, 0.70, 0.45);
    finish_stereo(wet, 0.44, false)
}

/// Level Failed sting (stereo): dramatic arena power-down pitch drop through a closing resonant
/// filter with a brief plasma discharge shatter at onset.
pub fn level_fail_samples() -> Vec<(f32, f32)> {
    let tau = std::f64::consts::TAU;
    let n = samples(1.42);
    let mut rng = Noise::new(0xfa11);
    let (mut lp_l, mut lp_r, mut hp) = (Svf::default(), Svf::default(), Svf::default());
    let (mut p1, mut p2, mut p3) = (0.0_f64, 0.0_f64, 0.0_f64);
    let dry: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let f1 = sweep(t, 215.0, 46.0, 0.98);
            let f2 = sweep(t, 228.0, 48.5, 0.98);
            let f3 = sweep(t, 108.0, 32.0, 1.05);
            p1 += f1 / MIX_RATE as f64;
            p2 += f2 / MIX_RATE as f64;
            p3 += f3 / MIX_RATE as f64;
            let env = envelope(t, 0.012, 0.44);
            let noise = rng.next();
            let crackle = hp.tick(noise, sweep(t, 3800.0, 600.0, 0.22), 1.4).high * envelope(t, 0.002, 0.065) * 0.55;
            let raw_l = soft_clip((p1 * tau).sin() + 0.45 * (p1 * 2.0 * tau).sin(), 2.4) * 0.7
                + (p3 * tau).sin() * 0.65
                + noise * 0.16;
            let raw_r = soft_clip((p2 * tau).sin() + 0.45 * (p2 * 2.0 * tau).sin(), 2.4) * 0.7
                + (p3 * tau).sin() * 0.65
                + rng.next() * 0.16;
            let cut = sweep(t, 1850.0, 95.0, 0.92);
            (
                lp_l.tick(raw_l, cut, 1.35).low * env + crackle * 0.8,
                lp_r.tick(raw_r, cut * 0.96, 1.35).low * env + crackle * 0.6,
            )
        })
        .collect();
    let wet = diffuse_stereo(&dry, 0.20, 0.58, 0.25);
    finish_stereo(wet, 0.52, false)
}

/// Subtle, musical multiplier-up ping (×2, ×4, ×8): crisp crystalline fifth that sits cleanly
/// underneath the music.
pub fn multiplier_up_samples(mult: u32) -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let base = match mult {
        2 => 659.25,  // E5
        4 => 880.00,  // A5
        _ => 1174.66, // D6 (×8)
    };
    let top = if mult >= 8 { base * 1.5 } else { base * 1.498 };
    let out = (0..samples(0.36))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let a = (t * base * tau).sin() * envelope(t, 0.003, 0.085);
            let tb = (t - 0.022).max(0.0);
            let b = if t > 0.022 {
                ((tb * top * tau).sin() + 0.28 * (tb * top * 2.0 * tau).sin()) * envelope(tb, 0.003, 0.095) * 0.62
            } else {
                0.0
            };
            a + b
        })
        .collect();
    finish(out, 0.22)
}

/// Whisper-clean crystalline sweet-spot harmonic sheen layered softly on dead-center accurate cuts.
pub fn perfect_cut_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let out = (0..samples(0.16))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let a = (t * 1760.0 * tau).sin() * envelope(t, 0.0012, 0.036) * 0.65;
            let b = (t * 2637.02 * tau).sin() * envelope(t, 0.0015, 0.028) * 0.45;
            let c = (t * 3520.0 * tau).sin() * envelope(t, 0.001, 0.018) * 0.22;
            a + b + c
        })
        .collect();
    finish(out, 0.24)
}

/// Subtle ascending harmonic shimmer on major combo milestones (25, 50, 100, 200+).
pub fn combo_milestone_samples(tier: u32) -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let root = match tier {
        0 => 587.33, // D5 (25)
        1 => 739.99, // F#5 (50)
        2 => 880.00, // A5 (100)
        _ => 1174.66, // D6 (200+)
    };
    let freqs = [root, root * 1.2599, root * 1.4983];
    let out = (0..samples(0.46))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let mut s = 0.0;
            for (k, &f) in freqs.iter().enumerate() {
                let delay = k as f64 * 0.032;
                if t > delay {
                    let lt = t - delay;
                    s += ((lt * f * tau).sin() + 0.22 * (lt * f * 2.0 * tau).sin())
                        * envelope(lt, 0.003, 0.11)
                        * (1.0 - k as f64 * 0.15);
                }
            }
            s
        })
        .collect();
    finish(out, 0.24)
}

/// Low-energy subtle muffled heartbeat warning pulse (played quietly only when energy < 25%).
pub fn danger_pulse_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut lp = Svf::default();
    let out = (0..samples(0.36))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            // Double-beat lub-dub pulse (115 Hz + 98 Hz so it's audible on Quest speakers too).
            let b1 = (t * 112.0 * tau).sin() * envelope(t, 0.008, 0.045);
            let t2 = (t - 0.12).max(0.0);
            let b2 = if t > 0.12 { (t2 * 96.0 * tau).sin() * envelope(t2, 0.008, 0.055) * 0.72 } else { 0.0 };
            lp.tick(b1 + b2, 240.0, 0.9).low
        })
        .collect();
    finish(out, 0.26)
}

/// Subtle combo-break drop: a soft descending muted cell drop (only played for long combos).
pub fn combo_break_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut ph = 0.0_f64;
    let mut lp = Svf::default();
    let out = (0..samples(0.30))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let f = sweep(t, 340.0, 142.0, 0.20);
            ph += f / MIX_RATE as f64;
            let s = ((ph * tau).sin() + 0.3 * (ph * 2.0 * tau).sin()) * envelope(t, 0.004, 0.085);
            lp.tick(s, sweep(t, 1200.0, 340.0, 0.20), 0.9).low
        })
        .collect();
    finish(out, 0.24)
}

/// A missed note: a soft spatialized pass-by air rush + subtle low drop so misses feel
/// unmistakable and physical without jarring.
pub fn miss_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut rng = Noise::new(0x1155);
    let (mut bp, mut lp) = (Svf::default(), Svf::default());
    let mut ph = 0.0_f64;
    let out = (0..samples(0.26))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let n = rng.next();
            let whoosh = bp.tick(n, sweep(t, 1350.0, 240.0, 0.16), 1.2).band * envelope(t, 0.012, 0.062);
            let air = lp.tick(n, sweep(t, 650.0, 150.0, 0.14), 0.8).low * envelope(t, 0.008, 0.052);
            ph += sweep(t, 185.0, 102.0, 0.13) / MIX_RATE as f64;
            let drop = (ph * tau).sin() * envelope(t, 0.006, 0.058);
            1.35 * whoosh + 0.7 * air + 0.5 * drop
        })
        .collect();
    finish(out, 0.36)
}

/// Head entering an energy wall: a deep resonant force-field impact + electric field arc.
pub fn wall_enter_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut rng = Noise::new(0x0a11);
    let (mut bp, mut lp) = (Svf::default(), Svf::default());
    let (mut p1, mut p2) = (0.0_f64, 0.0_f64);
    let out = (0..samples(0.44))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let f = sweep(t, 195.0, 78.0, 0.24);
            p1 += f / MIX_RATE as f64;
            p2 += (f * 1.498) / MIX_RATE as f64;
            let thrum = soft_clip((p1 * tau).sin() * 0.8 + (p2 * tau).sin() * 0.42, 2.0);
            let thrum = lp.tick(thrum, sweep(t, 1100.0, 240.0, 0.28), 1.5).low * envelope(t, 0.007, 0.14);
            let zap = bp.tick(rng.next(), sweep(t, 3100.0, 680.0, 0.15), 2.8).band * envelope(t, 0.002, 0.048);
            1.25 * thrum + 0.6 * zap
        })
        .collect();
    finish(out, 0.62)
}

/// Seamless looping electromagnetic barrier hum while the player's head stays inside a wall.
pub fn wall_loop_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let len = samples(1.6);
    let xfade = samples(0.20);
    let mut rng = Noise::new(0x0a12);
    let (mut lp, mut bp) = (Svf::default(), Svf::default());
    let raw: Vec<f64> = (0..len + xfade)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            // Exact integer cycles over 1.6 s for seamless wrap: 5 Hz pulse + deep barrier harmonics.
            let pulse = 0.72 + 0.28 * (t * 5.0 * tau).sin();
            let base = 75.0; // 120 cycles per 1.6 s
            let field = soft_clip(
                (t * base * tau).sin() * 0.65
                    + (t * base * 2.0 * tau).sin() * 0.40
                    + (t * (base * 2.0 + 1.25) * tau).sin() * 0.24,
                1.8,
            );
            let low = lp.tick(field, 320.0 + 90.0 * pulse, 1.4).low;
            let fizz = bp.tick(rng.next(), 1600.0, 2.8).band * 0.18 * pulse;
            low * pulse + fizz
        })
        .collect();
    let looped = seamless_loop(&raw, xfade);
    let max = looped.iter().fold(0.0_f64, |m, v| m.max(v.abs())).max(1e-6);
    looped.into_iter().map(|v| (v * 0.42 / max) as f32).collect()
}

/// Saber blade grazing an energy wall: a crisp short electrical crackle.
pub fn wall_graze_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut rng = Noise::new(0x9a2e);
    let (mut bp, mut hp) = (Svf::default(), Svf::default());
    let mut ph = 0.0_f64;
    let out = (0..samples(0.11))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let n = rng.next();
            ph += (185.0 + 95.0 * (t * 64.0 * tau).sin()) / MIX_RATE as f64;
            let buzz = (ph * tau).sin() * envelope(t, 0.002, 0.032);
            let crack = hp.tick(n, 3600.0, 1.2).high * envelope(t, 0.001, 0.018);
            let sizzle = bp.tick(n, 1950.0, 3.4).band * envelope(t, 0.002, 0.028);
            0.42 * buzz + 0.85 * crack + 0.92 * sizzle
        })
        .collect();
    finish(out, 0.42)
}

/// Seamless looping harmonic electric shimmer played softly while riding an arc.
pub fn arc_hum_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let len = samples(1.6);
    let xfade = samples(0.20);
    let mut rng = Noise::new(0xaa7c);
    let (mut bp, mut hp) = (Svf::default(), Svf::default());
    let raw: Vec<f64> = (0..len + xfade)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let f1 = 440.0;
            let f2 = 660.0;
            let shimmer = 0.76 + 0.24 * (t * 6.25 * tau).sin();
            let chorus = 0.85 + 0.15 * (t * 3.125 * tau).cos();
            let tone = ((t * f1 * tau).sin() * 0.42
                + (t * (f1 + 1.25) * tau).sin() * 0.20
                + (t * f2 * tau).sin() * 0.34 * chorus
                + (t * f1 * 3.0 * tau).sin() * 0.13)
                * shimmer;
            let n = rng.next();
            let fizz = bp.tick(n, 3400.0 + 450.0 * (t * 5.0 * tau).sin(), 3.2).band * 0.30;
            let spark = hp.tick(n, 6200.0, 1.0).high * 0.08 * shimmer;
            tone + fizz + spark
        })
        .collect();
    let looped = seamless_loop(&raw, xfade);
    let max = looped.iter().fold(0.0_f64, |m, v| m.max(v.abs())).max(1e-6);
    looped.into_iter().map(|v| (v * 0.34 / max) as f32).collect()
}

/// Seamless stereo atmospheric cathedral soundscape for the menus and quiet hall moments (12 s):
/// a lush, breathing analog D-add9 pad swept through slowly drifting stereo formant filters,
/// distant crystalline cathedral harmonic swells, and velvety uncorrelated hall air.
pub fn menu_ambience_samples() -> Vec<(f32, f32)> {
    let tau = std::f64::consts::TAU;
    let secs = 12.0;
    let len = samples(secs);
    let xfade = samples(1.5);
    let mut rng = Noise::new(0xca7e);
    let (mut pad_l, mut pad_r) = (Svf::default(), Svf::default());
    let (mut air_l, mut air_r) = (Svf::default(), Svf::default());
    // Warm band-limited analog voice (fundamental + 2nd + 3rd + soft 4th): rich without aliasing.
    let warm_voice = |t: f64, f: f64, ph: f64| -> f64 {
        let a = t * f * tau + ph;
        a.sin() * 0.56 + (2.0 * a).sin() * 0.25 + (3.0 * a).sin() * 0.12 + (4.0 * a).sin() * 0.05
    };
    // Choose LFO rates that are integer cycles over 12.0 s so phase modulation wraps smoothly.
    let raw: Vec<(f64, f64)> = (0..len + xfade)
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let lfo1 = 0.5 + 0.5 * (t * (1.0 / 12.0) * tau).sin();
            let lfo2 = 0.5 + 0.5 * (t * (2.0 / 12.0) * tau + 1.4).sin();
            let lfo3 = 0.5 + 0.5 * (t * (3.0 / 12.0) * tau + 2.8).sin();

            // Deep warm D2 + A2 + D3 cathedral foundation (clean on headphones, gentle on Quest).
            let sub = (t * 73.42 * tau).sin() * 0.34 + (t * 146.83 * tau).sin() * 0.30;
            // Chorused stereo analog D-add9 pad voices.
            let raw_l = warm_voice(t, 110.00, 0.0) * 0.32
                + warm_voice(t, 146.83, 0.4) * 0.36
                + warm_voice(t, 293.66, 0.9) * (0.20 + 0.14 * lfo1)
                + warm_voice(t, 329.63, 1.7) * (0.12 + 0.12 * lfo2) // E4 (add9 colour)
                + warm_voice(t, 440.00, 2.3) * (0.14 + 0.10 * lfo3);
            let raw_r = warm_voice(t, 110.25, 1.1) * 0.32
                + warm_voice(t, 147.08, 2.1) * 0.36
                + warm_voice(t, 294.16, 0.2) * (0.20 + 0.14 * lfo2)
                + warm_voice(t, 369.99, 1.3) * (0.11 + 0.11 * lfo1) // F#4 warm major 3rd
                + warm_voice(t, 440.50, 2.9) * (0.14 + 0.10 * (1.0 - lfo3));

            let cut_l = 290.0 + 360.0 * lfo1 + 140.0 * lfo3;
            let cut_r = 310.0 + 360.0 * lfo2 + 140.0 * (1.0 - lfo3);
            let fl = pad_l.tick(raw_l, cut_l, 1.25).low;
            let fr = pad_r.tick(raw_r, cut_r, 1.25).low;

            // Ethereal high crystal cathedral overtones drifting softly across stereo space.
            let halo_l = (t * 587.33 * tau).sin() * 0.045 * lfo2 + (t * 880.0 * tau).sin() * 0.025 * lfo3;
            let halo_r = (t * 659.25 * tau).sin() * 0.042 * lfo1 + (t * 1174.66 * tau).sin() * 0.020 * (1.0 - lfo2);

            // Uncorrelated velvety hall air circulation.
            let nl = air_l.tick(rng.next(), 420.0 + 180.0 * lfo1, 0.85).band * 0.095;
            let nr = air_r.tick(rng.next(), 460.0 + 180.0 * lfo2, 0.85).band * 0.095;
            (sub + fl + halo_l + nl, sub + fr + halo_r + nr)
        })
        .collect();
    let mut out = raw[..len].to_vec();
    for i in 0..xfade {
        let k = i as f64 / xfade as f64;
        let fi = (k * std::f64::consts::FRAC_PI_2).sin();
        let fo = (k * std::f64::consts::FRAC_PI_2).cos();
        out[i].0 = out[i].0 * fi + raw[len + i].0 * fo;
        out[i].1 = out[i].1 * fi + raw[len + i].1 * fo;
    }
    finish_stereo(out, 0.24, true)
}

/// Soft UI mallet note at MIDI pitch `midi`.
pub fn ui_note(midi: u8) -> Gd<AudioStreamWav> {
    wav_f32(&ui_note_samples(midi))
}

/// Menu confirm chime.
pub fn ui_confirm() -> Gd<AudioStreamWav> {
    wav_f32(&ui_confirm_samples())
}

/// Menu click.
pub fn ui_click() -> Gd<AudioStreamWav> {
    wav_f32(&ui_click_samples())
}

/// Menu hover tick.
pub fn ui_hover() -> Gd<AudioStreamWav> {
    wav_f32(&ui_hover_samples())
}

/// Menu back/cancel sound.
pub fn ui_back() -> Gd<AudioStreamWav> {
    wav_f32(&ui_back_samples())
}

/// Tab switch sound.
pub fn ui_tab() -> Gd<AudioStreamWav> {
    wav_f32(&ui_tab_samples())
}

/// On-screen keyboard key press.
pub fn ui_key() -> Gd<AudioStreamWav> {
    wav_f32(&ui_key_samples())
}

/// Sting when a song starts.
pub fn song_start() -> Gd<AudioStreamWav> {
    wav_stereo_f32(&song_start_samples(), false)
}

/// Pause sound.
pub fn pause_sound() -> Gd<AudioStreamWav> {
    wav_stereo_f32(&pause_samples(), false)
}

/// Countdown tick; `final_go` is the last, brighter one.
pub fn countdown_tick(final_go: bool) -> Gd<AudioStreamWav> {
    wav_f32(&countdown_tick_samples(final_go))
}

/// Level-clear sting, richer for a full combo or new best.
pub fn level_clear(full_combo: bool, new_best: bool) -> Gd<AudioStreamWav> {
    wav_stereo_f32(&level_clear_samples(full_combo, new_best), false)
}

/// Level-fail sting.
pub fn level_fail() -> Gd<AudioStreamWav> {
    wav_stereo_f32(&level_fail_samples(), false)
}

/// Multiplier step-up cue for multiplier `mult`.
pub fn multiplier_up(mult: u32) -> Gd<AudioStreamWav> {
    wav_f32(&multiplier_up_samples(mult))
}

/// Perfect-cut accent.
pub fn perfect_cut() -> Gd<AudioStreamWav> {
    wav_f32(&perfect_cut_samples())
}

/// Combo milestone cue, rising with `tier`.
pub fn combo_milestone(tier: u32) -> Gd<AudioStreamWav> {
    wav_f32(&combo_milestone_samples(tier))
}

/// Low-health danger pulse.
pub fn danger_pulse() -> Gd<AudioStreamWav> {
    wav_f32(&danger_pulse_samples())
}

/// Combo-break tone.
pub fn combo_break() -> Gd<AudioStreamWav> {
    wav_f32(&combo_break_samples())
}

/// Missed-note sound.
pub fn miss_sound() -> Gd<AudioStreamWav> {
    wav_f32(&miss_samples())
}

/// Head-enters-wall sound.
pub fn wall_enter_sound() -> Gd<AudioStreamWav> {
    wav_f32(&wall_enter_samples())
}

/// Loop played while the head stays inside a wall.
pub fn wall_loop() -> Gd<AudioStreamWav> {
    wav_loop_f32(&wall_loop_samples())
}

/// Wall graze (saber brushing a wall).
pub fn wall_graze_sound() -> Gd<AudioStreamWav> {
    wav_f32(&wall_graze_samples())
}

/// Loop played while holding an arc.
pub fn arc_hum_loop() -> Gd<AudioStreamWav> {
    wav_loop_f32(&arc_hum_samples())
}

/// Looping stereo hall drone for the menus.
pub fn menu_ambience_loop() -> Gd<AudioStreamWav> {
    wav_stereo_f32(&menu_ambience_samples(), true)
}

// ---- hit sound primitives & bomb ----

/// Which hit sound to play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitSound {
    Slash,
    BadCut,
    Link,
    Bomb,
}

/// xorshift32 noise in [-1, 1).
pub(crate) struct Noise(u32);

impl Noise {
    /// Seeded generator; the seed is scrambled and forced odd so it is never zero.
    pub(crate) fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9) | 1)
    }

    /// Next sample in [-1, 1).
    pub(crate) fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x as f64 / u32::MAX as f64 * 2.0 - 1.0
    }

    /// Uniform in [lo, hi).
    pub(crate) fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() * 0.5 + 0.5)
    }
}

/// A state-variable filter (topology-preserving transform), stable while its cutoff moves.
#[derive(Default)]
pub(crate) struct Svf {
    ic1: f64,
    ic2: f64,
}

pub(crate) struct SvfOut {
    pub(crate) low: f64,
    pub(crate) band: f64,
    pub(crate) high: f64,
}

impl Svf {
    /// Filter one sample `x` at `cutoff` Hz (clamped to 10 Hz..0.45 * rate) with resonance `q`.
    pub(crate) fn tick(&mut self, x: f64, cutoff: f64, q: f64) -> SvfOut {
        let g = (std::f64::consts::PI * cutoff.clamp(10.0, MIX_RATE as f64 * 0.45) / MIX_RATE as f64).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOut { low: v2, band: v1, high: x - k * v1 - v2 }
    }
}

/// Rises in `attack` s, then dies away with time constant `decay` s.
pub(crate) fn envelope(t: f64, attack: f64, decay: f64) -> f64 {
    (1.0 - (-t / attack).exp()) * (-t / decay).exp()
}

/// From `from` to `to` exponentially over `over` s, then holds.
pub(crate) fn sweep(t: f64, from: f64, to: f64, over: f64) -> f64 {
    from * (to / from).powf((t / over).min(1.0))
}

/// Scale to `peak` and fade the last few ms, so nothing clicks at the end.
pub(crate) fn finish(mut s: Vec<f64>, peak: f64) -> Vec<f32> {
    let max = s.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let fade = (0.004 * MIX_RATE as f64) as usize;
    let n = s.len();
    for (i, v) in s.iter_mut().enumerate() {
        *v *= if max > 0.0 { peak / max } else { 0.0 };
        if i + fade > n {
            *v *= (n - i) as f64 / fade as f64;
        }
    }
    s.into_iter().map(|v| v as f32).collect()
}

/// A pitched blob: a sine (plus a little second harmonic) gliding from `from` to `to` Hz,
/// with a jiggle in its pitch that dies out.
struct Thwop {
    phase: f64,
}

impl Thwop {
    /// Next sample at `t` s: pitch `base + drop` Hz decaying to `base` over `drop_time` s, plus a fading jiggle.
    fn tick(&mut self, t: f64, base: f64, drop: f64, drop_time: f64, jiggle: f64) -> f64 {
        let wobble = 1.0 + jiggle * (t * 28.0 * std::f64::consts::TAU).sin() * (-t / 0.08).exp();
        let freq = (base + drop * (-t / drop_time).exp()) * wobble;
        self.phase += freq / MIX_RATE as f64;
        let p = self.phase * std::f64::consts::TAU;
        p.sin() + 0.25 * (2.0 * p).sin()
    }
}

/// Number of samples in `length` seconds at `MIX_RATE`.
pub(crate) fn samples(length: f64) -> usize {
    (length * MIX_RATE as f64) as usize
}

/// A bomb going off: a deep shockwave boom, Quest-audible chest punch, metallic sea-mine shell
/// shatter partials, shrapnel debris, and a razor-sharp detonation crack.
pub fn bomb_samples() -> Vec<f32> {
    let tau = std::f64::consts::TAU;
    let mut rng = Noise::new(0xb0b);
    let (mut lp, mut hp, mut bp) = (Svf::default(), Svf::default(), Svf::default());
    let (mut sub, mut punch) = (Thwop { phase: 0.0 }, Thwop { phase: 0.0 });
    let (mut m1, mut m2, mut m3) = (0.0_f64, 0.0_f64, 0.0_f64);
    let out = (0..samples(0.68))
        .map(|i| {
            let t = i as f64 / MIX_RATE as f64;
            let n = rng.next();
            let boom = lp.tick(n, sweep(t, 2600.0, 62.0, 0.44), 1.15).low * envelope(t, 0.0012, 0.175);
            let crack = hp.tick(n, 2600.0, 0.85).high * envelope(t, 0.0003, 0.012);
            let debris = bp.tick(n, sweep(t, 4200.0, 820.0, 0.28), 2.1).band * envelope(t, 0.0025, 0.095);
            let thump = sub.tick(t, 48.0, 125.0, 0.068, 0.0) * envelope(t, 0.0018, 0.195);
            let chest = punch.tick(t, 138.0, 145.0, 0.032, 0.0) * envelope(t, 0.0012, 0.075);
            // Metallic sea-mine shell ring, briefly shattering at impact.
            m1 += 625.0 / MIX_RATE as f64;
            m2 += 1088.0 / MIX_RATE as f64;
            m3 += 1740.0 / MIX_RATE as f64;
            let shell = ((m1 * tau).sin() * 0.5 + (m2 * tau).sin() * 0.35 + (m3 * tau).sin() * 0.22)
                * envelope(t, 0.0007, 0.062);
            soft_clip(2.2 * boom + 0.85 * crack + 0.62 * debris + 0.98 * thump + 0.62 * chest + 0.42 * shell, 1.8)
        })
        .collect();
    finish(out, 0.9)
}

/// The bomb explosion as a one-shot WAV.
pub fn bomb_sound() -> Gd<AudioStreamWav> {
    wav_f32(&bomb_samples())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largest absolute sample.
    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Root-mean-square level.
    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }

    #[test]
    fn bomb_sound_is_loud_short_and_clean() {
        let s = bomb_samples();
        assert!(s.iter().all(|v| v.is_finite()), "bomb: NaN");
        assert!((peak(&s) - 0.9).abs() < 1e-3, "bomb: peak {}", peak(&s));
        assert!(rms(&s) > 0.03, "bomb: too quiet ({})", rms(&s));
        assert!(s.len() <= samples(0.7), "bomb: too long");
        assert!(s.last().unwrap().abs() < 0.01, "bomb: ends at {}", s.last().unwrap());
    }

    #[test]
    fn ui_sounds_are_soft() {
        for (name, s, peak_want) in [
            ("confirm", ui_confirm_samples(), 0.32),
            ("click", ui_click_samples(), 0.24),
            ("hover", ui_hover_samples(), 0.08),
            ("key", ui_key_samples(), 0.2),
            ("note", ui_note_samples(64), 0.14),
        ] {
            assert!(s.iter().all(|v| v.is_finite()), "{name}");
            assert!((peak(&s) - peak_want).abs() < 1e-3, "{name}: {}", peak(&s));
            // No hard click: the first 2 ms stay well under the peak.
            let start = peak(&s[..samples(0.002)]);
            assert!(start < peak_want * 0.6, "{name}: sharp attack {start}");
            assert!(s.last().unwrap().abs() < 0.01, "{name}");
        }
        // The hover is much quieter than a press.
        assert!(rms(&ui_hover_samples()) < rms(&ui_click_samples()) * 0.5);
    }

    #[test]
    fn new_event_and_loop_sounds_are_clean() {
        for (name, s) in [
            ("ui_back", ui_back_samples()),
            ("ui_tab", ui_tab_samples()),
            ("tick", countdown_tick_samples(false)),
            ("go", countdown_tick_samples(true)),
            ("mult2", multiplier_up_samples(2)),
            ("mult8", multiplier_up_samples(8)),
            ("perfect_cut", perfect_cut_samples()),
            ("milestone0", combo_milestone_samples(0)),
            ("milestone3", combo_milestone_samples(3)),
            ("danger_pulse", danger_pulse_samples()),
            ("combo_break", combo_break_samples()),
            ("miss", miss_samples()),
            ("wall_enter", wall_enter_samples()),
            ("wall_graze", wall_graze_samples()),
        ] {
            assert!(!s.is_empty() && s.iter().all(|v| v.is_finite()), "{name}");
            assert!(peak(&s) > 0.05 && peak(&s) <= 0.95, "{name}: peak {}", peak(&s));
            assert!(s.last().unwrap().abs() < 0.01, "{name}: clicks at end");
        }
        // Looping beds: non-empty, finite, seamless wrap (small jump from last sample to first).
        for (name, s) in [
            ("arc_hum", arc_hum_samples()),
            ("wall_loop", wall_loop_samples()),
        ] {
            assert!(!s.is_empty() && s.iter().all(|v| v.is_finite()), "{name}");
            let jump = (s[0] - *s.last().unwrap()).abs();
            assert!(jump < 0.15, "{name}: loop discontinuity {jump}");
        }
        for (name, s) in [
            ("song_start", song_start_samples()),
            ("pause", pause_samples()),
            ("clear", level_clear_samples(false, false)),
            ("clear_fc", level_clear_samples(true, true)),
            ("fail", level_fail_samples()),
            ("ambience", menu_ambience_samples()),
        ] {
            assert!(!s.is_empty() && s.iter().all(|&(l, r)| l.is_finite() && r.is_finite()), "{name}");
            let p = s.iter().fold(0.0_f32, |m, &(l, r)| m.max(l.abs()).max(r.abs()));
            assert!(p > 0.1 && p <= 0.9, "{name}: peak {p}");
        }
    }
}
