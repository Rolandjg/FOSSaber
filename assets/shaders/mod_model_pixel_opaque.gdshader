// Mod model material: nearest-filtered (pixel art) texture, opaque (no discard).
shader_type spatial;
render_mode cull_disabled, shadows_disabled, specular_schlick_ggx;

#define PIXELATED
#define OPAQUE
#include "res://assets/shaders/mod_model.gdshaderinc"
