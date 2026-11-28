// Sweeping volumetric concert laser beams (arena.rs): each beam is a quad along local +Y
// from 0 to `length_m`, billboarded around its own axis toward the eye so it reads as a round
// beam of light slicing through hazy air from every angle.
//
// Pure ALU, zero textures, OpenXR alpha-honest via additive.gdshaderinc.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

uniform vec3 light = vec3(0.0);
uniform vec3 base = vec3(0.0006, 0.0008, 0.0015);
uniform float length_m = 65.0;
/// Half-width of the volumetric glow sheath at the base and far end (m).
uniform float radius_near = 0.35;
uniform float radius_far = 1.20;
/// Overall beam intensity multiplier.
uniform float gain = 0.45;
/// Far camera fadeout distance (m).
uniform float far = 210.0;

instance uniform float beam_seed = 0.0;

varying vec2 uv;
varying float far_fade;
varying float view_align;

// Billboards the quad around the beam axis so it faces the eye.
void vertex() {
	// UV.x in [-1, 1] across the beam; UV.y in [0, 1] along its length.
	uv = vec2(VERTEX.x * 2.0, UV.y);
	vec3 a = (MODELVIEW_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	vec3 b = (MODELVIEW_MATRIX * vec4(0.0, length_m, 0.0, 1.0)).xyz;
	vec3 axis = normalize(b - a);
	vec3 p = mix(a, b, UV.y);
	vec3 view_dir = normalize(-p);
	vec3 side = cross(axis, view_dir);
	float sl = length(side);
	side = sl > 1e-4 ? side / sl : vec3(1.0, 0.0, 0.0);
	float rad = mix(radius_near, radius_far, UV.y);
	VERTEX = p + side * (uv.x * rad);
	NORMAL = vec3(0.0, 0.0, 1.0);
	float dist = length(p);
	far_fade = 1.0 - smoothstep(far * 0.55, far, dist);
	// Looking nearly along a beam makes it slightly subtler so it never blows out into a disc.
	float sin_a = clamp(sl, 0.0, 1.0);
	view_align = 0.35 + 0.65 * sin_a;
}

// Bright core and soft falloff across, fading along the length.
void fragment() {
	float x = abs(uv.x);
	float along = uv.y;
	// Soft outer atmospheric cone + crisp inner laser filament (pure ALU, no exp).
	float env = max(1.0 - x * x, 0.0);
	float env2 = env * env;
	float haze = env2 * env2 * 0.24;
	float c = max(1.0 - x * 6.5, 0.0);
	float c2 = c * c;
	float core = c2 * c2;
	float sheath = max(1.0 - x * 2.2, 0.0);
	sheath *= sheath * sheath;

	// Emitter flare at base, gentle decay along length into the cathedral vault.
	float emitter = smoothstep(0.0, 0.025, along);
	float tail = 1.0 - smoothstep(0.18, 1.0, along);
	tail = tail * (0.45 + 0.55 * tail);
	// Dual-wave volumetric haze drift climbing the beam + crisp emitter nozzle bloom.
	float air = 0.86 + 0.14 * sin(along * 16.0 - TIME * 1.15 + beam_seed * 6.2831)
		* (0.85 + 0.15 * cos(along * 34.0 + TIME * 0.7 - beam_seed * 4.1));
	float flare = max(1.0 - along * 9.0, 0.0);
	flare *= flare;
	float pulse = 1.0 + arena_energy.y * 0.22 + arena_energy.x * arena_energy.x * 0.35;

	vec3 lit = (light + base) * pulse;
	float lum = max(lit.r, max(lit.g, lit.b));
	float peak_hot = smoothstep(0.45, 1.2, lum);
	vec3 col = lit * (haze * 0.52 + sheath * 0.34 + core * 0.88 + flare * sheath * 0.65)
		+ vec3(lum) * (core * 0.75 * peak_hot + flare * core * 0.45 * peak_hot);
	vec4 o = additive(col * (emitter * tail * air * far_fade * view_align * gain));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
