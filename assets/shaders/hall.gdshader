// The hall: colossal dark basalt piers and pointed vault ribs around the track, deeply veiled
// in shadow (rust/src/hall.rs). Subtle organic weathered stone grain (no mechanical seams or
// geometric fluting) stays almost lost in darkness until peak light sweeps across its volumes.
//
// Mesh: UV = (across the face, along) in metres; UV2 = (face width m, seed). Opaque and unshaded:
// lean single-tap organic texture + analytical show lights for 90 Hz Quest 2.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_light_center;
global uniform vec4 arena_energy;
/// rgb = rave flash colour × strength, w = how far the song's energy lifts the scene (0..1).
global uniform vec4 arena_rave;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;
uniform vec3 stone = vec3(0.0008, 0.0010, 0.0018);
/// How strongly the dark weathered basalt catches the light.
uniform float albedo = 0.058;
/// Faint ambient skylight and floor bounce — kept deeply dark so volumes emerge only under peaks.
uniform vec3 sky_col = vec3(0.0045, 0.0055, 0.0095);
uniform vec3 sky_dir = vec3(0.0, 0.62, 0.78);
uniform vec3 bounce_col = vec3(0.0010, 0.0012, 0.0022);
/// The ring tunnel's axis (y, z from near to far) and each side's laser bay line (|x|, y).
uniform float ring_y = 2.5;
uniform vec2 ring_z = vec2(4.0, -100.0);
uniform vec2 side_line = vec2(13.0, -4.45);
/// Where the far glow sits.
uniform vec3 back_at = vec3(0.0, 4.0, -150.0);
uniform float fog_density = 0.034;
/// Dark above and below: the light fades out between these heights.
uniform vec2 dark_above = vec2(18.0, 46.0);
uniform vec2 dark_below = vec2(-6.0, -24.0);

varying vec3 wpos;
varying vec3 wnorm;
varying vec3 ring;
varying vec3 sides;
varying vec3 back;
varying vec3 env;
varying float right_side;

// Reinhard-style squash so bright HDR lights stay in range.
vec3 soft(vec3 c) {
	return c / (1.0 + c);
}

// World position/normal and the squashed show light colours.
void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	wnorm = normalize((MODEL_MATRIX * vec4(NORMAL, 0.0)).xyz);
	ring = soft(arena_light_ring.rgb);
	right_side = step(0.0, wpos.x);
	sides = soft(mix(arena_light_left.rgb, arena_light_right.rgb, right_side));
	back = soft(arena_light_back.rgb);
	env = soft(jelly_env_light.rgb);
}

// A long light along z through (x, y) = `at`: falls off with distance from its axis, lights faces
// turned toward it.
float line_light(vec3 p, vec3 n, vec2 at, float reach) {
	vec2 d = at - p.xy;
	float r2 = dot(d, d);
	vec2 l = d * inversesqrt(max(r2, 1e-3));
	float ndl = max(dot(n.xy, l), 0.0) * 0.85 + 0.15;
	return ndl / (1.0 + r2 / (reach * reach));
}

// Dark stone with grain, lit by the ring, side and back lights.
void fragment() {
	vec3 n = normalize(wnorm);
	vec3 to_cam = CAMERA_POSITION_WORLD - wpos;
	float d = length(to_cam);
	vec3 v = to_cam / d;
	float across = UV.x;
	float along = UV.y;
	float width = UV2.x;
	float seed = UV2.y;

	// Subtle organic weathered basalt grain + soft edge occlusion (no geometric grooves/seams).
	float fw = fwidth(across) + 1e-4;
	float e = min(across, width - across);
	vec2 n_uv = vec2(across, along) * 0.095 + vec2(seed * 3.7, seed * 1.9);
	vec4 tex = texture(noise_tex, n_uv);
	float organic = 0.74 + 0.36 * (tex.r * 0.58 + tex.g * 0.28 + tex.a * 0.14);
	float tone = (0.80 + 0.20 * smoothstep(0.0, width * 0.5, e)) * organic;

	// The tunnel only lights where it is (it ends somewhere down the hall).
	float in_tunnel = smoothstep(ring_z.y - 30.0, ring_z.y, wpos.z) * (1.0 - smoothstep(ring_z.x, ring_z.x + 25.0, wpos.z));
	float peak_boost = 1.0 + arena_energy.x * arena_energy.x * 0.45 + arena_energy.y * 0.18;
	vec3 light = ring * (line_light(wpos, n, vec2(0.0, ring_y), 11.0) * 1.15 * in_tunnel * peak_boost);
	vec2 line_at = vec2(right_side > 0.5 ? side_line.x : -side_line.x, side_line.y);
	light += sides * line_light(wpos, n, line_at, 6.8) * 0.95;
	light += soft(arena_light_center.rgb) * (0.16 / (1.0 + dot(wpos, wpos) * 0.004));
	light += env * 0.032;

	// Near the player platform (curbs, keels, deck wings), catch live saber blade glow.
	if (saber_light_left_pos.w > 0.0) {
		vec3 dl = saber_light_left_pos.xyz - wpos;
		float al = max(1.0 - dot(dl, dl) * saber_light_left_pos.w * 0.45, 0.0);
		float ndl = max(dot(n, normalize(dl)), 0.0) * 0.75 + 0.25;
		light += saber_light_left_col.rgb * (al * al * ndl * 0.52);
	}
	if (saber_light_right_pos.w > 0.0) {
		vec3 dr = saber_light_right_pos.xyz - wpos;
		float ar = max(1.0 - dot(dr, dr) * saber_light_right_pos.w * 0.45, 0.0);
		float ndl = max(dot(n, normalize(dr)), 0.0) * 0.75 + 0.25;
		light += saber_light_right_col.rgb * (ar * ar * ndl * 0.52);
	}

	float sky = max(dot(n, normalize(sky_dir)) * 0.75 + 0.25, 0.0);
	vec3 amb = sky_col * (sky * sky) + bounce_col * max(-n.y, 0.0);
	// Song energy lifts the whole hall out of the dark; rave flashes wash over it.
	float lift = 1.0 + arena_rave.w * 6.0;
	vec3 col = stone + (light * albedo * lift + amb) * tone;
	float face_flash = 0.55 + 0.45 * max(dot(n, vec3(-sign(wpos.x), 0.25, 0.0)), 0.0);
	col += arena_rave.rgb * (0.16 * face_flash * tone);

	// Restrained satin stone sheen catching peak ring & side lights (modulated by organic grain).
	vec3 rv = reflect(-v, n);
	vec2 to_ring = normalize(vec2(0.0, ring_y) - wpos.xy);
	float r_ring = max(dot(rv.xy, to_ring), 0.0);
	float rs2 = r_ring * r_ring;
	float rs8 = rs2 * rs2;
	rs8 *= rs8;
	float ndv = clamp(dot(n, v), 0.0, 1.0);
	float f = 1.0 - ndv;
	float rim = f * f * f;
	float sheen_var = 0.6 + 0.8 * tex.a;
	col += ring * (rs8 * (0.032 + 0.065 * rim) * in_tunnel * tone * sheen_var * peak_boost);
	vec2 to_side = normalize(line_at - wpos.xy);
	float r_side = max(dot(rv.xy, to_side), 0.0);
	float ss4 = r_side * r_side;
	ss4 *= ss4;
	col += sides * (ss4 * ss4 * 0.045 * rim * sheen_var / (1.0 + dot(line_at - wpos.xy, line_at - wpos.xy) * 0.015));

	// Subtle far-gateway silhouette rim.
	vec3 to_back = normalize(back_at - wpos);
	float behind = max(dot(-v, to_back), 0.0);
	col += back * (rim * behind * behind * 0.068) + env * (rim * 0.008);

	// Very faint bevel glint along pier edges only where show light hits them.
	float bev = 1.0 - smoothstep(0.04, 0.04 + fw * 1.5 + 0.03, e);
	col += (light * 0.055 + back * 0.010 + sky_col * (0.28 + 0.4 * sky)) * bev;

	// Darkness: everything melts away high up, far down, and with distance into deep black.
	float h = (1.0 - smoothstep(dark_above.x, dark_above.y, wpos.y)) * (1.0 - smoothstep(dark_below.x, dark_below.y, wpos.y));
	col *= 0.20 + 0.80 * h;
	float fog = exp(-d * fog_density);
	vec3 fog_col = vec3(0.0008, 0.0010, 0.0020) + env * (0.0035 + 0.02 * arena_rave.w) + arena_rave.rgb * 0.035;
	ALBEDO = mix(fog_col, col, fog);
}
