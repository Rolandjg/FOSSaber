// The saber blade's solid core: a thin white-hot line down the middle inside a deeply
// saturated tube of the saber's colour, the way a neon tube looks. Kept within the Mobile
// renderer's HDR range so the colour doesn't clip into a washed-out pink. A faint shimmer
// runs along it so it feels alive. `energy` is raised for a flash.
shader_type spatial;
render_mode unshaded, cull_back, shadows_disabled, fog_disabled;

uniform vec3 color = vec3(1.0, 0.15, 0.2);
uniform float energy = 1.0;

varying float along;
varying vec2 radial;

// Passes position along the blade and radial offset on.
void vertex() {
	along = VERTEX.y;
	radial = VERTEX.xz;
}

// White-hot centre line inside a saturated colour tube.
void fragment() {
	float facing = clamp(dot(NORMAL, VIEW), 0.0, 1.0);
	// Only the middle of the tube is white; the rest is pure saturated neon colour.
	float core = smoothstep(0.50, 0.96, facing);
	// Helical plasma containment veins streaming swiftly from emitter to tip.
	float phi = atan(radial.y, radial.x);
	float helix = 0.5 + 0.5 * sin(along * 34.0 - TIME * 28.0 + phi * 2.0)
		* sin(along * 17.0 - TIME * 19.0 - phi * 1.0);
	float shimmer = 0.90 + 0.10 * helix;
	// Superheated emitter choke flare where plasma leaves the hilt + bright energy crown at tip.
	float base_dist = max(along + 0.5, 0.0);
	float emitter = exp(-base_dist * 14.0);
	float tip = smoothstep(0.42, 0.50, along);
	vec3 rim = color * (1.72 + 0.16 * helix);
	vec3 hot = vec3(1.0) * 1.92 + color * 0.35;
	vec3 col = mix(rim, hot, clamp(core + emitter * 0.42 + tip * 0.25, 0.0, 1.0));
	ALBEDO = col * energy * shimmer * (1.0 + emitter * 0.52);
}
