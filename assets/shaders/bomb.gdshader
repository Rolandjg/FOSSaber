// Sea-mine bombs (note_field.rs): dark brushed gunmetal core with sharp analytical metallic
// highlights from the key light and both sabers, plus a menacing slow-pulsing crimson danger
// rim and subtle glowing seam so bombs read instantly as hazards against the dark arena.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_energy;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

varying vec3 wpos;
varying vec3 wnorm;
varying vec3 lpos;
varying float fog_f;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

// Specular + diffuse from one saber point light (smooth falloff to inv_r2 radius).
vec3 bomb_saber_light(vec3 wp, vec3 n, vec3 v, vec3 lp, float inv_r2, vec3 lcol) {
	if (inv_r2 <= 0.0) {
		return vec3(0.0);
	}
	vec3 d = lp - wp;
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
	float h4 = ndh * ndh;
	h4 *= h4;
	float spec = h4 * h4 * h4 * 0.65;
	return lcol * (att * ndl * (vec3(0.08) + vec3(spec)));
}

// World position/normal for lighting, plus distance fog (0.008 per metre).
void vertex() {
	lpos = VERTEX;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	wnorm = mat3(MODEL_MATRIX) * NORMAL;
	fog_f = exp(-length(CAMERA_POSITION_WORLD - wpos) * 0.008);
}

// Gunmetal core, key and saber highlights, pulsing crimson rim and seam.
void fragment() {
	vec3 n = normalize(wnorm);
	vec3 v = normalize(CAMERA_POSITION_WORLD - wpos);
	vec3 dndx = dFdx(n);
	vec3 dndy = dFdy(n);
	float n_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 1.0);
	float lobe_aa = 1.0 / (1.0 + n_var * 28.0);
	float ndv = clamp(dot(n, v), 0.0, 1.0);
	float fres = 1.0 - ndv;
	float f3 = fres * fres * fres;

	// Dark forged gunmetal base with anti-aliased metallic horizon glint and live arena reflections.
	vec3 base = vec3(0.036, 0.040, 0.056);
	float key_ndl = max(dot(n, KEY_LIGHT_DIR), 0.0);
	vec3 kh = normalize(KEY_LIGHT_DIR + v);
	float kh_d = max(dot(n, kh), 0.0);
	float kh4 = kh_d * kh_d;
	kh4 *= kh4;
	float kspec = kh4 * kh4 * kh4 * kh4 * 1.25 * lobe_aa;

	vec3 r = reflect(-v, n);
	float hor = smoothstep(-0.04, 0.06, r.y) * exp(-max(r.y, 0.0) / 0.12) * 0.22 * lobe_aa;
	float studio = smoothstep(0.35, 0.88, r.y) * 0.20 + hor;
	float r_xy = max(length(r.xy), 0.20);
	float z_ring = (wpos.z + r.z * (5.6 / r_xy)) * 1.25;
	float ring_vis = 1.0 - smoothstep(0.45, 1.8, fwidth(z_ring));
	float rw = 0.5 + 0.5 * cos(z_ring);
	rw *= rw;
	rw *= rw;
	float ring_band = (rw * rw) * smoothstep(-0.3, 0.3, r.y) * ring_vis;
	vec3 side_bounce = (arena_light_left.rgb * max(-n.x, 0.0) + arena_light_right.rgb * max(n.x, 0.0)) * 0.12;
	vec3 col = base * (0.14 + key_ndl * 0.34)
		+ vec3(0.80, 0.88, 1.0) * (kspec * key_ndl * 0.95 + studio * (0.35 + 0.65 * fres))
		+ arena_light_ring.rgb * (ring_band * 0.32);
	col += base * jelly_env_light.rgb * 0.22 + side_bounce;
	col += bomb_saber_light(wpos, n, v, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb);
	col += bomb_saber_light(wpos, n, v, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb);

	// Menacing crimson-violet hazard rim + rotating warning energy collar at spike roots.
	float pulse = 0.65 + 0.35 * sin(TIME * 4.8) + arena_energy.y * 0.22;
	float rad = length(lpos);
	float spike_band = smoothstep(0.115, 0.135, rad) * (1.0 - smoothstep(0.135, 0.16, rad));
	float sweep = 0.65 + 0.35 * sin(atan(lpos.z, lpos.x) * 3.0 + TIME * 3.8);
	vec3 danger = vec3(0.95, 0.14, 0.22);
	vec3 cold_rim = vec3(0.45, 0.54, 0.78);
	col += mix(cold_rim, danger, 0.58 * clamp(pulse, 0.0, 1.2)) * (f3 * 0.90)
		+ danger * (spike_band * 0.52 * pulse * sweep);
	col = col / (vec3(1.0) + max(col - vec3(1.15), vec3(0.0)) * 0.50);

	vec3 fog_col = vec3(0.0015, 0.0018, 0.0032) + jelly_env_light.rgb * 0.02;
	ALBEDO = mix(fog_col, col, fog_f);
}
