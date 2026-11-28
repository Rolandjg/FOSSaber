// Floating luminous dust motes drifting lazily through the hall (arena.rs): one single mesh
// (1 draw call), animated entirely in vertex() so CPU cost is zero. Each mote catches the
// nearby show lights (ring tunnel, left/right laser lines, back glow) AND moving saber blades!
//
// VERTEX = initial position in the volume box; UV = quad corner in [-1, 1];
// COLOR  = (radius_m, phase, speed, warm_tint).
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_energy;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

uniform float brightness = 0.45;

varying vec2 q;
varying vec3 mote_col;

// Animates each mote (rise, wander, wrap) and billboards it towards the camera.
void vertex() {
	q = UV;
	float radius = COLOR.r;
	float phase = COLOR.g * 6.283185;
	float speed = COLOR.b;
	float tint_seed = COLOR.a;

	// Wrap slowly upward through a tall box around the hall; gentle sinusoidal wander.
	vec3 box_min = vec3(-18.0, -3.5, -56.0);
	vec3 box_size = vec3(36.0, 17.5, 64.0);
	vec3 p = VERTEX;
	float rise = (0.14 + 0.17 * speed) * (1.0 + arena_energy.x * 0.55);
	p.y = box_min.y + mod(p.y - box_min.y + TIME * rise, box_size.y);
	p.x += sin(TIME * (0.26 + 0.15 * speed) + phase) * 0.52;
	p.z += cos(TIME * (0.21 + 0.12 * speed) + phase * 1.37) * 0.52;

	vec3 cam = CAMERA_POSITION_WORLD;
	float dist = length(p - cam);
	// Softly fade near the eyes (never pokes the player in VR) and far down the hall.
	float fade = smoothstep(1.4, 3.8, dist) * (1.0 - smoothstep(28.0, 56.0, dist));
	float twinkle = 0.48 + 0.52 * pow(0.5 + 0.5 * sin(TIME * (1.3 + 1.8 * speed) + phase * 2.7), 1.6);

	// Light caught from the arena show + moving saber blades + delicate crystalline bokeh tint.
	float right_side = smoothstep(-2.0, 2.0, p.x);
	vec3 side_c = mix(arena_light_left.rgb, arena_light_right.rgb, right_side);
	float near_sides = exp(-pow((abs(p.x) - 11.5) * 0.14, 2.0));
	float near_tunnel = exp(-dot(p.xy - vec2(0.0, 2.5), p.xy - vec2(0.0, 2.5)) * 0.025);
	vec3 grain_tint = mix(vec3(0.75, 0.88, 1.0), vec3(1.0, 0.90, 0.78), tint_seed);
	vec3 lit = vec3(0.008, 0.010, 0.018) * grain_tint
		+ jelly_env_light.rgb * 0.16
		+ arena_light_ring.rgb * (near_tunnel * 0.36)
		+ side_c * (near_sides * 0.36)
		+ arena_light_back.rgb * (smoothstep(-10.0, -52.0, p.z) * 0.32);

	if (saber_light_left_pos.w > 0.0) {
		vec3 d = p - saber_light_left_pos.xyz;
		float a = max(1.0 - dot(d, d) * saber_light_left_pos.w, 0.0);
		lit += saber_light_left_col.rgb * (a * a * 0.95);
	}
	if (saber_light_right_pos.w > 0.0) {
		vec3 d = p - saber_light_right_pos.xyz;
		float a = max(1.0 - dot(d, d) * saber_light_right_pos.w, 0.0);
		lit += saber_light_right_col.rgb * (a * a * 0.95);
	}

	mote_col = lit * (fade * twinkle * brightness * (0.48 + 0.16 * arena_energy.y));

	// Billboard quad in view space.
	vec3 vp = (VIEW_MATRIX * vec4(p, 1.0)).xyz;
	// Gently grow slightly with distance so far specks don't sub-pixel flicker.
	float sz = radius * (1.0 + dist * 0.042);
	VERTEX = vp + vec3(q * sz, 0.0);
	NORMAL = vec3(0.0, 0.0, 1.0);
}

// Soft round mote, tinted by the nearby lights.
void fragment() {
	float r2 = dot(q, q);
	float m = max(1.0 - r2, 0.0);
	float disc = m * m;
	float core = disc * disc;
	vec4 o = additive(mote_col * (disc * 0.75 + core * 0.65));
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
