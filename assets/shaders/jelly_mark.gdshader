// The arrow and dot inlaid on a cube's front face: crisp pure-white mark with analytical
// screen-space edge anti-aliasing (`UV.x` = signed inward distance to the exact mark perimeter
// in metres, crossing 0 along the outline and negative across a 6 mm AA feather skirt).
//
// Eliminates the glaring jagged stair-step edges on block arrows in VR across all distances
// and MSAA levels, while wobbling smoothly with the cube in Jell-O mode.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_back, shadows_disabled, fog_disabled;

#include "res://assets/shaders/jelly.gdshaderinc"

// Where this mark sits on its cube (cube space), so it bends with the face it's stuck to.
instance uniform vec3 jelly_origin = vec3(0.0);

uniform vec4 color : source_color = vec4(1.0);
uniform float fill_gain = 1.24;

global uniform vec4 jelly_env_light;

varying float fog_f;
varying float edge_m;

// Passes the edge distance, wobbles with the cube, computes fog.
void vertex() {
	edge_m = UV.x;
	jelly_vertex(VERTEX, NORMAL, jelly_origin, TIME);
	vec3 wp = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	fog_f = exp(-length(CAMERA_POSITION_WORLD - wp) * 0.008);
}

// White mark with screen-space anti-aliased edge.
void fragment() {
	float aa = max(fwidth(edge_m) * 1.15, 0.0005);
	float cov = smoothstep(-aa, aa, edge_m);
	if (cov < 0.005) {
		discard;
	}
	vec3 col = COLOR.rgb * color.rgb * mix(1.0, fill_gain, COLOR.a);
	vec3 fog_col = vec3(0.0015, 0.0018, 0.0032) + jelly_env_light.rgb * 0.02;
	ALBEDO = mix(fog_col, col, fog_f);
	ALPHA = cov;
}
