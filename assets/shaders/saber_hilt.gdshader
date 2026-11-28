// Machined lightsaber hilt (chrome, dark metal, ribbed rubber): unshaded with analytical
// metallic specular from the overhead key light and both saber blades, so each hilt catches
// colored reflections from both blades without any OmniLight3D overhead.
//
// Vertex COLOR.rgb = base albedo; UV.x = metallic; UV.y = roughness.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

global uniform vec4 saber_light_left_pos;
global uniform vec4 saber_light_left_col;
global uniform vec4 saber_light_right_pos;
global uniform vec4 saber_light_right_col;
global uniform vec4 jelly_env_light;
global uniform vec4 arena_light_left;
global uniform vec4 arena_light_right;
global uniform vec4 arena_light_ring;

uniform vec3 color = vec3(1.0, 0.15, 0.2);
uniform float energy = 1.0;

varying vec3 wpos;
varying vec3 wnorm;
varying float ly;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

// Diffuse + metallic specular from one saber point light (smooth falloff to inv_r2 radius).
vec3 hilt_point(vec3 wp, vec3 n, vec3 v, vec3 base, float metal, float smooth_k, vec3 lpos, float inv_r2, vec3 lcol) {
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
	float h8 = h4 * h4;
	float spec = mix(h8, h8 * h8, smooth_k) * mix(0.08, 0.9, metal);
	vec3 f0 = mix(vec3(0.04), base, metal);
	return lcol * (att * ndl * (base * (1.0 - metal) * 0.7 + f0 * spec * 2.2));
}

// Height along the hilt and world position/normal.
void vertex() {
	ly = VERTEX.y;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	wnorm = mat3(MODEL_MATRIX) * NORMAL;
}

// Picks the hilt material by height and lights it from the key and both blades.
void fragment() {
	vec3 base = COLOR.rgb;
	float metal = UV.x;
	float rough = UV.y;
	vec3 n = normalize(wnorm);
	vec3 v = normalize(CAMERA_POSITION_WORLD - wpos);
	vec3 dndx = dFdx(n);
	vec3 dndy = dFdy(n);
	float lobe_aa = 1.0 / (1.0 + clamp(dot(dndx, dndx) + dot(dndy, dndy), 0.0, 1.0) * 20.0);
	float ndv = clamp(dot(n, v), 0.0, 1.0);
	// Fine anti-aliased radial CNC lathe turning micro-grain along metallic sections.
	float lathe_px = fwidth(ly * 260.0);
	float lathe_fade = 1.0 - smoothstep(0.4, 1.2, lathe_px);
	float lathe = 1.0 + 0.055 * sin(ly * 1633.0) * lathe_fade * metal;
	float smooth_k = clamp((1.0 - rough) * lathe, 0.0, 1.0);

	// Key light + soft studio band for metallic chrome readability, plus subtle machined bands.
	float key_ndl = max(dot(n, KEY_LIGHT_DIR), 0.0);
	vec3 kh = normalize(KEY_LIGHT_DIR + v);
	float kh_d = max(dot(n, kh), 0.0);
	float kh2 = kh_d * kh_d;
	float kh4 = kh2 * kh2;
	float kh8 = kh4 * kh4;
	float kspec = mix(kh8, kh8 * kh8, smooth_k) * mix(0.08, 1.05, metal) * lobe_aa;
	vec3 f0 = mix(vec3(0.04), base, metal);
	vec3 col = vec3(0.76, 0.84, 1.0) * (0.64 * (base * (1.0 - metal) * key_ndl + f0 * kspec * 1.75));

	// Live cathedral + studio metallic reflections so chrome gleams crisply in the dark hall.
	vec3 r = reflect(-v, n);
	float env_band = mix(0.06, 0.32, smoothstep(-0.5, 0.85, r.y))
		+ 0.16 * smoothstep(0.62, 0.94, abs(r.x)) * smoothstep(-0.2, 0.55, r.y);
	vec3 side_refl = mix(arena_light_left.rgb, arena_light_right.rgb, smoothstep(-0.2, 0.2, r.x))
		* (smoothstep(0.25, 0.9, abs(r.x)) * 0.24);
	vec3 ring_refl = arena_light_ring.rgb * (smoothstep(0.15, 0.85, -r.z) * 0.20);
	col += base * (0.045 + jelly_env_light.rgb * 0.16)
		+ f0 * (vec3(env_band) + side_refl + ring_refl) * metal * lathe;

	// Moving colored reflections from both saber blades.
	col += hilt_point(wpos, n, v, base, metal, smooth_k, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb);
	col += hilt_point(wpos, n, v, base, metal, smooth_k, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb);

	// Soft bounce from own blade near the emitter.
	float fres = 1.0 - ndv;
	col += f0 * color * (0.14 + 0.28 * fres * fres) * energy * metal;

	ALBEDO = col;
}
