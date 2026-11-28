//! The Lua API mods call (documented for modders in `docs/modding.md`).
//!
//! Globals: `mod`, `log`, `on`, `game`, `colors`, `sounds`, `textures`, `image`, `models`,
//! `notes`, `sabers`, `scene`, `fx`, `render`, `input`, `settings`, `storage`, `api_version`.
//!
//! Vectors are tables `{x=…, y=…, z=…}` (or `{1, 2, 3}`), angles are degrees, colours are
//! `"#rrggbb"` / `"#rrggbbaa"` strings or `{r, g, b[, a]}` tables (0–1). Positions are in
//! metres in the world: the player stands at the origin facing −Z, the floor is y = 0.

use std::cell::RefCell;

use godot::classes::base_material_3d::BillboardMode;
use godot::classes::{
    AudioStream, AudioStreamMp3, AudioStreamOggVorbis, AudioStreamWav, DirectionalLight3D, Image, Label3D, Light3D, MeshInstance3D,
    Node3D, OmniLight3D, SpotLight3D, Texture2D,
};
use godot::builtin::EulerOrder;
use godot::prelude::*;
use mlua::{Function, Lua, MultiValue, Table, UserData, UserDataMethods, UserDataRef, Value, Variadic};

use super::model::{self, Builder, Look, Model};
use super::runtime::{self, Ctx};
use super::features::{self, Feature};
use super::{fx, with, Burst, CutMode, JellyOptions, NoteStyle, NoteVariant, SaberLook, When, BOMB_SLOT, HIDEABLE};

type LResult<T> = mlua::Result<T>;

/// A Lua runtime error with `msg`.
fn err<T>(msg: impl Into<String>) -> LResult<T> {
    Err(mlua::Error::runtime(msg.into()))
}

/// The calling mod's context (id, folder). Set on every mod's Lua state.
fn ctx(lua: &Lua) -> mlua::AppDataRef<'_, Ctx> {
    lua.app_data_ref::<Ctx>().expect("mod context")
}

/// This mod is about to change `f`: whether it gets to (see [`features`]).
fn may(lua: &Lua, f: Feature) -> bool {
    features::touch(&ctx(lua).id, f)
}

/// Whether this mod may reset `f` (resets don't count as using it).
fn may_reset(lua: &Lua, f: Feature) -> bool {
    features::allowed(&ctx(lua).id, f)
}

// ---- values ----

/// Lua vector (table, or a number for all three axes) to `Vector3`.
pub fn to_vec(v: &Value) -> Option<Vector3> {
    match v {
        Value::Integer(n) => Some(Vector3::splat(*n as f32)),
        Value::Number(n) => Some(Vector3::splat(*n as f32)),
        Value::Table(t) => {
            let get = |k: &str, i: i64| -> Option<f32> { t.raw_get::<Option<f32>>(k).ok().flatten().or_else(|| t.raw_get::<Option<f32>>(i).ok().flatten()) };
            Some(Vector3::new(get("x", 1)?, get("y", 2)?, get("z", 3)?))
        }
        _ => None,
    }
}

/// `Vector3` to `{x, y, z}`.
pub fn vec_table(lua: &Lua, v: Vector3) -> LResult<Table> {
    let t = lua.create_table_with_capacity(0, 3)?;
    t.raw_set("x", v.x)?;
    t.raw_set("y", v.y)?;
    t.raw_set("z", v.z)?;
    Ok(t)
}

/// Lua colour (`"#rrggbb[aa]"` or `{r, g, b[, a]}`) to `Color`.
pub fn to_color(v: &Value) -> Option<Color> {
    match v {
        Value::String(s) => {
            let s = s.to_str().ok()?;
            let hex = s.trim().trim_start_matches('#');
            let n = |i: usize, len: usize| u8::from_str_radix(hex.get(i..i + len)?, 16).ok();
            match hex.len() {
                3 => Some(Color::from_rgba8(n(0, 1)? * 17, n(1, 1)? * 17, n(2, 1)? * 17, 255)),
                6 => Some(Color::from_rgba8(n(0, 2)?, n(2, 2)?, n(4, 2)?, 255)),
                8 => Some(Color::from_rgba8(n(0, 2)?, n(2, 2)?, n(4, 2)?, n(6, 2)?)),
                _ => None,
            }
        }
        Value::Table(t) => {
            let get = |k: &str, i: i64| -> Option<f32> { t.raw_get::<Option<f32>>(k).ok().flatten().or_else(|| t.raw_get::<Option<f32>>(i).ok().flatten()) };
            Some(Color::from_rgba(get("r", 1)?, get("g", 2)?, get("b", 3)?, get("a", 4).unwrap_or(1.0)))
        }
        _ => None,
    }
}

/// `Color` to `{r, g, b, a}`.
fn color_table(lua: &Lua, c: Color) -> LResult<Table> {
    let t = lua.create_table_with_capacity(0, 4)?;
    t.raw_set("r", c.r)?;
    t.raw_set("g", c.g)?;
    t.raw_set("b", c.b)?;
    t.raw_set("a", c.a)?;
    Ok(t)
}

/// Reading an options table (missing table = all defaults).
struct Opts<'a>(Option<&'a Table>);

impl Opts<'_> {
    /// Field `k`, or nil.
    fn raw(&self, k: &str) -> Value {
        self.0.and_then(|t| t.get::<Value>(k).ok()).unwrap_or(Value::Nil)
    }
    fn has(&self, k: &str) -> bool {
        !self.raw(k).is_nil()
    }
    /// Number field, `default` if missing; error if not a number.
    fn num(&self, k: &str, default: f32) -> LResult<f32> {
        match self.raw(k) {
            Value::Nil => Ok(default),
            Value::Integer(n) => Ok(n as f32),
            Value::Number(n) => Ok(n as f32),
            _ => err(format!("{k} should be a number")),
        }
    }
    /// Boolean field, `default` if missing.
    fn boolean(&self, k: &str, default: bool) -> LResult<bool> {
        match self.raw(k) {
            Value::Nil => Ok(default),
            Value::Boolean(b) => Ok(b),
            _ => err(format!("{k} should be true or false")),
        }
    }
    /// Vector field, `default` if missing.
    fn vec(&self, k: &str, default: Vector3) -> LResult<Vector3> {
        match self.raw(k) {
            Value::Nil => Ok(default),
            v => to_vec(&v).map_or_else(|| err(format!("{k} should be a vector like {{x=0, y=1, z=0}}")), Ok),
        }
    }
    /// Colour field, `default` if missing.
    fn color(&self, k: &str, default: Color) -> LResult<Color> {
        match self.raw(k) {
            Value::Nil => Ok(default),
            v => to_color(&v).map_or_else(|| err(format!("{k} should be a colour like \"#ff8800\" or {{1, 0.5, 0}}")), Ok),
        }
    }
    /// String field, `None` if missing.
    fn string(&self, k: &str) -> LResult<Option<String>> {
        match self.raw(k) {
            Value::Nil => Ok(None),
            Value::String(s) => Ok(Some(s.to_str()?.to_string())),
            _ => err(format!("{k} should be a string")),
        }
    }
}

/// Degrees (YXZ, Godot's default order) to a rotation basis.
fn euler(deg: Vector3) -> Basis {
    Basis::from_euler(EulerOrder::YXZ, deg * (std::f32::consts::PI / 180.0))
}

/// position / rotation (degrees) / scale (number or vector) → a transform.
fn transform_from(o: &Opts) -> LResult<Transform3D> {
    let scale = o.vec("scale", Vector3::ONE)?;
    Ok(Transform3D::new(euler(o.vec("rotation", Vector3::ZERO)?).scaled(scale), o.vec("position", Vector3::ZERO)?))
}

/// `"left"`/`"right"`/`"both"` to hand indices (0 = left, 1 = right).
fn hand_index(s: &str) -> LResult<Vec<usize>> {
    match s {
        "left" => Ok(vec![0]),
        "right" => Ok(vec![1]),
        "both" => Ok(vec![0, 1]),
        _ => err(format!("hand should be \"left\", \"right\" or \"both\", not {s:?}")),
    }
}

// ---- userdata ----

#[derive(Clone)]
pub struct LSound(pub Gd<AudioStream>);
impl UserData for LSound {
    /// `play{...}`.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("play", |_, this, opts: Option<Table>| play_sound(&this.0, Opts(opts.as_ref())));
        m.add_method("length", |_, this, ()| Ok(this.0.get_length()));
    }
}

#[derive(Clone)]
pub struct LTexture(pub Gd<Texture2D>);
impl UserData for LTexture {
    /// Size queries.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("width", |_, this, ()| Ok(this.0.get_width()));
        m.add_method("height", |_, this, ()| Ok(this.0.get_height()));
    }
}

pub struct LImage(pub Gd<Image>);
impl UserData for LImage {
    /// Pixel access and turning it into a texture.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("width", |_, this, ()| Ok(this.0.get_width()));
        m.add_method("height", |_, this, ()| Ok(this.0.get_height()));
        m.add_method_mut("set", |_, this, (x, y, c): (i32, i32, Value)| {
            let c = to_color(&c).ok_or_else(|| mlua::Error::runtime("set: bad colour"))?;
            if x >= 0 && y >= 0 && x < this.0.get_width() && y < this.0.get_height() {
                this.0.set_pixel(x, y, c);
            }
            Ok(())
        });
        m.add_method("get", |lua, this, (x, y): (i32, i32)| {
            if x < 0 || y < 0 || x >= this.0.get_width() || y >= this.0.get_height() {
                return Ok(Value::Nil);
            }
            Ok(Value::Table(color_table(lua, this.0.get_pixel(x, y))?))
        });
        m.add_method_mut("fill", |_, this, c: Value| {
            let c = to_color(&c).ok_or_else(|| mlua::Error::runtime("fill: bad colour"))?;
            this.0.fill(c);
            Ok(())
        });
        m.add_method_mut("rect", |_, this, (x, y, w, h, c): (i32, i32, i32, i32, Value)| {
            let c = to_color(&c).ok_or_else(|| mlua::Error::runtime("rect: bad colour"))?;
            this.0.fill_rect(Rect2i::new(Vector2i::new(x, y), Vector2i::new(w.max(0), h.max(0))), c);
            Ok(())
        });
        m.add_method("texture", |_, this, ()| Ok(LTexture(model::texture_from_image(&this.0))));
    }
}

#[derive(Clone)]
pub struct LModel(pub Model);
impl UserData for LModel {
    /// Model queries and derived copies.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("bounds", |lua, this, ()| {
            let a = this.0.aabb;
            Ok((vec_table(lua, a.position)?, vec_table(lua, a.position + a.size)?))
        });
        m.add_method("size", |lua, this, ()| vec_table(lua, this.0.aabb.size));
    }
}

pub struct LBuilder(pub RefCell<Builder>);
impl UserData for LBuilder {
    /// Geometry building calls (`box`, ...) and `build`.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("box", |_, this, opts: Table| {
            let mut b = this.0.borrow_mut();
            let start = b.vertex_count();
            builder_box(&mut b, &opts, None)?;
            part_sway(&mut b, &Opts(Some(&opts)), start)
        });
        m.add_method("quad", |_, this, opts: Table| {
            let o = Opts(Some(&opts));
            let pts: Table = opts.get("points").map_err(|_| mlua::Error::runtime("quad: needs points = {a, b, c, d}"))?;
            let p: Vec<Vector3> = pts.sequence_values::<Value>().filter_map(|v| v.ok().and_then(|v| to_vec(&v))).collect();
            if p.len() != 4 {
                return err("quad: needs 4 points (top-left, top-right, bottom-right, bottom-left)");
            }
            let uv = uv_rect(&o.raw("uv"))?.unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let mut b = this.0.borrow_mut();
            let start = b.vertex_count();
            b.quad([p[0], p[1], p[2], p[3]], uv, o.color("color", Color::WHITE)?);
            part_sway(&mut b, &o, start)
        });
        m.add_method("triangle", |_, this, opts: Table| {
            let o = Opts(Some(&opts));
            let pts: Table = opts.get("points").map_err(|_| mlua::Error::runtime("triangle: needs points = {a, b, c}"))?;
            let p: Vec<Vector3> = pts.sequence_values::<Value>().filter_map(|v| v.ok().and_then(|v| to_vec(&v))).collect();
            if p.len() != 3 {
                return err("triangle: needs 3 points (clockwise seen from the front)");
            }
            let uvs: Vec<Vector2> = match opts.get::<Option<Table>>("uvs")? {
                Some(t) => t.sequence_values::<Table>().filter_map(|v| v.ok()).map(|t| Vector2::new(t.get(1).unwrap_or(0.0), t.get(2).unwrap_or(0.0))).collect(),
                None => vec![Vector2::ZERO; 3],
            };
            let uv = [0, 1, 2].map(|k| uvs.get(k).copied().unwrap_or(Vector2::ZERO));
            let c = o.color("color", Color::WHITE)?;
            let mut b = this.0.borrow_mut();
            let start = b.vertex_count();
            b.tri([p[0], p[1], p[2]], uv, [c; 3]);
            part_sway(&mut b, &o, start)
        });
        m.add_method("add", |_, this, (other, opts): (UserDataRef<LBuilder>, Option<Table>)| {
            let o = Opts(opts.as_ref());
            let xf = transform_from(&o)?;
            let tint = o.color("color", Color::WHITE)?;
            let copy = other.0.borrow().clone();
            let mut b = this.0.borrow_mut();
            let start = b.vertex_count();
            b.append(&copy, xf, tint);
            part_sway(&mut b, &o, start)
        });
        m.add_method("count", |_, this, ()| Ok(this.0.borrow().len()));
        m.add_method("build", |_, this, opts: Option<Table>| Ok(LModel(this.0.borrow().build(&look_from(&Opts(opts.as_ref()))?))));
    }
}

/// A node mods made (a model, a group, a light, a label).
#[derive(Clone)]
pub struct LObject(pub Gd<Node3D>);
impl LObject {
    /// The node, or an error if it was destroyed.
    fn alive(&self) -> LResult<Gd<Node3D>> {
        let alive = self.0.is_instance_valid() && !self.0.is_queued_for_deletion();
        if alive { Ok(self.0.clone()) } else { err("this object was destroyed") }
    }
}
impl UserData for LObject {
    /// Transform, visibility and lifetime of a spawned scene object.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("set_position", |_, this, v: Value| {
            this.alive()?.set_position(to_vec(&v).ok_or_else(|| mlua::Error::runtime("set_position: bad vector"))?);
            Ok(())
        });
        m.add_method("position", |lua, this, ()| vec_table(lua, this.alive()?.get_position()));
        m.add_method("set_rotation", |_, this, v: Value| {
            let deg = to_vec(&v).ok_or_else(|| mlua::Error::runtime("set_rotation: bad vector"))?;
            this.alive()?.set_rotation_degrees(deg);
            Ok(())
        });
        m.add_method("rotation", |lua, this, ()| vec_table(lua, this.alive()?.get_rotation_degrees()));
        m.add_method("set_scale", |_, this, v: Value| {
            this.alive()?.set_scale(to_vec(&v).ok_or_else(|| mlua::Error::runtime("set_scale: bad scale"))?);
            Ok(())
        });
        m.add_method("scale", |lua, this, ()| vec_table(lua, this.alive()?.get_scale()));
        m.add_method("set_transform", |_, this, (pos, rot, scale): (Value, Value, Value)| {
            let mut n = this.alive()?;
            let xf = object_transform(&n, &pos, &rot, &scale)?;
            n.set_transform(xf);
            Ok(())
        });
        m.add_method("set_visible", |_, this, on: bool| {
            this.alive()?.set_visible(on);
            Ok(())
        });
        m.add_method("visible", |_, this, ()| Ok(this.alive()?.is_visible()));
        m.add_method("look_at", |_, this, v: Value| {
            let target = to_vec(&v).ok_or_else(|| mlua::Error::runtime("look_at: bad vector"))?;
            let mut n = this.alive()?;
            let from = n.get_global_position();
            if (target - from).length() > 1e-4 {
                let up = if (target - from).normalized().cross(Vector3::UP).length() < 1e-3 { Vector3::BACK } else { Vector3::UP };
                n.look_at_ex(target).up(up).done();
            }
            Ok(())
        });
        m.add_method("set_tint", |_, this, c: Value| {
            let c = to_color(&c).ok_or_else(|| mlua::Error::runtime("set_tint: bad colour"))?;
            tint_all(&this.alive()?.upcast(), c);
            Ok(())
        });
        m.add_method("set_text", |_, this, text: String| {
            match this.alive()?.try_cast::<Label3D>() {
                Ok(mut l) => l.set_text(&text),
                Err(_) => return err("set_text: not a label"),
            }
            Ok(())
        });
        m.add_method("set_color", |_, this, c: Value| {
            let c = to_color(&c).ok_or_else(|| mlua::Error::runtime("set_color: bad colour"))?;
            let n = this.alive()?;
            if let Ok(mut l) = n.clone().try_cast::<Light3D>() {
                l.set_color(c);
            } else if let Ok(mut l) = n.try_cast::<Label3D>() {
                l.set_modulate(c);
            } else {
                return err("set_color: only lights and labels have a colour (use set_tint on models)");
            }
            Ok(())
        });
        m.add_method("set_energy", |_, this, e: f32| {
            match this.alive()?.try_cast::<Light3D>() {
                Ok(mut l) => l.set_param(godot::classes::light_3d::Param::ENERGY, e),
                Err(_) => return err("set_energy: not a light"),
            }
            Ok(())
        });
        m.add_method("set_model", |_, this, model: UserDataRef<LModel>| {
            match this.alive()?.try_cast::<MeshInstance3D>() {
                Ok(mut mi) => {
                    mi.set_mesh(&model.0.mesh);
                    mi.set_material_override(&model.0.material);
                }
                Err(_) => return err("set_model: not a model object"),
            }
            Ok(())
        });
        m.add_method("add", |_, this, child: UserDataRef<LObject>| {
            let mut c = child.alive()?;
            let parent = this.alive()?;
            c.reparent_ex(&parent).keep_global_transform(false).done();
            Ok(())
        });
        m.add_method("destroy", |_, this, ()| {
            if this.0.is_instance_valid() {
                this.0.clone().queue_free();
            }
            Ok(())
        });
    }
}

/// `obj:set_transform(position, rotation, scale)` as one transform: each nil part keeps the
/// object's current one. Same meaning as `set_position`, `set_rotation` (degrees) and `set_scale`
/// (scale along the object's own axes, then the rotation).
fn object_transform(n: &Gd<Node3D>, pos: &Value, rot: &Value, scale: &Value) -> LResult<Transform3D> {
    let part = |v: &Value, what: &str| -> LResult<Option<Vector3>> {
        match v {
            Value::Nil => Ok(None),
            v => to_vec(v).map(Some).ok_or_else(|| mlua::Error::runtime(format!("set_transform: bad {what}"))),
        }
    };
    let origin = match part(pos, "position")? {
        Some(p) => p,
        None => n.get_position(),
    };
    let rotation = match part(rot, "rotation")? {
        Some(r) => euler(r),
        None => Basis::from_euler(EulerOrder::YXZ, n.get_rotation()),
    };
    let scale = match part(scale, "scale")? {
        Some(s) => s,
        None => n.get_scale(),
    };
    Ok(Transform3D::new(rotation * Basis::from_scale(scale), origin))
}

/// Set `instance_tint` on every mesh under `node`.
fn tint_all(node: &Gd<Node>, c: Color) {
    if let Ok(mut mi) = node.clone().try_cast::<MeshInstance3D>() {
        mi.set_instance_shader_parameter("instance_tint", &c.to_variant());
    }
    for child in node.get_children().iter_shared() {
        tint_all(&child, c);
    }
}

// ---- helpers for the tables ----

/// Optional `{u0, v0, u1, v1}` table.
fn uv_rect(v: &Value) -> LResult<Option<[f32; 4]>> {
    match v {
        Value::Nil => Ok(None),
        Value::Table(t) => {
            let n: Vec<f32> = t.clone().sequence_values::<f32>().filter_map(Result::ok).collect();
            if n.len() == 4 { Ok(Some([n[0], n[1], n[2], n[3]])) } else { err("uv should be {u0, v0, u1, v1}") }
        }
        _ => err("uv should be {u0, v0, u1, v1}"),
    }
}

/// `b:box{from=…, to=…}` or `{size=…, position=…}`, with colour / uv / per-face overrides and
/// a rotation about `pivot` (default: its centre).
///
/// `vertex_color`: the colour the faces get when they don't set their own (`None` = the
/// box's `color`). `models.box` passes white and uses `color` as the model's tint instead, so
/// the colour isn't applied twice and can go above 1 to glow.
fn builder_box(b: &mut Builder, opts: &Table, vertex_color: Option<Color>) -> LResult<()> {
    let o = Opts(Some(opts));
    let (from, to) = if o.has("from") || o.has("to") {
        (o.vec("from", Vector3::ZERO)?, o.vec("to", Vector3::ONE)?)
    } else {
        let size = o.vec("size", Vector3::ONE)?;
        let c = o.vec("position", Vector3::ZERO)?;
        (c - size * 0.5, c + size * 0.5)
    };
    let pivot = o.vec("pivot", (from + to) * 0.5)?;
    let rot = euler(o.vec("rotation", Vector3::ZERO)?);
    let xf = Transform3D::new(Basis::IDENTITY, pivot) * Transform3D::new(rot, Vector3::ZERO) * Transform3D::new(Basis::IDENTITY, -pivot);
    let color = match vertex_color {
        Some(c) => c,
        None => o.color("color", Color::WHITE)?,
    };
    let uv = uv_rect(&o.raw("uv"))?.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let faces: Option<Table> = opts.get("faces")?;
    let mut per_face = Vec::new();
    for name in model::FACE_NAMES {
        let f = match faces.as_ref().map(|t| t.get::<Value>(name)).transpose()?.unwrap_or(Value::Nil) {
            Value::Nil => Some((uv, color)),
            Value::Boolean(false) => None,
            Value::Table(t) => {
                // Either a uv rectangle {u0, v0, u1, v1} or {uv=…, color=…}.
                if t.raw_len() == 4 {
                    Some((uv_rect(&Value::Table(t))?.unwrap(), color))
                } else {
                    let fo = Opts(Some(&t));
                    Some((uv_rect(&fo.raw("uv"))?.unwrap_or(uv), fo.color("color", color)?))
                }
            }
            _ => return err(format!("faces.{name} should be a uv rectangle, a table, or false")),
        };
        per_face.push((name, f));
    }
    b.cuboid(from, to, xf, &|name| per_face.iter().find(|(n, _)| *n == name).and_then(|(_, f)| *f));
    Ok(())
}

/// Surface look (texture, colour, shading) from an options table.
fn look_from(o: &Opts) -> LResult<Look> {
    let texture = match o.raw("texture") {
        Value::Nil => None,
        Value::UserData(ud) => Some(ud.borrow::<LTexture>().map_err(|_| mlua::Error::runtime("texture should be a texture"))?.0.clone()),
        _ => return err("texture should be a texture (textures.load or image:texture())"),
    };
    let d = Look::default();
    Ok(Look {
        texture,
        pixelated: o.boolean("pixelated", d.pixelated)?,
        tint: o.color("color", d.tint)?,
        emission: o.num("emission", d.emission)?,
        unshaded: o.boolean("unshaded", d.unshaded)?,
        roughness: o.num("roughness", d.roughness)?,
        metallic: o.num("metallic", d.metallic)?,
        cap: o.color("inside", d.cap)?,
        fog: o.boolean("fog", d.fog)?,
        cutout: if o.has("cutout") { Some(o.boolean("cutout", true)?) } else { None },
        sway: sway_from(&o.raw("sway"))?,
    })
}

/// `sway = true`, a number (the amount in metres) or `{amount, speed, music}`; nil/false = still.
fn sway_from(v: &Value) -> LResult<Option<model::Sway>> {
    let d = model::Sway::default();
    match v {
        Value::Nil | Value::Boolean(false) => Ok(None),
        Value::Boolean(true) => Ok(Some(d)),
        Value::Integer(n) => Ok(Some(model::Sway { amount: *n as f32, ..d })),
        Value::Number(n) => Ok(Some(model::Sway { amount: *n as f32, ..d })),
        Value::Table(t) => {
            let o = Opts(Some(t));
            Ok(Some(model::Sway { amount: o.num("amount", d.amount)?, speed: o.num("speed", d.speed)?, music: o.num("music", d.music)? }))
        }
        _ => err("sway should be true, a number (metres) or {amount = 0.05, speed = 0.5, music = 0}"),
    }
}

/// A part's `sway = weight` option: give the vertices it just added (from `start`) sway weights
/// by height, 0 at its bottom up to `weight` at its top.
fn part_sway(b: &mut Builder, o: &Opts, start: usize) -> LResult<()> {
    if o.has("sway") {
        let w = o.num("sway", 1.0)?;
        b.sway_by_height(start, w);
    }
    Ok(())
}

/// One model or a list of models; nil = none.
fn models_of(v: &Value) -> LResult<Vec<Model>> {
    match v {
        Value::UserData(ud) => Ok(vec![ud.borrow::<LModel>().map_err(|_| mlua::Error::runtime("expected a model"))?.0.clone()]),
        Value::Table(t) => t.clone().sequence_values::<UserDataRef<LModel>>().map(|m| m.map(|m| m.0.clone())).collect(),
        Value::Nil => Ok(Vec::new()),
        _ => err("expected a model or a list of models"),
    }
}

/// Particle burst settings from an options table (missing = defaults).
fn burst_from(o: &Opts) -> LResult<Burst> {
    let d = Burst::default();
    let mut models = models_of(&o.raw("models"))?;
    models.extend(models_of(&o.raw("model"))?);
    if models.is_empty() {
        return err("a burst needs model = … or models = {…}");
    }
    Ok(Burst {
        models,
        count: o.num("count", d.count as f32)?.max(0.0) as u32,
        speed: o.num("speed", d.speed)?,
        spread: o.num("spread", d.spread)?,
        up: o.num("up", d.up)?,
        gravity: o.num("gravity", d.gravity)?,
        lifetime: o.num("lifetime", d.lifetime)?.max(0.05),
        size: o.num("size", d.size)?,
        spin: o.num("spin", d.spin)?,
        bounce: o.num("bounce", d.bounce)?,
        floor: o.num("floor", d.floor)?,
    })
}

/// Play a sound, positional if `at` is given. `volume` in dB.
fn play_sound(s: &Gd<AudioStream>, o: Opts) -> LResult<()> {
    let at = if o.has("at") { Some(o.vec("at", Vector3::ZERO)?) } else { None };
    fx::play(s, at, o.num("volume", 0.0)?, o.num("pitch", 1.0)?);
    Ok(())
}

/// Load an ogg/mp3/wav from a mod file or an engine resource path.
fn load_sound(path: &str) -> LResult<Gd<AudioStream>> {
    let lower = path.to_ascii_lowercase();
    let loaded: Option<Gd<AudioStream>> = if model::read_bytes(path).is_some() {
        if lower.ends_with(".ogg") {
            AudioStreamOggVorbis::load_from_file(path).map(|s| s.upcast())
        } else if lower.ends_with(".wav") {
            AudioStreamWav::load_from_file(path).map(|s| s.upcast())
        } else if lower.ends_with(".mp3") {
            AudioStreamMp3::load_from_file(path).map(|s| s.upcast())
        } else {
            return err(format!("{path}: use .ogg, .wav or .mp3"));
        }
    } else if path.starts_with("res://") && godot::classes::ResourceLoader::singleton().exists(path) {
        godot::classes::ResourceLoader::singleton().load(path).and_then(|r| r.try_cast::<AudioStream>().ok())
    } else {
        return err(format!("{path}: not found"));
    };
    loaded.ok_or_else(|| mlua::Error::runtime(format!("{path}: can't read the sound")))
}

/// This mod's own branch of the mods' scene (hidden when another mod has the world).
fn scene_root(lua: &Lua) -> LResult<Gd<Node3D>> {
    let id = ctx(lua).id.clone();
    let shown = may(lua, Feature::World);
    if let Some(r) = with(|s| s.mod_roots.get(&id).filter(|r| r.is_instance_valid()).cloned()) {
        return Ok(r);
    }
    let mut root = with(|s| s.scene_root.clone()).ok_or_else(|| mlua::Error::runtime("the scene isn't ready"))?;
    let mut r = Node3D::new_alloc();
    r.set_name(&id);
    r.set_visible(shown);
    root.add_child(&r);
    with(|s| s.mod_roots.insert(id, r.clone()));
    Ok(r)
}

/// Put a new node in the mods' scene (under `parent` if given) and set it up from `opts`.
fn place(lua: &Lua, mut node: Gd<Node3D>, o: &Opts) -> LResult<LObject> {
    node.set_transform(transform_from(o)?);
    node.set_visible(o.boolean("visible", true)?);
    match o.raw("parent") {
        Value::Nil => scene_root(lua)?.add_child(&node),
        Value::UserData(ud) => {
            let parent = ud.borrow::<LObject>().map_err(|_| mlua::Error::runtime("parent should be an object"))?.alive()?;
            parent.clone().add_child(&node);
        }
        _ => return err("parent should be an object"),
    }
    let when = match o.string("when")?.as_deref() {
        None | Some("always") => When::Always,
        Some("song") => When::Song,
        Some("menu") => When::Menu,
        Some(w) => return err(format!("when should be \"always\", \"song\" or \"menu\", not {w:?}")),
    };
    if when != When::Always {
        // Start right for the phase we're in; the host flips it on phase changes.
        let in_song = with(|s| {
            s.phased.push((node.clone(), when));
            s.snap.phase != "menu" && !s.snap.phase.is_empty()
        });
        let shown = if when == When::Song { in_song } else { !in_song };
        node.set_visible(shown && o.boolean("visible", true)?);
    }
    if o.has("tint") {
        tint_all(&node.clone().upcast(), o.color("tint", Color::WHITE)?);
    }
    Ok(LObject(node))
}

/// `mod.files(path)` / `mod.folders(path)`: names in a folder of the mod (or `data/...`),
/// sorted; an empty list if it isn't there.
fn list_dir(lua: &Lua, path: &str, folders: bool) -> LResult<Table> {
    let p = ctx(lua).path(path.trim_end_matches('/'))?;
    if !godot::classes::DirAccess::dir_exists_absolute(&p) {
        return lua.create_table();
    }
    let mut names: Vec<String> = if folders {
        godot::classes::DirAccess::get_directories_at(&p).as_slice().iter().map(|s| s.to_string()).collect()
    } else {
        // Exported games list imported files as "x.png.import" / "x.png.remap": show "x.png".
        let mut v: Vec<String> = godot::classes::DirAccess::get_files_at(&p)
            .as_slice()
            .iter()
            .map(|s| s.to_string())
            .map(|s| s.strip_suffix(".import").or_else(|| s.strip_suffix(".remap")).map(str::to_string).unwrap_or(s))
            .collect();
        v.dedup();
        v
    };
    names.retain(|n| !n.starts_with('.'));
    names.sort();
    names.dedup();
    lua.create_sequence_from(names)
}

// ---- installing it all ----

/// Register every API global on a mod's Lua state.
pub fn install(lua: &Lua) -> LResult<()> {
    let g = lua.globals();
    g.set("api_version", super::API_VERSION)?;

    // mod: who am I
    {
        let c = ctx(lua);
        let t = lua.create_table()?;
        t.set("id", c.id.as_str())?;
        t.set("name", c.name.as_str())?;
        t.set("version", c.version.as_str())?;
        t.set("path", c.root.as_str())?;
        t.set("data_path", super::runtime::data_dir(&c.id))?;
        t.set("exists", lua.create_function(|lua, path: String| {
            let p = ctx(lua).path(&path)?;
            Ok(godot::classes::FileAccess::file_exists(&p))
        })?)?;
        t.set("files", lua.create_function(|lua, path: String| list_dir(lua, &path, false))?)?;
        t.set("folders", lua.create_function(|lua, path: String| list_dir(lua, &path, true))?)?;
        g.set("mod", t)?;
    }

    // log
    {
        let fmt = |args: &Variadic<Value>| -> String {
            args.iter()
                .map(|v| match v {
                    Value::String(s) => s.to_string_lossy(),
                    other => other.to_string().unwrap_or_else(|_| format!("{other:?}")),
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let log = lua.create_table()?;
        log.set("info", lua.create_function(move |lua, args: Variadic<Value>| {
            godot_print!("[mod {}] {}", ctx(lua).id, fmt(&args));
            Ok(())
        })?)?;
        log.set("warn", lua.create_function(move |lua, args: Variadic<Value>| {
            godot_warn!("[mod {}] {}", ctx(lua).id, fmt(&args));
            Ok(())
        })?)?;
        log.set("error", lua.create_function(move |lua, args: Variadic<Value>| {
            godot_error!("[mod {}] {}", ctx(lua).id, fmt(&args));
            Ok(())
        })?)?;
        let meta = lua.create_table()?;
        let info: Function = log.get("info")?;
        meta.set("__call", lua.create_function(move |_, args: Variadic<Value>| {
            // log(...) — the first argument is the log table itself.
            info.call::<()>(MultiValue::from_iter(args.into_iter().skip(1)))
        })?)?;
        log.set_metatable(Some(meta))?;
        g.set("print", log.get::<Function>("info")?)?;
        g.set("log", log)?;
    }

    // on(event, fn)
    g.set("on", lua.create_function(|lua, (event, f): (String, Function)| {
        const EVENTS: [&str; 17] = [
            "update", "song_start", "song_end", "pause", "resume", "menu", "beat", "note_spawn", "note_cut", "note_miss",
            "bomb_hit", "wall_hit", "light", "chart", "note_update", "unload", "setting",
        ];
        if !EVENTS.contains(&event.as_str()) {
            return err(format!("on: unknown event {event:?} (try one of: {})", EVENTS.join(", ")));
        }
        runtime::add_handler(lua, &event, f)
    })?)?;

    install_game(lua, &g)?;
    install_assets(lua, &g)?;
    install_notes_sabers(lua, &g)?;
    install_scene(lua, &g)?;
    install_misc(lua, &g)?;
    install_render(lua, &g)?;
    Ok(())
}

/// `game.*`: read-only state of the song and player.
fn install_game(lua: &Lua, g: &Table) -> LResult<()> {
    let game = lua.create_table()?;
    game.set("time", lua.create_function(|_, ()| Ok(with(|s| s.snap.time)))?)?;
    game.set("beat", lua.create_function(|_, ()| Ok(with(|s| s.snap.beat)))?)?;
    game.set("bpm", lua.create_function(|_, ()| Ok(with(|s| s.snap.bpm)))?)?;
    game.set("phase", lua.create_function(|_, ()| Ok(with(|s| s.snap.phase)))?)?;
    game.set("dt", lua.create_function(|_, ()| Ok(with(|s| s.snap.frame_dt)))?)?;
    game.set("song", lua.create_function(|lua, ()| {
        let Some(song) = with(|s| s.snap.song.clone()) else { return Ok(Value::Nil) };
        let t = lua.create_table()?;
        t.set("title", song.title)?;
        t.set("artist", song.artist)?;
        t.set("mapper", song.mapper)?;
        t.set("difficulty", song.difficulty)?;
        t.set("characteristic", song.characteristic)?;
        t.set("bpm", song.bpm)?;
        t.set("duration", song.duration)?;
        Ok(Value::Table(t))
    })?)?;
    game.set("score", lua.create_function(|lua, ()| {
        let s = with(|s| s.snap.clone());
        let t = lua.create_table()?;
        t.set("score", s.score)?;
        t.set("combo", s.combo)?;
        t.set("multiplier", s.multiplier)?;
        t.set("energy", s.energy)?;
        t.set("good", s.good)?;
        t.set("bad", s.bad)?;
        t.set("missed", s.missed)?;
        t.set("accuracy", s.accuracy)?;
        Ok(t)
    })?)?;
    game.set("add_score", lua.create_function(|lua, n: i64| {
        if !may(lua, Feature::Gameplay) {
            return Ok(());
        }
        with(|s| s.score_commands.push(super::ScoreCommand::AddScore(n)));
        Ok(())
    })?)?;
    game.set("add_energy", lua.create_function(|lua, e: f32| {
        if !may(lua, Feature::Gameplay) {
            return Ok(());
        }
        with(|s| s.score_commands.push(super::ScoreCommand::AddEnergy(e)));
        Ok(())
    })?)?;
    game.set("bands", lua.create_function(|lua, ()| {
        let b = with(|s| s.snap.bands);
        let t = lua.create_table()?;
        t.set("low", b[0])?;
        t.set("mid", b[1])?;
        t.set("high", b[2])?;
        Ok(t)
    })?)?;
    game.set("lights", lua.create_function(|lua, ()| {
        let l = with(|s| s.snap.lights);
        let t = lua.create_table()?;
        for (k, name) in ["back", "ring", "left", "right", "center", "left_extra", "right_extra"].into_iter().enumerate() {
            t.set(name, color_table(lua, l[k])?)?;
        }
        Ok(t)
    })?)?;
    game.set("head", lua.create_function(|lua, ()| vec_table(lua, with(|s| s.snap.head)))?)?;
    g.set("game", game)?;

    let colors = lua.create_table()?;
    colors.set("set", lua.create_function(|lua, (left, right): (Value, Value)| {
        if !may(lua, Feature::Colors) {
            return Ok(());
        }
        let current = with(|s| s.colors.unwrap_or([crate::note_field::LEFT_COLOR, crate::note_field::RIGHT_COLOR]));
        let l = if left.is_nil() { current[0] } else { to_color(&left).ok_or_else(|| mlua::Error::runtime("colors.set: bad left colour"))? };
        let r = if right.is_nil() { current[1] } else { to_color(&right).ok_or_else(|| mlua::Error::runtime("colors.set: bad right colour"))? };
        with(|s| {
            if s.colors != Some([l, r]) {
                s.colors = Some([l, r]);
                s.colors_generation += 1;
            }
        });
        Ok(())
    })?)?;
    colors.set("reset", lua.create_function(|lua, ()| {
        if !may_reset(lua, Feature::Colors) {
            return Ok(());
        }
        with(|s| {
            if s.colors.take().is_some() {
                s.colors_generation += 1;
            }
        });
        Ok(())
    })?)?;
    colors.set("get", lua.create_function(|lua, ()| {
        let c = with(|s| s.colors.unwrap_or(s.snap.colors));
        let t = lua.create_table()?;
        t.set("left", color_table(lua, c[0])?)?;
        t.set("right", color_table(lua, c[1])?)?;
        Ok(t)
    })?)?;
    g.set("colors", colors)?;
    Ok(())
}

const SOUND_SLOTS: [&str; 8] = ["cut", "cut_left", "cut_right", "bad_cut", "link", "bomb", "miss", "wall"];

/// `sounds`, `textures`, `image`, `models` and `colors`.
fn install_assets(lua: &Lua, g: &Table) -> LResult<()> {
    let sounds = lua.create_table()?;
    sounds.set("load", lua.create_function(|lua, path: String| {
        let p = ctx(lua).path(&path)?;
        Ok(LSound(load_sound(&p)?))
    })?)?;
    sounds.set("generate", lua.create_function(|_, opts: Table| {
        let o = Opts(Some(&opts));
        let duration = o.num("duration", 0.5)?.clamp(0.0, 30.0);
        let rate = o.num("rate", 22050.0)?.clamp(4000.0, 48000.0) as i32;
        let f: Function = opts.get("sample").map_err(|_| mlua::Error::runtime("sounds.generate: needs sample = function(t, i) return -1..1 end"))?;
        let n = (duration * rate as f32) as usize;
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let v: f32 = f.call((i as f64 / rate as f64, i))?;
            let s = (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let mut w = AudioStreamWav::new_gd();
        w.set_format(godot::classes::audio_stream_wav::Format::FORMAT_16_BITS);
        w.set_mix_rate(rate);
        w.set_stereo(false);
        w.set_data(&PackedByteArray::from(pcm.as_slice()));
        Ok(LSound(w.upcast()))
    })?)?;
    sounds.set("set", lua.create_function(|lua, (slot, v): (String, Value)| {
        if !SOUND_SLOTS.contains(&slot.as_str()) {
            return err(format!("sounds.set: unknown slot {slot:?} (try: {})", SOUND_SLOTS.join(", ")));
        }
        let allowed = if v.is_nil() { may_reset(lua, Feature::Sounds) } else { may(lua, Feature::Sounds) };
        if !allowed {
            return Ok(());
        }
        let takes: Vec<Gd<AudioStream>> = match v {
            Value::UserData(ud) => vec![ud.borrow::<LSound>()?.0.clone()],
            Value::Table(t) => t.sequence_values::<UserDataRef<LSound>>().map(|s| s.map(|s| s.0.clone())).collect::<LResult<_>>()?,
            Value::Nil => Vec::new(),
            _ => return err("sounds.set: give a sound or a list of sounds"),
        };
        with(|s| {
            let slots: Vec<&str> = if slot == "cut" { vec!["cut_left", "cut_right"] } else { vec![slot.as_str()] };
            for k in slots {
                if takes.is_empty() {
                    s.sounds.remove(k);
                } else {
                    s.sounds.insert(k.to_string(), takes.clone());
                }
            }
        });
        Ok(())
    })?)?;
    sounds.set("play", lua.create_function(|_, (snd, opts): (UserDataRef<LSound>, Option<Table>)| play_sound(&snd.0, Opts(opts.as_ref())))?)?;
    g.set("sounds", sounds)?;

    let textures = lua.create_table()?;
    textures.set("load", lua.create_function(|lua, path: String| {
        let p = ctx(lua).path(&path)?;
        let img = model::load_image(&p).map_err(mlua::Error::runtime)?;
        Ok(LTexture(model::texture_from_image(&img)))
    })?)?;
    g.set("textures", textures)?;

    let image = lua.create_table()?;
    image.set("new", lua.create_function(|_, (w, h, fill): (i32, i32, Option<Value>)| {
        if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
            return err("image.new: width and height must be 1–4096");
        }
        let mut img = Image::create_empty(w, h, false, godot::classes::image::Format::RGBA8).ok_or_else(|| mlua::Error::runtime("image.new failed"))?;
        if let Some(c) = fill.as_ref().and_then(to_color) {
            img.fill(c);
        }
        Ok(LImage(img))
    })?)?;
    image.set("load", lua.create_function(|lua, path: String| {
        let p = ctx(lua).path(&path)?;
        let mut img = model::load_image(&p).map_err(mlua::Error::runtime)?;
        if img.is_compressed() {
            img.decompress();
        }
        img.convert(godot::classes::image::Format::RGBA8);
        Ok(LImage(img))
    })?)?;
    g.set("image", image)?;

    let models = lua.create_table()?;
    models.set("builder", lua.create_function(|_, opts: Option<Table>| {
        let o = Opts(opts.as_ref());
        let mut b = Builder::new();
        if o.has("texture_size") {
            let s = o.raw("texture_size");
            let t = match &s {
                Value::Table(t) => t,
                _ => return err("texture_size should be {width, height}"),
            };
            b.uv_scale = Vector2::new(t.get::<f32>(1)?.max(1.0), t.get::<f32>(2)?.max(1.0));
        }
        Ok(LBuilder(RefCell::new(b)))
    })?)?;
    models.set("box", lua.create_function(|_, opts: Table| {
        let mut b = Builder::new();
        builder_box(&mut b, &opts, Some(Color::WHITE))?;
        Ok(LModel(b.build(&look_from(&Opts(Some(&opts)))?)))
    })?)?;
    models.set("load", lua.create_function(|lua, (path, opts): (String, Option<Table>)| {
        let p = ctx(lua).path(&path)?;
        let look = look_from(&Opts(opts.as_ref()))?;
        Ok(LModel(model::load_gltf(&p, &look).map_err(mlua::Error::runtime)?))
    })?)?;
    g.set("models", models)?;
    Ok(())
}

/// `notes.*` and `sabers.*`: replace and restyle notes and sabers.
/// The note models given to `notes.set_model`: one model, or a list whose entries are models
/// or `{model = …, weight = 1, particles = {…}, size, rotation, offset, scale}` tables (their
/// own fields override the call's options `o`).
fn note_variants(m: &Value, o: &Opts) -> LResult<Vec<NoteVariant>> {
    // One entry: the model and the options that place it (its own table, then the call's).
    let variant = |model: &Model, own: Option<&Table>| -> LResult<NoteVariant> {
        let mine = Opts(own);
        let pick = |k: &str| if mine.has(k) { mine.raw(k) } else { o.raw(k) };
        let num = |k: &str, d: f32| -> LResult<f32> {
            match pick(k) {
                Value::Nil => Ok(d),
                Value::Integer(n) => Ok(n as f32),
                Value::Number(n) => Ok(n as f32),
                _ => err(format!("{k} should be a number")),
            }
        };
        let vec = |k: &str| -> LResult<Vector3> {
            match pick(k) {
                Value::Nil => Ok(Vector3::ZERO),
                v => to_vec(&v).ok_or_else(|| mlua::Error::runtime(format!("{k} should be a vector like {{x=0, y=1, z=0}}"))),
            }
        };
        // Notes are cut in two: the material must be able to hide one side of the cut.
        let model = model.cuttable();
        let fit = match pick("size") {
            Value::Boolean(false) => Transform3D::IDENTITY,
            _ => model.fit(num("size", 0.5)?),
        };
        let local = Transform3D::new(euler(vec("rotation")?).scaled(Vector3::splat(num("scale", 1.0)?)), vec("offset")?) * fit;
        let particles = match mine.raw("particles") {
            Value::Nil => None,
            Value::Table(t) => Some(burst_from(&Opts(Some(&t)))?),
            _ => return err("particles should be a table like {model = …, count = 6}"),
        };
        Ok(NoteVariant { model, local, weight: mine.num("weight", 1.0)?.max(0.0), particles })
    };
    let out = match m {
        Value::UserData(ud) => vec![variant(&ud.borrow::<LModel>().map_err(|_| mlua::Error::runtime("notes.set_model: expected a model"))?.0, None)?],
        Value::Table(list) => {
            let mut out = Vec::new();
            for entry in list.clone().sequence_values::<Value>() {
                match entry? {
                    Value::UserData(ud) => out.push(variant(&ud.borrow::<LModel>().map_err(|_| mlua::Error::runtime("notes.set_model: the list should hold models"))?.0, None)?),
                    Value::Table(t) => {
                        let model = t.get::<UserDataRef<LModel>>("model").map_err(|_| mlua::Error::runtime("notes.set_model: each table in the list needs model = …"))?;
                        out.push(variant(&model.0, Some(&t))?);
                    }
                    _ => return err("notes.set_model: the list should hold models or {model = …} tables"),
                }
            }
            out
        }
        _ => return err("notes.set_model: expected a model or a list of models"),
    };
    if out.is_empty() {
        return err("notes.set_model: the list is empty");
    }
    if out.iter().all(|v| v.weight <= 0.0) {
        return err("notes.set_model: every weight is 0");
    }
    Ok(out)
}

fn install_notes_sabers(lua: &Lua, g: &Table) -> LResult<()> {
    let notes = lua.create_table()?;
    notes.set("set_model", lua.create_function(|lua, (target, m, opts): (String, Value, Option<Table>)| {
        let o = Opts(opts.as_ref());
        let slots: Vec<usize> = match target.as_str() {
            "bomb" => vec![BOMB_SLOT],
            t => hand_index(t).map_err(|_| mlua::Error::runtime(format!("notes.set_model: target should be \"left\", \"right\", \"both\" or \"bomb\", not {t:?}")))?,
        };
        let variants = note_variants(&m, &o)?;
        let cut = match o.string("cut")?.as_deref() {
            None | Some("split") => CutMode::Split,
            Some("vanish") => CutMode::Vanish,
            Some(c) => return err(format!("cut should be \"split\" or \"vanish\", not {c:?}")),
        };
        let particles = match o.raw("particles") {
            Value::Nil => None,
            Value::Table(t) => Some(burst_from(&Opts(Some(&t)))?),
            _ => return err("particles should be a table like {model = …, count = 6}"),
        };
        let style = NoteStyle {
            variants,
            upright: o.boolean("upright", true)?,
            arrow: o.boolean("arrow", true)?,
            cut,
            sparks: o.boolean("sparks", false)?,
            flash: o.boolean("flash", true)?,
            particles,
        };
        let feature = |k: usize| if k == BOMB_SLOT { Feature::Bombs } else { Feature::Notes };
        let slots: Vec<usize> = slots.into_iter().filter(|&k| may(lua, feature(k))).collect();
        if slots.is_empty() {
            return Ok(());
        }
        with(|s| {
            for k in slots {
                s.notes[k] = Some(style.clone());
            }
            s.generation += 1;
        });
        Ok(())
    })?)?;
    notes.set("set_jelly", lua.create_function(|lua, (on, opts): (bool, Option<Table>)| {
        if !(if on { may(lua, Feature::Notes) } else { may_reset(lua, Feature::Notes) }) {
            return Ok(());
        }
        let jelly = if on {
            let o = Opts(opts.as_ref());
            Some(JellyOptions {
                wobble: o.num("wobble", 1.0)?.clamp(0.0, 3.0),
                splats: o.boolean("splats", true)?,
            })
        } else {
            None
        };
        with(|s| {
            s.jelly = jelly;
            s.generation += 1;
        });
        Ok(())
    })?)?;
    notes.set("reset", lua.create_function(|lua, target: Option<String>| {
        let (notes, bombs) = (may_reset(lua, Feature::Notes), may_reset(lua, Feature::Bombs));
        with(|s| {
            match target.as_deref() {
                Some("left") if notes => s.notes[0] = None,
                Some("right") if notes => s.notes[1] = None,
                Some("both") if notes => {
                    s.notes[0] = None;
                    s.notes[1] = None;
                }
                Some("bomb") if bombs => s.notes[BOMB_SLOT] = None,
                None => {
                    if notes {
                        s.notes[0] = None;
                        s.notes[1] = None;
                        s.jelly = None;
                    }
                    if bombs {
                        s.notes[BOMB_SLOT] = None;
                    }
                }
                _ => {}
            }
            s.generation += 1;
        });
        Ok(())
    })?)?;
    g.set("notes", notes)?;

    let sabers = lua.create_table()?;
    sabers.set("set_model", lua.create_function(|lua, (hand, m, opts): (String, UserDataRef<LModel>, Option<Table>)| {
        if !may(lua, Feature::Sabers) {
            return Ok(());
        }
        let o = Opts(opts.as_ref());
        let look = SaberLook {
            model: m.0.clone(),
            local: Transform3D::new(euler(o.vec("rotation", Vector3::ZERO)?).scaled(Vector3::splat(o.num("scale", 1.0)?)), o.vec("offset", Vector3::ZERO)?),
            trail: o.boolean("trail", true)?,
            light: o.num("light", 0.3)?.max(0.0),
        };
        let hands = hand_index(&hand)?;
        with(|s| {
            for k in hands {
                s.sabers[k] = Some(look.clone());
            }
            s.generation += 1;
        });
        Ok(())
    })?)?;
    sabers.set("reset", lua.create_function(|lua, hand: Option<String>| {
        let hands = hand_index(hand.as_deref().unwrap_or("both"))?;
        if !may_reset(lua, Feature::Sabers) {
            return Ok(());
        }
        with(|s| {
            for k in hands {
                s.sabers[k] = None;
            }
            s.generation += 1;
        });
        Ok(())
    })?)?;
    sabers.set("pulse", lua.create_function(|_, (hand, strength, seconds): (String, Option<f32>, Option<f32>)| {
        let hands = hand_index(&hand)?;
        with(|s| {
            for k in hands {
                s.pulses.push((k, strength.unwrap_or(0.5).clamp(0.0, 1.0), seconds.unwrap_or(0.05).clamp(0.0, 2.0)));
            }
        });
        Ok(())
    })?)?;
    sabers.set("tip", lua.create_function(|lua, hand: String| {
        let k = hand_index(&hand)?[0];
        vec_table(lua, with(|s| s.snap.blades[k].1))
    })?)?;
    sabers.set("base", lua.create_function(|lua, hand: String| {
        let k = hand_index(&hand)?[0];
        vec_table(lua, with(|s| s.snap.blades[k].0))
    })?)?;
    g.set("sabers", sabers)?;
    Ok(())
}

/// `scene.*` and `fx.*`: spawn objects, lights, environment, particles.
fn install_scene(lua: &Lua, g: &Table) -> LResult<()> {
    let scene = lua.create_table()?;
    scene.set("spawn", lua.create_function(|lua, (m, opts): (Value, Option<Table>)| {
        let node: Gd<Node3D> = match &m {
            Value::Nil => Node3D::new_alloc(),
            Value::UserData(ud) => ud.borrow::<LModel>().map_err(|_| mlua::Error::runtime("scene.spawn: give a model (or nil for an empty group)"))?.0.instance().upcast(),
            _ => return err("scene.spawn: give a model (or nil for an empty group)"),
        };
        place(lua, node, &Opts(opts.as_ref()))
    })?)?;
    scene.set("group", lua.create_function(|lua, opts: Option<Table>| place(lua, Node3D::new_alloc(), &Opts(opts.as_ref())))?)?;
    scene.set("label", lua.create_function(|lua, (text, opts): (String, Option<Table>)| {
        let o = Opts(opts.as_ref());
        let mut l = Label3D::new_alloc();
        l.set_text(&text);
        l.set_font_size(o.num("size", 64.0)? as i32);
        l.set_pixel_size(o.num("pixel_size", 0.004)?);
        l.set_outline_size(o.num("outline", 8.0)? as i32);
        l.set_modulate(o.color("color", Color::WHITE)?);
        if o.boolean("billboard", false)? {
            l.set_billboard_mode(BillboardMode::ENABLED);
        }
        if let Some(f) = crate::fonts::hud_font() {
            l.set_font(&f);
        }
        crate::fonts::configure_label_3d(&mut l);
        place(lua, l.upcast(), &o)
    })?)?;
    scene.set("light", lua.create_function(|lua, opts: Option<Table>| {
        let o = Opts(opts.as_ref());
        let mut light: Gd<Light3D> = match o.string("type")?.as_deref() {
            None | Some("omni") => {
                let mut l = OmniLight3D::new_alloc();
                l.set_param(godot::classes::light_3d::Param::RANGE, o.num("range", 6.0)?);
                l.upcast()
            }
            Some("spot") => {
                let mut l = SpotLight3D::new_alloc();
                l.set_param(godot::classes::light_3d::Param::RANGE, o.num("range", 10.0)?);
                l.set_param(godot::classes::light_3d::Param::SPOT_ANGLE, o.num("angle", 30.0)?);
                l.upcast()
            }
            Some("directional") => DirectionalLight3D::new_alloc().upcast(),
            Some(t) => return err(format!("light type should be \"omni\", \"spot\" or \"directional\", not {t:?}")),
        };
        light.set_color(o.color("color", Color::WHITE)?);
        light.set_param(godot::classes::light_3d::Param::ENERGY, o.num("energy", 1.0)?);
        light.set_shadow(false);
        place(lua, light.upcast(), &o)
    })?)?;
    scene.set("hide", lua.create_function(|lua, names: Variadic<String>| {
        for n in names.iter() {
            if !HIDEABLE.iter().any(|(k, _)| k == n) {
                return err(format!("scene.hide: unknown part {n:?} (try: arena, track, hall, floor)"));
            }
        }
        if !may(lua, Feature::World) {
            return Ok(());
        }
        with(|s| {
            s.hidden.extend(names.iter().cloned());
            s.generation += 1;
        });
        Ok(())
    })?)?;
    scene.set("show", lua.create_function(|lua, names: Variadic<String>| {
        if !may_reset(lua, Feature::World) {
            return Ok(());
        }
        with(|s| {
            for n in names.iter() {
                s.hidden.remove(n);
            }
            s.generation += 1;
        });
        Ok(())
    })?)?;
    scene.set("environment", lua.create_function(|lua, opts: Table| {
        if !may(lua, Feature::World) {
            return Ok(());
        }
        set_environment(lua, &Opts(Some(&opts)))
    })?)?;
    g.set("scene", scene)?;

    let fxt = lua.create_table()?;
    fxt.set("burst", lua.create_function(|_, opts: Table| {
        let o = Opts(Some(&opts));
        let b = burst_from(&o)?;
        fx::burst(&b, o.vec("at", Vector3::ZERO)?, o.vec("direction", Vector3::ZERO)?);
        Ok(())
    })?)?;
    g.set("fx", fxt)?;
    Ok(())
}

/// `scene.environment{…}`: background / sky, ambient light, the sun, fog.
fn set_environment(lua: &Lua, o: &Opts) -> LResult<()> {
    let (env, sun) = with(|s| (s.environment.clone(), s.key_light.clone()));
    let root = Some(scene_root(lua)?);
    let Some(mut env) = env else { return err("scene.environment: not ready yet") };
    with(|s| s.env_override = true);
    if o.has("background") {
        let c = o.color("background", Color::BLACK)?;
        env.set_bg_color(c);
        godot::classes::RenderingServer::singleton().set_default_clear_color(c);
    }
    if o.has("ambient") {
        env.set_ambient_light_color(o.color("ambient", Color::BLACK)?);
    }
    if o.has("ambient_energy") {
        env.set_ambient_light_energy(o.num("ambient_energy", 1.0)?);
    }
    match o.raw("sky") {
        Value::Nil => {}
        Value::Boolean(false) => {
            if let Some(mut sky) = with(|s| s.sky.take()) {
                sky.queue_free();
            }
        }
        Value::Table(t) => {
            let so = Opts(Some(&t));
            let mut sky = match with(|s| s.sky.clone()) {
                Some(s) => s,
                None => {
                    let mut mesh = godot::classes::SphereMesh::new_gd();
                    mesh.set_radius(180.0);
                    mesh.set_height(360.0);
                    mesh.set_radial_segments(32);
                    mesh.set_rings(16);
                    let mut n = MeshInstance3D::new_alloc();
                    n.set_mesh(&mesh);
                    n.set_material_override(&crate::mesh_build::shader_material("mod_sky.gdshader"));
                    n.set_cast_shadows_setting(godot::classes::geometry_instance_3d::ShadowCastingSetting::OFF);
                    n.set_custom_aabb(Aabb::new(Vector3::splat(-200.0), Vector3::splat(400.0)));
                    let Some(mut root) = root.clone() else { return err("scene.environment: not ready yet") };
                    root.add_child(&n);
                    let n = n.upcast::<Node3D>();
                    with(|s| s.sky = Some(n.clone()));
                    n
                }
            };
            if let Ok(mi) = sky.clone().try_cast::<MeshInstance3D>() {
                if let Some(mut m) = mi.get_material_override().and_then(|m| m.try_cast::<godot::classes::ShaderMaterial>().ok()) {
                    for (k, param, d) in [
                        ("top", "top_color", Color::from_rgb(0.35, 0.55, 0.95)),
                        ("horizon", "horizon_color", Color::from_rgb(0.7, 0.82, 1.0)),
                        ("ground", "ground_color", Color::from_rgb(0.25, 0.3, 0.35)),
                    ] {
                        m.set_shader_parameter(param, &so.color(k, d)?.to_variant());
                    }
                    m.set_shader_parameter("sharpness", &so.num("sharpness", 2.5)?.to_variant());
                }
            }
            sky.set_visible(true);
        }
        _ => return err("sky should be {top=…, horizon=…, ground=…} or false"),
    }
    match o.raw("sun") {
        Value::Nil => {}
        Value::Table(t) => {
            let so = Opts(Some(&t));
            if let Some(mut sun) = sun {
                sun.set_color(so.color("color", Color::WHITE)?);
                sun.set_param(godot::classes::light_3d::Param::ENERGY, so.num("energy", 1.0)?);
                if so.has("rotation") {
                    sun.set_rotation_degrees(so.vec("rotation", Vector3::ZERO)?);
                }
            }
        }
        _ => return err("sun should be {color=…, energy=…, rotation=…}"),
    }
    let mut rs = godot::classes::RenderingServer::singleton();
    match o.raw("fog") {
        Value::Nil => {}
        Value::Boolean(false) => rs.global_shader_parameter_set("mod_fog_color", &Color::from_rgba(0.0, 0.0, 0.0, 0.0).to_variant()),
        Value::Table(t) => {
            let fo = Opts(Some(&t));
            let mut c = fo.color("color", Color::from_rgb(0.7, 0.8, 0.9))?;
            c.a = fo.num("amount", 1.0)?.clamp(0.0, 1.0);
            rs.global_shader_parameter_set("mod_fog_color", &c.to_variant());
            rs.global_shader_parameter_set("mod_fog_range", &Vector2::new(fo.num("from", 30.0)?, fo.num("to", 120.0)?).to_variant());
        }
        _ => return err("fog should be {color=…, from=…, to=…} or false"),
    }
    Ok(())
}

/// `input`, `storage` and the remaining small globals.
fn install_misc(lua: &Lua, g: &Table) -> LResult<()> {
    let input = lua.create_table()?;
    input.set("button", lua.create_function(|_, (hand, name): (String, String)| {
        let k = hand_index(&hand)?[0];
        let b = match name.as_str() {
            "trigger" => 0,
            "grip" => 1,
            "primary" | "a" | "x" => 2,
            "secondary" | "b" | "y" => 3,
            _ => return err("input.button: name should be \"trigger\", \"grip\", \"primary\" or \"secondary\""),
        };
        Ok(with(|s| s.snap.buttons[k][b]))
    })?)?;
    g.set("input", input)?;

    let storage = lua.create_table()?;
    storage.set("get", lua.create_function(|lua, key: String| {
        let id = ctx(lua).id.clone();
        let data = super::host::storage_load(&id);
        match data.get(&key) {
            Some(v) => json_to_lua(lua, v),
            None => Ok(Value::Nil),
        }
    })?)?;
    storage.set("set", lua.create_function(|lua, (key, value): (String, Value)| {
        let id = ctx(lua).id.clone();
        let mut data = super::host::storage_load(&id);
        if value.is_nil() {
            data.remove(&key);
        } else {
            data.insert(key, lua_to_json(&value, 0)?);
        }
        super::host::storage_save(&id, &data).map_err(mlua::Error::runtime)
    })?)?;
    g.set("storage", storage)?;
    install_settings(lua, &g)?;
    Ok(())
}

// ---- settings: the mod's panel in the Mods menu ----

use super::settings::{self, Item, Kind};

const SETTINGS_CB_KEY: &str = "jello.settings_cb";

/// Setting value to a Lua value.
fn setting_to_lua(lua: &Lua, v: &settings::Value) -> LResult<Value> {
    Ok(match v {
        settings::Value::Bool(b) => Value::Boolean(*b),
        settings::Value::Number(n) => Value::Number(*n),
        settings::Value::Text(t) => Value::String(lua.create_string(t)?),
    })
}

/// Lua value to a setting value; `None` for unsupported types.
fn setting_from_lua(v: &Value) -> Option<settings::Value> {
    match v {
        Value::Boolean(b) => Some(settings::Value::Bool(*b)),
        Value::Integer(n) => Some(settings::Value::Number(*n as f64)),
        Value::Number(n) => Some(settings::Value::Number(*n)),
        Value::String(s) => s.to_str().ok().map(|s| settings::Value::Text(s.to_string())),
        _ => None,
    }
}

/// Add a control from Lua: remember its function (`changed` or `press`) and return its value.
fn add_setting(lua: &Lua, item: Item, callback: Option<Function>) -> LResult<Value> {
    let id = ctx(lua).id.clone();
    let value = item.value.clone();
    let index = settings::add(&id, item).map_err(mlua::Error::runtime)?;
    if let Some(f) = callback {
        let cbs: Table = match lua.named_registry_value::<Value>(SETTINGS_CB_KEY)? {
            Value::Table(t) => t,
            _ => {
                let t = lua.create_table()?;
                lua.set_named_registry_value(SETTINGS_CB_KEY, t.clone())?;
                t
            }
        };
        cbs.raw_set(index + 1, f)?;
    }
    match value {
        Some(v) => setting_to_lua(lua, &v),
        None => Ok(Value::Nil),
    }
}

/// The function a control was given (`changed` / `press`), if any.
pub fn setting_callback(lua: &Lua, index: usize) -> Option<Function> {
    let cbs: Table = lua.named_registry_value(SETTINGS_CB_KEY).ok()?;
    cbs.raw_get::<Option<Function>>(index + 1).ok().flatten()
}

/// Public wrapper of `setting_to_lua` for the settings menu.
pub fn setting_value_to_lua(lua: &Lua, v: &settings::Value) -> LResult<Value> {
    setting_to_lua(lua, v)
}

/// `settings.*`: controls a mod adds to its settings panel.
fn install_settings(lua: &Lua, g: &Table) -> LResult<()> {
    let t = lua.create_table()?;
    // The common parts of every control that has a value.
    fn valued(lua: &Lua, o: &Table, kind: Kind, default: settings::Value) -> LResult<(Item, Option<Function>)> {
        let o2 = Opts(Some(o));
        let key = o2.string("id")?.ok_or_else(|| mlua::Error::runtime("settings: every control with a value needs an id"))?;
        if key.is_empty() {
            return err("settings: the id can't be empty");
        }
        let label = o2.string("label")?.unwrap_or_else(|| key.clone());
        let saved = settings::load_saved(&ctx(lua).id);
        let value = settings::initial(&kind, saved.get(&key), default);
        let reload = o2.boolean("reload", false)?;
        let f = o.raw_get::<Option<Function>>("changed")?;
        Ok((Item { key, label, kind, value: Some(value), reload }, f))
    }
    t.set("header", lua.create_function(|lua, text: String| {
        add_setting(lua, Item { key: String::new(), label: text, kind: Kind::Header, value: None, reload: false }, None)
    })?)?;
    t.set("text", lua.create_function(|lua, text: String| {
        add_setting(lua, Item { key: String::new(), label: text, kind: Kind::Text, value: None, reload: false }, None)
    })?)?;
    t.set("toggle", lua.create_function(|lua, o: Table| {
        let default = Opts(Some(&o)).boolean("default", false)?;
        let (item, f) = valued(lua, &o, Kind::Toggle, settings::Value::Bool(default))?;
        add_setting(lua, item, f)
    })?)?;
    t.set("slider", lua.create_function(|lua, o: Table| {
        let p = Opts(Some(&o));
        let (min, max) = (p.num("min", 0.0)? as f64, p.num("max", 1.0)? as f64);
        if !(max > min) {
            return err("settings.slider: max must be bigger than min");
        }
        let step = p.num("step", 0.0)?.max(0.0) as f64;
        let unit = p.string("unit")?.unwrap_or_default();
        let default = p.num("default", min as f32)? as f64;
        let kind = Kind::Slider { min, max, step, unit };
        let default = settings::normalize(&kind, &settings::Value::Number(default)).unwrap_or(settings::Value::Number(min));
        let (item, f) = valued(lua, &o, kind, default)?;
        add_setting(lua, item, f)
    })?)?;
    t.set("choice", lua.create_function(|lua, o: Table| {
        let options: Vec<String> = match o.raw_get::<Value>("options")? {
            Value::Table(list) => list.sequence_values::<Value>().filter_map(Result::ok).filter_map(|v| match v {
                Value::String(s) => s.to_str().ok().map(|s| s.to_string()),
                Value::Integer(n) => Some(n.to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }).collect(),
            _ => return err("settings.choice: options must be a list, like {\"Small\", \"Big\"}"),
        };
        if options.is_empty() {
            return err("settings.choice: no options");
        }
        if options.len() > 256 {
            return err("settings.choice: at most 256 options");
        }
        let kind = Kind::Choice { options: options.clone() };
        let default = match o.raw_get::<Value>("default")? {
            Value::Nil => None,
            v => setting_from_lua(&v).and_then(|v| settings::normalize(&kind, &v)),
        }
        .unwrap_or(settings::Value::Text(options[0].clone()));
        let (item, f) = valued(lua, &o, kind, default)?;
        add_setting(lua, item, f)
    })?)?;
    t.set("button", lua.create_function(|lua, o: Table| {
        let p = Opts(Some(&o));
        let label = p.string("label")?.ok_or_else(|| mlua::Error::runtime("settings.button: needs a label"))?;
        let key = p.string("id")?.unwrap_or_default();
        let reload = p.boolean("reload", false)?;
        let f = o.raw_get::<Option<Function>>("press")?;
        add_setting(lua, Item { key, label, kind: Kind::Button, value: None, reload }, f)
    })?)?;
    t.set("get", lua.create_function(|lua, key: String| {
        let id = ctx(lua).id.clone();
        match settings::value(&id, &key) {
            Some(v) => setting_to_lua(lua, &v),
            None => Ok(Value::Nil),
        }
    })?)?;
    t.set("set", lua.create_function(|lua, (key, v): (String, Value)| {
        let id = ctx(lua).id.clone();
        let index = settings::index_of(&id, &key).ok_or_else(|| mlua::Error::runtime(format!("settings.set: no setting called {key:?}")))?;
        let v = setting_from_lua(&v).ok_or_else(|| mlua::Error::runtime("settings.set: bad value"))?;
        match settings::set(&id, index, v) {
            Some(v) => setting_to_lua(lua, &v),
            None => err(format!("settings.set: that value doesn't fit {key:?}")),
        }
    })?)?;
    g.set("settings", t)
}

/// JSON (from `storage`) to Lua values.
fn json_to_lua(lua: &Lua, v: &serde_json::Value) -> LResult<Value> {
    use serde_json::Value as J;
    Ok(match v {
        J::Null => Value::Nil,
        J::Bool(b) => Value::Boolean(*b),
        J::Number(n) => n.as_i64().map(Value::Integer).unwrap_or_else(|| Value::Number(n.as_f64().unwrap_or(0.0))),
        J::String(s) => Value::String(lua.create_string(s)?),
        J::Array(a) => {
            let t = lua.create_table()?;
            for x in a {
                t.raw_push(json_to_lua(lua, x)?)?;
            }
            Value::Table(t)
        }
        J::Object(o) => {
            let t = lua.create_table()?;
            for (k, x) in o {
                t.raw_set(k.as_str(), json_to_lua(lua, x)?)?;
            }
            Value::Table(t)
        }
    })
}

/// Lua value to JSON for `storage`; tables nested over 32 deep are refused.
fn lua_to_json(v: &Value, depth: u32) -> LResult<serde_json::Value> {
    use serde_json::Value as J;
    if depth > 32 {
        return err("storage: too deeply nested");
    }
    Ok(match v {
        Value::Nil => J::Null,
        Value::Boolean(b) => J::Bool(*b),
        Value::Integer(n) => J::from(*n),
        Value::Number(n) => serde_json::Number::from_f64(*n).map_or(J::Null, J::Number),
        Value::String(s) => J::String(s.to_str()?.to_string()),
        Value::Table(t) => {
            let len = t.raw_len();
            if len > 0 {
                J::Array(t.clone().sequence_values::<Value>().map(|x| x.and_then(|x| lua_to_json(&x, depth + 1))).collect::<LResult<_>>()?)
            } else {
                let mut m = serde_json::Map::new();
                for pair in t.clone().pairs::<String, Value>() {
                    let (k, x) = pair?;
                    m.insert(k, lua_to_json(&x, depth + 1)?);
                }
                J::Object(m)
            }
        }
        _ => return err("storage: only numbers, strings, booleans and tables can be saved"),
    })
}

// ---- render: shader passes and post-processing ----

/// A full-screen shader pass (`render.pass{…}`); `None` when the player switched this mod's
/// effects off (the object still works, it just does nothing).
struct LPass {
    id: Option<u64>,
    params: Vec<(String, super::render::ParamKind)>,
}

/// Lua value to a shader parameter (float, colour or vector), padded to 4 floats.
fn param_value(v: &Value) -> Option<(super::render::ParamKind, [f32; 4])> {
    use super::render::ParamKind;
    match v {
        Value::Integer(n) => Some((ParamKind::Float, [*n as f32, 0.0, 0.0, 0.0])),
        Value::Number(n) => Some((ParamKind::Float, [*n as f32, 0.0, 0.0, 0.0])),
        Value::Boolean(b) => Some((ParamKind::Float, [if *b { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0])),
        Value::String(_) => to_color(v).map(|c| (ParamKind::Color, [c.r, c.g, c.b, c.a])),
        Value::Table(t) => {
            if t.contains_key("r").unwrap_or(false) {
                return to_color(v).map(|c| (ParamKind::Color, [c.r, c.g, c.b, c.a]));
            }
            let get = |k: &str, i: i64| -> Option<f32> {
                t.raw_get::<Option<f32>>(k).ok().flatten().or_else(|| t.raw_get::<Option<f32>>(i).ok().flatten())
            };
            let (x, y) = (get("x", 1)?, get("y", 2)?);
            match get("z", 3) {
                Some(z) => match get("w", 4) {
                    Some(w) => Some((ParamKind::Color, [x, y, z, w])),
                    None => Some((ParamKind::Vec3, [x, y, z, 0.0])),
                },
                None => Some((ParamKind::Vec2, [x, y, 0.0, 0.0])),
            }
        }
        _ => None,
    }
}

/// Shader parameter back to Lua, by kind.
fn param_to_lua(lua: &Lua, kind: super::render::ParamKind, v: [f32; 4]) -> LResult<Value> {
    use super::render::ParamKind;
    Ok(match kind {
        ParamKind::Float => Value::Number(v[0] as f64),
        ParamKind::Vec2 | ParamKind::Vec3 => {
            let t = lua.create_table()?;
            t.set("x", v[0])?;
            t.set("y", v[1])?;
            if kind == ParamKind::Vec3 {
                t.set("z", v[2])?;
            }
            Value::Table(t)
        }
        ParamKind::Color => Value::Table(color_table(lua, Color::from_rgba(v[0], v[1], v[2], v[3]))?),
    })
}

impl UserData for LPass {
    /// Shader-parameter and toggle calls on a render pass.
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("set", |_, this, (name, v): (String, Value)| {
            let Some(slot) = this.params.iter().position(|(n, _)| *n == name) else {
                return err(format!("pass:set: no parameter {name:?} (declare it in params = {{…}})"));
            };
            let kind = this.params[slot].1;
            let (got, mut vals) = param_value(&v).ok_or_else(|| mlua::Error::runtime(format!("pass:set: bad value for {name:?}")))?;
            if got != kind && !(kind == super::render::ParamKind::Color && got == super::render::ParamKind::Vec3) {
                return err(format!("pass:set: {name:?} takes the same kind of value it was declared with"));
            }
            if kind == super::render::ParamKind::Color && got == super::render::ParamKind::Vec3 {
                vals[3] = 1.0;
            }
            if let Some(id) = this.id {
                super::render::set_value(id, slot, vals);
            }
            Ok(())
        });
        m.add_method("get", |lua, this, name: String| {
            let Some(slot) = this.params.iter().position(|(n, _)| *n == name) else { return Ok(Value::Nil) };
            match this.id.and_then(|id| super::render::value(id, slot)) {
                Some(v) => param_to_lua(lua, this.params[slot].1, v),
                None => Ok(Value::Nil),
            }
        });
        m.add_method("set_enabled", |_, this, on: bool| {
            if let Some(id) = this.id {
                super::render::set_enabled(id, on);
            }
            Ok(())
        });
        m.add_method("enabled", |_, this, ()| Ok(this.id.is_some_and(super::render::enabled)));
        m.add_method_mut("remove", |_, this, ()| {
            if let Some(id) = this.id.take() {
                super::render::remove(id);
            }
            Ok(())
        });
    }
}

/// `render.*`: custom post-processing passes.
fn install_render(lua: &Lua, g: &Table) -> LResult<()> {
    use super::render::{self, ParamKind, Pass, MAX_PARAMS};
    let t = lua.create_table()?;
    t.set("pass", lua.create_function(|lua, opts: Table| {
        let o = Opts(Some(&opts));
        let code = match (o.string("shader")?, o.string("code")?) {
            (Some(path), _) => {
                let p = ctx(lua).path(&path)?;
                let bytes = model::read_bytes(&p).ok_or_else(|| mlua::Error::runtime(format!("render.pass: {path} not found in the mod")))?;
                String::from_utf8(bytes).map_err(|_| mlua::Error::runtime(format!("render.pass: {path} isn't text")))?
            }
            (None, Some(code)) => code,
            (None, None) => return err("render.pass: give shader = \"shaders/x.frag\" or code = [[ … ]]"),
        };
        // Parameters, in a stable order (sorted by name) so their slots don't shuffle.
        let mut params: Vec<(String, ParamKind)> = Vec::new();
        let mut values = [[0f32; 4]; MAX_PARAMS];
        if let Value::Table(pt) = o.raw("params") {
            let mut pairs: Vec<(String, Value)> = pt.pairs::<String, Value>().collect::<LResult<_>>()?;
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            if pairs.len() > MAX_PARAMS {
                return err(format!("render.pass: at most {MAX_PARAMS} params"));
            }
            for (i, (name, v)) in pairs.into_iter().enumerate() {
                if !render::valid_param_name(&name) {
                    return err(format!("render.pass: {name:?} can't be a parameter name (letters, digits and _, not a built-in)"));
                }
                let (kind, vals) = param_value(&v).ok_or_else(|| mlua::Error::runtime(format!("render.pass: bad value for param {name:?}")))?;
                params.push((name, kind));
                values[i] = vals;
            }
        }
        render::check(&code, &params).map_err(|e| mlua::Error::runtime(format!("render.pass: {e}")))?;
        if !may(lua, Feature::Effects) {
            return Ok(LPass { id: None, params });
        }
        let when = match o.string("when")?.as_deref() {
            None | Some("always") => render::When::Always,
            Some("song") => render::When::Song,
            Some("menu") => render::When::Menu,
            Some(w) => return err(format!("when should be \"always\", \"song\" or \"menu\", not {w:?}")),
        };
        let pass = Pass {
            id: 0,
            rank: features::rank(&ctx(lua).id),
            order: o.num("order", 0.0)? as i32,
            when,
            enabled: o.boolean("enabled", true)?,
            code,
            params: params.clone(),
            values,
        };
        let id = render::add(pass).map_err(mlua::Error::runtime)?;
        Ok(LPass { id: Some(id), params })
    })?)?;
    t.set("environment", lua.create_function(|lua, opts: Table| {
        if !may(lua, Feature::Effects) {
            return Ok(());
        }
        let Some(mut env) = with(|s| s.environment.clone()) else { return err("render.environment: not ready yet") };
        let o = Opts(Some(&opts));
        if let Some(tm) = o.string("tonemap")? {
            use godot::classes::environment::ToneMapper;
            env.set_tonemapper(match tm.as_str() {
                "linear" => ToneMapper::LINEAR,
                "reinhard" => ToneMapper::REINHARDT,
                "filmic" => ToneMapper::FILMIC,
                "aces" => ToneMapper::ACES,
                "agx" => ToneMapper::AGX,
                t => return err(format!("tonemap should be \"linear\", \"reinhard\", \"filmic\", \"aces\" or \"agx\", not {t:?}")),
            });
        }
        if o.has("exposure") {
            env.set_tonemap_exposure(o.num("exposure", 1.0)?.clamp(0.0, 16.0));
        }
        if o.has("white") {
            env.set_tonemap_white(o.num("white", 1.0)?.clamp(0.0, 16.0));
        }
        match o.raw("glow") {
            Value::Nil => {}
            Value::Boolean(on) => env.set_glow_enabled(on),
            Value::Table(t) => {
                let go = Opts(Some(&t));
                env.set_glow_enabled(true);
                env.set_glow_intensity(go.num("intensity", 0.8)?.clamp(0.0, 8.0));
                env.set_glow_strength(go.num("strength", 1.0)?.clamp(0.0, 2.0));
                env.set_glow_bloom(go.num("bloom", 0.0)?.clamp(0.0, 1.0));
                env.set_glow_hdr_bleed_threshold(go.num("threshold", 1.0)?.clamp(0.0, 4.0));
            }
            _ => return err("glow should be {intensity=…, strength=…, bloom=…, threshold=…}, true or false"),
        }
        match o.raw("adjust") {
            Value::Nil => {}
            Value::Boolean(false) => env.set_adjustment_enabled(false),
            Value::Table(t) => {
                let ao = Opts(Some(&t));
                env.set_adjustment_enabled(true);
                env.set_adjustment_brightness(ao.num("brightness", 1.0)?.clamp(0.0, 8.0));
                env.set_adjustment_contrast(ao.num("contrast", 1.0)?.clamp(0.0, 8.0));
                env.set_adjustment_saturation(ao.num("saturation", 1.0)?.clamp(0.0, 8.0));
            }
            _ => return err("adjust should be {brightness=…, contrast=…, saturation=…} or false"),
        }
        Ok(())
    })?)?;
    g.set("render", t)
}
