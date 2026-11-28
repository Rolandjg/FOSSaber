// Mod model material: nearest-filtered (pixel art) texture, alpha cut-out and cut-plane discard.
shader_type spatial;
render_mode cull_disabled, shadows_disabled, specular_schlick_ggx;

#define PIXELATED
#include "res://assets/shaders/mod_model.gdshaderinc"
