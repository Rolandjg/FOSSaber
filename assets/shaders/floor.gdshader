// The hall's deep floor: a vast, dark, organic volcanic basin a few metres below the track,
// fading smoothly into the dark void in every direction (rust/src/arena.rs).
//
// No slab grid, no glowing rails, no bright floor wash. Broad domain-warped organic stone/still-
// water undulations catch only whisper-quiet reflections of the distant portal and overhead
// lights when the song peaks, staying deeply shadowed everywhere else.
//
// Opaque and unshaded: covers a lot of the view, so it stays lean on Quest 2.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_energy;
/// rgb = rave flash colour × strength, w = how far the song's energy lifts the scene (0..1).
global uniform vec4 arena_rave;

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;
uniform vec3 floor_base = vec3(0.0008, 0.0010, 0.0018);
/// Each side's laser bay x-offset (m) and subtle light reach.
uniform float line_x = 13.0;
uniform float line_reach = 4.2;
/// The ring tunnel's axis height above the floor and its extent along z (near, far).
uniform float ring_h = 7.0;
uniform vec2 ring_z = vec2(4.0, -100.0);
/// The far glow the floor mirrors softly at peak (world position).
uniform vec3 back_at = vec3(0.0, 4.0, -150.0);
uniform float fog_density = 0.030;
/// Past the fog it sinks all the way into the black background (horizontal distance, m).
uniform vec2 black_at = vec2(68.0, 165.0);

varying vec3 wpos;
varying vec3 sides;
varying vec3 soft_ring;
varying vec3 soft_back;
varying vec3 env;

// Reinhard-style squash so bright HDR lights stay in range.
vec3 soft(vec3 c) {
	return c / (1.0 + c);
}

// World position and the squashed show light colours for this vertex.
void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	sides = soft(mix(arena_light_left.rgb, arena_light_right.rgb, step(0.0, wpos.x)));
	soft_ring = soft(arena_light_ring.rgb);
	soft_back = soft(arena_light_back.rgb);
	env = soft(jelly_env_light.rgb);
}

// Dark basin stone lit faintly by the show, fading into the void.
void fragment() {
	vec3 to_cam = CAMERA_POSITION_WORLD - wpos;
	float d = length(to_cam);
	vec3 v = to_cam / d;

	// Large-scale organic dark stone / still mineral basin variation (zero geometric grid).
	vec2 p = wpos.xz * 0.032;
	vec4 n0 = texture(noise_tex, p);
	vec4 n1 = texture(noise_tex, p * 2.3 + (n0.rg - 0.5) * 0.25);
	float organic_tone = 0.68 + 0.48 * (n1.r * 0.6 + n0.g * 0.4);
	float smooth_var = smoothstep(0.28, 0.82, n1.a * 0.6 + n0.r * 0.4);

	// Deeply restrained ambient light pools (no glowing floor rails or glowing joints).
	float dx = abs(wpos.x) - line_x;
	float side_pool = 1.0 / (1.0 + dx * dx / (line_reach * line_reach));
	float in_tunnel = smoothstep(ring_z.y - 30.0, ring_z.y, wpos.z) * (1.0 - smoothstep(ring_z.x, ring_z.x + 25.0, wpos.z));
	float under = 1.0 / (1.0 + (wpos.x * wpos.x) / (ring_h * ring_h * 2.0));
	float e = arena_energy.x;
	float peak = 0.20 + 0.80 * (e * e);

	vec3 light = sides * (side_pool * 0.24 * peak)
		+ soft_ring * (under * in_tunnel * 0.14 * peak)
		+ env * 0.015;

	vec3 col = floor_base * organic_tone + light * (0.022 * organic_tone * (1.0 + arena_rave.w * 7.0));
	col += arena_rave.rgb * (0.045 * organic_tone);

	// Whisper-subtle dark reflection of the distant portal & peak tunnel arches across organic ripples.
	vec3 rv = vec3(-v.x, v.y, -v.z);
	vec3 to_back = normalize(back_at - wpos);
	float k = max(dot(rv, to_back), 0.0);
	float k2 = k * k;
	float k4 = k2 * k2;
	float k16 = k4 * k4;
	k16 *= k16;
	float k64 = k16 * k16;
	k64 *= k64;
	float graze = 1.0 - clamp(v.y, 0.0, 1.0);
	float g2 = graze * graze;
	float g4 = g2 * g2;
	float ahead = clamp(v.z, 0.0, 1.0);
	float refl_mask = mix(0.35, 1.0, smooth_var) * peak;

	col += soft_back * ((k64 * 0.095 + k16 * 0.028) * g4 * refl_mask);
	col += soft_ring * (g4 * g4 * ahead * 0.024 * in_tunnel * refl_mask);

	float fog = exp(-d * fog_density);
	vec3 fog_col = vec3(0.0008, 0.0010, 0.0020) + env * (0.0035 + 0.02 * arena_rave.w) + arena_rave.rgb * 0.025;
	float gone = smoothstep(black_at.x, black_at.y, length(to_cam.xz));
	ALBEDO = mix(fog_col, col, fog) * (1.0 - gone);
}
