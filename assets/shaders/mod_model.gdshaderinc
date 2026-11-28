// Included by mod_model.gdshader and mod_model_pixel.gdshader (which set shader_type and
// PIXELATED), and their `_opaque` twins (OPAQUE: no `discard` at all, so tiled mobile GPUs keep
// their early depth test; used for models with nothing see-through that are never cut).
//
// Models made by mods (built in Lua or loaded from glTF). Vertex COLOR times the texture times
// the tint is the colour; alpha under 0.5 is cut out. A cut half passes its cut plane as
// `clip_plane` (mesh space: xyz the normal, w the offset; all zero = whole) and the inside shows
// in `cap_color`. Fog comes from the `mod_fog_*` globals (alpha 0 = no fog), scaled by
// `fog_amount` (0 for models that opt out).
//
// Sway (wind): UV2.x is each vertex's sway weight (0 = rooted). `sway` = (metres at weight 1,
// swings per second, how much the bass pushes it); all zero = still. The phase comes from the
// world position so neighbouring plants don't move in lockstep; `mod_music` is
// (low, mid, high, beat) from the mod host.
#ifdef PIXELATED
uniform sampler2D albedo_tex : source_color, filter_nearest_mipmap, repeat_enable;
#else
uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
#endif
uniform bool use_texture = false;
uniform vec4 tint : source_color = vec4(1.0);
uniform float roughness = 0.85;
uniform float metallic = 0.0;
uniform float emission = 0.0;
/// 1 = flat colour, no lighting.
uniform float unshaded = 0.0;
uniform vec4 cap_color : source_color = vec4(0.8, 0.25, 0.25, 1.0);
/// 0 = this model ignores the fog (skies, suns, far clouds).
uniform float fog_amount = 1.0;
uniform vec3 sway = vec3(0.0);

instance uniform vec4 clip_plane = vec4(0.0);
instance uniform vec4 instance_tint : source_color = vec4(1.0);

global uniform vec4 mod_fog_color;
global uniform vec2 mod_fog_range;
global uniform vec4 mod_music;

varying vec3 local_pos;
varying float fog_k;

void vertex() {
	vec3 world = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	if (sway.x > 0.0 && UV2.x != 0.0) {
		float phase = TIME * sway.y * 6.2831853 + dot(world.xz, vec2(0.23, 0.17));
		// A strong bass beat kicks it further, decaying through the beat.
		float kick = pow(1.0 - fract(mod_music.w), 3.0);
		float push = sway.x * UV2.x * (1.0 + sway.z * mod_music.x * (1.0 + 1.5 * kick));
		vec3 offset = vec3(sin(phase), 0.0, 0.6 * sin(phase * 0.73 + 1.7)) * push;
		// The offset is in world metres: undo the object's own rotation and scale.
		VERTEX += inverse(mat3(MODEL_MATRIX)) * offset;
		world += offset;
	}
	local_pos = VERTEX;
	float d = distance(world, CAMERA_POSITION_WORLD);
	fog_k = fog_amount * mod_fog_color.a * smoothstep(mod_fog_range.x, mod_fog_range.y, d);
}

void fragment() {
#ifndef OPAQUE
	if (dot(clip_plane.xyz, clip_plane.xyz) > 0.0 && dot(local_pos, clip_plane.xyz) > clip_plane.w) {
		discard;
	}
#endif
	vec4 c = COLOR * tint * instance_tint;
	if (use_texture) {
		c *= texture(albedo_tex, UV);
	}
#ifndef OPAQUE
	if (c.a < 0.5) {
		discard;
	}
#endif
	vec3 base = FRONT_FACING ? c.rgb : cap_color.rgb;
	ALBEDO = mix(base * (1.0 - unshaded), vec3(0.0), fog_k);
	EMISSION = mix(base * (emission + unshaded), mod_fog_color.rgb, fog_k);
	ROUGHNESS = roughness;
	METALLIC = metallic;
}
