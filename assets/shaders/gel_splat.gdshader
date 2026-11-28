// Gel splats on the floor (M9): a flat quad per splat, drawn as a soft blob with a wobbly
// edge, a darker rim and a glossy highlight. INSTANCE_CUSTOM.x picks the shape (a seed),
// .y is how faded it is (1 fresh, 0 gone). Transparent, no depth writes, so splats can
// overlap freely and never fight the floor.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_disabled, shadows_disabled;

global uniform vec4 jelly_env_light;

varying float seed;
varying float fade;
varying vec3 wpos;

// Reads the splat seed and fade from INSTANCE_CUSTOM.
void vertex() {
	seed = INSTANCE_CUSTOM.x;
	fade = INSTANCE_CUSTOM.y;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

// Wobbly blob with darker rim and highlight, fading out with `fade`.
void fragment() {
	vec2 q = UV * 2.0 - 1.0;
	float r = length(q);
	float a = atan(q.y, q.x);
	float s = seed * 37.0;
	// A round blob with a gently lumpy edge…
	float edge = 0.7 + 0.08 * sin(a * 3.0 + s) + 0.05 * sin(a * 5.0 - s * 1.7) + 0.025 * sin(a * 8.0 + s * 2.3);
	float inside = 1.0 - smoothstep(edge - 0.06, edge, r);
	// …and two satellite droplets that flew off it.
	vec2 c = vec2(cos(s), sin(s)) * (edge + 0.14);
	inside = max(inside, 1.0 - smoothstep(0.06, 0.09, length(q - c)));
	vec2 c2 = vec2(cos(s + 2.35), sin(s + 2.35)) * (edge + 0.11);
	inside = max(inside, 1.0 - smoothstep(0.035, 0.06, length(q - c2)));

	float rim = smoothstep(edge - 0.3, edge - 0.05, r);
	// View-angle-reactive domed droplet normal for authentic wet sheen on the black glass track.
	vec3 n_drop = normalize(vec3(q.x * 0.65, 1.0, q.y * 0.65));
	vec3 v_w = normalize(CAMERA_POSITION_WORLD - wpos);
	vec3 h_w = normalize(v_w + normalize(vec3(0.0, 0.78, 0.62)));
	float wet = pow(max(dot(n_drop, h_w), 0.0), 32.0) * 0.85;
	float shine = (1.0 - smoothstep(0.0, 0.24, length(q - vec2(-0.24, 0.24)))) * 0.42;
	vec3 col = COLOR.rgb * mix(0.95, 0.52, rim)
		+ vec3(0.92, 0.96, 1.0) * (shine + wet)
		+ jelly_env_light.rgb * (0.18 + 0.25 * (1.0 - rim));
	ALBEDO = col;
	ALPHA = inside * fade * 0.88;
}
