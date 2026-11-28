// Mod model material: textured, lit, opaque (no discard).
shader_type spatial;
render_mode cull_disabled, shadows_disabled, specular_schlick_ggx;

#define OPAQUE
#include "res://assets/shaders/mod_model.gdshaderinc"
