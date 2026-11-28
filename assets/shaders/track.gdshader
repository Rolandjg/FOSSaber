// The track under the player: dark, weathered organic basalt/slate — subtle and non-glowing.
//
// No glowing seams, no neon rails, no hexes. Domain-warped organic stone strata and smooth
// mineral pockets (from `noise_tex`) give a subtle physical surface with natural roughness
// contrast that stays deeply dark on its own, revealing faint organic ripples only where your
// moving saber blades sweep overhead or when the arena hits peak lighting.
//
// Unshaded and lean for 90 Hz Quest 2: mipmapped noise texture (automatic hardware AA, zero
// moiré), polynomial specular lobes, fading cleanly into the hall's dark fog.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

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

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;
uniform vec3 stone_base = vec3(0.0020, 0.0023, 0.0034);
/// Subtle peak reflection scale off smoother mineral pockets.
uniform float reflect_gain = 0.055;
/// The track's half width and half length (m), from the mesh.
uniform vec2 half_size = vec2(2.0, 60.0);
/// Fades into the hall's fog with distance (match hall.gdshader / floor.gdshader).
uniform float fog_density = 0.032;
/// Behind the player the track dissolves into the fog between these z (m), so its end never shows.
uniform vec2 back_fade = vec2(40.0, 68.0);

varying vec3 lp;
varying float top_face;
varying vec3 wpos;
varying float v_mid;

const vec3 KEY_DIR = vec3(0.0, 0.766044, 0.642788);

// Reinhard-style squash so bright HDR lights stay in range.
vec3 soft(vec3 c) {
	return c / (1.0 + c);
}

// Analytical moving saber reflection over the organic dark basalt surface.
vec3 saber_spec(vec3 wp, vec3 n, vec3 rv, vec3 lpos, float inv_r2, vec3 lcol, float spec_gain) {
	vec3 d = lpos - wp;
	float d2 = dot(d, d);
	float att = max(1.0 - d2 * inv_r2, 0.0);
	att *= att;
	float inv_d = inversesqrt(max(d2, 1e-4));
	float ndl = max(dot(n, d) * inv_d, 0.0);
	float rdl = max(dot(rv, d) * inv_d, 0.0);
	float s2 = rdl * rdl;
	float s4 = s2 * s2;
	float s8 = s4 * s4;
	return lcol * (att * (ndl * 0.014 + s8 * s8 * spec_gain));
}

// Local and world position, top-face flag, and a centre falloff across X.
void vertex() {
	lp = VERTEX;
	top_face = NORMAL.y;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	v_mid = exp(-VERTEX.x * VERTEX.x * 1.1);
}

// Weathered stone with faint show light and saber reflections.
void fragment() {
	float cam_dist = length(CAMERA_POSITION_WORLD - wpos);
	float far_fade = exp(-cam_dist * fog_density) * (1.0 - smoothstep(back_fade.x, back_fade.y, wpos.z));
	vec3 env = soft(jelly_env_light.rgb);
	vec3 fog_col = vec3(0.0008, 0.0010, 0.0020) + env * 0.0035;

	if (top_face < 0.5) {
		// Dark shadowed basalt curb lip — zero self-glow.
		ALBEDO = mix(fog_col, stone_base * 0.75 + env * 0.003, far_fade);
	} else {
		// Domain-warped organic stone flow: broad natural strata + smooth worn mineral pockets.
		vec2 p = lp.xz * 0.21;
		vec4 n0 = texture(noise_tex, p);
		vec2 warp = (n0.rg - 0.5) * 0.30;
		vec2 uv1 = p * 1.85 + warp;
		vec4 n1 = texture(noise_tex, uv1);
		// Analytical finite-difference normal from organic height (smooth, zero quad artifacts).
		float h0 = n1.r * 0.55 + n1.g * 0.30 + n1.a * 0.15;
		vec4 nx = texture(noise_tex, uv1 + vec2(0.016, 0.0));
		vec4 nz = texture(noise_tex, uv1 + vec2(0.0, 0.016));
		float hx = nx.r * 0.55 + nx.g * 0.30 + nx.a * 0.15;
		float hz = nz.r * 0.55 + nz.g * 0.30 + nz.a * 0.15;

		float detail = 1.0 - smoothstep(8.0, 32.0, cam_dist);
		vec2 grad = vec2(hx - h0, hz - h0) * (1.85 * detail);
		vec3 n = normalize(vec3(-grad.x, 1.0, -grad.y));

		// Subtle organic tonal & roughness variation: matte dark basalt with smoother worn pockets.
		float strata = n1.r * 0.58 + n1.g * 0.42;
		float smooth_pocket = smoothstep(0.42, 0.84, n1.a * 0.65 + n0.r * 0.35);
		float grain = n1.b;
		float edge_shadow = smoothstep(half_size.x, half_size.x - 0.16, abs(lp.x));
		float ao = (0.76 + 0.24 * strata) * (0.65 + 0.35 * edge_shadow);

		// Deeply dark stone albedo — only faintly tinted by overhead & side arena light.
		vec3 diffuse = stone_base * (0.72 + 0.44 * strata + 0.14 * grain)
			+ (soft(arena_light_ring.rgb) * 0.0045 + soft(arena_light_center.rgb) * 0.003) * n.y
			+ soft(arena_light_left.rgb) * (max(-n.x, 0.0) * 0.016)
			+ soft(arena_light_right.rgb) * (max(n.x, 0.0) * 0.016)
			+ env * 0.003;

		vec3 v = normalize(CAMERA_POSITION_WORLD - wpos);
		vec3 rv = reflect(-v, n);
		float fr = 1.0 - clamp(dot(n, v), 0.0, 1.0);
		float sheen = fr * fr * fr;
		float polish = mix(0.28, 1.0, smooth_pocket);
		float spec_gain = (0.025 + 0.14 * sheen) * polish;

		// Moving saber blades catch delicate colored highlights across the organic ripples.
		vec3 dyn_lit = vec3(0.0);
		if (saber_light_left_pos.w > 0.0) {
			dyn_lit += saber_spec(wpos, n, rv, saber_light_left_pos.xyz, saber_light_left_pos.w, saber_light_left_col.rgb, spec_gain * 1.15);
		}
		if (saber_light_right_pos.w > 0.0) {
			dyn_lit += saber_spec(wpos, n, rv, saber_light_right_pos.xyz, saber_light_right_pos.w, saber_light_right_col.rgb, spec_gain * 1.15);
		}
		// Subtle overhead key sheen on smoother mineral pockets.
		float krdl = max(dot(rv, KEY_DIR), 0.0);
		float k2 = krdl * krdl;
		float k4 = k2 * k2;
		dyn_lit += vec3(0.75, 0.82, 1.0) * (k4 * k4 * spec_gain * 0.16);

		// Very restrained reflection of the distant tunnel & gateway (barely visible until peak).
		float e = arena_energy.x;
		float peak = 0.22 + 0.78 * (e * e);
		vec3 tunnel = soft(arena_light_ring.rgb * 0.65 + arena_light_back.rgb * 0.55);
		float ahead = clamp(-rv.z, 0.0, 1.0);
		float a2 = ahead * ahead;
		float a8 = a2 * a2;
		a8 *= a8;
		float a16 = a8 * a8;
		float low = 1.0 - clamp(rv.y * 2.5, 0.0, 1.0);
		float streak = a16 * low * (0.12 + 0.88 * v_mid);
		vec3 refl = tunnel * (sheen * reflect_gain * polish * streak * peak)
			+ soft(arena_light_back.rgb) * (sheen * 0.008 * polish * ahead * peak);

		vec3 surface = (diffuse + refl + dyn_lit) * ao;
		ALBEDO = mix(fog_col, surface, far_fade);
	}
}
