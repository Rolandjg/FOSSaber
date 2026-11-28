// Output for additive (blend_add) shaders that keeps the eye buffer's alpha honest.
//
// The main menu is an OpenXR composition layer *behind* the scene, seen through a hole the
// panel punches into the eye buffer (alpha 0). The compositor uses the eye buffer's alpha to
// decide how much of the menu to cover. With the default ALPHA = 1, an additive card adds 1 to
// that alpha over its whole quad, even where it adds no light, and the compositor draws an
// opaque black box over the menu wherever the card is.
//
// Godot's blend_add is colour += ALBEDO * ALPHA and alpha += ALPHA * ALPHA. Picking ALPHA = the
// light's brightness (capped at 1) and dividing it back out of the colour leaves the colour that
// lands in the eye buffer unchanged, while the alpha only grows where there's actual light: the
// glow sits on the menu, and the rest of the card covers nothing.
//
//     vec4 o = additive(colour);  ALBEDO = o.rgb;  ALPHA = o.a;
vec4 additive(vec3 c) {
	c = max(c, vec3(0.0));
	float a = clamp(max(c.r, max(c.g, c.b)), 0.0, 1.0);
	if (a < 1e-4) {
		return vec4(0.0);
	}
	return vec4(c / a, a);
}
