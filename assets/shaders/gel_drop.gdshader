// Gel droplets and bomb sparks (M9), drawn as one MultiMesh of stretched spheres.
// Unshaded with analytical glossy highlight from the overhead key light.
shader_type spatial;
render_mode unshaded, shadows_disabled, fog_disabled;

const vec3 KEY_LIGHT_DIR = vec3(0.0, 0.766044, 0.642788);

varying vec3 wnorm;
varying vec3 wpos;

// World normal and position for the highlight.
void vertex() {
	wnorm = mat3(MODEL_MATRIX) * NORMAL;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

// Instance colour with a glossy key light highlight.
void fragment() {
	vec3 n = normalize(wnorm);
	vec3 v = normalize(CAMERA_POSITION_WORLD - wpos);
	float f = 1.0 - clamp(dot(n, v), 0.0, 1.0);
	float ndl = max(dot(n, KEY_LIGHT_DIR), 0.0);
	vec3 h = normalize(KEY_LIGHT_DIR + v);
	float ndh = max(dot(n, h), 0.0);
	float h4 = ndh * ndh;
	h4 *= h4;
	float spec = h4 * h4 * h4 * h4 * 0.55;
	ALBEDO = COLOR.rgb * (0.3 + COLOR.a * 3.0 + f * f * 0.8 + 0.35 * ndl) + vec3(0.75, 0.82, 1.0) * (spec * ndl);
}
