// The saber styles that are real objects (steel blades, wood, bread, a fish), not light. They
// keep the saber's colour as a glow, so each hand stays easy to tell apart: along a blade's
// cutting edge, in a katana's temper line, tinting the steel's reflections, in parts dyed with
// it (a ribbon, a fish's fins), and as a rim light round everything.
//
// Vertex COLOR is the base colour; alpha below 1 dyes it toward the saber colour. On a blade,
// UV.x runs along it (0 at the hilt, 1 at the tip) and UV.y across it (0 at the spine, 1 on the
// cutting edge, `bevel_from` where the edge bevel starts). On a tube, UV.x runs along and UV.y
// round it (0 = +X, 0.25 = up). The arena is dark, so the shader also lifts the base a little
// and fakes a soft studio reflection (a bright band from above), the way the notes do.
//
// The finishes (brushed, hamon, damascus, patina, crust, fish, rays) are 0 on parts that
// don't use them, and skipped there.
shader_type spatial;
render_mode cull_disabled, shadows_disabled, specular_schlick_ggx;

uniform vec3 color = vec3(1.0, 0.15, 0.2);
uniform float energy = 1.0;
uniform float metallic = 0.0;
uniform float roughness = 0.6;
/// The cutting edge glows in the saber colour, `edge_width` of the way up from it.
uniform float edge_glow = 0.0;
uniform float edge_width = 0.2;
/// A hand-coloured rim light round the whole part.
uniform float rim_glow = 0.15;
/// The fake studio reflection, and how much it takes on the saber colour.
uniform float sheen = 0.0;
uniform float tint_reflection = 0.0;
/// Across a blade (UV.y), where the edge bevel starts: polished below it, the finish above it,
/// and a bright line where they meet. Above 1: no bevel.
uniform float bevel_from = 2.0;
/// Fine streaks along the part.
uniform float brushed = 0.0;
/// A katana's temper line: frosted hard steel toward the edge, a wavy boundary sparkling in
/// the saber colour.
uniform float hamon = 0.0;
/// Folded steel: wavy dark and light layers over the flat.
uniform float damascus = 0.0;
/// Black forge scale along the spine, hammer-marked, with a ragged edge.
uniform float patina = 0.0;
/// Bread: blistered crust, and the score cuts from UV2 (x: signed distance to the nearest cut
/// in cut widths, < 0 inside the opening; y: how open the cut is there).
uniform float crust = 0.0;
/// A mackerel's skin: scales, wavy bars over the back, a lateral line in the saber colour,
/// gill covers and a mouth.
uniform float fish = 0.0;
/// Fin rays: this many dark lines across UV.x.
uniform float rays = 0.0;
/// A katana's handle: silk cord (the vertex colour) wrapped in diamonds this many times along
/// UV.x over white ray skin, with a gold ornament showing through on each side.
uniform float wrap = 0.0;

// Cheap 2D hash in [0, 1).
float hash(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

// 1 while a pattern's cells (at `p`) span a few pixels, fading to 0 as they shrink toward one
// (patterns finer than that only shimmer, worse in a headset).
float detail(vec2 p) {
	vec2 w = fwidth(p);
	return 1.0 - smoothstep(0.25, 0.6, max(w.x, w.y));
}

// Smooth value noise.
float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}

// Picks the material for the style and adds the saber colour glow.
void fragment() {
	vec3 base = COLOR.rgb;
	float dye = 1.0 - COLOR.a;
	float rough = roughness;
	float metal = metallic;
	// Extra light in the saber colour, and how strong the studio reflection is here.
	float glow = 0.0;
	float refl = 1.0;
	float glow_warm = 0.0;

	float bevel = smoothstep(bevel_from - 0.004, bevel_from + 0.004, UV.y);
	float flat_side = 1.0 - bevel;
	if (bevel_from < 1.0) {
		rough = mix(rough, rough * 0.5, bevel);
		refl *= 1.0 + 0.4 * bevel;
		refl += 0.9 * (1.0 - smoothstep(0.0, 0.012, abs(UV.y - bevel_from)));
	}

	if (brushed > 0.0) {
		vec2 fine = vec2(UV.x * 13.0, UV.y * 520.0);
		float s = noise(vec2(UV.x * 5.0, UV.y * 260.0)) * 0.6 + mix(0.5, noise(fine), detail(fine)) * 0.4;
		float k = brushed * flat_side;
		base *= 1.0 + (s - 0.5) * 0.4 * k;
		refl *= 1.0 + (s - 0.5) * 1.1 * k;
		rough += 0.1 * k;
	}

	if (hamon > 0.0) {
		float wave = 0.6 + 0.06 * sin(UV.x * 55.0) + 0.03 * sin(UV.x * 151.0 + 1.3) + 0.04 * (noise(vec2(UV.x * 70.0, 0.5)) - 0.5);
		float d = UV.y - wave;
		float hard = smoothstep(-0.02, 0.05, d);
		// Misty hardened steel toward the edge.
		float mist = 0.75 + 0.25 * noise(vec2(UV.x * 160.0, UV.y * 20.0));
		base = mix(base, vec3(0.93, 0.94, 0.96) * mist, hard * 0.6 * hamon);
		rough = mix(rough, 0.3, hard * hamon);
		metal = mix(metal, 0.75, hard * hamon);
		// Nie: crystals sparkling along the boundary.
		float line = exp(-d * d / 0.0012);
		vec2 grain = vec2(UV.x * 700.0, UV.y * 90.0);
		float nie = step(0.8, hash(floor(grain))) * detail(grain);
		glow += hamon * line * (0.35 + 1.2 * nie);
	}

	if (damascus > 0.0) {
		float w = UV.x * 26.0 + UV.y * 7.0 + 2.6 * noise(vec2(UV.x * 7.0, UV.y * 4.0)) + 0.9 * sin(UV.y * 14.0 + UV.x * 31.0);
		float layer = smoothstep(0.3, 0.7, abs(fract(w) * 2.0 - 1.0));
		float k = damascus * flat_side;
		base *= mix(1.0, mix(0.45, 1.1, layer), k);
		refl *= mix(1.0, mix(0.5, 1.15, layer), k);
	}

	if (patina > 0.0) {
		float edge = 0.3 + 0.1 * (noise(vec2(UV.x * 9.0, 1.7)) - 0.5) + 0.05 * (noise(vec2(UV.x * 45.0, 4.2)) - 0.5);
		float p = (1.0 - smoothstep(edge - 0.015, edge + 0.015, UV.y)) * patina;
		float dimple = noise(UV * vec2(70.0, 16.0));
		base = mix(base, vec3(0.045, 0.045, 0.05) * (0.7 + 0.6 * dimple), p);
		rough = mix(rough, 0.55 + 0.2 * dimple, p);
		metal = mix(metal, 0.5, p);
		refl *= 1.0 - 0.7 * p;
	}

	if (crust > 0.0) {
		float b = noise(UV * vec2(240.0, 50.0));
		vec2 fine = UV * vec2(800.0, 170.0);
		float b2 = mix(0.5, noise(fine), detail(fine));
		base *= 1.0 + crust * ((b - 0.5) * 0.4 + (b2 - 0.5) * 0.25);
		float open = UV2.y * crust;
		float inside = (1.0 - smoothstep(-0.25, 0.0, UV2.x)) * open;
		float lip = (1.0 - smoothstep(0.1, 0.9, abs(UV2.x - 0.3))) * open;
		vec3 crumb = vec3(0.95, 0.8, 0.52) * (0.8 + 0.35 * b2);
		base = mix(base, base * vec3(0.55, 0.45, 0.4), lip);
		base = mix(base, crumb, inside);
		rough = mix(rough, 0.95, inside);
		refl *= 1.0 - 0.6 * inside;
		// Light soaks into bread a little: a warm glow of its own.
		glow_warm = crust * 0.1;
	}

	if (fish > 0.0) {
		float up = sin(UV.y * TAU);
		float body = smoothstep(0.08, 0.12, UV.x) * (1.0 - smoothstep(0.76, 0.79, UV.x));
		// Scales in staggered rows, each darker at its free edge.
		vec2 s = vec2(UV.x * 80.0, UV.y * 44.0);
		s.y += 0.5 * mod(floor(s.x), 2.0);
		vec2 f = fract(s) - vec2(0.0, 0.5);
		float rim = smoothstep(0.55, 0.95, length(f * vec2(0.9, 1.0)));
		float shimmer = hash(floor(s));
		float sharp = detail(s);
		rim = mix(0.3, rim, sharp);
		shimmer = mix(0.5, shimmer, sharp);
		base *= 1.0 - fish * body * (0.22 * rim - (shimmer - 0.5) * 0.08);
		refl *= 1.0 + fish * body * ((shimmer - 0.5) * 0.4 - 0.4 * rim);
		// Wavy dark bars over the back.
		float bars = sin(UV.x * 120.0 + 2.4 * sin(UV.y * TAU * 4.0 + UV.x * 14.0));
		float back = smoothstep(0.3, 0.6, up);
		float bar = smoothstep(0.3, 0.7, bars) * back * body * fish;
		base = mix(base, vec3(0.015, 0.04, 0.06), bar);
		refl *= 1.0 - 0.7 * bar;
		// The lateral line.
		float line = 1.0 - smoothstep(0.025, 0.06, abs(up - 0.1 - 0.04 * sin(UV.x * 11.0)));
		dye = max(dye, line * body * fish);
		// The gill cover's edge, and the mouth.
		float gill = UV.x - (0.785 + 0.03 * up * up);
		base *= 1.0 - 0.65 * fish * (1.0 - smoothstep(0.0, 0.005, abs(gill))) * step(abs(up), 0.8);
		float mouth = (1.0 - smoothstep(0.04, 0.08, abs(up + 0.12))) * smoothstep(0.955, 0.965, UV.x);
		base = mix(base, vec3(0.1, 0.03, 0.03), mouth * fish);
	}

	if (rays > 0.0) {
		float r = abs(fract(UV.x * rays) - 0.5);
		float ray = 1.0 - smoothstep(0.08, 0.2, r);
		base *= mix(1.15, 0.55, ray);
		// Thin and lighter toward the edge.
		base *= 1.0 + 0.5 * UV.y;
	}

	if (wrap > 0.0) {
		// One row of diamonds down each side (centred on UV.y = 0 and 0.5), cord between them.
		float u = UV.x * wrap;
		float v = UV.y * 2.0 + 0.5;
		vec2 c = abs(fract(vec2(u, v)) - 0.5) * 2.0;
		float gap = 1.0 - smoothstep(0.5, 0.6, c.x + c.y);
		// The cord crosses over diagonally; each turn is rounded, lit along its middle.
		float cord = max(abs(fract(u + v) - 0.5), abs(fract(u - v) - 0.5)) * 2.0;
		vec3 silk = base * (0.5 + 1.2 * cord * cord);
		float side = smoothstep(0.75, 0.85, abs(cos(UV.y * TAU)));
		float menuki = side * step(0.4, UV.x) * step(UV.x, 0.6);
		vec3 skin = mix(vec3(0.86, 0.84, 0.78), vec3(0.85, 0.62, 0.22), menuki);
		base = mix(silk, skin, gap);
		dye *= 1.0 - gap;
		metal = mix(metal, 0.9, gap * menuki);
		rough = mix(rough, 0.3, gap * menuki);
	}

	float lum = dot(base, vec3(0.3, 0.55, 0.15));
	base = mix(base, color * (0.3 + 0.9 * lum), dye);
	glow += dye * 0.3;

	ALBEDO = base;
	METALLIC = metal;
	ROUGHNESS = clamp(rough, 0.04, 1.0);
	vec3 n = normalize(NORMAL);
	float fres = 1.0 - clamp(abs(dot(n, VIEW)), 0.0, 1.0);
	fres = fres * fres * fres;
	vec3 r = reflect(-VIEW, n);
	float band = smoothstep(0.35, 0.9, r.y) + 0.35 * smoothstep(0.25, 0.0, abs(r.x - 0.35)) * smoothstep(-0.2, 0.3, r.y);
	vec3 refl_col = mix(mix(base, vec3(1.0), metal * 0.5), color, tint_reflection);
	// A dim room round the bright band: darker below, lighter above, so metal never goes black.
	float room = mix(0.07, 0.26, smoothstep(-0.7, 0.9, r.y)) * metal;
	vec3 em = base * (0.07 + glow_warm) + refl_col * (band + room) * sheen * refl + color * fres * rim_glow;
	float edge = smoothstep(1.0 - edge_width, 1.0, UV.y) * edge_glow;
	// The saber's own light, soft and even (a real light inside the blade only blows out a
	// spot), so each hand's colour shows from any side; it swells with the touch flash.
	em += base * color * 0.2 * energy;
	em += color * (edge * 2.2 + glow) * energy;
	EMISSION = em;
}
