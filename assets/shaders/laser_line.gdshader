// Real-world laser beams through haze (arena.rs): collimated, so the beam stays the same thin
// width its whole length, with a hot, slightly whitened core, a faint scatter glow around it, a
// pinpoint at the aperture, and the soft flicker of haze drifting through the light. Each beam
// is a quad along local +Y from 0 to `length_m`, billboarded around its own axis toward the eye.
//
// A real beam is a few millimetres wide, far below a pixel at a distance: the quad never gets
// narrower than `min_px` pixels, and its brightness drops to match so it doesn't shimmer or
// crawl, and doesn't get brighter as it gets thinner on screen.
//
// The core runs several times brighter than the display's white, and the tonemapper clips it
// there, so sampled once per pixel (all MSAA does inside a triangle) it shows as a flat bar with
// hard, stair-stepped edges on a slanted beam at any resolution. The core is therefore clipped
// and averaged over 4 points across each pixel, giving its edges the ~1 px ramp that real
// supersampling would.
//
// Works for single MeshInstance3Ds and MultiMeshes (INSTANCE_ID varies the flicker per beam).
// Pure ALU, no textures, OpenXR alpha-honest via additive.gdshaderinc.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

uniform vec3 light = vec3(0.0);
uniform float length_m = 60.0;
/// Visible core radius (m): the bright line itself.
uniform float width_m = 0.025;
/// The quad reaches this many core radii out, for the scatter glow.
uniform float halo = 7.0;
/// How strong the scatter glow around the core is.
uniform float glow = 0.35;
/// Overall brightness.
uniform float gain = 1.0;
/// Haze swallows the beam slowly along its length (1/m).
uniform float haze_falloff = 0.006;
/// Never thinner on screen than this (pixels).
uniform float min_px = 2.2;
/// Eye-buffer pixels per pixel of `min_px` (grows with the render scale; xr_boot.rs).
global uniform float line_px_scale;
/// Camera distance where beams have faded out (m).
uniform float far = 220.0;

instance uniform float beam_seed = 0.0;

varying vec2 uv;
varying float energy;
/// Pixels per core radius on screen (>= min_px).
varying float core_px;
varying float far_fade;
varying float view_align;
varying float seed;

// Billboards the quad around the beam axis, at least `min_px` wide.
void vertex() {
	uv = vec2(VERTEX.x * 2.0, UV.y);
	vec3 a = (MODELVIEW_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	vec3 b = (MODELVIEW_MATRIX * vec4(0.0, length_m, 0.0, 1.0)).xyz;
	vec3 axis = normalize(b - a);
	vec3 p = mix(a, b, UV.y);
	vec3 view_dir = normalize(-p);
	vec3 side = cross(axis, view_dir);
	float sl = length(side);
	side = sl > 1e-4 ? side / sl : vec3(1.0, 0.0, 0.0);
	float dist = length(p);
	// Size of one pixel at this distance (m).
	float px = dist * 2.0 / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	float core = max(width_m, px * min_px * line_px_scale);
	// Dim pixel-clamped beams less than their true width says: far beams should still read as
	// solid lines of light, not faint hairlines.
	energy = max(width_m / core, 0.55);
	core_px = core / px;
	VERTEX = p + side * (uv.x * core * halo);
	NORMAL = vec3(0.0, 0.0, 1.0);
	far_fade = 1.0 - smoothstep(far * 0.5, far, dist);
	// Seen end-on the quad collapses to a sliver: fade it rather than flare.
	view_align = smoothstep(0.02, 0.3, sl);
	seed = beam_seed + float(INSTANCE_ID) * 0.371;
}

/// The beam's hot part (coloured core plus white centre line) `x` core radii off the axis.
vec3 hot_part(float x, vec3 hot, vec3 white) {
	// Crisp core (variance 1/4.4 core radii^2) and a thin white-hot centre line (1/20) inside
	// it: what makes a beam look intense.
	float core = exp(-x * x * 2.2);
	float inner = exp(-x * x * 10.0);
	return hot * core + white * inner;
}

void fragment() {
	// Distance from the axis in core radii (signed, for the taps across the pixel).
	float xs = uv.x * halo;
	float x = abs(xs);
	float along_m = uv.y * length_m;
	float edge = 1.0 - abs(uv.x);
	float scatter = exp(-x * 0.7) * edge * edge * glow;
	// Haze: slow loss along the beam, a soft drifting flicker, a pinpoint at the aperture,
	// and the last metres trailing off.
	float haze = exp(-along_m * haze_falloff);
	float drift = 0.84 + 0.16 * sin(along_m * 0.9 - TIME * 1.7 + seed * 6.283)
		* sin(along_m * 0.37 + TIME * 0.6 + seed * 3.1);
	float aperture = exp(-along_m * 4.0) * 2.5;
	float tail = 1.0 - smoothstep(0.9, 1.0, uv.y);
	// Peaks kick the beams hard (dark when quiet, rave-bright on peaks).
	float pulse = 1.0 + arena_energy.y * 0.5;

	float lum = max(light.r, max(light.g, light.b));
	// The core of a bright beam reads whiter than its scatter.
	// The coloured body stays fully saturated; only the centre line goes white.
	float k = (haze * drift + aperture) * tail * far_fade * view_align * pulse * gain;
	vec3 hot = light * (1.15 * energy * k);
	vec3 white = mix(light, vec3(lum), 0.75) * (1.5 * energy * k);
	// The hot part clipped at white. Past 3 core radii it's gone (< 1e-8). On a beam wider than
	// 8 px a radius its clipped edge already ramps over a pixel or more, so one sample does; on
	// narrower ones it's averaged over the pixel's width (taps 1/4 px apart). Near beams cover a
	// lot of screen, so this keeps the extra cost to the thin far ones.
	vec3 lit = vec3(0.0);
	if (x < 3.0 + 0.5 / core_px) {
		if (core_px > 8.0) {
			lit = min(hot_part(x, hot, white), vec3(1.0));
		} else {
			float px_step = 0.25 / core_px;
			for (int i = 0; i < 4; i++) {
				float xi = abs(xs + px_step * (float(i) - 1.5));
				lit += min(hot_part(xi, hot, white), vec3(1.0));
			}
			lit *= 0.25;
		}
	}
	vec3 col = lit + light * scatter * mix(energy, 1.0, 0.5) * k;
	vec4 o = additive(col);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
