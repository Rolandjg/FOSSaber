// The cleaved interior of a cut classic metallic note: freshly sheared solid billet alloy
// framed by an anodized outer shell rim, with geometric specular AA so spinning cut halves
// stay silky smooth in VR without fireflies or HDR MSAA stair-stepping.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/jelly.gdshaderinc"

uniform vec4 color : source_color = vec4(1.0, 0.15, 0.25, 1.0);

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

instance uniform vec3 jelly_core = vec3(0.0);
instance uniform vec3 jelly_half = vec3(0.24);
instance uniform float cut_heat : instance_index(15) = 0.0;

varying vec3 cube_pos;
varying vec3 world_pos;
varying vec3 world_normal;
varying float fog_f;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

// Specular + diffuse from one saber point light (smooth falloff to inv_r2 radius).
vec3 cap_saber_light(vec3 wp, vec3 n, vec3 v, vec3 f0, float lobe_aa, vec3 lp, float inv_r2, vec3 lcol) {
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
	float h16 = h4 * h4 * h4 * h4;
	return lcol * (att * ndl * (f0 * (0.06 + 0.75 * h16 * lobe_aa) + vec3(0.35 * h16 * h16 * lobe_aa)));
}

// Records the pre-wobble position, wobbles, then world position/normal and fog.
void vertex() {
	cube_pos = VERTEX - jelly_core;
	jelly_vertex(VERTEX, NORMAL, vec3(0.0), TIME);
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	world_normal = mat3(MODEL_MATRIX) * NORMAL;
	fog_f = exp(-length(CAMERA_POSITION_WORLD - world_pos) * 0.008);
}

// Sheared billet interior with an anodized rim.
void fragment() {
	vec3 q = abs(cube_pos / jelly_half);
	float depth = clamp(max(q.x, max(q.y, q.z)), 0.0, 1.0);
	float d_aa = fwidth(depth);
	float shell = smoothstep(0.84 - d_aa, 0.96 + d_aa, depth);
	float metal_lip = smoothstep(0.94 - d_aa, 0.995 + d_aa, depth);

	vec3 n = normalize(world_normal);
	vec3 v = normalize(CAMERA_POSITION_WORLD - world_pos);
	vec3 r = reflect(-v, n);
	vec3 dndx = dFdx(n);
	vec3 dndy = dFdy(n);
	float n_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 1.0);
	float lobe_aa = 1.0 / (1.0 + n_var * 24.0);

	float ndv = clamp(dot(n, v), 0.0, 1.0);
	float f = 1.0 - ndv;
	float f2 = f * f;
	float fres = f2 * f2 * f;

	vec3 core_f0 = mix(vec3(0.30, 0.33, 0.39), color.rgb * 0.55, 0.28);
	vec3 shell_f0 = color.rgb * 0.98 + vec3(0.04);
	vec3 f0 = mix(core_f0, shell_f0, shell);
	vec3 f_metal = mix(f0, vec3(0.94, 0.97, 1.0), fres * 0.70);

	float shear_coord = cube_pos.x * 165.0 + cube_pos.y * 125.0;
	float shear_px = fwidth(shear_coord);
	float shear_vis = 1.0 - smoothstep(0.35, 1.15, shear_px);
	float grain = 1.0 + (0.10 * sin(shear_coord) + 0.04 * sin(shear_coord * 2.3)) * shear_vis;

	float key_ndl = max(dot(n, KEY_LIGHT_DIR), 0.0);
	vec3 kh = normalize(KEY_LIGHT_DIR + v);
	float kh_d = max(dot(n, kh), 0.0);
	float kh4 = kh_d * kh_d;
	kh4 *= kh4;
	float kh16 = kh4 * kh4 * kh4 * kh4;
	float kh64 = kh16 * kh16 * kh16 * kh16;

	float hor_lip = smoothstep(-0.05, 0.05, r.y) * exp(-max(r.y, 0.0) / 0.13);
	float sky_band = smoothstep(0.45, 0.85, r.y) * (1.0 - smoothstep(0.08, 0.28, abs(r.x)));
	vec3 env = vec3(0.018, 0.022, 0.032) * smoothstep(-0.15, 0.85, r.y)
		+ vec3(0.30, 0.35, 0.46) * hor_lip
		+ vec3(0.86, 0.92, 1.0) * (sky_band * 0.95)
		+ jelly_env_light.rgb * 0.42
		+ arena_light_ring.rgb * (smoothstep(0.05, 0.8, r.y) * 0.40)
		+ mix(arena_light_left.rgb, arena_light_right.rgb, smoothstep(-0.2, 0.2, r.x)) * (smoothstep(0.28, 0.88, abs(r.x)) * 0.42);

	vec3 c = f_metal * grain * (env * 0.90 + vec3(0.88, 0.93, 1.0) * (0.04 * key_ndl + 0.85 * kh16 * key_ndl * lobe_aa + 1.15 * kh64 * key_ndl * lobe_aa));
	c += cap_saber_light(world_pos, n, v, f_metal, lobe_aa, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb);
	c += cap_saber_light(world_pos, n, v, f_metal, lobe_aa, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb);
	c += mix(color.rgb, vec3(0.95, 0.98, 1.0), 0.70) * (metal_lip * (0.24 + 0.48 * fres));

	float ember_heat = clamp(cut_heat * (0.88 + 0.55 * shell), 0.0, 1.0);
	vec3 ember = mix(color.rgb * 1.35, vec3(1.0, 0.96, 0.90) * 1.55, clamp(ember_heat * 1.12, 0.0, 1.0));
	vec3 col = mix(c, ember, ember_heat);
	col = col / (vec3(1.0) + max(col - vec3(1.15), vec3(0.0)) * 0.50);

	vec3 fog_col = vec3(0.0015, 0.0018, 0.0032) + jelly_env_light.rgb * 0.02;
	ALBEDO = mix(fog_col, col, fog_f);
}
