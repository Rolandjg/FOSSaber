// VR menu pointer laser (ui/pointer.rs): sleek additive beam with a white-hot core and soft
// coloured sheath, fading smoothly toward the far end. OpenXR alpha-honest.
//
// Drawn as a ribbon that turns around the beam's axis to face the eye, with the round beam's
// cross-section computed per pixel instead of modelled: a few-millimetre beam is only a pixel or
// two wide at arm's length, where a real cylinder's hard silhouette and sub-pixel core alias and
// crawl as the hand moves. The ribbon never gets narrower than `min_px` pixels, dimming to match.
// Its centre is brighter than the display's white (the tonemapper clips it), so the profile is
// clipped and averaged over 4 points across each pixel: the edges get the ~1 px ramp real
// supersampling would give instead of a hard, stair-stepped bar.
//
// The mesh is a 1 × 1 quad along local Y (-0.5 at the hand, +0.5 at the far end); the node's
// basis stretches Y from the start to the end of the beam.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

uniform vec3 color = vec3(1.0, 0.4, 0.6);
uniform float on_panel = 1.0;
/// Beam radius at the hand and at the far end (m).
uniform float radius_start = 0.0035;
uniform float radius_end = 0.0025;
/// The ribbon reaches this many radii out from the axis (room for the soft profile).
uniform float reach = 3.0;
/// Never thinner on screen than this (pixels).
uniform float min_px = 1.6;
/// Eye-buffer pixels per pixel of `min_px` (grows with the render scale; xr_boot.rs).
global uniform float line_px_scale;

/// Distance from the axis in radii (signed; ±reach at the ribbon's edges).
varying float across;
/// 0 at the hand, 1 at the far end.
varying float t;
/// Pixels per radius on screen.
varying float radius_px;
/// Brightness kept after widening (1 = not widened).
varying float energy;

// Turns the ribbon around the beam axis toward the eye, at least `min_px` wide.
void vertex() {
	t = VERTEX.y + 0.5;
	vec3 a = (MODELVIEW_MATRIX * vec4(0.0, -0.5, 0.0, 1.0)).xyz;
	vec3 b = (MODELVIEW_MATRIX * vec4(0.0, 0.5, 0.0, 1.0)).xyz;
	vec3 axis = normalize(b - a);
	vec3 p = mix(a, b, t);
	vec3 side = cross(axis, normalize(-p));
	float sl = length(side);
	side = sl > 1e-4 ? side / sl : vec3(1.0, 0.0, 0.0);
	// Size of one pixel at this distance (m).
	float px = length(p) * 2.0 / (PROJECTION_MATRIX[1][1] * VIEWPORT_SIZE.y);
	float r = mix(radius_start, radius_end, t);
	float shown = max(r, px * min_px * line_px_scale * 0.5);
	// Keep the light a widened beam spreads over, but not so dim it stops reading as a beam.
	energy = max(r / shown, 0.6);
	radius_px = shown / px;
	across = sign(VERTEX.x) * reach;
	VERTEX = p + side * (sign(VERTEX.x) * shown * reach);
	NORMAL = vec3(0.0, 0.0, 1.0);
}

/// The beam `x` radii off its axis: a soft coloured body (variance 0.36 radii^2, most of it inside
/// the radius) and a white-hot centre (0.12), clipped where the display tops out.
vec3 beam(float x, vec3 body_col, vec3 core_col) {
	float body = exp(-x * x / 0.72);
	float core = exp(-x * x / 0.24);
	return min(body_col * body + core_col * core, vec3(1.0));
}

// A round beam's look across its width, averaged over the pixel (taps 1/4 px apart).
void fragment() {
	// Taper gracefully when pointing into open space; stay crisp right into the cursor on a panel.
	float along = mix(1.0 - smoothstep(0.15, 1.0, t), 1.0, on_panel);
	float k = energy * along;
	vec3 body_col = color * (0.34 * k);
	vec3 core_col = (vec3(0.8) + color * 0.48) * k;
	float px_step = 0.25 / radius_px;
	vec3 c = vec3(0.0);
	for (int i = 0; i < 4; i++) {
		c += beam(abs(across + px_step * (float(i) - 1.5)), body_col, core_col);
	}
	// Nothing left at the ribbon's edge, so it never shows as a hard edge.
	float edge = 1.0 - abs(across) / reach;
	vec4 o = additive(c * (0.25 * edge * edge));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
