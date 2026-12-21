// Fels als Geometrie (#341, Pfeiler, Rinnen, Felsköpfe), Schritt 1 von 4:
// Gefälle und Wölbung der GEGLÄTTETEN Sim-Fläche je Sim-Zelle. Die übrigen
// Schritte (crag_noise, crag_lic, crag_form) lesen es bilinear: Richtung der
// Falllinie für die Rinnen, Wölbung für Grate und Rücken.
//
// Sobel über ±1,5 Zellen statt der Differenz zweier Nachbarn: das Gefälle
// der bilinearen Sim-Fläche springt an jeder Zellkante, die Stromlinien in
// crag_lic.glsl knickten dort.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D sim_height;  // linear
layout(set = 0, binding = 1, rgba16f) uniform writeonly image2D dst_dir;
layout(push_constant, std430) uniform Params {
	vec4 size;   // x Sim-Gitter n, y Überhöhung, z Sim-Zellweite (Welteinheiten)
} pc;

float h_at(vec2 uv, vec2 o, float r) {
	return textureLod(sim_height, uv + o * r, 0.0).r;
}

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	int n = int(pc.size.x);
	if (p.x >= n || p.y >= n) {
		return;
	}
	vec2 uv = (vec2(p) + 0.5) / float(n);
	float r = 1.5 / float(n);
	float a = h_at(uv, vec2(-1.0, -1.0), r);
	float b = h_at(uv, vec2(0.0, -1.0), r);
	float c = h_at(uv, vec2(1.0, -1.0), r);
	float d = h_at(uv, vec2(-1.0, 0.0), r);
	float e = h_at(uv, vec2(0.0, 0.0), r);
	float f = h_at(uv, vec2(1.0, 0.0), r);
	float g = h_at(uv, vec2(-1.0, 1.0), r);
	float h = h_at(uv, vec2(0.0, 1.0), r);
	float i = h_at(uv, vec2(1.0, 1.0), r);
	// Steigung in Welteinheiten je Welteinheit (zeigt bergauf).
	float k = pc.size.y / (8.0 * 1.5 * pc.size.z);
	vec2 grad = vec2((c + 2.0 * f + i) - (a + 2.0 * d + g), (g + 2.0 * h + i) - (a + 2.0 * b + c)) * k;
	// Wölbung (Welteinheiten): Mitte minus Ring, positiv auf Graten und
	// Rücken, negativ in Mulden und Rinnen.
	float convex = (e - (a + b + c + d + f + g + h + i) * 0.125) * pc.size.y;
	imageStore(dst_dir, p, vec4(grad, convex, 0.0));
}
