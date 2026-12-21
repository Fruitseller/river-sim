// Korrekturfeld zum Mittel der Abweichung; bind.glsl zieht es BILINEAR ab,
// damit an Zellgrenzen keine Stufe entsteht. Zwei Fassungen:
//
// Fenster (`size.y` = σ in Sim-Zellen > 0): das Zellmittel, mit einer
// Gauß-Glocke geglättet. Die Verfeinerung erhält dann das Mittel über einige
// Zellen, nicht je Zelle: Rinnen von ein bis vier Zellen Breite bleiben
// stehen, eine großräumige Abweichung von der Sim gibt es nicht.
//
// Streng (σ = 0): das Mittel JEDER Zelle bleibt erhalten. Das Zellmittel
// eines bilinear interpolierten Felds k ist k gefaltet mit (1, 6, 1)/8 je
// Achse (vier Feintexel bei ±1/8 und ±3/8 der Zelle); zöge man einfach das
// Mittel m ab, bliebe gemessen über die Hälfte stehen. Hier steht deshalb die
// Umkehrung dieser Faltung: k = m gefaltet mit √2 · r^|j| je Achse,
// r = 2√2 − 3. Nach |j| = 4 ist der Rest unter 2e-4.
//
// Beide Kanäle gleich: r die Abweichung der Erosion, g die Felsform (#341).
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D src_mean;
layout(set = 0, binding = 1, rg32f) uniform writeonly image2D dst_correction;
layout(push_constant, std430) uniform Params {
	vec4 size;   // x Sim-Gitter n, y Fensterbreite σ in Zellen (0 = streng), z dasselbe für
	             // die Felsform (Kanal g; ihre Pfeiler sind breiter als die Rinnen der Erosion)
} pc;

const float R = -0.17157288;
const float C = 1.41421356;
const int REACH = 8;

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	int n = int(pc.size.x);
	if (p.x >= n || p.y >= n) {
		return;
	}
	float sigma = pc.size.y;
	vec2 sum = vec2(0.0);
	if (sigma > 0.0) {
		int reach = min(REACH, int(ceil(2.5 * sigma)));
		float norm = 0.0;
		for (int b = -reach; b <= reach; b++) {
			for (int a = -reach; a <= reach; a++) {
				ivec2 q = clamp(p + ivec2(a, b), ivec2(0), ivec2(n - 1));
				float w = exp(-float(a * a + b * b) / (2.0 * sigma * sigma));
				sum += w * texelFetch(src_mean, q, 0).rg;
				norm += w;
			}
		}
		sum /= norm;
		// Felsform im eigenen, breiteren Fenster: Abgriffe im Abstand zweier
		// Zellen, jeder auf der Ecke zwischen 2×2 Zellen, also bilinear ihr
		// Mittel (der Sampler ist linear).
		float sg = pc.size.z;
		if (sg > sigma) {
			int rg = int(ceil(1.25 * sg));
			float g = 0.0;
			float ng = 0.0;
			for (int b = -rg; b < rg; b++) {
				for (int a = -rg; a < rg; a++) {
					vec2 o = vec2(float(a), float(b)) * 2.0 + 1.0;
					vec2 c = o - 0.5;   // Mitte des 2×2-Blocks
					float w = exp(-dot(c, c) / (2.0 * sg * sg));
					vec2 q = clamp(vec2(p) + o, vec2(1.0), vec2(float(n) - 1.0));
					g += w * textureLod(src_mean, q / float(n), 0.0).g;
					ng += w;
				}
			}
			sum.g = g / ng;
		}
	} else {
		float w[5] = float[5](C, C * R, C * R * R, C * R * R * R, C * R * R * R * R);
		for (int b = -4; b <= 4; b++) {
			for (int a = -4; a <= 4; a++) {
				ivec2 q = clamp(p + ivec2(a, b), ivec2(0), ivec2(n - 1));
				sum += w[abs(a)] * w[abs(b)] * texelFetch(src_mean, q, 0).rg;
			}
		}
	}
	imageStore(dst_correction, p, vec4(sum, 0.0, 0.0));
}
