// Wolkenkarte der experimentellen Variante (#341, scripts/Air.gd): einmal
// beim Start gerechnet, kachelbar. Körper (pass.glsl) und Schatten
// (sun_bake.gdshaderinc) lesen dieselbe Karte; sie driftet nur als Ganzes.
//
// Zwei Fassungen aus EINER Datei (Air.gd setzt `#define VOLUME` davor):
//   ohne  2D-Deckungsfeld: Zellrauschen (Worley) für die Quellform der
//         Kumuli, gegen ein grobes Wertrauschen gestellt, das sie zu
//         Gruppen sammelt (Perlin-Worley nach Schneider 2015).
//   VOLUME 3D-Detailrauschen, das die Ränder der Körper anfrisst.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(push_constant, std430) uniform Params {
	vec4 size;   // xyz Kantenlänge in Texeln, w frei
} p;

vec3 hash3(vec3 q) {
	q = fract(q * vec3(0.1031, 0.1030, 0.0973));
	q += dot(q, q.yxz + 33.33);
	return fract((q.xxy + q.yxx) * q.zyx);
}

// Zellrauschen mit Periode `period` (Zellen je Kachel): 1 im Zellkern, 0 am Rand.
float worley(vec3 x, float period) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	float best = 1.0;
	for (int dz = -1; dz <= 1; dz++) {
		for (int dy = -1; dy <= 1; dy++) {
			for (int dx = -1; dx <= 1; dx++) {
				vec3 o = vec3(dx, dy, dz);
				vec3 c = hash3(mod(i + o, period)) + o - f;
				best = min(best, dot(c, c));
			}
		}
	}
	return 1.0 - clamp(sqrt(best), 0.0, 1.0);
}

float value(vec3 x, float period) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	vec3 u = f * f * (3.0 - 2.0 * f);
	float r = 0.0;
	for (int k = 0; k < 8; k++) {
		vec3 o = vec3(k & 1, (k >> 1) & 1, (k >> 2) & 1);
		vec3 w = mix(1.0 - u, u, o);
		r += hash3(mod(i + o, period) + 17.0).x * w.x * w.y * w.z;
	}
	return r;
}

#ifdef VOLUME
layout(set = 0, binding = 0, r8) uniform restrict writeonly image3D dst;

void main() {
	ivec3 c = ivec3(gl_GlobalInvocationID);
	if (any(greaterThanEqual(c, ivec3(p.size.xyz)))) {
		return;
	}
	vec3 x = (vec3(c) + 0.5) / p.size.xyz;
	float n = worley(x * 4.0, 4.0) * 0.55 + worley(x * 8.0, 8.0) * 0.30 + worley(x * 16.0, 16.0) * 0.15;
	imageStore(dst, c, vec4(n));
}
#else
layout(set = 0, binding = 0, r8) uniform restrict writeonly image2D dst;

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(c, ivec2(p.size.xy)))) {
		return;
	}
	vec3 x = vec3((vec2(c) + 0.5) / p.size.xy, 0.37);
	// Quellform: drei Oktaven Zellrauschen, die feinen kräftig: sie sind die
	// Türmchen auf der Kuppe. Die gröbste Zelle ist eine Kuppe (ein
	// Zweiunddreißigstel der Kachel).
	float puff = worley(vec3(x.xy * 32.0, 0.5), 32.0) * 0.46
	           + worley(vec3(x.xy * 64.0, 1.5), 64.0) * 0.32
	           + worley(vec3(x.xy * 128.0, 2.5), 128.0) * 0.22;
	// Gruppen: grobes Wertrauschen, drei Oktaven (Felder aus einigen Kuppen).
	float group = value(vec3(x.xy * 6.0, 3.5), 6.0) * 0.50 + value(vec3(x.xy * 13.0, 4.5), 13.0) * 0.32
	            + value(vec3(x.xy * 27.0, 5.5), 27.0) * 0.18;
	// Die Gruppe entscheidet, WO Wolken stehen; das Zellrauschen trennt sie
	// in einzelne Kuppen und gibt jeder ihre Höhe.
	group = smoothstep(0.36, 0.66, group);
	float v = clamp(group * 0.42 + puff * 0.86 - 0.20, 0.0, 1.0);
	imageStore(dst, c, vec4(v));
}
#endif
