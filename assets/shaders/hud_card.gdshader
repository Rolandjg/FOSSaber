// Minimal translucent glass card with a crisp, restrained glowing outline (score_hud.rs,
// results_panel.rs, game_session.rs).
//
// Designed around the game's minimal glowing-border aesthetic:
// - Clean rounded-rectangle SDF inset slightly inside the quad so a soft outer halo fades
//   naturally to zero before the quad edge (real glow with zero bloom pass needed on Quest).
// - Crisp fwidth()-anti-aliased bright hairline border + subtle inner bleed + soft outer aura.
// - Translucent dark frosted interior with delicate glass depth and zero scanlines or clunky
//   corner brackets. Single quad, zero textures, cheap on Quest 2 Mobile Vulkan.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_back, shadows_disabled, fog_disabled;

global uniform vec4 jelly_env_light;
global uniform vec4 arena_energy;

/// Width / height of the card quad so corner radii and border thickness stay uniform.
uniform float aspect = 4.0;
/// Corner radius in height-normalized units (full quad height = 1.0).
uniform float chamfer = 0.08;
/// Margin reserved around the card for the soft outer glow halo (height-normalized).
uniform float glow_pad = 0.065;
uniform vec4 bg_top : source_color = vec4(0.012, 0.016, 0.032, 0.44);
uniform vec4 bg_bottom : source_color = vec4(0.008, 0.011, 0.024, 0.54);
uniform vec4 accent : source_color = vec4(0.94, 0.97, 1.0, 1.0);
uniform vec4 accent2 : source_color = vec4(0.94, 0.97, 1.0, 1.0);
uniform float border_gain = 0.95;
/// Subtle celebratory glass highlight sweep (0..1, used on FC / New Best / Clear).
uniform float shimmer = 0.0;
/// Gentle warning shift along the border (0..1, used on low energy / combo break / fail).
uniform float alert = 0.0;

// Glass card with a glowing outline.
void fragment() {
	vec2 quad_h = vec2(aspect * 0.5, 0.5);
	vec2 p = (UV - 0.5) * vec2(aspect, 1.0);

	// Inset the rounded card inside the quad so the outer glow halo never clips at the quad edge.
	float pad = min(glow_pad, min(quad_h.x, quad_h.y) * 0.28);
	vec2 h = quad_h - vec2(pad);
	float r = clamp(chamfer, 0.01, min(h.x, h.y) * 0.85);

	// Exact signed distance to the rounded rectangle (< 0 inside, 0 on border, > 0 outside).
	vec2 q = abs(p) - (h - vec2(r));
	float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;

	// Analytical screen-space anti-aliasing width for razor-smooth borders at every VR distance.
	float aa = max(fwidth(d) * 1.15, 0.0022);
	float inside = 1.0 - smoothstep(-aa, aa, d);

	// Smooth outer envelope reaching zero cleanly before the quad edge.
	float out_t = clamp(d / max(pad, 0.01), 0.0, 1.0);
	float out_env = 1.0 - smoothstep(0.60, 1.0, out_t);

	if (inside < 0.002 && out_env < 0.002) {
		discard;
	}

	// Crisp minimal glowing outline: thin luminous core + gentle inner bleed + soft outer halo.
	float core_w = max(0.0075, aa * 0.85);
	float border_core = 1.0 - smoothstep(core_w * 0.35, core_w + aa, abs(d));
	float inner_glow = exp(min(d, 0.0) * 16.0) * inside * 0.22;
	float outer_glow = exp(-max(d, 0.0) / max(pad * 0.32, 0.012)) * out_env * (1.0 - inside * 0.65) * 0.38;

	// Clean border tint (white or subtle accent), shifting calmly on alert (no harsh strobing).
	float calm_breath = 0.88 + 0.12 * sin(TIME * 3.0);
	vec3 grad_accent = mix(accent.rgb, accent2.rgb, smoothstep(0.15, 0.85, UV.x));
	vec3 rim_col = mix(grad_accent, vec3(1.0, 0.30, 0.36), clamp(alert * 0.82, 0.0, 1.0));
	vec3 core_col = mix(rim_col, vec3(1.0), 0.38);
	float gain = border_gain * (1.0 + arena_energy.y * 0.06) * mix(1.0, calm_breath, clamp(alert, 0.0, 1.0));

	// Translucent dark frosted interior with a subtle upper glass sheen.
	vec4 bg = mix(bg_top, bg_bottom, smoothstep(0.08, 0.92, UV.y));
	float gloss = smoothstep(0.55, 0.08, UV.y) * 0.045;
	float sweep = 0.0;
	if (shimmer > 0.01) {
		float ph = fract((UV.x * 0.68 + UV.y * 0.32) - TIME * 0.26);
		float sd = (ph - 0.5) * 8.0;
		sweep = exp(-sd * sd) * shimmer * 0.14 * inside;
	}

	vec3 interior = bg.rgb + jelly_env_light.rgb * 0.018 + vec3(0.85, 0.92, 1.0) * gloss;
	vec3 glow_light = rim_col * ((inner_glow + outer_glow) * gain) + core_col * (border_core * 0.95 * gain) + mix(rim_col, vec3(1.0), 0.6) * sweep;

	// Blend cleanly: opaque-ish translucent glass inside, pure soft additive-feeling halo outside.
	float body_a = bg.a * inside;
	float glow_a = clamp(border_core * 0.92 + inner_glow * 0.45 + outer_glow * 0.85, 0.0, 1.0);
	float alpha = clamp(max(body_a, glow_a), 0.0, 1.0);
	vec3 col = mix(glow_light / max(alpha, 0.05), interior + glow_light, inside);

	ALBEDO = col;
	ALPHA = alpha;
}
