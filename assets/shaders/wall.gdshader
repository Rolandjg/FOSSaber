// Walls: thin, translucent tinted glass panes with a crisp lit frame, in the colour of the saber
// on the wall's side (rust/src/walls.rs). Mostly see-through: a faint tint that thickens a little
// with depth and at grazing angles, a slow soft shimmer, and a clean glowing outline.
// Premultiplied alpha keeps the eye buffer's alpha honest for OpenXR composition layers.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, shadows_disabled, fog_disabled;

global uniform vec4 arena_energy;

/// The wall's tint (the saber colour on its side).
uniform vec4 color : source_color = vec4(0.10, 0.56, 1.0, 1.0);
uniform float edge_width = 0.026;
/// Interior luminance level (raised while the head is inside, as a warning).
uniform float fill = 0.065;
/// Smoothly interpolated 0..1 warning intensity while the head is inside a wall.
uniform float alarm = 0.0;
/// Frame brightness.
uniform float edge = 0.85;
/// How much of the background a metre of wall absorbs, and the cap: kept low (glass, not a block).
uniform float absorb = 0.12;
uniform float max_absorb = 0.09;
uniform sampler2D noise_tex : hint_default_white, filter_linear_mipmap, repeat_enable;

varying vec3 pos_m;
varying vec3 half_m;
varying vec3 cam_m;

// Wall size, position and camera in metres (undoes the model scale).
void vertex() {
	vec3 size = vec3(length(MODEL_MATRIX[0].xyz), length(MODEL_MATRIX[1].xyz), length(MODEL_MATRIX[2].xyz));
	pos_m = VERTEX * size;
	half_m = 0.5 * size;
	vec3 cam_local = (inverse(MODEL_MATRIX) * vec4(CAMERA_POSITION_WORLD, 1.0)).xyz;
	cam_m = cam_local * size;
}

// Tinted glass with shimmer and a glowing frame.
void fragment() {
	bool inside = all(lessThan(abs(cam_m), half_m));
	// Draw each wall once: its front faces from outside, its back faces from inside.
	if (FRONT_FACING == inside) {
		discard;
	}

	// View-ray thickness through the box (box-local metres).
	vec3 rd = normalize(pos_m - cam_m);
	vec3 inv = 1.0 / (rd + vec3(1e-6));
	vec3 t0 = (-half_m - cam_m) * inv;
	vec3 t1 = (half_m - cam_m) * inv;
	vec3 tmin = min(t0, t1);
	vec3 tmax = max(t0, t1);
	float t_in = max(max(max(tmin.x, tmin.y), tmin.z), 0.0);
	float t_out = min(min(tmax.x, tmax.y), tmax.z);
	float thick = max(t_out - t_in, 0.0);

	// Coordinates on the nearest face, and distance to the nearest box edge (`mid`).
	vec3 d = max(half_m - abs(pos_m), vec3(0.0));
	vec2 fp = (d.x <= d.y && d.x <= d.z) ? pos_m.zy : ((d.y <= d.z) ? pos_m.xz : pos_m.xy);
	float lo = min(d.x, min(d.y, d.z));
	float hi = max(d.x, max(d.y, d.z));
	float mid = d.x + d.y + d.z - lo - hi;
	float aa = max(fwidth(mid) * 1.3, 0.0020);

	// Frame: a thin hot line and a soft glow just inside it.
	float core_w = max(edge_width * 0.25, aa * 0.7);
	float core = 1.0 - smoothstep(core_w * 0.5, core_w + aa, mid);
	float glow = exp(-mid / max(edge_width * 1.6, 0.02));

	// Slow, faint shimmer drifting through the glass.
	float t = TIME * (0.05 + 0.10 * alarm);
	vec4 n0 = texture(noise_tex, fp * 0.22 + vec2(t * 0.5, -t * 0.7));
	vec4 n1 = texture(noise_tex, fp * 0.47 + (n0.rg - 0.5) * 0.3 + vec2(-t * 0.4, -t * 0.6));
	float ridge = clamp(1.0 - abs(n1.r * 2.0 - 1.0), 0.0, 1.0);
	float shimmer = ridge * ridge * ridge * ridge;

	// Glassy grazing-angle sheen.
	float fres = 1.0 - abs(dot(normalize(NORMAL), normalize(VIEW)));
	float f2 = fres * fres;
	float f3 = f2 * fres;

	float pulse = 0.72 + 0.28 * sin(TIME * 8.5);
	vec3 tint = mix(color.rgb, vec3(1.0, 0.16, 0.20), alarm * 0.85 * pulse);
	vec3 hot = mix(tint, vec3(1.0), 0.55);
	float bass = 1.0 + arena_energy.y * 0.15;
	float boost = fill / 0.065;

	float depth = 1.0 - exp(-thick * 0.6);
	vec3 body = tint * ((0.018 + 0.025 * depth + 0.05 * shimmer + 0.09 * f3) * boost)
		+ tint * (0.18 * alarm * pulse);
	vec3 frame = hot * (core * 1.05 * edge * bass) + tint * (glow * 0.32 * edge * bass);

	vec3 total = body + frame;
	total = total / (vec3(1.0) + max(total - vec3(1.2), vec3(0.0)) * 0.5);

	ALBEDO = total;
	float body_abs = (1.0 - exp(-thick * absorb)) * max_absorb;
	float edge_alpha = core * 0.65 + glow * 0.08 + f3 * 0.05;
	ALPHA = clamp(body_abs + edge_alpha + alarm * 0.12, 0.0, 0.85);
}
