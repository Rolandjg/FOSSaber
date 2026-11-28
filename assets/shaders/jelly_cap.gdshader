// The inside of a cut Jell-O cube: what the blade leaves on the cut face.
// Unlit (it has to read at a glance), glowing brightest in the core of the old cube and darker
// towards its skin, with a thin pale rind right at the skin and a few tiny air bubbles
// suspended in it. All procedural from the position inside the original cube, so it lines up
// between the two halves. Wobbles with jelly.gdshaderinc.
shader_type spatial;
render_mode unshaded, shadows_disabled;

#include "res://assets/shaders/jelly.gdshaderinc"

uniform vec4 color : source_color = vec4(1.0, 0.15, 0.25, 1.0);
// Where the original cube's centre is in this piece's space, and its half size (set per piece).
instance uniform vec3 jelly_core = vec3(0.0);
instance uniform vec3 jelly_half = vec3(0.2);
// Set on cut halves for the classic cap's white-hot cut face; unused here.
// Pinned to one index: every material on a cut half must agree on it.
instance uniform float cut_heat : instance_index(15) = 0.0;

const float BUBBLE_CELL = 0.045;

varying vec3 cube_pos;

// Cheap 3D hash in [0, 1).
float hash3(vec3 c) {
	return fract(sin(dot(c, vec3(127.1, 311.7, 74.7))) * 43758.5453);
}

// Records the pre-wobble position, then wobbles with the cube.
void vertex() {
	cube_pos = VERTEX - jelly_core; // before the wobble, so the pattern sticks to the jelly
	jelly_vertex(VERTEX, NORMAL, vec3(0.0), TIME);
}

// Glowing core, pale rind at the skin, a few bubbles.
void fragment() {
	vec3 q = cube_pos / jelly_half;                     // -1..1 inside the old cube
	float depth = clamp(max(abs(q.x), max(abs(q.y), abs(q.z))), 0.0, 1.0);
	float skin = min(min(jelly_half.x, jelly_half.y), jelly_half.z) * (1.0 - depth); // m to the skin
	vec3 core = mix(color.rgb, vec3(1.0), 0.45) * 1.35;
	vec3 deep = color.rgb * 0.8;
	vec3 c = mix(core, deep, smoothstep(0.1, 1.0, depth * depth));
	c = mix(c, mix(color.rgb, vec3(1.0), 0.7), 1.0 - smoothstep(0.004, 0.014, skin));

	// One bubble at most per cell, small enough never to cross into the next one.
	vec3 cell = floor(cube_pos / BUBBLE_CELL);
	float h = hash3(cell);
	if (h > 0.82) {
		vec3 centre = (cell + 0.5 + (vec3(hash3(cell + 1.7), hash3(cell + 3.1), hash3(cell + 5.3)) - 0.5) * 0.4) * BUBBLE_CELL;
		float radius = BUBBLE_CELL * mix(0.08, 0.22, fract(h * 7.0));
		float d = length(cube_pos - centre) / radius;
		float ring = smoothstep(1.0, 0.75, d) * smoothstep(0.35, 0.8, d);
		c = mix(c, vec3(1.0), ring * 0.6);
		c *= mix(1.0, 0.85, smoothstep(1.0, 0.9, d) * (1.0 - ring));
	}

	float facing = clamp(dot(normalize(NORMAL), normalize(VIEW)), 0.0, 1.0);
	// Wet glistening specular highlight across the freshly sliced gelatin surface.
	vec3 h_wet = normalize(normalize(VIEW) + vec3(0.0, 0.65, 0.76));
	float wet_spec = pow(max(dot(normalize(NORMAL), h_wet), 0.0), 28.0) * 0.42;
	float rind = 1.0 - smoothstep(0.004, 0.016, skin);
	vec3 fresh_glaze = mix(color.rgb, vec3(1.0), 0.78) * (1.25 + 0.65 * rind);
	c = mix(c * mix(0.82, 1.04, facing) + vec3(wet_spec), fresh_glaze, cut_heat * 0.68);
	ALBEDO = c;
}
