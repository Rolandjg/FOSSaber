// A mod's sky: a big dome round the play space with a three-colour gradient (ground, horizon,
// top), unlit. Cheap: no sky pass, just one mesh.
shader_type spatial;
render_mode unshaded, cull_front, shadows_disabled, depth_draw_never, fog_disabled;

uniform vec4 top_color : source_color = vec4(0.35, 0.55, 0.95, 1.0);
uniform vec4 horizon_color : source_color = vec4(0.7, 0.82, 1.0, 1.0);
uniform vec4 ground_color : source_color = vec4(0.25, 0.3, 0.35, 1.0);
/// How sharp the horizon band is (higher = thinner).
uniform float sharpness = 2.5;

varying vec3 dir;

// Direction from the dome centre.
void vertex() {
	dir = normalize(VERTEX);
}

// Ground/horizon/top gradient by height.
void fragment() {
	float y = normalize(dir).y;
	vec3 c = y >= 0.0
		? mix(horizon_color.rgb, top_color.rgb, pow(clamp(y, 0.0, 1.0), 1.0 / sharpness))
		: mix(horizon_color.rgb, ground_color.rgb, pow(clamp(-y, 0.0, 1.0), 1.0 / sharpness));
	ALBEDO = c;
}
