//! Gel droplets, floor splats and bomb sparks (M9, plan §4 phase D): a tiny particle simulation
//! on the CPU. The engine side ([`crate::gel_fx`]) draws it with two `MultiMesh`es in one
//! buffer upload each.
//!
//! A cut throws a spray of droplets along the swing and out of both cut faces. They fall, and
//! where one lands it leaves a splat on the floor that fades out over a few seconds. The floor
//! can be limited to an area (the track, in the void): droplets that miss it fall on out of
//! sight. Sparks (bombs) fly fast, slow down quickly, hardly fall, and leave nothing behind.
//! Fixed-size pools: no allocation once warmed up. When a pool is full, a new splat replaces
//! the oldest and extra droplets are dropped.

use godot::builtin::Vector3;

/// Linear RGB; values above 1 glow.
pub type Rgb = [f32; 3];

/// Downward accelerations (m/s²) for droplets and sparks.
const GRAVITY: f32 = 9.8;
const SPARK_GRAVITY: f32 = 6.0;
/// A spark hitting the floor keeps this much of its fall speed (bouncing back up) and of its
/// speed along the floor.
const SPARK_BOUNCE: f32 = 0.4;
const SPARK_SKID: f32 = 0.7;
/// Sparks lose speed with this rate (1/s).
const SPARK_DRAG: f32 = 4.0;
/// Embers drift: strong drag, barely any gravity.
const EMBER_DRAG: f32 = 2.5;
const EMBER_GRAVITY: f32 = 0.8;
/// A splat is this many times wider than its droplet.
const SPLAT_SPREAD: (f32, f32) = (5.0, 8.0);
/// Splat lifetime range (s).
const SPLAT_LIFE: (f32, f32) = (3.0, 4.5);

/// One airborne particle: a gel droplet, a spark or an ember. `age`/`life` in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drop {
    pub pos: Vector3,
    pub vel: Vector3,
    pub age: f32,
    pub life: f32,
    /// Radius (m).
    pub size: f32,
    pub color: Rgb,
    pub spark: bool,
    /// A slow, glowing ember (a spark that floats and flickers instead of streaking).
    pub ember: bool,
}

/// A fading gel stain on the floor. `age`/`life` in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Splat {
    /// On the floor.
    pub pos: Vector3,
    /// Radius (m).
    pub size: f32,
    /// Turn about the vertical (rad), so splats don't all look alike.
    pub angle: f32,
    /// 0..1, picks the splat's shape in the shader.
    pub seed: f32,
    pub age: f32,
    pub life: f32,
    pub color: Rgb,
}

impl Splat {
    /// 1 when fresh, easing out to 0 at the end of its life.
    pub fn opacity(&self) -> f32 {
        let left = (1.0 - self.age / self.life).clamp(0.0, 1.0);
        left * left * (3.0 - 2.0 * left) // smoothstep
    }
}

impl Drop {
    /// Scale for the last moments of a droplet's life (it shrinks away instead of popping).
    pub fn shrink(&self) -> f32 {
        // Shrinks over the last 0.15 s.
        ((self.life - self.age) / 0.15).clamp(0.0, 1.0)
    }
}

/// The particle pools and the floor they land on.
pub struct GelSim {
    pub drops: Vec<Drop>,
    pub splats: Vec<Splat>,
    /// Height of the floor (in the space of the positions).
    pub floor_y: f32,
    /// Where there is floor: x from `[0]` to `[1]`, z from `[2]` to `[3]` (everywhere if `None`).
    pub floor_area: Option<[f32; 4]>,
    max_drops: usize,
    max_splats: usize,
    rng: u32,
}

impl GelSim {
    /// Empty sim with fixed pool sizes, floor at y = 0 everywhere.
    pub fn new(max_drops: usize, max_splats: usize) -> Self {
        Self {
            drops: Vec::with_capacity(max_drops),
            splats: Vec::with_capacity(max_splats),
            floor_y: 0.0,
            floor_area: None,
            max_drops,
            max_splats,
            rng: 0x1234_5678,
        }
    }

    /// Removes all droplets and splats.
    pub fn clear(&mut self) {
        self.drops.clear();
        self.splats.clear();
    }

    /// True when nothing is left to draw.
    pub fn is_empty(&self) -> bool {
        self.drops.is_empty() && self.splats.is_empty()
    }

    /// A cut at `at`: `count` droplets thrown along `swing` and out of both sides of the cut
    /// (`normal`), at `speed` times the usual pace (calm debris uses less).
    pub fn burst(&mut self, at: Vector3, swing: Vector3, normal: Vector3, color: Rgb, count: usize, speed: f32) {
        for k in 0..count {
            if self.drops.len() >= self.max_drops {
                return;
            }
            // Alternate droplets go out of opposite cut faces.
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            // RNG calls stay in this order (the sim is deterministic per seed).
            let thrown = swing * self.range(0.8, 2.4);
            let out_of_face = normal * (side * self.range(0.3, 1.2));
            let jitter = self.in_sphere() * 0.7;
            let vel = thrown + out_of_face + jitter + Vector3::UP * 0.8;
            let pos = at + self.in_sphere() * 0.08;
            let (life, size) = (self.range(1.0, 1.6), self.range(0.01, 0.026));
            self.drops.push(Drop { pos, vel: vel * speed, age: 0.0, life, size, color, spark: false, ember: false });
        }
    }

    /// A bomb going off at `at`: fast sparks in every direction.
    pub fn sparks(&mut self, at: Vector3, color: Rgb, count: usize) {
        for _ in 0..count {
            if self.drops.len() >= self.max_drops {
                return;
            }
            let dir = self.in_sphere().normalized_or_zero();
            let vel = dir * self.range(2.5, 6.0);
            let (life, size) = (self.range(0.3, 0.7), self.range(0.006, 0.014));
            self.drops.push(Drop { pos: at, vel, age: 0.0, life, size, color, spark: true, ember: false });
        }
    }

    /// A cut at `at`: a fan of sparks sprayed out of the cut line, mostly along the swing
    /// (`swing`) and spread across it within the cut plane (`normal` is the plane's normal), the
    /// way sparks fly off a grinding wheel; then a few slow embers that hang in the air and
    /// flicker out. The sparks fall, skitter and bounce along the track and burn out.
    /// `power` (0..1, how hard the swing was) bunches the fan tighter along the swing.
    pub fn cut_sparks(&mut self, at: Vector3, swing: Vector3, normal: Vector3, color: Rgb, count: usize, speed: f32, power: f32) {
        let fan = 1.2 - 0.5 * power.clamp(0.0, 1.0);
        let along = swing.normalized_or_zero();
        let across = normal.cross(along).normalized_or_zero();
        for _ in 0..count {
            if self.drops.len() >= self.max_drops {
                return;
            }
            // Bunched toward the swing direction, fanning out up to ~70° either way.
            let spread = self.range(-1.0, 1.0);
            let a = spread * spread.abs() * fan;
            let dir = along * a.cos() + across * a.sin();
            // Squared, so most sparks are slowish and a few really fly (2..8.5 m/s).
            let fast = self.next();
            let vel = dir * (2.0 + 6.5 * fast * fast)
                + normal * self.range(-0.9, 0.9)
                + self.in_sphere() * 0.5
                + Vector3::UP * self.range(0.0, 1.2);
            let pos = at + across * self.range(-0.18, 0.18) + self.in_sphere() * 0.04;
            let (life, size) = (self.range(0.3, 0.85), self.range(0.0035, 0.008));
            self.drops.push(Drop { pos, vel: vel * speed, age: 0.0, life, size, color, spark: true, ember: false });
        }
        // Embers: one per five sparks.
        for _ in 0..count / 5 {
            if self.drops.len() >= self.max_drops {
                return;
            }
            let vel = along * self.range(0.4, 1.4) + self.in_sphere() * 0.7 + Vector3::UP * self.range(0.1, 0.6);
            let pos = at + across * self.range(-0.15, 0.15) + self.in_sphere() * 0.06;
            let (life, size) = (self.range(0.7, 1.4), self.range(0.007, 0.012));
            self.drops.push(Drop { pos, vel: vel * speed, age: 0.0, life, size, color, spark: true, ember: true });
        }
    }

    /// Advances every particle and splat by `dt` seconds; landed droplets become splats.
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        // Manual index loop: swap_remove moves the last drop into slot k, so k is re-checked.
        let mut k = 0;
        while k < self.drops.len() {
            let d = &mut self.drops[k];
            d.age += dt;
            if d.ember {
                d.vel *= (-EMBER_DRAG * dt).exp();
                d.vel.y -= EMBER_GRAVITY * dt;
            } else if d.spark {
                d.vel *= (-SPARK_DRAG * dt).exp();
                d.vel.y -= SPARK_GRAVITY * dt;
            } else {
                d.vel.y -= GRAVITY * dt;
            }
            d.pos += d.vel * dt;
            let over_floor = match self.floor_area {
                None => true,
                Some([x0, x1, z0, z1]) => (x0..=x1).contains(&d.pos.x) && (z0..=z1).contains(&d.pos.z),
            };
            let on_floor = over_floor && d.pos.y <= self.floor_y + d.size;
            if d.spark && on_floor && d.vel.y < 0.0 {
                // Sparks bounce and skid along the track instead of sinking through it.
                d.pos.y = self.floor_y + d.size;
                d.vel = Vector3::new(d.vel.x * SPARK_SKID, -d.vel.y * SPARK_BOUNCE, d.vel.z * SPARK_SKID);
            }
            let landed = !d.spark && on_floor;
            if landed || d.age >= d.life {
                let d = self.drops.swap_remove(k);
                if landed {
                    self.splat(d);
                }
                continue;
            }
            k += 1;
        }
        self.splats.retain_mut(|s| {
            s.age += dt;
            s.age < s.life
        });
    }

    /// Leaves a splat where `d` hit the floor, replacing the most-faded one if the pool is full.
    fn splat(&mut self, d: Drop) {
        let s = Splat {
            pos: Vector3::new(d.pos.x, self.floor_y, d.pos.z),
            size: d.size * self.range(SPLAT_SPREAD.0, SPLAT_SPREAD.1),
            angle: self.range(0.0, std::f32::consts::TAU),
            seed: self.range(0.0, 1.0),
            age: 0.0,
            life: self.range(SPLAT_LIFE.0, SPLAT_LIFE.1),
            color: d.color,
        };
        if self.splats.len() < self.max_splats {
            self.splats.push(s);
        } else {
            let faded = |p: &Splat| p.age / p.life;
            let oldest = self.splats.iter_mut().max_by(|a, b| faded(a).total_cmp(&faded(b)));
            if let Some(oldest) = oldest {
                *oldest = s;
            }
        }
    }

    /// xorshift32 → [0, 1).
    fn next(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Uniform random value in [lo, hi).
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }

    /// A random point in the unit ball.
    fn in_sphere(&mut self) -> Vector3 {
        // Rejection sampling from the enclosing cube.
        loop {
            let v = Vector3::new(self.range(-1.0, 1.0), self.range(-1.0, 1.0), self.range(-1.0, 1.0));
            if v.length_squared() <= 1.0 {
                return v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = [1.0, 0.0, 0.0];

    /// Steps the sim at 90 Hz for `seconds`.
    fn run(sim: &mut GelSim, seconds: f32) {
        for _ in 0..(seconds * 90.0) as usize {
            sim.step(1.0 / 90.0);
        }
    }

    #[test]
    fn droplets_fall_and_splat_on_the_floor() {
        let mut sim = GelSim::new(64, 64);
        sim.burst(Vector3::new(0.0, 1.0, -0.6), Vector3::RIGHT, Vector3::UP, RED, 12, 1.0);
        assert_eq!(sim.drops.len(), 12);
        // Thrown up a little at first, mostly along the swing.
        sim.step(1.0 / 90.0);
        let mean_vx: f32 = sim.drops.iter().map(|d| d.vel.x).sum::<f32>() / 12.0;
        assert!(mean_vx > 0.5, "{mean_vx}");
        run(&mut sim, 1.0);
        // From 1 m up they're all down within a second, and each left a splat on the floor.
        assert!(sim.drops.is_empty(), "{} still flying", sim.drops.len());
        assert_eq!(sim.splats.len(), 12);
        for s in &sim.splats {
            assert_eq!(s.pos.y, 0.0);
            assert!(s.size > 0.03 && s.size < 0.2, "{}", s.size);
            assert_eq!(s.color, RED);
        }
        // The splats fade and go.
        let fresh = sim.splats[0].opacity();
        run(&mut sim, 2.0);
        assert!(sim.splats.iter().all(|s| s.opacity() < fresh));
        run(&mut sim, 3.0);
        assert!(sim.is_empty());
    }

    #[test]
    fn the_floor_can_be_anywhere() {
        let mut sim = GelSim::new(16, 16);
        sim.floor_y = -0.5;
        sim.burst(Vector3::new(0.0, 0.5, 0.0), Vector3::LEFT, Vector3::UP, RED, 4, 1.0);
        run(&mut sim, 1.5);
        assert_eq!(sim.splats.len(), 4);
        assert!(sim.splats.iter().all(|s| s.pos.y == -0.5));
    }

    #[test]
    fn droplets_off_the_floor_area_fall_through() {
        let mut sim = GelSim::new(64, 64);
        // A floor only on the far side of x = 5: nothing lands.
        sim.floor_area = Some([5.0, 6.0, -10.0, 10.0]);
        sim.burst(Vector3::new(0.0, 1.0, 0.0), Vector3::RIGHT, Vector3::UP, [1.0, 0.0, 0.0], 12, 1.0);
        run(&mut sim, 3.0);
        assert!(sim.splats.is_empty());
        assert!(sim.drops.is_empty(), "they still go away");
    }

    #[test]
    fn sparks_fly_slow_down_and_leave_nothing() {
        let mut sim = GelSim::new(64, 64);
        sim.sparks(Vector3::new(0.0, 0.2, 0.0), [2.0; 3], 30);
        assert_eq!(sim.drops.len(), 30);
        let fast = sim.drops.iter().map(|d| d.vel.length()).fold(0.0, f32::max);
        assert!(fast >= 2.5);
        run(&mut sim, 0.2);
        let later = sim.drops.iter().map(|d| d.vel.length()).fold(0.0, f32::max);
        assert!(later < fast * 0.6, "{later} vs {fast}");
        run(&mut sim, 1.0);
        assert!(sim.is_empty(), "sparks don't splat");
    }

    #[test]
    fn sparks_bounce_off_the_floor() {
        let mut sim = GelSim::new(64, 64);
        sim.cut_sparks(Vector3::new(0.0, 0.3, 0.0), Vector3::new(0.0, -6.0, 0.0), Vector3::RIGHT, [2.0; 3], 20, 1.0, 0.5);
        // 20 sparks and a fifth as many embers.
        assert_eq!(sim.drops.len(), 24);
        for _ in 0..40 {
            sim.step(0.01);
            for d in &sim.drops {
                assert!(d.pos.y >= -0.001, "a spark sank into the floor: {d:?}");
            }
        }
        assert!(sim.splats.is_empty());
    }

    #[test]
    fn pools_stay_bounded() {
        let mut sim = GelSim::new(10, 5);
        sim.burst(Vector3::new(0.0, 0.3, 0.0), Vector3::RIGHT, Vector3::UP, RED, 25, 1.0);
        assert_eq!(sim.drops.len(), 10);
        sim.sparks(Vector3::ZERO, RED, 5);
        assert_eq!(sim.drops.len(), 10);
        run(&mut sim, 1.0);
        assert_eq!(sim.splats.len(), 5);
        // Newer splats replace the oldest.
        sim.burst(Vector3::new(0.0, 0.3, 0.0), Vector3::RIGHT, Vector3::UP, [0.0, 1.0, 0.0], 3, 1.0);
        run(&mut sim, 1.0);
        assert_eq!(sim.splats.len(), 5);
        assert_eq!(sim.splats.iter().filter(|s| s.color[1] == 1.0).count(), 3);
        assert!(sim.drops.capacity() <= 10 && sim.splats.capacity() <= 5, "no growth");
    }

    #[test]
    fn calm_bursts_are_slower_and_paused_time_stands_still() {
        let mut a = GelSim::new(32, 32);
        let mut b = GelSim::new(32, 32);
        a.burst(Vector3::UP, Vector3::RIGHT, Vector3::UP, RED, 8, 1.0);
        b.burst(Vector3::UP, Vector3::RIGHT, Vector3::UP, RED, 8, 0.5);
        let speed = |s: &GelSim| s.drops.iter().map(|d| d.vel.length()).sum::<f32>();
        assert!((speed(&b) - speed(&a) * 0.5).abs() < 1e-3);
        let before = a.drops.clone();
        a.step(0.0);
        assert_eq!(a.drops, before);
    }
}
