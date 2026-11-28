// The light of a cut (rust/src/cut_flash.rs): one quad per cut, shaped here.
//
// A streak along the swing through the cut: a white-hot core with the note's colour around it.
// It snaps out across the block in the first frames, thick and over-bright, then thins to a
// thread and burns off. Turns about its own axis to face the camera, so it never goes edge-on.
//
// fx_t runs 0 → 1 over the effect's life (set by the game each frame). Additive and unlit; drawn
// over the cut halves (no depth test) so it isn't hidden inside the block it came from.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, depth_test_disabled, cull_disabled, shadows_disabled, fog_disabled, skip_vertex_transform;

#include "res://assets/shaders/additive.gdshaderinc"

instance uniform float fx_t = 0.0;
instance uniform vec3 fx_color = vec3(1.0);
/// The swing's direction (this node's space).
instance uniform vec3 fx_axis = vec3(1.0, 0.0, 0.0);
/// How strong this one is (a harder swing burns brighter and reaches further).
instance uniform float fx_power = 1.0;
/// 0 = directional slash streak + shockwave ring; 1 = radial camera-facing bomb blast flare.
instance uniform float fx_kind = 0.0;

varying vec2 q;

// Builds the camera-facing quad: a streak along the swing, or a ring burst.
void vertex() {
	q = VERTEX.xy;
	vec3 c = (MODEL_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	vec3 to_cam = normalize(CAMERA_POSITION_WORLD - c);
	// Full length within the first quarter of its life, then a slow creep outward.
	float k = 1.0 - min(fx_t * 4.0, 1.0);
	float snap = 1.0 - k * k * k;
	vec3 w;
	if (fx_kind > 0.5) {
		vec3 up_ref = abs(to_cam.y) > 0.92 ? vec3(1.0, 0.0, 0.0) : vec3(0.0, 1.0, 0.0);
		vec3 right = normalize(cross(up_ref, to_cam));
		vec3 up = cross(to_cam, right);
		float rad = (0.18 + 0.46 * snap + 0.14 * fx_t) * (0.75 + 0.45 * fx_power);
		w = c + right * (q.x * rad) + up * (q.y * rad);
	} else {
		vec3 ax = normalize(mat3(MODEL_MATRIX) * fx_axis);
		vec3 side = normalize(cross(ax, to_cam));
		float len = (0.24 + 0.34 * snap + 0.10 * fx_t) * (0.85 + 0.40 * fx_power);
		// Wide enough across to carry both the razor slash streak AND the expanding impact shockwave ring.
		float wid = (0.16 + 0.19 * snap) * (0.85 + 0.32 * fx_power);
		w = c + ax * (q.x * len) + side * (q.y * wid);
	}
	VERTEX = (VIEW_MATRIX * vec4(w, 1.0)).xyz;
	NORMAL = vec3(0.0, 0.0, 1.0);
}

// Shapes the flash: white core, note colour round it, fading with fx_t.
void fragment() {
	float e = 1.0 - fx_t;
	vec3 c;
	if (fx_kind > 0.5) {
		// Radial dual-ring shockwave + 4-point electric starburst (bombs).
		float r = length(q);
		float ring1_r = 0.14 + 0.78 * (1.0 - e * e);
		float d1 = (r - ring1_r) / mix(0.11, 0.04, fx_t);
		float ring1 = exp(-d1 * d1 * 4.2) * e * e;
		float ring2_r = 0.06 + 0.56 * (1.0 - e * e * e);
		float d2 = (r - ring2_r) / mix(0.08, 0.035, fx_t);
		float ring2 = exp(-d2 * d2 * 5.0) * e * e * 0.7;
		float a = atan(q.y, q.x);
		float rays = pow(abs(cos(a * 2.0 + fx_t * 2.5)), 8.0) * exp(-r * 3.8) * exp(-fx_t * 7.5);
		float core = exp(-r * r * 16.0) * exp(-fx_t * 8.5);
		float edge_fade = smoothstep(1.0, 0.75, r);
		vec3 hot = vec3(1.0, 0.96, 1.0) + fx_color * 0.45;
		c = (fx_color * (ring1 * 1.15 + ring2 * 0.75) + hot * (ring1 * 0.35 + core * 1.75 + rays * 1.25)) * edge_fade * fx_power;
	} else {
		// 1. Directional razor slash streak along the cut axis.
		float slash_w = mix(0.45, 0.045, sqrt(fx_t));
		float ay = q.y / max(slash_w, 0.038);
		float core = exp(-ay * ay * 30.0);
		float glow = exp(-ay * ay * 3.0);
		float taper = max(1.0 - q.x * q.x, 0.0);
		taper *= sqrt(taper);
		float burst = 1.0 + 1.9 * exp(-fx_t * 14.0);
		vec3 streak = (vec3(1.0) * core * 1.72 + fx_color * glow * 1.0) * taper * e * e * burst;

		// 2. Crisp dual expanding impact shockwave ring + center starburst at the cut point.
		vec2 rp = vec2(q.x * 1.45, q.y * 1.1);
		float r = length(rp);
		float ring_r = 0.16 + 0.74 * (1.0 - e * e);
		float dr = (r - ring_r) / mix(0.10, 0.04, fx_t);
		float ring = exp(-dr * dr * 3.8) * e * e * smoothstep(1.0, 0.76, r);
		float inner_r = 0.08 + 0.48 * (1.0 - e * e);
		float dr2 = (r - inner_r) / mix(0.07, 0.035, fx_t);
		float ring2 = exp(-dr2 * dr2 * 4.5) * e * e * 0.45 * smoothstep(1.0, 0.78, r);
		float star = exp(-r * r * 14.0) * exp(-fx_t * 9.0);
		vec3 impact = fx_color * (ring * 1.05 + ring2 * 0.7)
			+ (vec3(1.0) + fx_color * 0.4) * (ring * 0.38 + star * 1.45);
		c = (streak + impact) * fx_power;
	}
	vec4 o = additive(c);
	ALBEDO = o.rgb;
	ALPHA = o.a;
}
