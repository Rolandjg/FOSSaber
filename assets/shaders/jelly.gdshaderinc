// The Jell-O soft-body wobble (M8), shared by the cube, cut-face and arrow shaders.
//
// The springs live on the CPU (rust/src/jelly/body.rs); each object hands this shader two
// per-instance values every frame it moves:
//   jelly_sway  how far the outer parts lag behind the core (object space, m). A vertex moves by
//               sway × (r / 0.3 m)², so the middle stays put and the corners swing.
//   jelly_dent  xyz: an impact point, w: how far the surface around it is pushed in (m). Vertices
//               within ~15 cm move along the radial direction (not the face normal, which differs
//               on either side of an edge and would crack the mesh open).
// Both also feed a small surface ripple. Positions are measured from the object's centre
// (`origin` shifts a child mesh, like the arrow on a cube's face, into its parent's space).
// The normal is bent with the surface, from two extra samples a centimetre away.
// Cheap enough for Quest: a few dozen ALU ops per vertex, nothing per pixel.

instance uniform vec3 jelly_sway = vec3(0.0);
instance uniform vec4 jelly_dent = vec4(0.0);

const float JELLY_REACH2 = 0.09;   // (0.3 m)²: the sway's full strength this far out
const float JELLY_DENT_R2 = 0.0225; // (0.15 m)²
const float JELLY_RIPPLE = 0.12;

vec3 jelly_offset(vec3 p, float time) {
	float r2 = dot(p, p);
	vec3 radial = p * inversesqrt(max(r2, 1e-6));
	vec3 d = jelly_sway * min(r2 / JELLY_REACH2, 1.5);
	vec3 q = p - jelly_dent.xyz;
	d -= radial * (jelly_dent.w * exp(-dot(q, q) / JELLY_DENT_R2));
	float energy = length(jelly_sway) + abs(jelly_dent.w);
	d += radial * (energy * JELLY_RIPPLE * sin(time * 29.0 + dot(p, vec3(19.0, 23.0, 17.0))));
	return d;
}

void jelly_vertex(inout vec3 vertex, inout vec3 normal, vec3 origin, float time) {
	if (dot(jelly_sway, jelly_sway) + jelly_dent.w * jelly_dent.w < 1e-10) {
		return; // at rest: most cubes, most of the time
	}
	vec3 p = vertex + origin;
	vec3 t1 = normalize(cross(normal, abs(normal.y) < 0.9 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0)));
	vec3 t2 = cross(normal, t1);
	const float H = 0.01;
	vec3 d0 = jelly_offset(p, time);
	vec3 e1 = t1 * H + jelly_offset(p + t1 * H, time) - d0;
	vec3 e2 = t2 * H + jelly_offset(p + t2 * H, time) - d0;
	vec3 n = normalize(cross(e1, e2));
	normal = dot(n, normal) < 0.0 ? -n : n;
	vertex += d0;
}
