// Low drifting abyss mist hovering above the cathedral floor (arena.rs): layered translucent
// planes that catch the left/right side light lines, the ring tunnel and the far gateways,
// giving the space below the glass track genuine atmospheric depth.
//
// OpenXR alpha-honest via additive.gdshaderinc.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_light_center;
global uniform vec4 arena_energy;

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;
uniform float strength = 0.042;
uniform float line_x = 13.0;

varying vec3 wpos;
varying vec2 uv;
varying float layer_seed;
varying float layer_gain;

// Passes UV, layer seed/gain and world position on.
void vertex() {
	uv = UV;
	layer_seed = COLOR.r;
	layer_gain = COLOR.g;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

// Drifting translucent mist lit by the side, ring and gateway lights.
void fragment() {
	// Soft elliptical envelope so the mist sheets never show a straight edge.
	vec2 q = uv * 2.0 - 1.0;
	float edge = max(1.0 - dot(q, q), 0.0);
	edge *= edge;

	vec3 to_cam = CAMERA_POSITION_WORLD - wpos;
	float dist = length(to_cam);
	float near_fade = smoothstep(3.2, 10.5, dist);
	float far_fade = 1.0 - smoothstep(48.0, 128.0, dist);

	// Two slow, silky low-frequency drift octaves (never busy or grainy).
	vec2 p = wpos.xz * 0.017;
	float t = TIME * (0.016 + 0.008 * arena_energy.x);
	float n1 = texture(noise_tex, p + vec2(t + layer_seed * 0.37, -t * 0.72)).r;
	float n2 = texture(noise_tex, p * 1.85 + vec2(-t * 0.58, t * 0.88 + layer_seed * 0.61)).g;
	float cloud = smoothstep(0.16, 0.86, n1 * 0.58 + n2 * 0.42);

	float right_side = smoothstep(-3.0, 3.0, wpos.x);
	vec3 side_c = mix(arena_light_left.rgb, arena_light_right.rgb, right_side);
	float dx = abs(wpos.x) - line_x;
	float side_pool = 1.0 / (1.0 + dx * dx * 0.017);
	float mid_pool = 1.0 / (1.0 + wpos.x * wpos.x * 0.016);
	float far_pool = smoothstep(-25.0, -95.0, wpos.z);
	float e = arena_energy.x;
	float peak = 0.18 + 0.82 * (e * e);

	vec3 lit = vec3(0.0012, 0.0015, 0.0028)
		+ side_c * (side_pool * 0.45)
		+ arena_light_ring.rgb * (mid_pool * 0.32)
		+ arena_light_back.rgb * (mid_pool * (0.16 + 0.72 * far_pool))
		+ jelly_env_light.rgb * 0.06;
	lit = lit / (1.0 + lit * 0.58);

	vec4 o = additive(lit * (cloud * edge * near_fade * far_fade * strength * layer_gain * peak * (1.0 + arena_energy.y * 0.18)));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
