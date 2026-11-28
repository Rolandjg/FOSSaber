// Minimal glowing border and soft ambient outer halo for floating 3D VR menu panels (ui/panel.rs).
//
// Replaces rigid 3D wireframe bezel bars (which alias heavily in VR) with an analytically
// fwidth()-anti-aliased rounded-rectangle glowing outline + restrained soft halo just outside
// the panel perimeter. Outputs zero inside the panel interior so OpenXR quad composition layers
// stay crystal clear and alpha-honest via additive().
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/additive.gdshaderinc"

global uniform vec4 arena_energy;

/// Width / height of the halo quad.
uniform float aspect = 1.6;
/// Inner panel half-extents inside the quad, in height-normalized units (quad half-height = 0.5).
uniform vec2 inner_half = vec2(0.68, 0.38);
/// Corner radius matching the 2D panel's rounded corners, in height-normalized units.
uniform float corner_radius = 0.02;
uniform vec4 color_left : source_color = vec4(0.86, 0.94, 1.0, 1.0);
uniform vec4 color_right : source_color = vec4(0.86, 0.94, 1.0, 1.0);
uniform float intensity = 0.34;

// Glowing border plus a soft outer halo.
void fragment() {
	vec2 p = (UV - 0.5) * vec2(aspect, 1.0);
	float r = clamp(corner_radius, 0.002, min(inner_half.x, inner_half.y) * 0.85);
	vec2 q = abs(p) - (inner_half - vec2(r));
	// Exact signed distance from the rounded panel edge (< 0 inside panel, 0 on border, > 0 outside).
	float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;

	float aa = max(fwidth(d) * 1.2, 0.0018);
	// Stay clear of the panel interior (the 2D panel draws its own razor-sharp inner border).
	float outside_mask = smoothstep(-aa * 1.5, aa * 0.5, d);
	if (outside_mask < 0.002) {
		discard;
	}

	float margin = max(0.5 - inner_half.y, 0.04);
	float t = clamp(max(d, 0.0) / margin, 0.0, 1.0);
	float env = 1.0 - smoothstep(0.62, 1.0, t);
	float x_fade = 1.0 - smoothstep(aspect * 0.5 - margin * 0.35, aspect * 0.5, abs(p.x));

	// Crisp thin luminous border line hugging the outer edge + soft restrained ambient aura.
	float rim = exp(-max(d, 0.0) / max(aa * 2.2, 0.0045)) * 0.72;
	float halo = exp(-t * 4.2) * env * x_fade * 0.42;

	float breath = 0.94 + 0.06 * sin(TIME * 1.3 + p.x * 1.1) + arena_energy.x * 0.08;
	vec3 saber_grad = mix(color_left.rgb, color_right.rgb, smoothstep(0.15, 0.85, UV.x));
	// Keep the border predominantly luminous white-ice with a subtle whisper of the saber scheme.
	vec3 border_tint = mix(vec3(0.92, 0.96, 1.0), saber_grad, 0.24);
	vec3 halo_tint = mix(vec3(0.70, 0.86, 1.0), saber_grad, 0.38);

	vec3 c = (border_tint * rim + halo_tint * halo) * (intensity * breath * outside_mask);
	vec4 o = additive(c);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
