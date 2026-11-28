//! A flat VR panel: a 2D `Control` tree drawn into a supersampled, 4× MSAA `SubViewport` and
//! shown on a quad (or OpenXR quad composition layer) in the world. Pointers hit-test the quad
//! and push mouse events into the viewport, so ordinary Godot buttons work with lasers, pokes
//! and the desktop mouse alike.
//!
//! The viewport only renders while the panel is visible, so hidden menus cost nothing during play.
//!
//! In XR panels are shown on OpenXR **quad composition layers** ([`VrPanel::use_xr_layer`]): the
//! headset's compositor samples the supersampled panel texture straight onto the display so text
//! and glowing borders stay razor sharp without eye-buffer resampling. A layer is never hidden
//! once it has shown: hiding makes Godot destroy its swapchain while the GPU may still be drawing
//! into it (GPU page faults, a seconds-long freeze, and sometimes a crashed compositor on Quest 2),
//! so a hidden panel's layer is shrunk to a speck far below the floor instead. Surrounding the panel is
//! an analytically anti-aliased glowing border halo (`panel_halo.gdshader`) with no jagged 3D
//! bezel bars or opaque metal backing.

use godot::classes::base_material_3d::{ShadingMode, TextureFilter, Transparency};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::sub_viewport::UpdateMode;
use godot::classes::viewport::Msaa;
use godot::classes::{
    Button, Control, InputEventMouseButton, InputEventMouseMotion, MeshInstance3D, Node3D, OpenXrCompositionLayerQuad, QuadMesh,
    ShaderMaterial, StandardMaterial3D, SubViewport,
};
use godot::global::{MouseButton, MouseButtonMask};
use godot::prelude::*;

use super::pop::Pops;
use super::widgets;
use crate::mesh_build::shader_material;

/// Off the panel: where the "mouse" goes when no pointer is on it.
const OUTSIDE: Vector2 = Vector2::new(-1000.0, -1000.0);
/// Supersample UI SubViewports by 1.5× over logical pixels for crisp text and borders in VR.
const UI_SUPERSAMPLE: f32 = 1.5;
/// A hidden panel's composition layer: this size (m), this far below the origin (m).
const PARKED_SIZE: Vector2 = Vector2::new(0.001, 0.001);
const PARKED_DEPTH: f32 = 500.0;

pub struct VrPanel {
    pub root: Gd<Node3D>,
    viewport: Gd<SubViewport>,
    /// Full-size root of the 2D content (in logical `px` coordinates).
    pub content: Gd<Control>,
    px: Vector2,
    size_m: Vector2,
    mouse: Vector2,
    down: bool,
    /// The textured quad (hidden while a composition layer shows the panel).
    mesh: Gd<MeshInstance3D>,
    layer: Option<Gd<OpenXrCompositionLayerQuad>>,
    /// The layer is shrunk and moved out of sight (the panel is hidden) rather than hidden.
    parked: bool,
    /// Smooth anti-aliased outer glowing border & subtle ambient halo.
    halo_mat: Gd<ShaderMaterial>,
    /// Hover transition tracker for hover audio and keyboard melodies.
    pops: Pops,
}

impl VrPanel {
    /// A hidden panel `width_m` wide under `parent`, laid out in logical `px` pixels and
    /// rasterized at `UI_SUPERSAMPLE`× with 4× 2D MSAA.
    pub fn new(parent: &mut Gd<Node3D>, name: &str, px: Vector2i, width_m: f32) -> Self {
        let mut root = Node3D::new_alloc();
        root.set_name(name);
        parent.add_child(&root);

        let phys_px = Vector2i::new(
            (px.x as f32 * UI_SUPERSAMPLE).round() as i32,
            (px.y as f32 * UI_SUPERSAMPLE).round() as i32,
        );
        let mut viewport = SubViewport::new_alloc();
        viewport.set_size(phys_px);
        viewport.set_size_2d_override(px);
        viewport.set_size_2d_override_stretch(true);
        viewport.set_oversampling_override(UI_SUPERSAMPLE);
        viewport.set_msaa_2d(Msaa::MSAA_4X);
        viewport.set_transparent_background(true);
        viewport.set_disable_3d(true);
        viewport.set_embedding_subwindows(true);
        viewport.set_snap_2d_transforms_to_pixel(true);
        viewport.set_update_mode(UpdateMode::DISABLED);
        root.add_child(&viewport);

        let mut content = Control::new_alloc();
        content.set_theme(&widgets::theme());
        viewport.add_child(&content);
        content.set_position(Vector2::ZERO);
        content.set_size(Vector2::new(px.x as f32, px.y as f32));

        let size_m = Vector2::new(width_m, width_m * px.y as f32 / px.x as f32);
        let mut quad = QuadMesh::new_gd();
        quad.set_size(size_m);
        let mut mat = StandardMaterial3D::new_gd();
        mat.set_shading_mode(ShadingMode::UNSHADED);
        mat.set_transparency(Transparency::ALPHA);
        mat.set_texture_filter(TextureFilter::LINEAR_WITH_MIPMAPS_ANISOTROPIC);
        if let Some(tex) = viewport.get_texture() {
            mat.set_texture(godot::classes::base_material_3d::TextureParam::ALBEDO, &tex);
        }
        let mut mesh = MeshInstance3D::new_alloc();
        mesh.set_mesh(&quad);
        mesh.set_material_override(&mat);
        mesh.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        root.add_child(&mesh);
        let halo_mat = add_glow_frame(&mut root, size_m, Vector2::new(px.x as f32, px.y as f32));
        let pops = Pops::new(&mut root, Vector2::new(px.x as f32, px.y as f32), size_m);

        root.set_visible(false);
        Self {
            root,
            viewport,
            content,
            px: Vector2::new(px.x as f32, px.y as f32),
            size_m,
            mouse: OUTSIDE,
            down: false,
            mesh,
            layer: None,
            parked: false,
            halo_mat,
            pops,
        }
    }

    /// Subtle saber-scheme tint for the panel's outer ambient glow (keeping the border mostly clean white).
    pub fn set_accent_colors(&mut self, left: Color, right: Color) {
        self.halo_mat.set_shader_parameter("color_left", &left.to_variant());
        self.halo_mat.set_shader_parameter("color_right", &right.to_variant());
    }

    /// Show this panel on a quad composition layer when the runtime supports one. `origin` must
    /// be the `XROrigin3D` (layers have to be its children). Call [`Self::sync_layer`] every frame.
    /// `under`: behind the projection layer, seen through a punched hole, so whatever is in front
    /// still occludes it; otherwise drawn over everything.
    pub fn use_xr_layer(&mut self, origin: &mut Gd<Node3D>, under: bool) {
        let mut layer = OpenXrCompositionLayerQuad::new_alloc();
        layer.set_name(&format!("{}Layer", self.root.get_name()));
        layer.set_quad_size(self.size_m);
        layer.set_alpha_blend(true);
        layer.set_sort_order(if under { -1 } else { 1 });
        layer.set_enable_hole_punch(under);
        layer.set_visible(false);
        origin.add_child(&layer);
        layer.set_layer_viewport(&self.viewport);
        self.layer = Some(layer);
    }

    /// Keep the composition layer on the panel (the origin can move when the player recentres)
    /// and pick layer or textured quad. Once shown, the layer stays visible to Godot for good:
    /// a hidden panel parks it instead (see the module docs for why).
    pub fn sync_layer(&mut self) {
        let Some(layer) = self.layer.as_mut() else { return };
        let native = layer.is_natively_supported();
        let shown = native && self.root.is_visible_in_tree();
        if shown {
            layer.set_global_transform(self.root.get_global_transform());
            if self.parked || !layer.is_visible() {
                layer.set_quad_size(self.size_m);
                layer.set_visible(true);
                self.parked = false;
            }
        } else if layer.is_visible() && !self.parked {
            // The viewport has stopped drawing, so the layer keeps its last image; too small
            // and far away to see.
            layer.set_quad_size(PARKED_SIZE);
            layer.set_transform(Transform3D::new(Basis::IDENTITY, Vector3::new(0.0, -PARKED_DEPTH, 0.0)));
            self.parked = true;
        }
        if self.mesh.is_visible() == native {
            self.mesh.set_visible(!native);
            godot_print!("[VrPanel] {}: {}", self.root.get_name(), if native { "composition layer" } else { "textured quad" });
        }
    }

    /// Each frame: track hovered button transitions. True when a new one just came under the pointer.
    pub fn update_pops(&mut self, delta: f32) -> bool {
        let hovered = if self.is_visible() && self.mouse != OUTSIDE {
            self.viewport.gui_get_hovered_control().and_then(|c| c.try_cast::<Button>().ok())
        } else {
            None
        };
        self.pops.update(delta, hovered, self.down)
    }

    /// Show or hide the panel; hiding drops hover and press state.
    pub fn set_visible(&mut self, on: bool) {
        if on == self.root.is_visible() {
            return;
        }
        if !on {
            self.leave();
            self.pops.clear();
        }
        self.root.set_visible(on);
        self.viewport.set_update_mode(if on { UpdateMode::ALWAYS } else { UpdateMode::DISABLED });
    }

    /// What the panel shows right now, at full resolution (for screenshots).
    pub fn image(&self) -> Option<Gd<godot::classes::Image>> {
        self.viewport.get_texture()?.get_image()
    }

    /// Visible, including all parents.
    pub fn is_visible(&self) -> bool {
        self.root.is_visible_in_tree()
    }

    /// Place the panel in world space.
    pub fn set_transform(&mut self, xf: Transform3D) {
        self.root.set_global_transform(xf);
    }

    /// Where a ray from `origin` along `dir` (unit, world space) meets the front of the panel:
    /// (distance, logical pixel position). `None` if it misses, comes from behind, or the panel is hidden.
    pub fn hit(&self, origin: Vector3, dir: Vector3) -> Option<(f32, Vector2)> {
        if !self.is_visible() {
            return None;
        }
        let xf = self.root.get_global_transform();
        let inv = xf.affine_inverse();
        let o = inv * origin;
        let d = inv.basis * dir;
        if let Some((t, px)) = self.pops.hit(o, d) {
            let dist = (xf * (o + d * t) - origin).length();
            return Some((dist, px));
        }
        let (_, local) = ray_plane(o, d)?;
        let half = self.size_m * 0.5;
        if local.x.abs() > half.x || local.y.abs() > half.y {
            return None;
        }
        let dist = (xf * Vector3::new(local.x, local.y, 0.0) - origin).length();
        let px = Vector2::new((local.x / self.size_m.x + 0.5) * self.px.x, (0.5 - local.y / self.size_m.y) * self.px.y);
        Some((dist, px))
    }

    /// Move the pointer to `px` (logical panel coordinates).
    pub fn hover(&mut self, px: Vector2) {
        if px == self.mouse {
            return;
        }
        let mut ev = InputEventMouseMotion::new_gd();
        ev.set_position(px);
        ev.set_global_position(px);
        if self.mouse != OUTSIDE {
            ev.set_relative(px - self.mouse);
        }
        if self.down {
            ev.set_button_mask(MouseButtonMask::LEFT);
        }
        self.mouse = px;
        self.viewport.push_input_ex(&ev).in_local_coords(true).done();
    }

    /// Pointer pressed at `px`: hover there, then send a left-button down once.
    pub fn press(&mut self, px: Vector2) {
        self.hover(px);
        if !self.down {
            self.down = true;
            self.button(true);
        }
    }

    /// Pointer released at `px`: hover there, then send a left-button up if it was down.
    pub fn release(&mut self, px: Vector2) {
        self.hover(px);
        if self.down {
            self.down = false;
            self.button(false);
        }
    }

    /// The pointer left the panel: let go of anything held and clear the hover.
    pub fn leave(&mut self) {
        if self.down {
            // Release off the panel, so a button that was held isn't clicked.
            self.hover(OUTSIDE);
            self.down = false;
            self.button(false);
        }
        self.hover(OUTSIDE);
    }

    /// Send a left mouse button event at the current pointer position.
    fn button(&mut self, pressed: bool) {
        let mut ev = InputEventMouseButton::new_gd();
        ev.set_button_index(MouseButton::LEFT);
        ev.set_pressed(pressed);
        ev.set_position(self.mouse);
        ev.set_global_position(self.mouse);
        if pressed {
            ev.set_button_mask(MouseButtonMask::LEFT);
        }
        self.viewport.push_input_ex(&ev).in_local_coords(true).done();
    }
}

/// Smooth, analytically anti-aliased glowing border & restrained outer halo surrounding the
/// rounded translucent panel (`panel_halo.gdshader`). Zero 3D wireframe aliasing, zero opaque
/// metal backplate.
fn add_glow_frame(root: &mut Gd<Node3D>, size: Vector2, px: Vector2) -> Gd<ShaderMaterial> {
    let halo_pad = 0.16_f32.min(size.y * 0.65);
    let halo_size = size + Vector2::splat(halo_pad * 2.0);
    let mut halo_quad = QuadMesh::new_gd();
    halo_quad.set_size(halo_size);
    let mut halo_mat = shader_material("panel_halo.gdshader");
    let inv_h = 1.0 / halo_size.y.max(1e-3);
    let aspect = halo_size.x * inv_h;
    let inner_half = Vector2::new((size.x * 0.5) * inv_h, (size.y * 0.5) * inv_h);
    // Match the 2D PanelContainer's rounded corner radius (`widgets::PANEL_RADIUS` px).
    let radius_m = (widgets::PANEL_RADIUS as f32 * size.x / px.x.max(1.0)).min(size.y * 0.42);
    halo_mat.set_shader_parameter("aspect", &aspect.to_variant());
    halo_mat.set_shader_parameter("inner_half", &inner_half.to_variant());
    halo_mat.set_shader_parameter("corner_radius", &(radius_m * inv_h).to_variant());
    halo_mat.set_shader_parameter("intensity", &0.55f32.to_variant());

    let mut halo = MeshInstance3D::new_alloc();
    halo.set_mesh(&halo_quad);
    halo.set_material_override(&halo_mat);
    halo.set_cast_shadows_setting(ShadowCastingSetting::OFF);
    halo.set_position(Vector3::new(0.0, 0.0, -0.002));
    root.add_child(&halo);

    halo_mat
}

/// Ray (panel space) against the panel plane z = 0, hitting the front (+Z) side only:
/// (distance along `d`, hit point).
pub fn ray_plane(o: Vector3, d: Vector3) -> Option<(f32, Vector3)> {
    if o.z <= 0.0 || d.z >= -1e-4 {
        return None;
    }
    let t = -o.z / d.z;
    Some((t, o + d * t))
}

#[cfg(test)]
mod tests {
    use super::ray_plane;
    use godot::builtin::Vector3;

    #[test]
    fn hits_only_from_the_front() {
        let (t, p) = ray_plane(Vector3::new(0.1, 0.2, 2.0), Vector3::new(0.0, 0.0, -1.0)).unwrap();
        assert!((t - 2.0).abs() < 1e-6 && (p - Vector3::new(0.1, 0.2, 0.0)).length() < 1e-6);
        assert!(ray_plane(Vector3::new(0.0, 0.0, -1.0), Vector3::new(0.0, 0.0, 1.0)).is_none());
        assert!(ray_plane(Vector3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, 1.0)).is_none());
        assert!(ray_plane(Vector3::new(0.0, 0.0, 1.0), Vector3::new(1.0, 0.0, 0.0)).is_none());
    }
}
