// Minimal translucent glowing-border HUD bar (score_hud.rs, game_session.rs):
// clean rounded capsule track with translucent dark glass interior, crisp anti-aliased
// luminous white border, smooth gradient fill, and subtle leading edge glint.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_back, shadows_disabled, fog_disabled;

uniform float fill = 0.5;
uniform vec4 fill_color : source_color = vec4(0.3, 1.0, 0.5, 1.0);
uniform vec4 track_color : source_color = vec4(0.02, 0.03, 0.06, 0.50);
uniform float danger = 0.0;
uniform float shimmer = 0.0;
/// Aspect ratio (width / height) of the bar quad, for crisp uniform corner rounding.
uniform float aspect = 24.0;

// Capsule track, border, fill gradient and leading edge glint.
void fragment() {
	// Signed distance to a rounded capsule bar in aspect-corrected space.
	vec2 p = (UV - 0.5) * vec2(aspect, 1.0);
	float r = 0.42;
	vec2 b = vec2(aspect * 0.5 - r, 0.5 - r);
	vec2 q = abs(p) - b;
	float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
	float aa = max(fwidth(d) * 1.15, 0.015);
	float shape = 1.0 - smoothstep(-aa, aa, d);
	if (shape < 0.005) {
		discard;
	}

	// Crisp glowing hairline outline around the track.
	float rim = smoothstep(-0.14 - aa, -0.02, d) * shape;

	// Fill mask along X (0..1) with soft anti-aliased leading edge.
	float fx = UV.x;
	float fx_aa = max(fwidth(fx) * 1.2, 0.004);
	float fill_mask = 1.0 - smoothstep(fill - fx_aa, fill + fx_aa, fx);
	fill_mask *= step(0.001, fill);

	// Subtle white-hot leading tip spark right at `fill`.
	float tip = exp(-pow((fx - fill) * 42.0, 2.0)) * step(0.02, fill) * step(fill, 0.985);
	float gloss = smoothstep(0.65, 0.15, UV.y) * 0.16;
	float wave = 0.0;
	if (shimmer > 0.01) {
		float w = fract(fx * 1.4 - TIME * 0.55);
		float wd = (w - 0.5) * 7.5;
		wave = exp(-wd * wd) * shimmer * 0.35;
	}
	float pulse = 1.0 + danger * (0.18 + 0.18 * sin(TIME * 4.5));

	vec3 fg = fill_color.rgb * (0.86 + 0.24 * fx + gloss) * pulse + vec3(1.0) * (tip * 0.72 + wave);
	vec3 bg = track_color.rgb + vec3(0.22, 0.28, 0.42) * (gloss * 0.2);
	vec3 border_col = mix(vec3(0.86, 0.92, 1.0), fill_color.rgb, 0.22 + 0.45 * danger);
	vec3 col = mix(bg, fg, fill_mask) + border_col * (rim * 0.72);
	float alpha = mix(track_color.a, 0.92, fill_mask) * shape;
	alpha = max(alpha, rim * 0.85);
	ALBEDO = col;
	ALPHA = alpha;
}
