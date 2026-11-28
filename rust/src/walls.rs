//! Walls on screen. Pooled box meshes with the translucent glass wall shader,
//! tinted by the saber colour on each wall's side
//! (`res://assets/shaders/wall.gdshader`), placed every frame from the song clock.
//!
//! Walls carry no state of their own: which ones are on screen, and whether the head or a blade
//! is inside one, follows from the time. The [`NoteField`](crate::note_field::NoteField) turns
//! "the head went in" into a combo break and "the head is in" into an energy drain.

use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{BoxMesh, MeshInstance3D, Node3D, Shader, ShaderMaterial};
use godot::prelude::*;

use crate::gameplay::geom::segment_hits_box;
use crate::gameplay::grid::HIT_Z;
use crate::gameplay::wall::{WallBox, DESPAWN_Z};

/// Wall shader path.
const SHADER: &str = "res://assets/shaders/wall.gdshader";
/// Normal translucent fill of the glass.
const FILL: f32 = 0.065;
/// Fill while the head is inside a wall, so the player sees why the energy drops.
const ALARM_FILL: f32 = 0.22;
/// Walls whose centre is within this of the middle (m) take the blend of both saber colours.
const CENTRE_X: f32 = 0.2;

/// All walls of the loaded map plus the pooled nodes that draw the visible ones.
pub struct WallField {
    /// Sorted by start time.
    walls: Vec<WallBox>,
    /// Longest time any wall stays on screen, to bound the search for visible ones.
    longest: f64,
    /// Node pool; grows to the most walls ever visible at once.
    nodes: Vec<Gd<MeshInstance3D>>,
    /// How many nodes were shown last frame.
    shown: usize,
    mesh: Gd<BoxMesh>,
    /// [left side, right side, centred]: walls take the colour of the saber on their side.
    mats: [Gd<ShaderMaterial>; 3],
    /// Head-in-wall warning, 0..1, as last uploaded to the materials.
    alarm_level: f32,
}

impl WallField {
    /// Builds the three side materials (left, right, centre) with default saber colours.
    pub fn new() -> Self {
        let mut mesh = BoxMesh::new_gd();
        mesh.set_size(Vector3::ONE);
        let shader = match try_load::<Shader>(SHADER) {
            Ok(s) => Some(s),
            Err(e) => {
                godot_error!("[Walls] {SHADER}: {e}");
                None
            }
        };
        let noise = crate::mesh_build::texture("noise.png");
        let mats = std::array::from_fn(|_| {
            let mut mat = ShaderMaterial::new_gd();
            if let Some(shader) = shader.as_ref() {
                mat.set_shader(shader);
            }
            mat.set_shader_parameter("fill", &FILL.to_variant());
            mat.set_shader_parameter("alarm", &0.0f32.to_variant());
            if let Some(noise) = noise.as_ref() {
                mat.set_shader_parameter("noise_tex", &noise.to_variant());
            }
            mat
        });
        let mut me = Self {
            walls: Vec::new(),
            longest: 0.0,
            nodes: Vec::new(),
            shown: 0,
            mesh,
            mats,
            alarm_level: 0.0,
        };
        me.set_colors([Color::from_rgb(1.0, 0.15, 0.25), Color::from_rgb(0.15, 0.45, 1.0)]);
        me
    }

    /// Replaces the map's walls; sorts them and works out the longest on-screen time.
    pub fn load(&mut self, mut walls: Vec<WallBox>) {
        // By appearing time, which the searches below rely on (with NJS changes it can differ
        // from the start order).
        walls.sort_by(|a, b| a.appear_time().total_cmp(&b.appear_time()));
        // On screen from appearing until the end has flown from the hit line to despawn.
        let on_screen = |w: &WallBox| {
            let fly_out = ((DESPAWN_Z - HIT_Z) / w.njs.max(0.1)) as f64;
            (w.end - w.appear_time()) + fly_out
        };
        self.longest = walls.iter().map(on_screen).fold(0.0, f64::max);
        self.walls = walls;
    }

    /// Number of walls in the loaded map.
    pub fn len(&self) -> usize {
        self.walls.len()
    }

    /// One of the (identical-shader) wall materials, for pipeline warm-up.
    pub fn material(&self) -> Gd<ShaderMaterial> {
        self.mats[0].clone()
    }

    /// When the first wall appears.
    pub fn first_spawn(&self) -> Option<f64> {
        self.walls.iter().map(WallBox::appear_time).reduce(f64::min)
    }

    /// Walls on screen at song time `t`.
    pub fn visible(&self, t: f64) -> impl Iterator<Item = &WallBox> {
        visible_in(&self.walls, self.longest, t)
    }

    /// Place the visible walls (field space, under `parent`) and hide the rest.
    pub fn update(&mut self, parent: &mut Gd<Node3D>, t: f64) {
        let count = self.visible(t).count();
        // Grow the pool if this frame needs more nodes than ever before.
        while self.nodes.len() < count {
            let mut node = MeshInstance3D::new_alloc();
            node.set_mesh(&self.mesh);
            node.set_cast_shadows_setting(ShadowCastingSetting::OFF);
            node.set_visible(false);
            parent.add_child(&node);
            self.nodes.push(node);
        }
        for (node, w) in self.nodes.iter_mut().zip(visible_in(&self.walls, self.longest, t)) {
            let (centre, size) = w.bounds(t);
            // Index into `mats`: 0 left, 1 right, 2 centred.
            let side = if centre.x < -CENTRE_X {
                0
            } else if centre.x > CENTRE_X {
                1
            } else {
                2
            };
            node.set_material_override(&self.mats[side]);
            node.set_transform(Transform3D::new(Basis::from_scale(size), centre + w.fly_offset(t)));
            node.set_visible(true);
        }
        // Hide nodes that were shown last frame but aren't needed now.
        for node in &mut self.nodes[count..self.shown.max(count)] {
            node.set_visible(false);
        }
        self.shown = count;
    }

    /// Hides all walls and turns the alarm off.
    pub fn clear(&mut self) {
        for node in &mut self.nodes[..self.shown] {
            node.set_visible(false);
        }
        self.shown = 0;
        self.set_alarm(false);
    }

    /// Is a head sphere (`head`, `radius`) inside any wall at time `t`?
    pub fn head_inside(&self, head: Vector3, radius: f32, t: f64) -> bool {
        self.visible(t).any(|w| w.contains(head, radius, t))
    }

    /// Will a head at `head` be inside any wall at some moment in [`t0`, `t1`]?
    pub fn covers_during(&self, head: Vector3, radius: f32, t0: f64, t1: f64) -> bool {
        // Skip walls that are gone before `t0`, stop at ones that appear after `t1`.
        let from = self.walls.partition_point(|w| w.appear_time() < t0 - self.longest);
        self.walls[from..]
            .iter()
            .take_while(|w| w.appear_time() <= t1)
            .any(|w| w.covers_during(head.x, head.y, head.z, radius, t0, t1))
    }

    /// Does the blade segment `base`..`tip` cut through any wall at time `t`?
    pub fn blade_inside(&self, base: Vector3, tip: Vector3, t: f64) -> bool {
        self.visible(t).any(|w| {
            let (c, size) = w.bounds(t);
            // Test in the box's own frame (centred on the origin).
            segment_hits_box(base - c, tip - c, size * 0.5).is_some()
        })
    }

    /// [left, right] saber colours: left-side walls glow in the left colour, right-side in the
    /// right, and walls across the middle in a blend of the two.
    pub fn set_colors(&mut self, colors: [Color; 2]) {
        let mid = colors[0].lerp(colors[1], 0.5);
        for (mat, c) in self.mats.iter_mut().zip([colors[0], colors[1], mid]) {
            mat.set_shader_parameter("color", &c.to_variant());
        }
    }

    /// Snaps the alarm fully on or off (no ramp).
    pub fn set_alarm(&mut self, on: bool) {
        let target = if on { 1.0 } else { 0.0 };
        if (target - self.alarm_level).abs() > 1e-4 {
            self.alarm_level = target;
            self.upload_alarm();
        }
    }

    /// Smoothly ramp the wall warning glow in when the head enters a wall and back down when clear.
    pub fn step_alarm(&mut self, inside: bool, dt: f32) {
        let target = if inside { 1.0 } else { 0.0 };
        // Per-second rates: fast in, slower out. Snap once within 0.004 so it settles.
        let rate = if inside { 14.0 } else { 6.0 };
        let next = self.alarm_level + (target - self.alarm_level) * (rate * dt).min(1.0);
        let next = if (next - target).abs() < 0.004 { target } else { next };
        if (next - self.alarm_level).abs() > 1e-4 {
            self.alarm_level = next;
            self.upload_alarm();
        }
    }

    /// Pushes the current alarm level (and the matching fill) to all three materials.
    fn upload_alarm(&mut self) {
        let fill = FILL + (ALARM_FILL - FILL) * self.alarm_level;
        for mat in self.mats.iter_mut() {
            mat.set_shader_parameter("fill", &fill.to_variant());
            mat.set_shader_parameter("alarm", &self.alarm_level.to_variant());
        }
    }
}

/// Walls visible at `t` from a start-sorted list; `longest` bounds how far back to look.
fn visible_in(walls: &[WallBox], longest: f64, t: f64) -> impl Iterator<Item = &WallBox> {
    let from = walls.partition_point(|w| w.appear_time() < t - longest);
    walls[from..]
        .iter()
        .take_while(move |w| w.appear_time() <= t)
        .filter(move |w| w.is_visible(t))
}
