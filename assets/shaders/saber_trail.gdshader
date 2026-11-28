// The saber's motion trail: a ribbon swept by the blade. UV.x is the sample's age (0 now,
// 1 oldest) and UV.y runs from the blade's base side (0) to its tip (1). Hot and pale right
// behind the blade, then the saber colour fading out, brighter toward the tip where the blade
// moves fastest, with soft edges on both sides.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

uniform vec3 color = vec3(1.0, 0.15, 0.2);
uniform float energy = 1.0;
/// 0 at rest, 1 during a full swing (brightens and sharpens the plasma ribbon).
uniform float swing_speed = 0.0;

// Hot behind the blade, then saber colour fading with age.
void fragment() {
	float age = UV.x;
	float across = UV.y;
	float fade = pow(1.0 - age, 1.78);
	float edges = smoothstep(0.0, 0.28, across) * smoothstep(1.0, 0.92, across);
	// Hot white-tinted leading lip right behind the moving blade + luminous tip & inner filaments.
	float hot = exp(-age * 22.0);
	float tip_rim = exp(-pow((across - 0.94) * 16.0, 2.0));
	float inner_rim = exp(-pow((across - 0.36) * 14.0, 2.0)) * 0.4;
	// Swing-speed-driven ionization wisps streaking across the plasma wake.
	float streak = 0.84 + 0.16 * sin(across * 32.0 - TIME * 18.0 + age * 14.0)
		* (0.65 + 0.35 * sin(across * 13.0 + age * 26.0 - TIME * 9.0));
	float boost = 0.72 + 0.62 * swing_speed;
	float white_mix = clamp(hot * 0.78 + (tip_rim * 0.42 + inner_rim * 0.18) * (1.0 - age) * (0.55 + 0.45 * swing_speed), 0.0, 1.0);
	vec3 c = mix(color, vec3(1.0) + color * 0.45, white_mix);
	float body_gain = (0.24 + 0.76 * across) + tip_rim * 0.28 * (1.0 - age);
	vec4 o = additive(c * fade * edges * streak * body_gain * energy * boost);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
