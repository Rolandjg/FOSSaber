// Atmospheric haze lit by the show: a big soft sheet of glow across the far end of the tunnel,
// the stand-in for real volumetric fog (which the Mobile renderer doesn't have).
//
// Perfectly smooth: no noise, no drifting smoke, just soft gradients — a broad glow that peaks
// where the rings converge and thins out toward the sheet's edges and down toward the floor.
// Pure ALU, no texture.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_energy;

uniform float strength = 0.075;
/// Where the tunnel's axis crosses the sheet (world x, y).
uniform vec2 axis_at = vec2(0.0, 2.5);
uniform vec3 base = vec3(0.0008, 0.0010, 0.0020);
/// The hall floor's height: the haze thins out toward it, so the floor never cuts it in a line.
uniform float floor_y = -4.5;

varying vec2 uv;
varying vec2 wxy;

// Passes UV and world XY on.
void vertex() {
	uv = UV;
	wxy = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xy;
}

// Soft glow sheet tinted by the show lights.
void fragment() {
	vec2 q = uv * 2.0 - 1.0;
	// Elliptical falloff to nothing well before the sheet's edges, so it has no shape of its own.
	float r = dot(q * vec2(1.0, 1.15), q * vec2(1.0, 1.15));
	float edges = max(1.0 - r, 0.0);
	edges *= edges;
	edges *= smoothstep(floor_y, floor_y + 7.0, wxy.y);

	vec2 c = (wxy - axis_at) * vec2(0.052, 0.082);
	float r2 = dot(c, c);
	float ax = max(1.0 - r2 * 0.46, 0.0);
	ax *= ax;
	float axis = ax * ax;
	// Layered slow atmospheric god-ray curtains radiating from the monumental far gateways.
	float ang = atan(wxy.y - axis_at.y, wxy.x - axis_at.x);
	float rays = 0.82 + 0.18 * sin(ang * 6.0 + TIME * 0.18) * cos(ang * 4.0 - TIME * 0.11)
		+ 0.07 * sin(ang * 11.0 - TIME * 0.24);
	float horizon = exp(-pow((wxy.y - (floor_y + 5.5)) * 0.13, 2.0));
	float side_w = smoothstep(-16.0, 16.0, wxy.x);
	vec3 side_bleed = mix(arena_light_left.rgb, arena_light_right.rgb, side_w) * (0.26 * (1.0 - axis * 0.5));
	float e = arena_energy.x;
	float peak = 0.14 + 0.86 * (e * e);
	float swell = peak * (1.0 + arena_energy.y * 0.22);
	vec3 lit = arena_light_ring.rgb * (0.35 + axis * 1.10)
		+ arena_light_back.rgb * (0.28 + axis * 1.35 + horizon * 0.35)
		+ side_bleed;
	lit = lit / (1.0 + lit * 0.48);
	vec4 o = additive((lit * swell + base * (0.6 + horizon * 0.7)) * ((0.35 + axis * 1.65) * rays * edges * strength));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
