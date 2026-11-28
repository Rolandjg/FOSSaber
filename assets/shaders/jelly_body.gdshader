// The outside of a Jell-O cube (whole notes, chain links, and the outer faces of cut halves).
// Unshaded with analytical key light and moving saber blade specular highlights so translucent
// cubes stay fast on Quest while keeping glossy highlights and light-show response.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_opaque, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/jelly.gdshaderinc"

uniform vec4 albedo : source_color = vec4(0.75, 0.11, 0.19, 1.0);
uniform vec4 emission : source_color = vec4(1.0, 0.15, 0.25, 1.0);
uniform float emission_energy = 0.4;
uniform float sheen = 0.45;
// How much of the background the thinnest jelly lets through (0 = opaque).
uniform float clarity = 0.65;
// How fast light dies out in the jelly (1/m).
uniform float absorption = 3.5;
uniform float core_glow = 0.55;
// The heart's radius, as a fraction of the jelly's smallest half size.
uniform float core_size = 0.55;
uniform float env_glow = 0.9;
// Glow on the rounded edges, and how far toward white it goes.
uniform float edge_glow = 0.85;
uniform float edge_whiten = 0.45;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

// The box this jelly came from: its centre in this mesh's space and its half size (m).
instance uniform vec3 jelly_core = vec3(0.0);
instance uniform vec3 jelly_half = vec3(0.2);
// A cut half's cut plane in this mesh's space: inside where dot(xyz, p) + w >= 0. Zero for whole cubes.
instance uniform vec4 jelly_cut = vec4(0.0);
// Set on cut halves for the classic cap's white-hot cut face; unused here.
// Pinned to one index: every material on a cut half must agree on it.
instance uniform float cut_heat : instance_index(15) = 0.0;

varying vec3 obj_pos;
varying vec3 obj_eye;
varying vec3 obj_normal;
varying vec3 world_pos;
varying vec3 world_normal;
varying float fog_f;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

// Diffuse + specular from one saber point light (smooth falloff to inv_r2 radius).
vec3 jelly_point_light(vec3 wp, vec3 n, vec3 v, vec3 base_col, vec3 lpos, float inv_r2, vec3 lcol) {
	if (inv_r2 <= 0.0) {
		return vec3(0.0);
	}
	vec3 d = lpos - wp;
	float d2 = dot(d, d);
	float att = max(1.0 - d2 * inv_r2, 0.0);
	if (att <= 0.0) {
		return vec3(0.0);
	}
	att *= att;
	vec3 l = d * inversesqrt(max(d2, 1e-4));
	float ndl = max(dot(n, l), 0.0);
	vec3 h = normalize(l + v);
	float ndh = max(dot(n, h), 0.0);
	float h2 = ndh * ndh;
	float h4 = h2 * h2;
	float h16 = h4 * h4 * h4 * h4;
	return lcol * (att * (base_col * ndl * 0.5 + vec3(0.35 * h16 * h2 * ndl)));
}

// Saves object-space inputs, applies the wobble, then world position and fog.
void vertex() {
	obj_pos = VERTEX;
	obj_normal = NORMAL; // before the wobble bends it
	mat3 m = mat3(MODEL_MATRIX);
	obj_eye = inverse(m) * (CAMERA_POSITION_WORLD - MODEL_MATRIX[3].xyz);
	jelly_vertex(VERTEX, NORMAL, vec3(0.0), TIME);
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	world_normal = m * NORMAL;
	fog_f = exp(-length(CAMERA_POSITION_WORLD - world_pos) * 0.008);
}

// Translucent jelly: tint, key and saber highlights, rim glow, fog.
void fragment() {
	vec3 d = normalize(obj_pos - obj_eye);
	d += vec3(1e-5) * step(abs(d), vec3(1e-5)); // no zero components to divide by
	vec3 p = obj_pos - jelly_core;

	// Where the ray leaves the box…
	vec3 t_far = max((jelly_half - p) / d, (-jelly_half - p) / d);
	float t_exit = min(min(t_far.x, t_far.y), t_far.z);
	// …or the cut face, if it gets there first.
	float dn = dot(jelly_cut.xyz, d);
	if (dn < -1e-4) {
		t_exit = min(t_exit, -(dot(jelly_cut.xyz, obj_pos) + jelly_cut.w) / dn);
	}
	float thickness = clamp(t_exit, 0.0, 1.0);
	float transmit = exp(-thickness * absorption);

	// The heart: the length of the ray inside a sphere at the core.
	float rc = core_size * min(min(jelly_half.x, jelly_half.y), jelly_half.z);
	float b = dot(p, d);
	float disc = b * b - (dot(p, p) - rc * rc);
	float heart = 0.0;
	if (disc > 0.0) {
		float s = sqrt(disc);
		float chord = max(min(-b + s, t_exit) - max(-b - s, 0.0), 0.0);
		heart = chord / (2.0 * rc);
	}

	vec3 n_w = normalize(world_normal);
	vec3 v_w = normalize(CAMERA_POSITION_WORLD - world_pos);
	vec3 dndx = dFdx(n_w);
	vec3 dndy = dFdy(n_w);
	float n_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 1.0);
	float spec_aa = 1.0 / (1.0 + n_var * 28.0);

	float facing = clamp(dot(n_w, v_w), 0.0, 1.0);
	float f = 1.0 - facing;
	float f3 = f * f * f;
	float body = 1.0 - transmit;

	// 0 on a flat face, ~0.29 halfway round an edge, ~0.42 at a corner.
	vec3 an = abs(normalize(obj_normal));
	float edge = smoothstep(0.03, 0.22, 1.0 - max(max(an.x, an.y), an.z));
	vec3 rim = mix(emission.rgb, vec3(1.0), edge_whiten);

	// Analytical glossy key light + anti-aliased studio softbox reflection + arena & saber lights.
	float key_ndl = max(dot(n_w, KEY_LIGHT_DIR), 0.0);
	vec3 kh = normalize(KEY_LIGHT_DIR + v_w);
	float kh_d = max(dot(n_w, kh), 0.0);
	float kh2 = kh_d * kh_d;
	float kh4 = kh2 * kh2;
	float kh32 = kh4 * kh4 * kh4 * kh4 * kh4 * kh4 * kh4 * kh4;
	vec3 refl = reflect(-v_w, n_w);
	float box_glint = smoothstep(0.68 - sqrt(n_var) * 0.25, 0.92 + sqrt(n_var) * 0.15, dot(refl, normalize(vec3(0.14, 0.86, 0.48))))
		* smoothstep(0.25, 0.75, refl.y);
	float wet_spec = (0.68 * kh32 * key_ndl + 0.50 * box_glint * (0.2 + 0.8 * f)) * spec_aa;

	// Subtle internal caustic shimmer swimming through the thick translucent gel.
	float caustic = 0.5 + 0.5 * sin(p.x * 24.0 + p.y * 19.0 + TIME * 2.2) * cos(p.z * 21.0 - p.y * 17.0 - TIME * 1.7);
	caustic = caustic * caustic * body * (0.28 + 0.72 * heart);

	vec3 direct = vec3(0.78, 0.85, 1.0) * (0.58 * (albedo.rgb * (key_ndl * 0.42 + 0.09) + vec3(wet_spec)));
	direct += albedo.rgb * (arena_light_left.rgb * max(-n_w.x, 0.0) + arena_light_right.rgb * max(n_w.x, 0.0)) * 0.52;
	// Subsurface forward scatter from arena side lights passing through thin gelatin edges.
	direct += (arena_light_left.rgb * max(n_w.x, 0.0) + arena_light_right.rgb * max(-n_w.x, 0.0)) * emission.rgb * (0.14 * transmit);
	direct += jelly_point_light(world_pos, n_w, v_w, albedo.rgb, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb);
	direct += jelly_point_light(world_pos, n_w, v_w, albedo.rgb, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb);

	// Delicate sugar-glass iridescence right along grazing Fresnel rims.
	vec3 irid = mix(emission.rgb, vec3(0.82, 0.94, 1.0), 0.45) * (f3 * 0.22);

	vec3 col = direct
		+ emission.rgb * (emission_energy * (0.4 + 0.6 * body) + sheen * f3 + core_glow * heart * heart + 0.24 * caustic)
		+ irid
		+ jelly_env_light.rgb * emission.rgb * env_glow * (body + f3)
		+ (rim * edge_glow + jelly_env_light.rgb * 0.65) * edge;
	col = col / (vec3(1.0) + max(col - vec3(1.18), vec3(0.0)) * 0.48);

	vec3 fog_col = vec3(0.004, 0.004, 0.008) + jelly_env_light.rgb * 0.05;
	ALBEDO = mix(fog_col, col, fog_f);
	ALPHA = clamp(mix(1.0 - clarity * transmit, 1.0, f3 * 0.82) + heart * 0.25 + edge * 0.6 + wet_spec * 0.25, 0.0, 1.0);
}
