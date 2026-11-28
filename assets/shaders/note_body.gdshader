// Classic note body: bare CNC-machined anodized metal with mirror-polished squircle bevels,
// a refined chamfered rim, and a finely brushed anisotropic recessed face.
//
// VR Anti-Aliasing (Vlachos / Kaplanyan geometric specular AA):
// - Computes per-pixel normal variance (`dFdx(n_w)` / `dFdy(n_w)`) and widens reflection strips,
//   horizon breaks, tunnel ring bands, and Phong lobes to match the exact pixel footprint so
//   curved bevels and chamfers stay silky smooth with zero sparkling or crawling at any distance.
// - Smooths the 45° chamfer corner transition and fades sub-pixel normal detail cleanly.
// - Soft-shoulders peak linear radiance so hardware MSAA resolves silhouette edges smoothly
//   without post-tonemap HDR stair-stepping.
//
// Pure-ALU unshaded metallic PBR approximation so Quest 2 stays locked at 90 Hz without
// reflection probes or dynamic OmniLight3D loops.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_opaque, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/jelly.gdshaderinc"

uniform vec4 color : source_color = vec4(1.0, 0.15, 0.25, 1.0);
// Overall metallic reflection intensity.
uniform float env_scale = 1.0;
// Recessed panel: where the machined chamfer starts and ends (fraction of the half size).
uniform float panel_from = 0.69;
uniform float panel_to = 0.78;
// Local bounce light cast onto the front metallic recess by the inlaid white arrow / dot.
uniform vec2 arrow_a = vec2(-0.15, -0.155);
uniform vec2 arrow_b = vec2(0.15, -0.155);
uniform vec2 arrow_c = vec2(0.0, -0.05);
uniform float arrow_round = 0.014;
uniform float dot_radius = 0.07;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_back;
global uniform vec4 arena_light_ring;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_light_center;
global uniform vec4 arena_energy;
global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;

// The block this mesh came from: its centre in this mesh's space and its half size (m).
instance uniform vec3 jelly_core = vec3(0.0);
instance uniform vec3 jelly_half = vec3(0.24);
// Set on cut halves for the jelly shader; unused here.
instance uniform vec4 jelly_cut = vec4(0.0);
// What's on the front face: 0 nothing, 1 arrow, 2 cube dot, 3 chain-link dot.
instance uniform float note_mark = 0.0;
// Set on cut halves for the classic cap's plasma sear; pinned so every material agrees.
instance uniform float cut_heat : instance_index(15) = 0.0;

varying vec3 obj_pos;
varying vec3 obj_normal;
varying vec3 world_pos;
varying float fog_f;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

const vec3 SKY_KEY_AXIS = vec3(0.145, 0.855, 0.498);
const vec3 SKY_KEY_R = vec3(0.960, 0.0, -0.280);
const vec3 SKY_KEY_U = vec3(-0.240, 0.518, -0.821);

const vec3 FRONT_KEY_AXIS = vec3(0.195, 0.385, 0.902);
const vec3 FRONT_KEY_R = vec3(0.977, 0.0, -0.211);
const vec3 FRONT_KEY_U = vec3(-0.081, 0.923, -0.376);

const vec3 FRONT_FILL_AXIS = vec3(-0.425, 0.175, 0.888);
const vec3 FRONT_FILL_R = vec3(0.902, 0.0, 0.432);
const vec3 FRONT_FILL_U = vec3(0.076, 0.985, -0.158);

const vec3 LOW_RIM_AXIS = vec3(-0.18, -0.34, 0.923);
const vec3 LOW_RIM_R = vec3(0.981, 0.0, 0.191);
const vec3 LOW_RIM_U = vec3(-0.065, 0.940, 0.334);

// Saves object-space inputs, applies the wobble, then world position and fog.
void vertex() {
	obj_pos = VERTEX - jelly_core;
	obj_normal = NORMAL;
	jelly_vertex(VERTEX, NORMAL, vec3(0.0), TIME);
	world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	fog_f = exp(-length(CAMERA_POSITION_WORLD - world_pos) * 0.008);
}

// Signed distance to the triangle a, b, c in 2D (Inigo Quilez).
float sd_triangle(vec2 p, vec2 a, vec2 b, vec2 c) {
	vec2 e0 = b - a, e1 = c - b, e2 = a - c;
	vec2 v0 = p - a, v1 = p - b, v2 = p - c;
	vec2 pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
	vec2 pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
	vec2 pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
	float s = sign(e0.x * e2.y - e0.y * e2.x);
	vec2 d = min(min(vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
			vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))),
			vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)));
	return -sqrt(d.x) * sign(d.y);
}

// Anti-aliased studio/architectural light strip seen along `axis` (world space).
// Energy-conserving attenuation lowers peak intensity gently as `soft` widens over a pixel.
float soft_box(vec3 r, vec3 axis, vec3 right, vec3 up, vec2 size, float soft) {
	float k = dot(r, axis);
	if (k <= 0.04) {
		return 0.0;
	}
	vec2 p = vec2(dot(r, right), dot(r, up)) / k;
	vec2 q = abs(p) - size;
	float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
	float cov = 1.0 - smoothstep(-soft, soft, d);
	float energy = 1.0 / (1.0 + soft * 2.2);
	return cov * energy;
}

// High-contrast 360° dark-vault metallic reflection map in direction `r` from `wp`, filtered
// by `soft` (roughness + geometric normal-variance AA) and `ring_fw` (pixel footprint on rings).
vec3 arena_env(vec3 r, vec3 wp, float soft, float ring_fw) {
	const vec3 studio_cool = vec3(0.86, 0.92, 1.0);
	const vec3 studio_warm = vec3(1.0, 0.97, 0.94);

	float sky_strip = soft_box(r, SKY_KEY_AXIS, SKY_KEY_R, SKY_KEY_U, vec2(0.32, 0.085), soft);
	float front_strip = soft_box(r, FRONT_KEY_AXIS, FRONT_KEY_R, FRONT_KEY_U, vec2(0.28, 0.078), soft * 1.15);
	float side_strip = soft_box(r, FRONT_FILL_AXIS, FRONT_FILL_R, FRONT_FILL_U, vec2(0.17, 0.065), soft * 1.3);
	float low_kick = soft_box(r, LOW_RIM_AXIS, LOW_RIM_R, LOW_RIM_U, vec2(0.30, 0.052), soft * 1.5);

	float up_mask = smoothstep(0.28, 0.65, r.y);
	float ax_over = abs(r.x) / max(r.y, 0.25);
	float rail_aa = soft * 1.6 + 0.035;
	float rails = up_mask * (1.0 - smoothstep(0.025, 0.06 + rail_aa, abs(ax_over - 0.56))) / (1.0 + soft * 3.0);
	float center_rib = smoothstep(0.58, 0.86, r.y) * (1.0 - smoothstep(0.015, 0.05 + soft * 1.4, abs(r.x))) / (1.0 + soft * 3.0);

	vec3 c = studio_cool * (sky_strip * 1.78 + rails * 1.12 + center_rib * 0.86)
		+ studio_warm * (front_strip * 1.36 + side_strip * 0.82 + low_kick * 0.48);

	// Smooth metallic horizon contrast break (filtered by `soft`).
	float above_hor = smoothstep(-0.04 - soft * 0.75, 0.04 + soft * 0.65, r.y);
	float hor_lip = above_hor * exp(-max(r.y, 0.0) / (0.095 + soft * 1.6)) / (1.0 + soft * 1.8);
	c += vec3(0.018, 0.022, 0.032) * smoothstep(-0.1, 0.85, r.y);
	c += vec3(0.006, 0.007, 0.012) * smoothstep(0.05, -0.7, r.y);
	c += (vec3(0.28, 0.33, 0.44) + jelly_env_light.rgb * 0.85) * hor_lip;

	// Live passing tunnel ring reflections, smoothly band-limited by `ring_fw` to avoid moiré.
	float r_xy = max(length(r.xy), 0.20);
	float z_ring = wp.z + r.z * (5.6 / r_xy);
	float ring_cos = max(0.5 + 0.5 * cos(z_ring * 1.25), 1e-4);
	float ring_vis = 1.0 - smoothstep(0.45, 1.8, ring_fw);
	float ring_sharp = mix(14.0, 3.0, clamp(soft * 5.0 + ring_fw * 0.5, 0.0, 1.0));
	float ring_band = pow(ring_cos, ring_sharp) * smoothstep(0.14, 0.44, r_xy) * smoothstep(-0.4, 0.2, r.y) * ring_vis;
	c += arena_light_ring.rgb * (ring_band * 1.45 + smoothstep(0.2, 0.85, r.y) * 0.14);

	// Flanking side laser shafts & pier lights (smooth left-right transition, no hard step seam).
	vec3 side_col = mix(arena_light_left.rgb, arena_light_right.rgb, smoothstep(-0.18 - soft, 0.18 + soft, r.x));
	float side_x = smoothstep(0.32, 0.90, abs(r.x));
	float side_slit = side_x * exp(-abs(r.y - 0.05) / (0.10 + soft * 1.5)) / (1.0 + soft * 1.5);
	float side_wash = side_x * (1.0 - smoothstep(0.30, 0.88, abs(r.y))) * 0.24;
	c += side_col * (side_slit * 1.25 + side_wash);

	// Far gateway glow along -Z.
	float back_gate = smoothstep(0.42, 0.94, -r.z) * (1.0 - smoothstep(0.24, 0.72, abs(r.y - 0.08)));
	c += arena_light_back.rgb * (back_gate * 1.25);

	// Subtle center accent reflection.
	float cen = smoothstep(0.10, -0.55, r.y) * (1.0 - smoothstep(0.15, 0.65 + soft, abs(r.x)));
	c += arena_light_center.rgb * (cen * 0.34);

	return c * env_scale;
}

// Analytical moving saber blade reflection on bare metal, damped by geometric specular AA.
vec3 saber_point_light(vec3 wp, vec3 n, vec3 v, vec3 f_metal, float sharp, float lobe_aa, float tight_aa, vec3 lpos, float inv_r2, vec3 lcol) {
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
	float h64 = h16 * h16 * h16 * h16;
	vec3 spec_broad = f_metal * (0.58 * h16 * lobe_aa);
	vec3 spec_tight = mix(f_metal, vec3(1.0), 0.35) * (mix(0.65, 1.35, sharp) * h64 * tight_aa);
	return lcol * (att * ndl * (f_metal * 0.035 + spec_broad + spec_tight));
}

// Anodized metal body: bevels, rim, brushed face, env and saber reflections.
void fragment() {
	vec3 n0 = normalize(obj_normal);
	vec3 an = abs(n0);
	float m = max(max(an.x, an.y), an.z);
	// 0 on a flat face, 1 round the curved squircle bevel edges.
	float edge = smoothstep(0.14, 0.34, 1.0 - m);
	float flat_face = 1.0 - edge;

	// In-plane face coordinates (-1..1) and local tangent axes for brushed CNC metal grain.
	vec3 p = obj_pos / jelly_half;
	vec3 ax_u, ax_v;
	vec2 fp;
	if (an.x >= m) {
		ax_u = vec3(0.0, 0.0, 1.0); ax_v = vec3(0.0, 1.0, 0.0); fp = p.zy;
	} else if (an.y >= m) {
		ax_u = vec3(1.0, 0.0, 0.0); ax_v = vec3(0.0, 0.0, 1.0); fp = p.xz;
	} else {
		ax_u = vec3(1.0, 0.0, 0.0); ax_v = vec3(0.0, 1.0, 0.0); fp = p.xy;
	}
	vec2 fa = abs(fp);
	float r = max(fa.x, fa.y);
	float px = fwidth(r);
	// Fade the thin machined chamfer out smoothly before it drops below ~3 screen pixels.
	float detail = 1.0 - smoothstep(0.009, 0.034, px);

	// Machined chamfer step around the recessed inner plate with smooth 45° diagonal corners.
	float t = clamp((r - panel_from) / (panel_to - panel_from), 0.0, 1.0);
	float ring = sin(t * 3.14159) * flat_face * detail;
	float sx = fp.x >= 0.0 ? 1.0 : -1.0;
	float sy = fp.y >= 0.0 ? 1.0 : -1.0;
	float diag_w = smoothstep(-0.045 - px, 0.045 + px, fa.x - fa.y);
	vec3 out_dir = normalize(mix(ax_v * sy, ax_u * sx, diag_w));
	float recess = (1.0 - smoothstep(panel_from - 0.02 - px, panel_to + px, r)) * flat_face;

	// Fine anti-aliased horizontal CNC brushed metal micro-grain inside the recessed plate.
	float brush_px = fwidth(fp.y * 135.0);
	float brush_vis = (1.0 - smoothstep(0.25, 0.90, brush_px)) * recess * flat_face;
	float b1 = sin(fp.y * 270.0 + sin(fp.x * 17.0) * 0.45);
	float b2 = sin(fp.y * 580.0 + fp.x * 6.5);
	float brush = (b1 * 0.62 + b2 * 0.38) * brush_vis;

	vec3 n_obj = n0 - out_dir * (ring * 0.62) + ax_v * (brush * 0.038);
	// Anti-aliased CNC groove crease where the chamfer drops into the recessed face.
	float groove_w = max(0.042, px * 2.2);
	float groove_ao = 1.0 - (1.0 - smoothstep(0.0, groove_w, abs(r - panel_from))) * 0.46 * flat_face * detail;

	mat3 model3 = mat3(MODEL_MATRIX);
	vec3 n_w = normalize(model3 * n_obj);
	vec3 t_w = normalize(model3 * ax_u);
	vec3 b_w = normalize(model3 * ax_v);
	vec3 v_w = normalize(CAMERA_POSITION_WORLD - world_pos);
	vec3 refl = reflect(-v_w, n_w);

	// Geometric Specular Anti-Aliasing: measure world-normal variation across the 2×2 pixel quad.
	vec3 dndx = dFdx(n_w);
	vec3 dndy = dFdy(n_w);
	float n_var = clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 1.0);
	float spec_aa = sqrt(n_var);
	float lobe_aa = 1.0 / (1.0 + n_var * 24.0);
	float tight_aa = 1.0 / (1.0 + n_var * 64.0);

	float r_xy_fw = max(length(refl.xy), 0.20);
	float ring_fw = fwidth((world_pos.z + refl.z * (5.6 / r_xy_fw)) * 1.25);

	float ndv = clamp(dot(n_w, v_w), 0.0, 1.0);
	float f = 1.0 - ndv;
	float f2 = f * f;
	float fres = f2 * f2 * f;

	// True metallic conductor Fresnel: richly saturated anodized metal F0 sweeping to clean chrome at grazing angles.
	vec3 deep = color.rgb * color.rgb;
	vec3 metal_hue = mix(deep, color.rgb, 0.74);
	vec3 f0_frame = metal_hue * 1.04 + vec3(0.045);
	vec3 f0_recess = metal_hue * 0.90 + vec3(0.025);
	vec3 f0_metal = mix(f0_frame, f0_recess, recess) * (1.0 + brush * 0.075);
	vec3 grazing_chrome = mix(color.rgb, vec3(1.0), 0.68);
	vec3 f_metal = mix(f0_metal, grazing_chrome, clamp(fres * 0.88 + edge * f2 * 0.24, 0.0, 1.0));

	// Two-finish machined metal with pixel-footprint-filtered environment softness (zero bevel shimmer).
	float polished = clamp((1.0 - recess) + ring * 0.80, 0.0, 1.0);
	float env_soft = mix(0.068, 0.028, polished) + spec_aa * 0.60;
	vec3 env_metal = arena_env(refl, world_pos, env_soft, ring_fw);

	float cavity = mix(1.04, 0.84, recess) * groove_ao;
	vec3 metal_refl = f_metal * env_metal * (0.98 * cavity);

	// Filtered edge-catch highlight on the chamfer and curved squircle bevel (softened by spec_aa).
	float crisp_soft = 0.036 + spec_aa * 0.72;
	vec3 env_crisp = arena_env(refl, world_pos, crisp_soft, ring_fw);
	metal_refl += mix(f_metal, vec3(1.0), 0.32) * env_crisp * ((ring * 0.36 + edge * fres * 0.42) * lobe_aa);

	// Subtle luminous rim accent along the curved bevel so blocks stay crisp and unmistakable in dark verses.
	vec3 edge_rim = mix(color.rgb, vec3(0.92, 0.96, 1.0), 0.25) * (edge * (0.10 + 0.16 * f2) * cavity);

	// Rich subtle base sheen so anodized color always reads cleanly even away from specular strips.
	vec3 diffuse_col = deep * 0.038 * cavity;

	// Direct KeyLight: filtered metallic specular + anisotropic brushed highlight.
	float key_ndl = max(dot(n_w, KEY_LIGHT_DIR), 0.0);
	vec3 kh = normalize(KEY_LIGHT_DIR + v_w);
	float kh_d = max(dot(n_w, kh), 0.0);
	float kh2 = kh_d * kh_d;
	float kh4 = kh2 * kh2;
	float kh16 = kh4 * kh4 * kh4 * kh4;
	float kh64 = kh16 * kh16 * kh16 * kh16;
	float kh256 = kh64 * kh64 * kh64 * kh64;
	float ht = dot(kh, t_w);
	float hb = dot(kh, b_w);
	float aniso_e = -(ht * ht * 110.0 + hb * hb * 14.0);
	float aniso_spec = exp(max(aniso_e, -24.0)) * recess * flat_face * lobe_aa;

	vec3 key_spec = f_metal * (mix(0.42, 0.82, polished) * kh64 * lobe_aa + aniso_spec * 0.78)
		+ mix(f_metal, vec3(1.0), 0.48) * (mix(0.28, 1.15, polished) * kh256 * tight_aa);
	vec3 direct = vec3(0.88, 0.93, 1.0) * (key_ndl * (diffuse_col + key_spec));

	// Directional metallic sheen from flanking left/right arena lights.
	vec3 side_diff = arena_light_left.rgb * max(-n_w.x, 0.0) + arena_light_right.rgb * max(n_w.x, 0.0);
	direct += f0_metal * (side_diff * 0.18 * cavity);

	// Live moving saber blades casting anti-aliased metallic specular across the approaching block.
	direct += saber_point_light(world_pos, n_w, v_w, f_metal, polished, lobe_aa, tight_aa, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb);
	direct += saber_point_light(world_pos, n_w, v_w, f_metal, polished, lobe_aa, tight_aa, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb);

	// Soft metallic reflection of the inlaid white arrow/dot onto the surrounding brushed cavity.
	vec3 mark_bounce = vec3(0.0);
	if (note_mark > 0.5 && n0.z > 0.55) {
		vec2 q = obj_pos.xy;
		float d;
		if (note_mark < 1.5) {
			d = sd_triangle(q, arrow_a, arrow_b, arrow_c) - arrow_round;
		} else {
			float dr = note_mark > 2.5 ? dot_radius * 0.55 : dot_radius;
			d = length(q) - dr;
		}
		d = max(d, 0.0);
		float front = smoothstep(0.55, 0.82, n0.z);
		float near_spill = exp(-d / 0.013);
		float wide_spill = exp(-d / 0.044);
		float tight_edge = exp(-d / 0.0055);
		float grain_k = 1.0 + brush * 0.12;
		mark_bounce = (f0_metal * (near_spill * 0.54 + wide_spill * 0.16) + mix(f0_metal, vec3(1.0), 0.52) * (tight_edge * 0.22)) * front * grain_k;
	}

	vec3 col = direct + metal_refl + edge_rim + mark_bounce;
	// Soft highlight shoulder prevents multi-stop HDR spikes from breaking MSAA silhouette coverage.
	col = col / (vec3(1.0) + max(col - vec3(1.12), vec3(0.0)) * 0.55);

	vec3 fog_col = vec3(0.0015, 0.0018, 0.0032) + jelly_env_light.rgb * 0.02;
	ALBEDO = mix(fog_col, col, fog_f);
}
