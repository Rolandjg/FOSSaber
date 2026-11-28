//! Mods' models: meshes built in Lua out of boxes, quads and triangles, or loaded from glTF
//! (`.gltf` / `.glb`), drawn with `mod_model.gdshader` (vertex colour × texture × tint, with an
//! optional cut plane for the halves of cut notes). Also images (drawn pixel by pixel in Lua)
//! and textures.

use godot::classes::image::Format as ImageFormat;
use godot::classes::mesh::{ArrayType, PrimitiveType};
use godot::classes::geometry_instance_3d::ShadowCastingSetting;
use godot::classes::{
    ArrayMesh, BaseMaterial3D, FileAccess, GltfDocument, GltfState, Image, ImageTexture, Material, Mesh, MeshInstance3D,
    Node, Node3D, ResourceLoader, ShaderMaterial, Texture2D,
};
use godot::prelude::*;

use crate::mesh_build::shader_material;

/// A mesh with its material, ready to drop into the world (any number of times).
#[derive(Clone)]
pub struct Model {
    pub mesh: Gd<ArrayMesh>,
    pub material: Gd<ShaderMaterial>,
    pub aabb: Aabb,
    /// The material can cut pixels away (see-through texels, the cut plane of a note's halves).
    /// Models with nothing see-through get the opaque shader, which has no `discard` (cheaper on
    /// the Quest's tiled GPU); [`Model::cuttable`] gives a copy that can be cut.
    pub cutout: bool,
}

impl Model {
    /// This model with a material that can show just one side of a cut plane (for notes).
    pub fn cuttable(&self) -> Model {
        if self.cutout {
            return self.clone();
        }
        let mut m = self.clone();
        // Swap the opaque shader for its cutout twin, keeping the pixelated/smooth choice.
        let opaque = self.material.get_shader().map(|s| s.get_path().to_string()).unwrap_or_default();
        let name = if opaque.contains("pixel") { "mod_model_pixel.gdshader" } else { "mod_model.gdshader" };
        let mut dup = self.material.duplicate_resource();
        if let Some(shader) = shader_material(name).get_shader() {
            dup.set_shader(&shader);
        }
        m.material = dup;
        m.cutout = true;
        m
    }

    /// A new node showing this model.
    pub fn instance(&self) -> Gd<MeshInstance3D> {
        let mut n = MeshInstance3D::new_alloc();
        n.set_mesh(&self.mesh);
        n.set_material_override(&self.material);
        n.set_cast_shadows_setting(ShadowCastingSetting::OFF);
        n
    }

    /// Scale that makes the longest side `size` metres, and the offset that centres it.
    pub fn fit(&self, size: f32) -> Transform3D {
        // Floor avoids dividing by zero for a flat or empty model.
        let longest = self.aabb.size.x.max(self.aabb.size.y).max(self.aabb.size.z).max(1e-4);
        let k = size / longest;
        let centre = self.aabb.position + self.aabb.size * 0.5;
        Transform3D::new(Basis::from_scale(Vector3::splat(k)), -centre * k)
    }
}

/// How a model's surface looks.
#[derive(Clone)]
pub struct Look {
    pub texture: Option<Gd<Texture2D>>,
    /// Sharp texture pixels (no smoothing).
    pub pixelated: bool,
    pub tint: Color,
    pub emission: f32,
    pub unshaded: bool,
    pub roughness: f32,
    pub metallic: f32,
    /// The inside, where a note is cut through.
    pub cap: Color,
    /// Fades into the fog like the rest of the world (off for skies, suns, far clouds).
    pub fog: bool,
    /// See-through texels (alpha under 0.5) are cut out. `None`: only if the model has any
    /// (a texture with alpha, or colours with alpha below 1).
    pub cutout: Option<bool>,
    /// Sways in the wind, moved in the vertex shader (no per-frame cost in Lua).
    pub sway: Option<Sway>,
}

/// How a model sways: each vertex moves sideways by `amount × its sway weight` (set per part
/// with `sway = …` in the builder; a model without weights sways by height, 0 at its base).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sway {
    /// Metres at weight 1.
    pub amount: f32,
    /// Swings per second.
    pub speed: f32,
    /// How much the music's bass pushes it (0 = not at all, 1 = about double on a strong beat).
    pub music: f32,
}

impl Default for Sway {
    /// A gentle breeze, deaf to the music.
    fn default() -> Self {
        Self { amount: 0.05, speed: 0.5, music: 0.0 }
    }
}

impl Default for Look {
    /// Untextured, pixelated, rough, fogged, with a reddish cut cap.
    fn default() -> Self {
        Self {
            texture: None,
            pixelated: true,
            tint: Color::WHITE,
            emission: 0.0,
            unshaded: false,
            roughness: 0.85,
            metallic: 0.0,
            cap: Color::from_rgb(0.8, 0.25, 0.25),
            fog: true,
            cutout: None,
            sway: None,
        }
    }
}

/// Whether a texture has see-through pixels.
fn has_alpha(tex: &Gd<Texture2D>) -> bool {
    tex.get_image().is_some_and(|img| img.detect_alpha() != godot::classes::image::AlphaMode::NONE)
}

/// The model's material; `cutout`: whether it may cut pixels away (alpha test, cut plane).
pub fn material(look: &Look, cutout: bool) -> Gd<ShaderMaterial> {
    let shader = match (look.pixelated, cutout) {
        (true, true) => "mod_model_pixel.gdshader",
        (false, true) => "mod_model.gdshader",
        (true, false) => "mod_model_pixel_opaque.gdshader",
        (false, false) => "mod_model_opaque.gdshader",
    };
    let mut m = shader_material(shader);
    if let Some(t) = &look.texture {
        m.set_shader_parameter("albedo_tex", &t.to_variant());
        m.set_shader_parameter("use_texture", &true.to_variant());
    }
    m.set_shader_parameter("tint", &look.tint.to_variant());
    m.set_shader_parameter("emission", &look.emission.to_variant());
    // The shaders take these switches as 0/1 floats.
    let unshaded = if look.unshaded { 1.0f32 } else { 0.0 };
    let fog_amount = if look.fog { 1.0f32 } else { 0.0 };
    m.set_shader_parameter("unshaded", &unshaded.to_variant());
    m.set_shader_parameter("roughness", &look.roughness.to_variant());
    m.set_shader_parameter("metallic", &look.metallic.to_variant());
    m.set_shader_parameter("cap_color", &look.cap.to_variant());
    m.set_shader_parameter("fog_amount", &fog_amount.to_variant());
    if let Some(w) = look.sway {
        m.set_shader_parameter("sway", &Vector3::new(w.amount.max(0.0), w.speed.max(0.0), w.music.max(0.0)).to_variant());
    }
    m
}

/// Collects triangles (with normals, UVs and colours) and turns them into a [`Model`].
#[derive(Default, Clone)]
pub struct Builder {
    verts: Vec<Vector3>,
    normals: Vec<Vector3>,
    uvs: Vec<Vector2>,
    colors: Vec<Color>,
    /// Per vertex: how much it sways (0 = rooted). Stored in the mesh's UV2.x.
    sway: Vec<f32>,
    /// UVs are divided by this (a texture's size in pixels, for pixel coordinates).
    pub uv_scale: Vector2,
}

/// A box face: its outward normal and corners (top-left, top-right, bottom-right, bottom-left
/// seen from outside), as indices into the box's 8 corners (bit 0 = +x, bit 1 = +y, bit 2 = +z).
const FACES: [(&str, [usize; 4], Vector3); 6] = [
    ("south", [6, 7, 5, 4], Vector3::BACK),    // +Z, toward the player
    ("north", [3, 2, 0, 1], Vector3::FORWARD), // −Z
    ("east", [7, 3, 1, 5], Vector3::RIGHT),    // +X
    ("west", [2, 6, 4, 0], Vector3::LEFT),     // −X
    ("up", [2, 3, 7, 6], Vector3::UP),
    ("down", [4, 5, 1, 0], Vector3::DOWN),
];

/// The face names mods can address, in [`FACES`] order.
pub const FACE_NAMES: [&str; 6] = ["south", "north", "east", "west", "up", "down"];

impl Builder {
    /// An empty builder with UVs in 0..1.
    pub fn new() -> Self {
        Self { uv_scale: Vector2::ONE, ..Default::default() }
    }

    /// Number of triangles.
    pub fn len(&self) -> usize {
        self.verts.len() / 3
    }

    /// One triangle, clockwise seen from its front.
    pub fn tri(&mut self, p: [Vector3; 3], uv: [Vector2; 3], c: [Color; 3]) {
        // Flat normal; operand order matches the clockwise winding.
        let n = (p[2] - p[0]).cross(p[1] - p[0]).normalized_or_zero();
        for k in 0..3 {
            self.verts.push(p[k]);
            self.normals.push(n);
            self.uvs.push(uv[k] / self.uv_scale);
            self.colors.push(c[k]);
            self.sway.push(0.0);
        }
    }

    /// Number of vertices so far (to mark where a part starts, for [`Builder::sway_by_height`]).
    pub fn vertex_count(&self) -> usize {
        self.verts.len()
    }

    /// Give the vertices from `start` on a sway weight by height within them: 0 at their
    /// lowest point, `weight` at their highest (all `weight` if they're flat).
    pub fn sway_by_height(&mut self, start: usize, weight: f32) {
        let part = &self.verts[start.min(self.verts.len())..];
        let lo = part.iter().map(|v| v.y).fold(f32::INFINITY, f32::min);
        let hi = part.iter().map(|v| v.y).fold(f32::NEG_INFINITY, f32::max);
        let span = hi - lo;
        for k in start..self.verts.len() {
            // Flat parts (a lily pad, a leaf) sway as one.
            let h = if span > 1e-5 { (self.verts[k].y - lo) / span } else { 1.0 };
            self.sway[k] = weight * h;
        }
    }

    /// Every vertex's sway weight (tests).
    #[cfg(test)]
    pub fn sway_weights(&self) -> &[f32] {
        &self.sway
    }

    /// Whether any vertex has a sway weight.
    pub fn has_sway(&self) -> bool {
        self.sway.iter().any(|w| *w != 0.0)
    }

    /// A quad: top-left, top-right, bottom-right, bottom-left seen from its front. `uv` is the
    /// texture rectangle (u0, v0, u1, v1) its top-left and bottom-right corners get.
    pub fn quad(&mut self, p: [Vector3; 4], uv: [f32; 4], c: Color) {
        let [u0, v0, u1, v1] = uv;
        let t = [Vector2::new(u0, v0), Vector2::new(u1, v0), Vector2::new(u1, v1), Vector2::new(u0, v1)];
        self.tri([p[0], p[1], p[2]], [t[0], t[1], t[2]], [c; 3]);
        self.tri([p[0], p[2], p[3]], [t[0], t[2], t[3]], [c; 3]);
    }

    /// A box from `a` to `b` (any two opposite corners), turned by `xf` afterwards. `face` gives
    /// each face's UV rectangle and colour (or `None` to leave that face out).
    pub fn cuboid(&mut self, a: Vector3, b: Vector3, xf: Transform3D, face: &dyn Fn(&str) -> Option<([f32; 4], Color)>) {
        let (lo, hi) = (a.coord_min(b), a.coord_max(b));
        // Corner `i` of the box (bits as in FACES), transformed.
        let corner = |i: usize| {
            xf * Vector3::new(
                if i & 1 != 0 { hi.x } else { lo.x },
                if i & 2 != 0 { hi.y } else { lo.y },
                if i & 4 != 0 { hi.z } else { lo.z },
            )
        };
        for (name, idx, _) in FACES {
            if let Some((uv, c)) = face(name) {
                self.quad(idx.map(corner), uv, c);
            }
        }
    }

    /// Append another model's triangles, moved by `xf` and coloured by `tint`.
    pub fn append(&mut self, other: &Builder, xf: Transform3D, tint: Color) {
        // Normals transform by the inverse transpose (stays right under non-uniform scale).
        let nb = xf.basis.inverse().transposed();
        for k in 0..other.verts.len() {
            self.verts.push(xf * other.verts[k]);
            self.normals.push((nb * other.normals[k]).normalized_or_zero());
            self.uvs.push(other.uvs[k]);
            let c = other.colors[k];
            self.colors.push(Color::from_rgba(c.r * tint.r, c.g * tint.g, c.b * tint.b, c.a * tint.a));
            self.sway.push(other.sway[k]);
        }
    }

    /// Bounding box of all vertices (zero-size at the origin when empty).
    pub fn aabb(&self) -> Aabb {
        let Some(&first) = self.verts.first() else { return Aabb::new(Vector3::ZERO, Vector3::ZERO) };
        let (mut lo, mut hi) = (first, first);
        for &v in &self.verts {
            lo = lo.coord_min(v);
            hi = hi.coord_max(v);
        }
        Aabb::new(lo, hi - lo)
    }

    /// The triangles as a one-surface mesh (no surface when empty). Sway weights go in UV2
    /// only when there are any.
    pub fn mesh(&self) -> Gd<ArrayMesh> {
        let mut mesh = ArrayMesh::new_gd();
        if self.verts.is_empty() {
            return mesh;
        }
        let mut arrays = VarArray::new();
        arrays.resize(ArrayType::MAX.ord() as usize, &Variant::nil());
        arrays.set(ArrayType::VERTEX.ord() as usize, &PackedVector3Array::from(self.verts.as_slice()).to_variant());
        arrays.set(ArrayType::NORMAL.ord() as usize, &PackedVector3Array::from(self.normals.as_slice()).to_variant());
        arrays.set(ArrayType::TEX_UV.ord() as usize, &PackedVector2Array::from(self.uvs.as_slice()).to_variant());
        arrays.set(ArrayType::COLOR.ord() as usize, &PackedColorArray::from(self.colors.as_slice()).to_variant());
        if self.has_sway() {
            let uv2: Vec<Vector2> = self.sway.iter().map(|w| Vector2::new(*w, 0.0)).collect();
            arrays.set(ArrayType::TEX_UV2.ord() as usize, &PackedVector2Array::from(uv2.as_slice()).to_variant());
        }
        mesh.add_surface_from_arrays(PrimitiveType::TRIANGLES, &arrays);
        mesh
    }

    /// Whether anything in it could be see-through (colours with alpha, or the look's).
    fn needs_cutout(&self, look: &Look) -> bool {
        if let Some(forced) = look.cutout {
            return forced;
        }
        // 0.999: treat alpha that's 1 up to rounding as opaque.
        look.tint.a < 0.999 || self.colors.iter().any(|c| c.a < 0.999) || look.texture.as_ref().is_some_and(has_alpha)
    }

    /// The finished model, with the cheaper opaque shader unless something is see-through.
    pub fn build(&self, look: &Look) -> Model {
        let cutout = self.needs_cutout(look);
        // A swaying model nobody gave weights to sways by height, rooted at its base.
        let mesh = if look.sway.is_some() && !self.has_sway() && !self.verts.is_empty() {
            let mut b = self.clone();
            b.sway_by_height(0, 1.0);
            b.mesh()
        } else {
            self.mesh()
        };
        if let Some(w) = look.sway {
            // The shader moves vertices out of the mesh's box: grow it so culling doesn't pop.
            let reach = w.amount.max(0.0) * (1.0 + 2.5 * w.music.max(0.0)) + 0.01;
            let mut mesh = mesh.clone();
            mesh.set_custom_aabb(self.aabb().grow(reach));
        }
        Model { mesh, material: material(look, cutout), aabb: self.aabb(), cutout }
    }
}

// ---- files ----

/// The bytes of a file in a mod (`res://…` or `user://…`), if it's there.
pub fn read_bytes(path: &str) -> Option<Vec<u8>> {
    FileAccess::file_exists(path).then(|| FileAccess::get_file_as_bytes(path).to_vec())
}

/// A resource the editor imported (shipped mods' textures, sounds and models in an exported
/// game, where the original file isn't packed).
fn imported<T: GodotClass + Inherits<Resource>>(path: &str) -> Option<Gd<T>> {
    if !path.starts_with("res://") {
        return None;
    }
    let mut rl = ResourceLoader::singleton();
    if !rl.exists(path) {
        return None;
    }
    rl.load(path)?.try_cast::<T>().ok()
}

/// An image from a mod file (.png/.jpg/.webp), or the imported texture in an exported game.
pub fn load_image(path: &str) -> Result<Gd<Image>, String> {
    if let Some(bytes) = read_bytes(path) {
        let mut img = Image::new_gd();
        let lower = path.to_ascii_lowercase();
        let buf = PackedByteArray::from(bytes.as_slice());
        let err = if lower.ends_with(".png") {
            img.load_png_from_buffer(&buf)
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            img.load_jpg_from_buffer(&buf)
        } else if lower.ends_with(".webp") {
            img.load_webp_from_buffer(&buf)
        } else {
            return Err(format!("{path}: use .png, .jpg or .webp"));
        };
        if err != godot::global::Error::OK {
            return Err(format!("{path}: can't read the image ({err:?})"));
        }
        return Ok(img);
    }
    if let Some(tex) = imported::<Texture2D>(path) {
        return tex.get_image().ok_or_else(|| format!("{path}: no image"));
    }
    Err(format!("{path}: not found"))
}

/// A mipmapped RGBA8 texture from an image (the caller's image is left untouched).
pub fn texture_from_image(img: &Gd<Image>) -> Gd<Texture2D> {
    let mut img = img.clone();
    if img.get_format() != ImageFormat::RGBA8 {
        img.convert(ImageFormat::RGBA8);
    }
    let mut img = img.duplicate_resource();
    img.generate_mipmaps();
    match ImageTexture::create_from_image(&img) {
        Some(t) => t.upcast(),
        None => ImageTexture::new_gd().upcast(),
    }
}

/// A glTF model, flattened into one mesh: each part's material colour goes into the vertex
/// colours, and the first texture found becomes the model's texture.
pub fn load_gltf(path: &str, look: &Look) -> Result<Model, String> {
    let scene: Gd<Node> = if let Some(bytes) = read_bytes(path) {
        let mut doc = GltfDocument::new_gd();
        let state = GltfState::new_gd();
        // Folder of the file, for the glTF's external buffers and images.
        let base = path.rsplit_once('/').map_or("", |(d, _)| d);
        let err = doc.append_from_buffer_ex(&PackedByteArray::from(bytes.as_slice()), base, &state).done();
        if err != godot::global::Error::OK {
            return Err(format!("{path}: can't read the glTF ({err:?})"));
        }
        doc.generate_scene(&state).ok_or_else(|| format!("{path}: empty glTF"))?
    } else if let Some(packed) = imported::<godot::classes::PackedScene>(path) {
        packed.instantiate().ok_or_else(|| format!("{path}: can't open"))?
    } else {
        return Err(format!("{path}: not found"));
    };
    let mut b = Builder::new();
    let mut texture: Option<Gd<Texture2D>> = None;
    collect(&scene, Transform3D::IDENTITY, &mut b, &mut texture);
    let mut scene = scene;
    scene.queue_free();
    if b.len() == 0 {
        return Err(format!("{path}: no meshes in it"));
    }
    let mut look = look.clone();
    if look.texture.is_none() {
        look.texture = texture;
    }
    Ok(b.build(&look))
}

/// Walk the scene tree, appending every mesh's triangles in scene space.
fn collect(node: &Gd<Node>, parent: Transform3D, b: &mut Builder, texture: &mut Option<Gd<Texture2D>>) {
    let xf = match node.clone().try_cast::<Node3D>() {
        Ok(n) => parent * n.get_transform(),
        Err(_) => parent,
    };
    if let Ok(mi) = node.clone().try_cast::<MeshInstance3D>() {
        if let Some(mesh) = mi.get_mesh() {
            for s in 0..mesh.get_surface_count() {
                let mat = mi.get_surface_override_material(s).or_else(|| mesh.surface_get_material(s));
                append_surface(&mesh, s, mat, xf, b, texture);
            }
        }
    }
    for child in node.get_children().iter_shared() {
        collect(&child, xf, b, texture);
    }
}

/// Append one mesh surface (triangles only), tinted by its material's albedo.
fn append_surface(mesh: &Gd<Mesh>, s: i32, mat: Option<Gd<Material>>, xf: Transform3D, b: &mut Builder, texture: &mut Option<Gd<Texture2D>>) {
    if let Ok(am) = mesh.clone().try_cast::<ArrayMesh>() {
        if am.surface_get_primitive_type(s) != PrimitiveType::TRIANGLES {
            return;
        }
    }
    let mut tint = Color::WHITE;
    if let Some(m) = mat.and_then(|m| m.try_cast::<BaseMaterial3D>().ok()) {
        tint = m.get_albedo();
        if texture.is_none() {
            *texture = m.get_texture(godot::classes::base_material_3d::TextureParam::ALBEDO);
        }
    }
    let arrays = mesh.surface_get_arrays(s);
    let get = |t: ArrayType| arrays.get(t.ord() as usize).unwrap_or_default();
    let Ok(verts) = get(ArrayType::VERTEX).try_to::<PackedVector3Array>() else { return };
    let normals = get(ArrayType::NORMAL).try_to::<PackedVector3Array>().unwrap_or_default();
    let uvs = get(ArrayType::TEX_UV).try_to::<PackedVector2Array>().unwrap_or_default();
    let colors = get(ArrayType::COLOR).try_to::<PackedColorArray>().unwrap_or_default();
    let indices = get(ArrayType::INDEX).try_to::<PackedInt32Array>().unwrap_or_default();
    // Vertex order: the index buffer, or the vertices in sequence if unindexed.
    let order: Vec<usize> = if indices.is_empty() {
        (0..verts.len()).collect()
    } else {
        indices.as_slice().iter().map(|&i| i as usize).collect()
    };
    let nb = xf.basis.inverse().transposed();
    // glTF UVs are already 0..1.
    let saved = b.uv_scale;
    b.uv_scale = Vector2::ONE;
    for tri in order.chunks_exact(3) {
        if tri.iter().any(|&i| i >= verts.len()) {
            continue;
        }
        let p = [0, 1, 2].map(|k| xf * verts[tri[k]]);
        let uv = [0, 1, 2].map(|k| uvs.as_slice().get(tri[k]).copied().unwrap_or(Vector2::ZERO));
        let c = [0, 1, 2].map(|k| {
            let v = colors.as_slice().get(tri[k]).copied().unwrap_or(Color::WHITE);
            Color::from_rgba(v.r * tint.r, v.g * tint.g, v.b * tint.b, v.a * tint.a)
        });
        // glTF triangles are counter-clockwise; Godot's importer already flipped them to its
        // clockwise order, so they go in as they are.
        b.tri(p, uv, c);
        // Replace `tri`'s flat normals with the mesh's own where it has them.
        if !normals.is_empty() {
            let at = b.normals.len() - 3;
            for k in 0..3 {
                if let Some(&n) = normals.as_slice().get(tri[k]) {
                    b.normals[at + k] = (nb * n).normalized_or_zero();
                }
            }
        }
    }
    b.uv_scale = saved;
}
