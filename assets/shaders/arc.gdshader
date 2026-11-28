// Arcs: a ribbon of energy, like a force field strung between two notes.
//
// The ribbon faces the eye. UV.x runs along it (metres of flight), UV.y across it (0..1).
// COLOR is the hand colour, its alpha the fade-in. UV2.x is how firmly the player's saber is
// riding this arc right now (0..1): the whole field brightens and the flow speeds up.
//
// - a thin white-hot core down the middle,
// - a soft glow around it that shimmers with drifting noise,
// - pulses of light flowing from the head toward the tail,
// - two faint rails along the field's edges, crackling gently.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;

// Hot core down the middle, pulses and chevrons running along; brighter while ridden.
void fragment() {
	float across = UV.y * 2.0 - 1.0;
	float a = abs(across);
	float along = UV.x;
	float ride = clamp(UV2.x, 0.0, 1.0);
	float t = TIME;

	float core = exp(-a * a * 120.0);
	float glow = exp(-a * a * 5.0) * (1.0 - smoothstep(0.85, 1.0, a));
	// Pulses of light running along the arc, faster and sharper while it's being ridden.
	float flow = pow(0.5 + 0.5 * sin(along * 9.0 - t * (7.0 + ride * 9.0)), 3.0);
	// Focused plasma chevron beads racing along the core toward the tail note.
	float chev_phase = fract(along * 1.4 - t * (1.6 + ride * 2.4) + a * 0.45);
	float chev = exp(-pow((chev_phase - 0.5) * 9.0, 2.0)) * (1.0 - smoothstep(0.1, 0.85, a));
	float n = texture(noise_tex, vec2(along * 0.4 - t * 0.5, UV.y * 0.6 + t * 0.07)).r;
	float n2 = texture(noise_tex, vec2(along * 1.3 + t * 0.9, UV.y * 1.7)).g;
	float field = glow * (0.18 + 0.52 * flow) * (0.55 + 0.9 * n * n2);
	float rails = exp(-pow((a - 0.7) * 16.0, 2.0)) * (0.35 + 0.65 * n2) * (0.5 + 0.5 * flow);

	vec3 c = COLOR.rgb;
	vec3 hot = mix(c, vec3(1.0), 0.7);
	float bass_lift = 1.0 + arena_energy.y * 0.14;
	vec3 light = (hot * core * (1.15 + ride * 1.35)
		+ hot * chev * (0.28 + ride * 0.72)
		+ c * field * (1.0 + ride * 1.45)
		+ c * rails * (0.38 + ride * 0.65)) * bass_lift;
	vec4 o = additive(light * COLOR.a);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
