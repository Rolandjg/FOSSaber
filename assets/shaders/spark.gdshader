// Sparks from cuts and bombs: tiny streaks of light stretched along their motion (one MultiMesh
// of stretched low-poly spheres). White-hot down the middle, the spark's colour at the edges,
// burning out over the last part of their life (instance colour alpha: 1 fresh, 0 gone).
// Additive and unlit, so they read as light, not as little plastic beads.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

varying vec4 inst;

// Passes the instance colour (alpha = life left) on.
void vertex() {
	inst = COLOR;
}

// White-hot centre, coloured edges, burning out with age.
void fragment() {
	float facing = clamp(dot(NORMAL, VIEW), 0.0, 1.0);
	float core = facing * facing;
	vec3 c = mix(inst.rgb * 0.8, vec3(1.0) + inst.rgb * 0.4, core * core);
	vec4 o = additive(c * core * (0.4 + 0.6 * inst.a) * inst.a * 1.8);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
