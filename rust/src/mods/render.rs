//! Mods in the rendering pipeline: full-screen shader passes and the camera's post-processing.
//!
//! **Passes** (`render.pass{…}` in Lua) are little GLSL fragment programs that run on the finished
//! frame, after the transparent objects (so Jell-O notes, glass walls and saber glow are in the
//! picture) and before tonemapping. They run in a [`ModPostEffect`], a Godot `CompositorEffect` on
//! the player's camera, once per eye. Passes chain: each one reads what the one before it made
//! (`source(uv)`), lowest-priority mod first, so the top mod's effect is on top.
//!
//! The effect is only attached to the camera while a pass is on: with none, the Mobile renderer
//! keeps its cheaper single-pass post-processing.
//!
//! A pass is (user code, up to [`MAX_PARAMS`] parameters). The code defines
//! `vec4 effect(vec2 uv)`; it's wrapped in [`FRAGMENT_HEAD`], which gives it `source(uv)`, the
//! built-in uniforms (`TIME`, `BEAT`, `BANDS`, …) and each parameter by name. Parameters and the
//! built-ins travel as push constants (128 bytes), so changing them every frame costs nothing.
//!
//! The pass list is shared through a mutex (the compositor callback runs on the render thread
//! when the project renders on its own thread).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use godot::classes::compositor_effect::EffectCallbackType;
use godot::classes::rendering_device::{
    DataFormat, DrawFlags, PolygonCullMode, RenderPrimitive, SamplerFilter, SamplerRepeatMode, ShaderLanguage, ShaderStage, TextureSamples, TextureType,
    TextureUsageBits, UniformType,
};
use godot::classes::{
    Compositor, CompositorEffect, Environment, ICompositorEffect, RdPipelineColorBlendState, RdPipelineColorBlendStateAttachment, RdPipelineDepthStencilState,
    RdPipelineMultisampleState, RdPipelineRasterizationState, RdSamplerState, RdShaderSource, RdTextureFormat, RdTextureView, RdUniform, RenderData,
    RenderSceneBuffersRd, RenderingDevice, RenderingServer, UniformSetCacheRd, XrCamera3D,
};
use godot::prelude::*;

/// The most parameters one pass can have (each takes a vec4 of push constants).
pub const MAX_PARAMS: usize = 5;
/// The most passes running at once.
pub const MAX_PASSES: usize = 8;

/// What a parameter is in GLSL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamKind {
    Float,
    Vec2,
    Vec3,
    /// A colour (`vec4`).
    Color,
}

impl ParamKind {
    /// The GLSL expression reading this parameter from push-constant slot `slot`.
    fn glsl(self, slot: usize) -> String {
        match self {
            ParamKind::Float => format!("(fx.p[{slot}].x)"),
            ParamKind::Vec2 => format!("(fx.p[{slot}].xy)"),
            ParamKind::Vec3 => format!("(fx.p[{slot}].xyz)"),
            ParamKind::Color => format!("(fx.p[{slot}])"),
        }
    }
}

/// When a pass runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    Always,
    Song,
    Menu,
}

/// One mod shader pass and its current parameter values.
#[derive(Debug, Clone)]
pub struct Pass {
    pub id: u64,
    /// The owning mod's place in the priority order (0 = top), when the pass was made.
    pub rank: usize,
    /// Sort order within the mod (lower runs first).
    pub order: i32,
    pub when: When,
    pub enabled: bool,
    /// The mod's `effect` code.
    pub code: String,
    pub params: Vec<(String, ParamKind)>,
    pub values: [[f32; 4]; MAX_PARAMS],
}

impl Pass {
    /// Cache key for the compiled shader: code plus parameter layout.
    fn code_hash(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.code.hash(&mut h);
        self.params.hash(&mut h);
        h.finish()
    }
}

/// The shared pass list and this frame's built-in values.
#[derive(Default)]
struct Pipe {
    passes: Vec<Pass>,
    next_id: u64,
    /// Built-ins: [time, song time, beat, eye] and [low, mid, high, in song].
    builtins: [[f32; 4]; 2],
    in_song: bool,
}

static PIPE: Mutex<Option<Pipe>> = Mutex::new(None);

/// Run `f` on the shared pipe (a poisoned lock is recovered, not fatal).
fn pipe<R>(f: impl FnOnce(&mut Pipe) -> R) -> R {
    let mut guard = PIPE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Pipe::default))
}

// ---- GLSL ----

/// One full-screen triangle from 3 procedural vertices (no vertex buffer).
const VERTEX_SOURCE: &str = r#"#version 450
layout(location = 0) out vec2 fx_uv;
// Vertex 0,1,2 -> uv (0,0), (2,0), (0,2): a triangle that covers the whole screen.
void main() {
    vec2 p = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2));
    fx_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Everything a pass's code can use. `{PARAMS}` becomes one `#define` per parameter.
const FRAGMENT_HEAD: &str = r#"#version 450
layout(location = 0) in vec2 fx_uv;
layout(location = 0) out vec4 fx_out;
layout(set = 0, binding = 0) uniform sampler2D fx_source;
layout(push_constant, std430) uniform FxPush {
    vec4 a;     // time, song time, beat, eye
    vec4 b;     // bands low, mid, high, in song
    vec4 c;     // texel w, texel h, aspect, 0
    vec4 p[5];  // parameters
} fx;
#define TIME (fx.a.x)
#define SONG_TIME (fx.a.y)
#define BEAT (fx.a.z)
#define EYE (int(fx.a.w))
#define BANDS (fx.b.xyz)
#define IN_SONG (fx.b.w > 0.5)
#define TEXEL (fx.c.xy)
#define RESOLUTION (1.0 / fx.c.xy)
#define ASPECT (fx.c.z)
// The previous pass's picture at `uv`.
vec4 source(vec2 uv) { return texture(fx_source, uv); }
// Rec. 709 luminance.
float luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
// Cheap 2D -> 1D hash in 0..1 (Dave Hoskins' hash12).
float hash12(vec2 p) { vec3 p3 = fract(vec3(p.xyx) * 0.1031); p3 += dot(p3, p3.yzx + 33.33); return fract((p3.x + p3.y) * p3.z); }
{PARAMS}
// Restart line numbers so compile errors point at the mod's own code.
#line 1
"#;

/// Calls the mod's `effect` for each pixel. Alpha is always the frame's own: the VR menu panels sit
/// behind the projection layer and show through holes punched in its alpha, so a pass writing
/// alpha 1 would black them out.
const FRAGMENT_TAIL: &str = "\nvoid main() { fx_out = vec4(effect(fx_uv).rgb, texture(fx_source, fx_uv).a); }\n";

/// A plain copy, used to move the frame into and out of the scratch textures.
const BLIT_CODE: &str = "vec4 effect(vec2 uv) { return source(uv); }";

/// The full fragment shader for a pass: head, one `#define` per parameter, the mod's code, tail.
pub fn fragment_source(code: &str, params: &[(String, ParamKind)]) -> String {
    let defines: String = params
        .iter()
        .enumerate()
        .map(|(i, (name, kind))| format!("#define {name} {}\n", kind.glsl(i)))
        .collect();
    let head = FRAGMENT_HEAD.replace("{PARAMS}", &defines);
    format!("{head}{code}{FRAGMENT_TAIL}")
}

/// A valid GLSL name for a parameter that won't clash with the built-ins.
pub fn valid_param_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    const RESERVED: [&str; 15] =
        ["TIME", "SONG_TIME", "BEAT", "EYE", "BANDS", "IN_SONG", "TEXEL", "RESOLUTION", "ASPECT", "source", "effect", "luma", "hash12", "main", "uv"];
    let identifier = first_ok && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    // `fx*` and `gl_*` are the wrapper's and GLSL's own names.
    let reserved_prefix = name.starts_with("fx") || name.starts_with("gl_");
    identifier && !reserved_prefix && !RESERVED.contains(&name)
}

/// The main RenderingDevice (none on the Compatibility renderer).
fn rd() -> Option<Gd<RenderingDevice>> {
    RenderingServer::singleton().get_rendering_device()
}

/// Compile a pass's code to check it; the error (with the line in the mod's code) if it fails.
pub fn check(code: &str, params: &[(String, ParamKind)]) -> Result<(), String> {
    let mut rd = rd().ok_or("render passes need the Mobile or Forward+ renderer")?;
    let mut src = RdShaderSource::new_gd();
    src.set_language(ShaderLanguage::GLSL);
    src.set_stage_source(ShaderStage::FRAGMENT, &fragment_source(code, params));
    let spirv = rd.shader_compile_spirv_from_source(&src).ok_or("the shader didn't compile")?;
    let e = spirv.get_stage_compile_error(ShaderStage::FRAGMENT).to_string();
    if e.trim().is_empty() {
        Ok(())
    } else {
        // glslang: "ERROR: 0:12: 'x' : undeclared identifier" → keep the first error lines.
        let lines: Vec<&str> = e.lines().map(str::trim).filter(|l| l.starts_with("ERROR")).take(3).collect();
        if lines.is_empty() {
            Err(e.lines().next().unwrap_or("compile error").to_string())
        } else {
            Err(lines.join(" / "))
        }
    }
}

// ---- the pass list (main thread) ----

/// Add a pass and give it a fresh id; fails past [`MAX_PASSES`].
pub fn add(mut pass: Pass) -> Result<u64, String> {
    pipe(|p| {
        if p.passes.len() >= MAX_PASSES {
            return Err(format!("render.pass: at most {MAX_PASSES} passes at once"));
        }
        p.next_id += 1;
        pass.id = p.next_id;
        let id = pass.id;
        p.passes.push(pass);
        Ok(id)
    })
}

/// Drop a pass.
pub fn remove(id: u64) {
    pipe(|p| p.passes.retain(|x| x.id != id));
}

/// Switch a pass on or off.
pub fn set_enabled(id: u64, on: bool) {
    pipe(|p| {
        if let Some(x) = p.passes.iter_mut().find(|x| x.id == id) {
            x.enabled = on;
        }
    });
}

/// Whether a pass exists and is on.
pub fn enabled(id: u64) -> bool {
    pipe(|p| p.passes.iter().any(|x| x.id == id && x.enabled))
}

/// Set parameter `slot` of a pass (ignored if out of range).
pub fn set_value(id: u64, slot: usize, v: [f32; 4]) {
    pipe(|p| {
        if let Some(x) = p.passes.iter_mut().find(|x| x.id == id) {
            if slot < MAX_PARAMS {
                x.values[slot] = v;
            }
        }
    });
}

/// Parameter `slot` of a pass.
pub fn value(id: u64, slot: usize) -> Option<[f32; 4]> {
    pipe(|p| p.passes.iter().find(|x| x.id == id).and_then(|x| x.values.get(slot).copied()))
}

/// Forget every pass (the mods are reloading).
pub fn clear() {
    pipe(|p| p.passes.clear());
}

/// The passes that run this frame, in order (lowest-priority mod first).
fn active(p: &Pipe) -> Vec<Pass> {
    let runs_now = |x: &&Pass| {
        if !x.enabled {
            return false;
        }
        match x.when {
            When::Always => true,
            When::Song => p.in_song,
            When::Menu => !p.in_song,
        }
    };
    let mut v: Vec<Pass> = p.passes.iter().filter(runs_now).cloned().collect();
    // Higher rank = lower priority = runs first, so the top mod's pass is applied last.
    v.sort_by_key(|x| (std::cmp::Reverse(x.rank), x.order, x.id));
    v
}

// ---- every frame (main thread) ----

/// Owns the compositor and hangs it on the camera while any pass runs.
pub struct Stage {
    compositor: Option<Gd<Compositor>>,
    effect: Option<Gd<ModPostEffect>>,
    attached: bool,
    started: f64,
}

impl Default for Stage {
    /// Nothing attached yet; `started` is now (s), the zero of the `TIME` built-in.
    fn default() -> Self {
        let started = godot::classes::Time::singleton().get_ticks_msec() as f64 / 1000.0;
        Self { compositor: None, effect: None, attached: false, started }
    }
}

impl Stage {
    /// Push this frame's built-ins and attach/detach the compositor as passes come and go.
    pub fn update(&mut self, camera: Option<&Gd<XrCamera3D>>, song_time: f64, beat: f64, bands: [f32; 3], in_song: bool) {
        let now = godot::classes::Time::singleton().get_ticks_msec() as f64 / 1000.0 - self.started;
        let any = pipe(|p| {
            p.in_song = in_song;
            p.builtins[0] = [now as f32, song_time as f32, beat as f32, 0.0];
            p.builtins[1] = [bands[0], bands[1], bands[2], if in_song { 1.0 } else { 0.0 }];
            !active(p).is_empty()
        });
        let Some(mut cam) = camera.cloned() else { return };
        if any && !self.attached {
            // Built once, on the first pass ever.
            if self.compositor.is_none() {
                let mut effect = ModPostEffect::new_gd();
                effect.set_effect_callback_type(EffectCallbackType::POST_TRANSPARENT);
                effect.set_access_resolved_color(true);
                effect.set_enabled(true);
                let mut c = Compositor::new_gd();
                let mut arr: Array<Gd<CompositorEffect>> = Array::new();
                arr.push(&effect.clone().upcast::<CompositorEffect>());
                c.set_compositor_effects(&arr);
                self.compositor = Some(c);
                self.effect = Some(effect);
            }
            cam.set_compositor(self.compositor.as_ref());
            self.attached = true;
        } else if !any && self.attached {
            cam.set_compositor(Option::<&Gd<Compositor>>::None);
            self.attached = false;
        }
    }
}

// ---- the compositor effect (render thread) ----

/// Runs the active passes on the camera's frame, per eye, on the render thread.
#[derive(GodotClass)]
#[class(base = CompositorEffect, init)]
pub struct ModPostEffect {
    sampler: Option<Rid>,
    /// Compiled shaders by code hash.
    shaders: HashMap<u64, Rid>,
    /// Pipelines by (code hash, framebuffer format).
    pipelines: HashMap<(u64, i64), Rid>,
    /// Two scratch textures per eye, for the size and format they were made for.
    scratch: Vec<[Rid; 2]>,
    scratch_key: (Vector2i, i64, u32),
    /// Framebuffers by texture.
    framebuffers: HashMap<Rid, Rid>,
    /// Code hashes that failed to compile (not retried).
    failed: HashMap<u64, bool>,
    base: Base<CompositorEffect>,
}

/// Shader cache key for [`BLIT_CODE`].
const BLIT_HASH: u64 = 0;

#[godot_api]
impl ICompositorEffect for ModPostEffect {
    /// Runs the pass chain on each eye's colour layer.
    fn render_callback(&mut self, callback_type: i32, render_data: Option<Gd<RenderData>>) {
        if callback_type != EffectCallbackType::POST_TRANSPARENT.ord() {
            return;
        }
        let (passes, builtins) = pipe(|p| (active(p), p.builtins));
        if passes.is_empty() {
            return;
        }
        let Some(mut rd) = rd() else { return };
        let buffers = render_data
            .and_then(|d| d.get_render_scene_buffers())
            .and_then(|b| b.try_cast::<RenderSceneBuffersRd>().ok());
        let Some(buffers) = buffers else { return };
        let size = buffers.get_internal_size();
        if size.x <= 0 || size.y <= 0 {
            return;
        }
        let views = buffers.get_view_count();
        let first = buffers.get_color_layer(0);
        let Some(fmt) = rd.texture_get_format(first) else { return };
        self.ensure_scratch(&mut rd, size, fmt.get_format(), views);
        let sampler = self.sampler(&mut rd);

        // Push constants (128 bytes), laid out as `FxPush` in FRAGMENT_HEAD: a, b, c, p[5].
        let mut push = [0f32; 32];
        push[..4].copy_from_slice(&builtins[0]);
        push[4..8].copy_from_slice(&builtins[1]);
        push[8] = 1.0 / size.x as f32;
        push[9] = 1.0 / size.y as f32;
        push[10] = size.x as f32 / size.y as f32;

        for view in 0..views {
            let color = buffers.get_color_layer(view);
            let [a, b] = self.scratch[view as usize];
            push[3] = view as f32;
            // color → a, then a ⇄ b through the passes, the last one back into color.
            let mut src = a;
            if !self.draw(&mut rd, BLIT_HASH, BLIT_CODE, &[], color, a, sampler, &push) {
                return;
            }
            for (k, pass) in passes.iter().enumerate() {
                let last = k + 1 == passes.len();
                let dst = if last { color } else if src == a { b } else { a };
                // Parameters start at p[0] = float 12.
                for (i, v) in pass.values.iter().enumerate() {
                    push[12 + i * 4..16 + i * 4].copy_from_slice(v);
                }
                if !self.draw(&mut rd, pass.code_hash(), &pass.code, &pass.params, src, dst, sampler, &push) {
                    // A broken pass: put the picture back so the frame isn't left half-done.
                    if dst != color {
                        self.draw(&mut rd, BLIT_HASH, BLIT_CODE, &[], src, color, sampler, &push);
                    }
                    break;
                }
                src = dst;
            }
        }
    }
}

impl ModPostEffect {
    /// The shared linear, clamped sampler (made on first use).
    fn sampler(&mut self, rd: &mut Gd<RenderingDevice>) -> Rid {
        if let Some(s) = self.sampler {
            return s;
        }
        let mut st = RdSamplerState::new_gd();
        st.set_mag_filter(SamplerFilter::LINEAR);
        st.set_min_filter(SamplerFilter::LINEAR);
        st.set_repeat_u(SamplerRepeatMode::CLAMP_TO_EDGE);
        st.set_repeat_v(SamplerRepeatMode::CLAMP_TO_EDGE);
        let s = rd.sampler_create(&st);
        self.sampler = Some(s);
        s
    }

    /// (Re)make two scratch textures per eye when the size, format or eye count changes.
    fn ensure_scratch(&mut self, rd: &mut Gd<RenderingDevice>, size: Vector2i, format: DataFormat, views: u32) {
        let key = (size, format.ord() as i64, views);
        if key == self.scratch_key && self.scratch.len() == views as usize {
            return;
        }
        for pair in self.scratch.drain(..) {
            for t in pair {
                if t.is_valid() {
                    rd.free_rid(t);
                }
            }
        }
        // Framebuffers on freed textures go with them; forget all (the eye layers may change too).
        self.framebuffers.clear();
        for _ in 0..views {
            let mut pair = [Rid::Invalid; 2];
            for t in pair.iter_mut() {
                let mut f = RdTextureFormat::new_gd();
                f.set_format(format);
                f.set_width(size.x as u32);
                f.set_height(size.y as u32);
                f.set_texture_type(TextureType::TYPE_2D);
                f.set_samples(TextureSamples::SAMPLES_1);
                f.set_usage_bits(TextureUsageBits::SAMPLING_BIT | TextureUsageBits::COLOR_ATTACHMENT_BIT);
                *t = rd.texture_create(&f, &RdTextureView::new_gd());
            }
            self.scratch.push(pair);
        }
        self.scratch_key = key;
    }

    /// A cached framebuffer for `texture` (remade if Godot freed it).
    fn framebuffer(&mut self, rd: &mut Gd<RenderingDevice>, texture: Rid) -> Rid {
        if let Some(&fb) = self.framebuffers.get(&texture) {
            if rd.framebuffer_is_valid(fb) {
                return fb;
            }
        }
        let mut arr: Array<Rid> = Array::new();
        arr.push(texture);
        let fb = rd.framebuffer_create(&arr);
        self.framebuffers.insert(texture, fb);
        fb
    }

    /// The compiled shader for `hash`, compiling on first use; `None` if it fails (logged once).
    fn shader(&mut self, rd: &mut Gd<RenderingDevice>, hash: u64, code: &str, params: &[(String, ParamKind)]) -> Option<Rid> {
        if let Some(&s) = self.shaders.get(&hash) {
            return Some(s);
        }
        if self.failed.contains_key(&hash) {
            return None;
        }
        let mut src = RdShaderSource::new_gd();
        src.set_language(ShaderLanguage::GLSL);
        src.set_stage_source(ShaderStage::VERTEX, VERTEX_SOURCE);
        src.set_stage_source(ShaderStage::FRAGMENT, &fragment_source(code, params));
        let spirv = rd.shader_compile_spirv_from_source(&src)?;
        for stage in [ShaderStage::VERTEX, ShaderStage::FRAGMENT] {
            let e = spirv.get_stage_compile_error(stage).to_string();
            if !e.trim().is_empty() {
                godot_warn!("[Mods] render pass didn't compile: {}", e.lines().next().unwrap_or(""));
                self.failed.insert(hash, true);
                return None;
            }
        }
        let s = rd.shader_create_from_spirv(&spirv);
        if !s.is_valid() {
            self.failed.insert(hash, true);
            return None;
        }
        self.shaders.insert(hash, s);
        Some(s)
    }

    /// A cached render pipeline for (shader, framebuffer format): no culling, no blending, no depth.
    fn pipeline(&mut self, rd: &mut Gd<RenderingDevice>, hash: u64, shader: Rid, fb_format: i64) -> Rid {
        if let Some(&p) = self.pipelines.get(&(hash, fb_format)) {
            return p;
        }
        let mut raster = RdPipelineRasterizationState::new_gd();
        raster.set_cull_mode(PolygonCullMode::DISABLED);
        let mut blend = RdPipelineColorBlendState::new_gd();
        let mut atts: Array<Gd<RdPipelineColorBlendStateAttachment>> = Array::new();
        atts.push(&RdPipelineColorBlendStateAttachment::new_gd());
        blend.set_attachments(&atts);
        let p = rd.render_pipeline_create(
            shader,
            fb_format,
            RenderingDevice::INVALID_FORMAT_ID as i64,
            RenderPrimitive::TRIANGLES,
            &raster,
            &RdPipelineMultisampleState::new_gd(),
            &RdPipelineDepthStencilState::new_gd(),
            &blend,
        );
        self.pipelines.insert((hash, fb_format), p);
        p
    }

    /// One full-screen triangle: `code` reading `src`, writing `dst`.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, rd: &mut Gd<RenderingDevice>, hash: u64, code: &str, params: &[(String, ParamKind)], src: Rid, dst: Rid, sampler: Rid, push: &[f32; 32]) -> bool {
        let Some(shader) = self.shader(rd, hash, code, params) else { return false };
        let fb = self.framebuffer(rd, dst);
        if !fb.is_valid() {
            return false;
        }
        let fb_format = rd.framebuffer_get_format(fb);
        let pipeline = self.pipeline(rd, hash, shader, fb_format);
        if !pipeline.is_valid() {
            return false;
        }
        let mut u = RdUniform::new_gd();
        u.set_uniform_type(UniformType::SAMPLER_WITH_TEXTURE);
        u.set_binding(0);
        u.add_id(sampler);
        u.add_id(src);
        let mut us: Array<Gd<RdUniform>> = Array::new();
        us.push(&u);
        let set = UniformSetCacheRd::get_cache(shader, 0, &us);
        let bytes: Vec<u8> = push.iter().flat_map(|f| f.to_le_bytes()).collect();
        let bytes = PackedByteArray::from(bytes.as_slice());
        // Every pixel is overwritten, so skip clearing/loading colour 0.
        let dl = rd.draw_list_begin_ex(fb).draw_flags(DrawFlags::IGNORE_COLOR_0).done();
        rd.draw_list_bind_render_pipeline(dl, pipeline);
        rd.draw_list_bind_uniform_set(dl, set, 0);
        rd.draw_list_set_push_constant(dl, &bytes, bytes.len() as u32);
        rd.draw_list_draw_ex(dl, false, 1).procedural_vertex_count(3).done();
        rd.draw_list_end();
        true
    }
}

// ---- the camera's post-processing (`render.environment`) ----

/// The environment's post-processing as the game set it, to put back when the mods reload.
#[derive(Clone)]
pub struct EnvLook {
    tonemapper: godot::classes::environment::ToneMapper,
    exposure: f32,
    white: f32,
    glow: bool,
    glow_intensity: f32,
    glow_strength: f32,
    glow_bloom: f32,
    glow_threshold: f32,
    adjust: bool,
    brightness: f32,
    contrast: f32,
    saturation: f32,
}

impl EnvLook {
    /// Read the environment's current post-processing.
    pub fn capture(env: &Gd<Environment>) -> Self {
        Self {
            tonemapper: env.get_tonemapper(),
            exposure: env.get_tonemap_exposure(),
            white: env.get_tonemap_white(),
            glow: env.is_glow_enabled(),
            glow_intensity: env.get_glow_intensity(),
            glow_strength: env.get_glow_strength(),
            glow_bloom: env.get_glow_bloom(),
            glow_threshold: env.get_glow_hdr_bleed_threshold(),
            adjust: env.is_adjustment_enabled(),
            brightness: env.get_adjustment_brightness(),
            contrast: env.get_adjustment_contrast(),
            saturation: env.get_adjustment_saturation(),
        }
    }

    /// Put the captured post-processing back.
    pub fn restore(&self, env: &mut Gd<Environment>) {
        env.set_tonemapper(self.tonemapper);
        env.set_tonemap_exposure(self.exposure);
        env.set_tonemap_white(self.white);
        env.set_glow_enabled(self.glow);
        env.set_glow_intensity(self.glow_intensity);
        env.set_glow_strength(self.glow_strength);
        env.set_glow_bloom(self.glow_bloom);
        env.set_glow_hdr_bleed_threshold(self.glow_threshold);
        env.set_adjustment_enabled(self.adjust);
        env.set_adjustment_brightness(self.brightness);
        env.set_adjustment_contrast(self.contrast);
        env.set_adjustment_saturation(self.saturation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parameters turn into `#define`s over the push constants; user code starts at line 1.
    #[test]
    fn params_become_push_constant_defines() {
        let src = fragment_source("vec4 effect(vec2 uv) { return source(uv) * amount; }", &[("amount".into(), ParamKind::Float), ("tint".into(), ParamKind::Color)]);
        assert!(src.contains("#define amount (fx.p[0].x)"));
        assert!(src.contains("#define tint (fx.p[1])"));
        assert!(src.contains("#line 1\nvec4 effect"));
        assert!(src.ends_with("void main() { fx_out = vec4(effect(fx_uv).rgb, texture(fx_source, fx_uv).a); }\n"));
    }

    /// Built-in and malformed names are rejected.
    #[test]
    fn param_names_stay_out_of_the_way() {
        assert!(valid_param_name("amount") && valid_param_name("wobble_2"));
        for bad in ["", "2x", "TIME", "source", "fx_a", "gl_Position", "a-b", "uv"] {
            assert!(!valid_param_name(bad), "{bad}");
        }
    }
}
