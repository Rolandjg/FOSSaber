// VR menu pointer reticle (ui/pointer.rs): glowing pinpoint center dot surrounded by a crisp
// holographic target ring. OpenXR alpha-honest via additive.gdshaderinc.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, depth_test_disabled, cull_disabled, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

uniform vec3 color = vec3(1.0, 0.4, 0.6);

// Centre dot and target ring.
void fragment() {
	vec2 q = UV * 2.0 - 1.0;
	float r = length(q);
	float dot_c = 1.0 - smoothstep(0.18, 0.34, r);
	float ring = exp(-pow((r - 0.66) * 10.0, 2.0)) * smoothstep(1.0, 0.85, r);
	float halo = max(1.0 - r, 0.0);
	halo *= halo * 0.35;
	vec3 c = (vec3(1.0) + color * 0.35) * dot_c * 1.5 + color * (ring * 1.2 + halo);
	vec4 o = additive(c);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
