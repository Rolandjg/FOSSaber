// A tracked bare hand, drawn as a soft translucent "ghost" made of joint spheres and bone
// cylinders: faint in the middle, glowing at the silhouette. The depth pre-pass keeps the
// overlapping pieces from stacking up into darker blobs. Per-instance colour (MultiMesh)
// tints single joints, e.g. the thumb and index tips while pinching.
shader_type spatial;
render_mode unshaded, depth_prepass_alpha, cull_back, shadows_disabled, fog_disabled;

uniform vec3 tint = vec3(0.78, 0.86, 1.0);
uniform float opacity = 0.6;

varying vec3 inst_color;

// Passes the per-instance colour on.
void vertex() {
	inst_color = COLOR.rgb;
}

// Ghost look: faint at the centre, glowing at the silhouette (fresnel).
void fragment() {
	float facing = clamp(dot(NORMAL, VIEW), 0.0, 1.0);
	float rim = pow(1.0 - facing, 2.0);
	ALBEDO = tint * inst_color * (0.25 + 1.4 * rim);
	ALPHA = opacity * (0.35 + 0.65 * rim);
}
