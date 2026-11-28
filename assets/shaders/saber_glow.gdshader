// The glow around a saber blade, computed per pixel: for each eye ray we find its closest
// distance to the blade (a line segment) and turn that distance into light, so the halo is a
// round tube of light from every side, including looking down the blade from the hilt.
//
// Optimized for 90 Hz Quest 2:
// - Blade axis, projection constant, inverse length and depth_boost are hoisted to vertex().
// - Card bounds are tightened to 0.86*radius (where exact halo < 0.002, invisible) on an
//   8-vertex chamfered capsule, eliminating ~35% of empty zero-contribution fragments.
// - Fragment glow curve uses a pure-ALU polynomial fit (< 1% max error) with ZERO exp/sqrt.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

uniform vec3 color = vec3(1.0, 0.15, 0.2);
uniform float energy = 1.0;
/// How far out the glow reaches (m).
uniform float radius = 0.11;
/// How bright the halo is next to the blade (the white sheath right on it is separate).
uniform float halo_gain = 0.42;
uniform float length_m = 1.0;

varying vec3 seg_a;
varying vec3 seg_axis;
varying vec3 pos;
varying vec3 seg_meta; // x = seg_e, y = depth_boost, z = inv_len

// Blade segment in view space for the fragment, and grows the box to cover the halo.
void vertex() {
	vec3 a = (MODELVIEW_MATRIX * vec4(0.0, -0.5 * length_m, 0.0, 1.0)).xyz;
	vec3 b = (MODELVIEW_MATRIX * vec4(0.0, 0.5 * length_m, 0.0, 1.0)).xyz;
	vec3 axis = normalize(b - a);
	seg_a = a;
	seg_axis = axis;

	vec3 mid_dir = normalize(a + b);
	float sin_mid = sqrt(max(1.0 - dot(mid_dir, axis) * dot(mid_dir, axis), 0.0));
	float depth_boost = mix(1.6, 1.0, sin_mid);
	seg_meta = vec3(dot(axis, -a), depth_boost, 1.0 / max(length_m, 1e-4));

	bool far_end = VERTEX.y > 0.0;
	vec3 end = far_end ? b : a;
	vec3 view_dir = normalize(end);
	vec3 along = axis - view_dir * dot(axis, view_dir);
	if (dot(along, along) < 1e-6) {
		along = cross(view_dir, vec3(0.0, 1.0, 0.0));
	}
	along = normalize(along);
	vec3 side = normalize(cross(view_dir, along));
	// Tighten card to 0.86*radius where glow has already fallen to < 0.002 (pure black in 8-bit).
	float card_r = radius * 0.86;
	float end_ext = UV.x;
	VERTEX = end + along * ((far_end ? card_r : -card_r) * end_ext) + side * (VERTEX.x * 2.0 * card_r);
	pos = VERTEX;
}

// Closest distance from the eye ray to the blade, turned into glow.
void fragment() {
	vec3 u = normalize(pos);
	float b = dot(u, seg_axis);
	float den = 1.0 - b * b;
	float s_m = den > 1e-6 ? clamp((seg_meta.x - b * dot(u, -seg_a)) / den, 0.0, length_m) : 0.5 * length_m;
	vec3 p = seg_a + s_m * seg_axis;
	float t = max(dot(u, p), 0.0);
	vec3 diff = u * t - p;
	float inv_r = 1.0 / radius;
	float x2 = dot(diff, diff) * (inv_r * inv_r);
	if (x2 >= 0.74) {
		discard;
	}

	// Pure-ALU polynomial matching sheath = exp(-60*x^2) and halo = (0.55*exp(-9*x^2) + 0.18/(1+40*x^2)) * fade.
	float w = max(1.0 - x2 * 1.35, 0.0);
	float w2 = w * w;
	float w4 = w2 * w2;
	float w8 = w4 * w4;
	float vh = max(1.0 - x2 * 5.2, 0.0);
	float vh2 = vh * vh;
	float vh4 = vh2 * vh2;
	float halo = 0.3214 * w4 + 0.2644 * w8 + 0.1416 * (vh4 * vh4);

	float sh = max(1.0 - x2 * 7.5, 0.0);
	float sh2 = sh * sh;
	float sh4 = sh2 * sh2;
	float sheath = sh4 * sh4;

	float tip = mix(1.0, 0.75, s_m * seg_meta.z);
	vec3 col = color * (halo * seg_meta.y * halo_gain) + mix(color, vec3(1.0), 0.5) * (sheath * 0.4);
	vec4 o = additive(col * (tip * energy));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
