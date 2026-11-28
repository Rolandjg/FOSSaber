// The ring lights: a tunnel of smooth curved organic light arcs (built in arena.rs, flat in
// the ring's XY plane). Stays dark and restrained until the song peaks.
//
// Optimized: far distance fade computed in vertex(), pure-ALU halo mask and chase lobe.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

uniform vec3 light = vec3(0.0);
uniform vec3 base = vec3(0.0015, 0.0018, 0.0032);
uniform float far = 90.0;
uniform float chase_speed = 1.6;
instance uniform float ring_index = 0.0;

varying vec2 uv;
varying vec4 part;
/// Strips never get thinner on screen than this (pixels): thinner ones are widened and dimmed
/// to match, so far rings stay steady lines instead of breaking up between MSAA samples.
uniform float min_px = 1.6;
/// Eye-buffer pixels per pixel of `min_px` (grows with the render scale; xr_boot.rs).
global uniform float line_px_scale;

varying float ang;
varying float far_fade;

// Passes UV, part tag and angle round the ring; widens sub-pixel strips; fades far rings.
void vertex() {
	uv = UV;
	part = COLOR;
	ang = atan(VERTEX.y, VERTEX.x);
	// UV2 = (-1 inner / +1 outer edge, half width in m): push the edges apart radially.
	float hw = UV2.y * length(MODEL_MATRIX[0].xyz);
	vec3 view = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
	float dist = length(view);
	if (hw > 0.0) {
		vec2 radial = normalize(VERTEX.xy);
		// Seen at an angle the strip looks narrower by the sine between it and the view ray.
		vec3 radial_view = normalize(mat3(MODELVIEW_MATRIX) * vec3(radial, 0.0));
		float cos_a = dot(radial_view, view / dist);
		float seen = hw * sqrt(max(1.0 - cos_a * cos_a, 0.04));
		// Size of one pixel at this distance (m).
		float px = dist * 2.0 / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
		float s = max(1.0, px * min_px * line_px_scale * 0.5 / seen);
		VERTEX.xy += radial * (UV2.x * UV2.y * (s - 1.0));
		part.r /= s;
	}
	far_fade = 1.0 - smoothstep(far * 0.55, far, dist);
}

// Draws the ring arc in the ring light colour.
void fragment() {
	float across = uv.y * 2.0 - 1.0;
	bool halo = part.g > 0.5;
	float a2 = across * across;
	float hm = max(1.0 - a2, 0.0);
	float hm2 = hm * hm;
	float mask = halo ? (hm2 * hm2 * hm) : (1.0 - smoothstep(0.52, 1.0, abs(across)));
	// Dual-lobe energy chase accelerates subtly with chorus intensity.
	float spd = chase_speed * (1.0 + arena_energy.x * 0.65);
	float ct = 0.5 + 0.5 * cos(ang * 2.0 - TIME * spd + ring_index * 0.55);
	float ct2 = ct * ct;
	float ct4 = ct2 * ct2;
	float chase = ct4 * ct4 * ct2;
	// Restrained song-start wave rippling outward through the tunnel.
	float wake_pos = arena_energy.w * 18.0;
	float wd = (ring_index - wake_pos) * 0.55;
	float wake = arena_energy.w > 0.001 ? exp(-wd * wd) * (1.0 - arena_energy.w) * 0.85 : 0.0;
	float bass = 1.0 + arena_energy.y * 0.22;
	float b = part.r * mask * (1.0 + chase * (halo ? 0.65 : 1.35) + wake) * bass;
	// White-hot core overdrive kicks in only when the light genuinely peaks.
	float lum = max(light.r, max(light.g, light.b));
	float peak_hot = smoothstep(0.55, 1.35, lum);
	float hot = halo ? 0.0 : (1.0 - abs(across)) * (1.0 - abs(across)) * part.r * (0.48 * peak_hot + 0.18 * wake);
	vec3 wake_tint = vec3(0.55, 0.72, 0.95) * (wake * part.r * mask * 0.42);
	vec3 c = (light * b + vec3(lum) * hot * mask + base * part.r * mask + wake_tint) * far_fade;
	vec4 o = additive(c);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
