//! How hard the song is going right now, from the music's spectrum (the `Music` bus analyser).
//!
//! - **Intensity** (0..1): the loudness of the last moment against the song's own running
//!   average, so a chorus that's a few dB hotter than the verses reads as "up", whatever the
//!   mastering. It moves slowly (a second or so), like a mood, not a beat.
//! - **Highs** (0..1): how busy the top end (hats, cymbals, sizzle) is against its own average.
//!   It has a hard floor: quiet or missing highs read as exactly 0, so whatever it drives stops
//!   dead instead of twitching on noise.
//!
//! The first seconds of a song are averaged evenly (not with the long time constant), so the
//! average settles fast instead of dragging up from silence.

/// Time constants (s): the "now" loudness, and the running average it's measured against.
const SHORT_TAU: f32 = 0.35;
const LONG_TAU: f32 = 14.0;
const HIGHS_SHORT_TAU: f32 = 0.06;
const HIGHS_LONG_TAU: f32 = 8.0;
/// Loudness over the average (dB) that maps to intensity 0 and 1.
const QUIET_DB: f32 = -2.0;
const LOUD_DB: f32 = 4.0;
/// Intensity eases up and down at these rates (1/s).
const RISE: f32 = 1.6;
const FALL: f32 = 0.7;
/// Highs: the ratio to their average below which they count as nothing, and where they're full.
const HIGHS_FLOOR: f32 = 0.7;
const HIGHS_FULL: f32 = 1.8;
/// Below this magnitude there's simply nothing up there (silence, or a song without highs).
const HIGHS_SILENT: f32 = 1e-5;
/// Highs fall back at this rate (1/s); they jump up at once.
const HIGHS_FALL: f32 = 6.0;
/// Bass punch: fast kick/sub transient tracker against its running average.
const BASS_SHORT_TAU: f32 = 0.045;
const BASS_LONG_TAU: f32 = 6.0;
const BASS_FLOOR: f32 = 0.85;
const BASS_FULL: f32 = 1.95;
const BASS_FALL: f32 = 7.5;
/// Guards the dB ratio against division by zero / log of zero.
const EPS: f32 = 1e-9;

/// Running loudness followers (`*_short` / `*_long`) and the 0..1 readings derived from them.
#[derive(Debug, Clone, Default)]
pub struct EnergyMeter {
    short: f32,
    long: f32,
    highs_short: f32,
    highs_long: f32,
    bass_short: f32,
    bass_long: f32,
    /// Seconds of music measured so far.
    heard: f32,
    intensity: f32,
    highs: f32,
    bass: f32,
}

/// One step of a one-pole follower toward `x` with time constant `tau`, never slower than an
/// even average over the `heard` seconds so far.
fn follow(v: f32, x: f32, tau: f32, heard: f32, dt: f32) -> f32 {
    let k = (dt / tau).max(dt / heard.max(dt)).min(1.0);
    v + (x - v) * k
}

/// Hermite ease from 0 at `e0` to 1 at `e1`, clamped.
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl EnergyMeter {
    /// Start over (a new song, a restart).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Feed `dt` s of music: `bands` = [lows, mids, highs] magnitudes.
    pub fn update(&mut self, bands: [f32; 3], dt: f32) {
        if !(dt > 0.0) || bands.iter().any(|b| !b.is_finite()) {
            return;
        }
        let [lo, mid, hi] = bands.map(|b| b.max(0.0));
        self.heard += dt;

        // Intensity: short vs long loudness in dB, eased with separate rise/fall rates.
        let loud = lo * 0.8 + mid + hi * 0.5;
        self.short = follow(self.short, loud, SHORT_TAU, self.heard, dt);
        self.long = follow(self.long, loud, LONG_TAU, self.heard, dt);
        let db = 20.0 * ((self.short + EPS) / (self.long + EPS)).log10();
        let target = if self.long < EPS { 0.0 } else { smoothstep(QUIET_DB, LOUD_DB, db) };
        let rate = if target > self.intensity { RISE } else { FALL };
        self.intensity += (target - self.intensity) * (rate * dt).min(1.0);

        // Highs: ratio to their own average; jump up, fall back linearly.
        self.highs_short = follow(self.highs_short, hi, HIGHS_SHORT_TAU, self.heard, dt);
        self.highs_long = follow(self.highs_long, hi, HIGHS_LONG_TAU, self.heard, dt);
        let target = if self.highs_short < HIGHS_SILENT || self.highs_long < HIGHS_SILENT {
            0.0
        } else {
            ((self.highs_short / self.highs_long - HIGHS_FLOOR) / (HIGHS_FULL - HIGHS_FLOOR)).clamp(0.0, 1.0)
        };
        self.highs = if target >= self.highs { target } else { (self.highs - HIGHS_FALL * dt).max(target) };

        // Bass punch: same scheme as highs, on the low band.
        self.bass_short = follow(self.bass_short, lo, BASS_SHORT_TAU, self.heard, dt);
        self.bass_long = follow(self.bass_long, lo, BASS_LONG_TAU, self.heard, dt);
        let b_target = if self.bass_short < HIGHS_SILENT || self.bass_long < HIGHS_SILENT {
            0.0
        } else {
            ((self.bass_short / self.bass_long - BASS_FLOOR) / (BASS_FULL - BASS_FLOOR)).clamp(0.0, 1.0)
        };
        self.bass = if b_target >= self.bass { b_target } else { (self.bass - BASS_FALL * dt).max(b_target) };
    }

    /// No music coming in (paused, between songs): let readings settle back to 0, keeping
    /// the averages for when it picks up again.
    pub fn rest(&mut self, dt: f32) {
        self.intensity -= self.intensity * (FALL * dt).min(1.0);
        self.highs = (self.highs - HIGHS_FALL * dt).max(0.0);
        self.bass = (self.bass - BASS_FALL * dt).max(0.0);
    }

    /// 0 (the song's quiet parts) to 1 (its loudest, the chorus).
    pub fn intensity(&self) -> f32 {
        self.intensity
    }

    /// 0 (no highs worth the name) to 1 (the top end going hard).
    pub fn highs(&self) -> f32 {
        self.highs
    }

    /// 0 (steady/quiet low end) to 1 (kick drum / bass drop hitting hard).
    pub fn bass(&self) -> f32 {
        self.bass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    /// Feed constant `bands` for `secs` seconds at 60 Hz.
    fn run(m: &mut EnergyMeter, bands: [f32; 3], secs: f32) {
        for _ in 0..(secs / DT) as usize {
            m.update(bands, DT);
        }
    }

    #[test]
    fn the_chorus_reads_louder_than_the_verse() {
        let mut m = EnergyMeter::default();
        run(&mut m, [0.02, 0.02, 0.002], 20.0);
        let verse = m.intensity();
        // Twice as loud (+6 dB) for a few seconds.
        run(&mut m, [0.04, 0.04, 0.004], 4.0);
        let chorus = m.intensity();
        assert!(chorus > 0.8 && chorus > verse + 0.4, "verse {verse} chorus {chorus}");
        // Back down: it eases off.
        run(&mut m, [0.01, 0.01, 0.001], 6.0);
        assert!(m.intensity() < 0.2, "{}", m.intensity());
    }

    #[test]
    fn mastering_level_doesnt_matter() {
        let (mut a, mut b) = (EnergyMeter::default(), EnergyMeter::default());
        run(&mut a, [0.01, 0.01, 0.001], 10.0);
        run(&mut b, [0.1, 0.1, 0.01], 10.0);
        assert!((a.intensity() - b.intensity()).abs() < 1e-3);
    }

    #[test]
    fn highs_stop_dead_without_highs() {
        let mut m = EnergyMeter::default();
        run(&mut m, [0.02, 0.02, 0.003], 10.0);
        // Hats come in hard.
        run(&mut m, [0.02, 0.02, 0.009], 0.3);
        assert!(m.highs() > 0.5, "{}", m.highs());
        // Then nothing up top: exactly still.
        run(&mut m, [0.02, 0.02, 0.0], 0.5);
        assert_eq!(m.highs(), 0.0);
        // Steady, ordinary highs sit under the floor too.
        let mut m = EnergyMeter::default();
        run(&mut m, [0.02, 0.02, 0.003], 10.0);
        assert!(m.highs() < 0.3, "{}", m.highs());
    }

    #[test]
    fn bass_tracks_kick_punches_and_settles() {
        let mut m = EnergyMeter::default();
        run(&mut m, [0.02, 0.02, 0.002], 10.0);
        assert!(m.bass() < 0.25, "steady bass should sit low: {}", m.bass());
        // Sudden kick drum punch.
        run(&mut m, [0.08, 0.02, 0.002], 0.12);
        assert!(m.bass() > 0.5, "kick punch should register: {}", m.bass());
        // Silence / rest decays cleanly to 0.
        for _ in 0..60 {
            m.rest(DT);
        }
        assert_eq!(m.bass(), 0.0);
    }

    #[test]
    fn silence_and_junk() {
        let mut m = EnergyMeter::default();
        run(&mut m, [0.0; 3], 5.0);
        assert_eq!((m.intensity(), m.highs(), m.bass()), (0.0, 0.0, 0.0));
        m.update([f32::NAN, 1.0, 1.0], DT);
        m.update([1.0; 3], 0.0);
        assert!(m.intensity().is_finite() && m.bass().is_finite());
    }
}
