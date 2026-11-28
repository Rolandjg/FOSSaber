// The arena's lights (M9): lasers, rings and strips. One material per light group; the game
// sets `light` (a linear HDR colour, its brightness folded in) every frame from the light show.
// Additive and unlit, so the glow does the rest. When a group is off its shapes still show
// faintly (`base`), so the void never goes completely empty.
// Beams fade out along their length (local +Y, from `fade_from` to `fade_to` m) and everything
// fades with distance, so nothing ends in a hard edge. Cheap for Quest: no textures, no lighting.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

uniform vec3 light = vec3(0.0);
uniform vec3 base = vec3(0.0012, 0.0014, 0.0024);
uniform float fade_from = 1000.0;
uniform float fade_to = 1001.0;
uniform float far = 90.0;
/// Overall brightness (dimmer copies of a group's lights far off).
uniform float gain = 1.0;

/// Bars never get thinner on screen than this (pixels): thinner ones are widened and dimmed to
/// match, so long thin bars running into the distance stay steady lines instead of breaking up
/// into crawling dashes between MSAA samples.
uniform float min_px = 1.6;
/// Eye-buffer pixels per pixel of `min_px` (grows with the render scale; xr_boot.rs).
global uniform float line_px_scale;

varying float along;
varying vec3 wpos;
/// Brightness kept after widening (1 = not widened).
varying float thin_dim;

// Widens sub-pixel bars (boxes from MeshBuilder::with_extents carry their axes in CUSTOM0..2),
// then passes the distance along the shape and its world position on.
void vertex() {
	along = VERTEX.y;
	thin_dim = 1.0;
	if (CUSTOM0.w > 0.0) {
		vec3 view = (MODELVIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;
		float dist = length(view);
		// Half of the narrowest allowed width at this distance (m).
		float min_half = dist * min_px * line_px_scale / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
		vec3 h = vec3(CUSTOM0.w, CUSTOM1.w, CUSTOM2.w);
		vec3 s = max(vec3(1.0), vec3(min_half) / h);
		VERTEX += CUSTOM0.xyz * (s.x - 1.0) + CUSTOM1.xyz * (s.y - 1.0) + CUSTOM2.xyz * (s.z - 1.0);
		// Dim by how much the box's area on screen grew: each face pair's area times how
		// squarely it faces the eye.
		vec3 v = view / dist;
		mat3 mv = mat3(MODELVIEW_MATRIX);
		vec3 d = abs(vec3(dot(v, normalize(mv * CUSTOM0.xyz)), dot(v, normalize(mv * CUSTOM1.xyz)),
			dot(v, normalize(mv * CUSTOM2.xyz))));
		vec3 hs = h * s;
		float before = h.y * h.z * d.x + h.x * h.z * d.y + h.x * h.y * d.z;
		float after = hs.y * hs.z * d.x + hs.x * hs.z * d.y + hs.x * hs.y * d.z;
		thin_dim = before / max(after, 1e-12);
	}
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

// Additive glow in the group colour, with a faint idle outline when off.
void fragment() {
	float f = 1.0 - smoothstep(fade_from, fade_to, along);
	// Per pixel: the bars are long, and a distance from the vertices would be wrong along them.
	float dist = length(wpos - CAMERA_POSITION_WORLD);
	f *= 1.0 - smoothstep(far * 0.55, far, dist);
	// Restrained bass punch and subtle song-start ripple.
	float bass_lift = 1.0 + arena_energy.y * 0.12;
	float wake = arena_energy.w;
	float wake_wave = wake > 0.001
		? exp(-pow(((-wpos.z) - (1.0 - wake) * 185.0) * 0.08, 2.0)) * wake * 0.24
		: 0.0;
	vec3 col = light * bass_lift + base * (1.0 + arena_energy.x * 0.25) + (light + vec3(0.20, 0.30, 0.72)) * wake_wave;
	vec4 o = additive(col * (f * gain * thin_dim));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
