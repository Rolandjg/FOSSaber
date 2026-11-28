//! One hand of the player: places its saber from whichever tracking source is live.
//!
//! - **Hand tracking** (no controllers needed): the grip pose is built from the tracked
//!   hand joints (see [`hand_grip`](crate::xr::hand_grip)) and smoothed with a One Euro
//!   filter. Works with any runtime exposing `XR_EXT_hand_tracking`: Quest standalone,
//!   WiVRn/Monado on Linux, Quest Link/SteamVR on Windows.
//! - **Controller**: the controller's grip pose, as-is.
//!
//! Hands win when both report data, because a runtime only tracks bare hands when the
//! controllers are put down. Place as a direct child of `XROrigin3D` with a `Saber` child.
//!
//! Bare hands are drawn as a translucent hand. While a menu is open ([`SaberHand::set_menu_mode`])
//! a tracked hand hides its saber and offers a **pinch ray** instead ([`SaberHand::menu_ray`]):
//! a ray from an estimated shoulder through the hand, clicked by pinching thumb and index.

use godot::classes::multi_mesh::TransformFormat;
use godot::classes::xr_hand_tracker::{HandJoint, HandJointFlags, HandTrackingSource};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{
    CylinderMesh, INode3D, Mesh, MultiMesh, MultiMeshInstance3D, Node3D, ShaderMaterial, SphereMesh, XrController3D,
    XrHandTracker, XrServer,
};
use godot::obj::{EngineBitfield, EngineEnum};
use godot::prelude::*;

use crate::saber::Saber;
use crate::xr::hand_grip::{HandJoints, grip_from_joints};
use crate::xr::one_euro::{OneEuro, OneEuroParams, PoseFilter};
use crate::xr::pinch::{Pinch, aim_ray};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Which tracking source currently drives a hand.
pub enum PoseSource {
    #[default]
    None,
    Controller,
    Hand,
}

impl PoseSource {
    /// Short name for logs and debug UI.
    pub fn label(self) -> &'static str {
        match self {
            PoseSource::None => "—",
            PoseSource::Controller => "controller",
            PoseSource::Hand => "hand",
        }
    }
}

/// Hand-tracked grip smoothing (position, then rotation).
const POS_FILTER: OneEuroParams = OneEuroParams { min_cutoff: 1.2, beta: 2.0, d_cutoff: 1.0 };
const ROT_FILTER: OneEuroParams = OneEuroParams { min_cutoff: 1.0, beta: 1.2, d_cutoff: 1.0 };
/// The menu ray: steady when the hand is still, quick when it sweeps.
const RAY_FILTER: OneEuroParams = OneEuroParams { min_cutoff: 1.5, beta: 4.0, d_cutoff: 1.0 };
const JOINT_COUNT: i32 = 26; // HandJoint::MAX
/// Bones drawn between joints (Godot `HandJoint` order): each finger's chain, the thumb, and
/// the palm's outline.
const BONES: [(i32, i32); 26] = [
    // Thumb: wrist → metacarpal → proximal → distal → tip.
    (1, 2), (2, 3), (3, 4), (4, 5),
    // Index, middle, ring, little: metacarpal → proximal → intermediate → distal → tip.
    (7, 8), (8, 9), (9, 10),
    (12, 13), (13, 14), (14, 15),
    (17, 18), (18, 19), (19, 20),
    (22, 23), (23, 24), (24, 25),
    // Palm: wrist to the knuckles, and across the knuckles.
    (1, 7), (1, 22), (2, 7), (7, 12), (12, 17), (17, 22),
    (1, 12), (1, 17), (3, 7), (6, 7),
];
const THUMB_TIP: i32 = 5;
const INDEX_TIP: i32 = 10;

#[derive(GodotClass)]
#[class(base = Node3D, init)]
/// One hand: drives its pose, the saber's visibility, the hand mesh and the menu pinch ray.
pub struct SaberHand {
    /// The XRController3D for this side (haptics + controller pose).
    #[export]
    controller: Option<Gd<XrController3D>>,
    #[export]
    is_right: bool,
    /// Hand tracking: lean the blade this many degrees from "straight out of the fist"
    /// towards the fingertips.
    #[export]
    #[init(val = 15.0)]
    hand_blade_tilt_deg: f32,
    /// Draw small spheres on the tracked hand joints.
    #[export]
    #[init(val = true)]
    show_hand_joints: bool,
    /// When true, the pose is driven by someone else (desktop mode).
    #[var]
    pub(crate) manual: bool,
    /// Scales every buzz (settings).
    #[init(val = 1.0)]
    haptics: f32,
    source: PoseSource,
    #[init(val = PoseFilter::new(POS_FILTER, ROT_FILTER))]
    filter: PoseFilter,
    saber: Option<Gd<Saber>>,
    joints_viz: Option<Gd<MultiMeshInstance3D>>,
    bones_viz: Option<Gd<MultiMeshInstance3D>>,
    /// A menu is open: a tracked hand points and pinches instead of holding a saber.
    menu_mode: bool,
    pinch: Pinch,
    ray: Option<MenuRay>,
    #[init(val = OneEuro::new(RAY_FILTER))]
    ray_origin_filter: OneEuro<3>,
    #[init(val = OneEuro::new(RAY_FILTER))]
    ray_dir_filter: OneEuro<3>,
    /// Pinch highlight colour (the saber's).
    #[init(val = Color::WHITE)]
    accent: Color,
    base: Base<Node3D>,
}

/// Where a hand points in a menu, in world space.
#[derive(Clone, Copy, Debug)]
pub struct MenuRay {
    pub origin: Vector3,
    pub dir: Vector3,
    pub pinching: bool,
}

#[godot_api]
impl INode3D for SaberHand {
    /// Finds the `Saber` child and builds the (hidden) hand joint/bone meshes.
    fn ready(&mut self) {
        self.saber = self.base().try_get_node_as::<Saber>("Saber");
        self.build_joint_viz();
    }

    /// Each frame: pick a pose source, place the hand, swap saber/pinch ray in menus, update the hand mesh.
    fn process(&mut self, delta: f64) {
        if self.manual {
            return;
        }
        let hand = self.hand_tracker();
        let hand_pose = hand.as_ref().and_then(|h| self.grip_from_tracker(h));

        let (source, pose) = if let Some(p) = hand_pose {
            (PoseSource::Hand, self.filter.filter(p, delta as f32))
        } else if let Some(c) = self.controller.as_ref().filter(|c| c.get_has_tracking_data()) {
            (PoseSource::Controller, c.get_transform())
        } else {
            (PoseSource::None, self.base().get_transform())
        };

        if source != PoseSource::Hand {
            self.filter.reset();
        }
        if source != self.source {
            godot_print!(
                "[SaberHand] {} hand: {} -> {}",
                if self.is_right { "right" } else { "left" },
                self.source.label(),
                source.label()
            );
            self.source = source;
            if let Some(s) = self.saber.as_mut() {
                s.bind_mut().reset_trail();
            }
        }

        let mut base = self.base_mut();
        base.set_visible(source != PoseSource::None);
        base.set_transform(pose);
        drop(base);

        // In menus a bare hand points and pinches; the saber comes back for the song.
        let pointing = self.menu_mode && source == PoseSource::Hand;
        if let Some(s) = self.saber.as_mut() {
            if s.is_visible() == pointing {
                s.set_visible(!pointing);
                s.bind_mut().reset_trail();
            }
        }
        self.ray = match (pointing, hand.as_ref()) {
            (true, Some(h)) => self.compute_menu_ray(h, delta as f32),
            _ => None,
        };
        if self.ray.is_none() {
            self.pinch = Pinch::default();
            self.ray_origin_filter.reset();
            self.ray_dir_filter.reset();
        }

        let show_hand = self.show_hand_joints && source == PoseSource::Hand;
        if show_hand {
            if let Some(h) = hand.as_ref() {
                self.update_hand_viz(h);
            }
        }
        for viz in [self.joints_viz.as_mut(), self.bones_viz.as_mut()].into_iter().flatten() {
            viz.set_visible(show_hand);
        }
    }
}

#[godot_api]
impl SaberHand {
    /// Buzz the controller (no-op when playing with bare hands).
    #[func]
    pub fn pulse(&mut self, amplitude: f64, duration_sec: f64) {
        let amplitude = amplitude * self.haptics as f64;
        if self.source != PoseSource::Controller || amplitude <= 0.0 {
            return;
        }
        if let Some(c) = self.controller.as_mut() {
            c.trigger_haptic_pulse("haptic", 0.0, amplitude.min(1.0), duration_sec, 0.0);
        }
    }

    #[func]
    /// Current pose source as a label, for GDScript/debug UI.
    pub fn get_source_label(&self) -> GString {
        GString::from(self.source.label())
    }
}

impl SaberHand {
    pub fn source(&self) -> PoseSource {
        self.source
    }

    pub fn saber(&self) -> Option<Gd<Saber>> {
        self.saber.clone()
    }

    /// Menus are open (bare hands point and pinch, sabers hide) or not.
    pub fn set_menu_mode(&mut self, on: bool) {
        self.menu_mode = on;
    }

    /// The pinch ray, while a tracked hand is pointing in a menu.
    pub fn menu_ray(&self) -> Option<MenuRay> {
        self.ray
    }

    /// Tint for the pinching fingertips.
    pub fn set_accent(&mut self, c: Color) {
        self.accent = c;
    }

    /// Haptics strength, 0..1.
    pub fn set_haptics(&mut self, strength: f32) {
        self.haptics = strength.clamp(0.0, 1.0);
    }

    /// Place the saber relative to the grip: `forward`/`up` in metres, `pitch` tips the blade up
    /// and `yaw` turns it outwards (mirrored for the left hand), in degrees.
    pub fn set_saber_offset(&mut self, forward: f32, up: f32, pitch_deg: f32, yaw_deg: f32) {
        let yaw = if self.is_right { -yaw_deg } else { yaw_deg };
        let euler = Vector3::new(pitch_deg.to_radians(), yaw.to_radians(), 0.0);
        let basis = Basis::from_euler(EulerOrder::YXZ, euler);
        let xf = Transform3D::new(basis, Vector3::new(0.0, up, -forward));
        if let Some(s) = self.saber.as_mut() {
            s.set_transform(xf);
            s.bind_mut().reset_trail();
        }
    }

    /// This side's hand tracker, if it has real (not controller-emulated) tracking data.
    fn hand_tracker(&self) -> Option<Gd<XrHandTracker>> {
        let name = if self.is_right { "/user/hand_tracker/right" } else { "/user/hand_tracker/left" };
        XrServer::singleton()
            .get_tracker(name)
            .and_then(|t| t.try_cast::<XrHandTracker>().ok())
            // Controller-derived hand data would fight the real controller pose.
            .filter(|h| {
                let tracking = h.get_has_tracking_data();
                tracking && h.get_hand_tracking_source() != HandTrackingSource::CONTROLLER
            })
    }

    /// Grip pose from the tracker's joints (in XROrigin3D space); `None` if a needed joint is invalid.
    fn grip_from_tracker(&self, h: &Gd<XrHandTracker>) -> Option<Transform3D> {
        let pos = |j: HandJoint| {
            h.get_hand_joint_flags(j)
                .is_set(HandJointFlags::POSITION_VALID)
                .then(|| h.get_hand_joint_transform(j).origin)
        };
        let joints = HandJoints {
            palm: pos(HandJoint::PALM)?,
            wrist: pos(HandJoint::WRIST)?,
            index_knuckle: pos(HandJoint::INDEX_FINGER_PHALANX_PROXIMAL)?,
            pinky_knuckle: pos(HandJoint::PINKY_FINGER_PHALANX_PROXIMAL)?,
        };
        grip_from_joints(&joints, self.is_right, self.hand_blade_tilt_deg.to_radians())
    }

    /// Joint positions in world space, `None` for joints the runtime isn't sure of.
    fn world_joints(&self, h: &Gd<XrHandTracker>) -> [Option<Vector3>; JOINT_COUNT as usize] {
        // Joint transforms are relative to the XROrigin3D (our parent).
        let origin = self
            .base()
            .get_parent_node_3d()
            .map(|p| p.get_global_transform())
            .unwrap_or(Transform3D::IDENTITY);
        std::array::from_fn(|i| {
            let j = HandJoint::from_ord(i as i32);
            h.get_hand_joint_flags(j)
                .is_set(HandJointFlags::POSITION_VALID)
                .then(|| origin * h.get_hand_joint_transform(j).origin)
        })
    }

    /// Updates the pinch state and returns the filtered pointing ray; `None` when the palm faces the head.
    fn compute_menu_ray(&mut self, h: &Gd<XrHandTracker>, dt: f32) -> Option<MenuRay> {
        let joints = self.world_joints(h);
        let head = self.base().get_viewport()?.get_camera_3d()?.get_global_transform();
        let j = |i: i32| joints[i as usize];
        let (thumb_tip, index_tip) = (j(THUMB_TIP)?, j(INDEX_TIP)?);
        let pinching = self.pinch.update(thumb_tip.distance_to(index_tip));
        let (origin, dir) = aim_ray(
            head,
            self.is_right,
            j(HandJoint::INDEX_FINGER_PHALANX_PROXIMAL.ord())?,
            j(HandJoint::THUMB_METACARPAL.ord())?,
        )?;
        // Palm turned towards the face: that's the system gesture, not pointing.
        let palm = self.base().get_global_transform().basis.col_b(); // out of the back of the hand
        let to_head = (head.origin - origin).try_normalized()?;
        // Back of the hand facing away from the head by more than ~57 degrees.
        if palm.dot(to_head) < -0.55 {
            return None;
        }
        let o = self.ray_origin_filter.filter([origin.x, origin.y, origin.z], dt);
        let d = self.ray_dir_filter.filter([dir.x, dir.y, dir.z], dt);
        let dir = Vector3::new(d[0], d[1], d[2]).try_normalized()?;
        Some(MenuRay { origin: Vector3::new(o[0], o[1], o[2]), dir, pinching })
    }

    /// Creates the joint-sphere and bone-cylinder multimeshes (unit size, scaled per instance).
    fn build_joint_viz(&mut self) {
        let mut mat = crate::mesh_build::shader_material("hand.gdshader");
        mat.set_render_priority(1);
        let mut sphere = SphereMesh::new_gd();
        sphere.set_radius(0.5);
        sphere.set_height(1.0);
        sphere.set_radial_segments(10);
        sphere.set_rings(5);
        let mut cylinder = CylinderMesh::new_gd();
        cylinder.set_top_radius(0.5);
        cylinder.set_bottom_radius(0.5);
        cylinder.set_height(1.0);
        cylinder.set_radial_segments(8);
        cylinder.set_rings(1);
        cylinder.set_cap_top(false);
        cylinder.set_cap_bottom(false);
        self.joints_viz = Some(self.multimesh(&sphere.upcast(), JOINT_COUNT, &mat));
        self.bones_viz = Some(self.multimesh(&cylinder.upcast(), BONES.len() as i32, &mat));
    }

    /// Adds a hidden, top-level multimesh child with `count` white instances.
    fn multimesh(&mut self, mesh: &Gd<Mesh>, count: i32, mat: &Gd<ShaderMaterial>) -> Gd<MultiMeshInstance3D> {
        let mut mm = MultiMesh::new_gd();
        mm.set_transform_format(TransformFormat::TRANSFORM_3D);
        mm.set_use_colors(true);
        mm.set_mesh(mesh);
        mm.set_instance_count(count);
        for i in 0..count {
            mm.set_instance_color(i, Color::WHITE);
        }
        let mut viz = MultiMeshInstance3D::new_alloc();
        viz.set_multimesh(&mm);
        viz.set_material_override(mat);
        viz.set_as_top_level(true); // instance transforms are in world space
        viz.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        viz.set_visible(false);
        self.base_mut().add_child(&viz);
        viz
    }

    /// Moves the joint spheres and bones onto the tracked hand; tints the tips while pinching.
    fn update_hand_viz(&mut self, h: &Gd<XrHandTracker>) {
        let joints = self.world_joints(h);
        let radius = |i: i32| (h.get_hand_joint_radius(HandJoint::from_ord(i))).clamp(0.004, 0.02);
        let pinching = self.ray.is_some_and(|r| r.pinching);
        // Pinching tips: mostly accent colour, pushed over 1.0 so they glow.
        let hot = Color::WHITE.lerp(self.accent, 0.8) * 1.6;
        if let Some(mut viz) = self.joints_viz.clone() {
            viz.set_global_transform(Transform3D::IDENTITY);
            if let Some(mut mm) = viz.get_multimesh() {
                for i in 0..JOINT_COUNT {
                    // Metacarpals and the palm joint sit inside the palm; leave them out.
                    let shown = !matches!(i, 0 | 6 | 11 | 16 | 21);
                    // Hidden joints get a zero-scale transform.
                    let xf = match joints[i as usize].filter(|_| shown) {
                        Some(p) => Transform3D::new(Basis::from_scale(Vector3::splat(radius(i) * 2.0)), p),
                        None => Transform3D::new(Basis::from_scale(Vector3::ZERO), Vector3::ZERO),
                    };
                    mm.set_instance_transform(i, xf);
                    let tip = i == THUMB_TIP || i == INDEX_TIP;
                    mm.set_instance_color(i, if tip && pinching { hot } else { Color::WHITE });
                }
            }
        }
        if let Some(mut viz) = self.bones_viz.clone() {
            viz.set_global_transform(Transform3D::IDENTITY);
            if let Some(mut mm) = viz.get_multimesh() {
                for (k, &(a, b)) in BONES.iter().enumerate() {
                    let xf = match (joints[a as usize], joints[b as usize]) {
                        (Some(pa), Some(pb)) => bone_transform(pa, pb, radius(b) * 1.6),
                        _ => None,
                    };
                    let hidden = Transform3D::new(Basis::from_scale(Vector3::ZERO), Vector3::ZERO);
                    mm.set_instance_transform(k as i32, xf.unwrap_or(hidden));
                }
            }
        }
    }
}

/// A unit cylinder (Y axis, radius 0.5) stretched from `a` to `b`, `width` thick.
fn bone_transform(a: Vector3, b: Vector3, width: f32) -> Option<Transform3D> {
    let axis = b - a;
    let len = axis.length();
    let y = axis.try_normalized()?;
    let helper = if y.y.abs() < 0.9 { Vector3::UP } else { Vector3::RIGHT };
    let x = helper.cross(y).normalized();
    let z = x.cross(y);
    let basis = Basis::from_cols(x * width, y * len, z * width);
    Some(Transform3D::new(basis, (a + b) * 0.5))
}
