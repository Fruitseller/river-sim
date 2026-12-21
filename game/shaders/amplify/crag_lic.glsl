// Fels als Geometrie (#341), Schritt 3 von 4: Linienintegral-Faltung (LIC,
// Cabral und Leedom 1993) des Schwächefelds (crag_noise.glsl) entlang der
// Falllinie der geglätteten Sim-Fläche (crag_dir.glsl). Ergebnis ist ein
// Feld, das längs der Falllinie fast gleich bleibt und quer dazu im Abstand
// der Klüfte schwankt: daraus formt crag_form.glsl Rinnen und Pfeiler, die
// über die ganze Wand laufen, und darunter Schuttkegel (dieselbe Stromlinie
// läuft über den Wandfuß hinaus).
//
// Warum keine Rinnen aus der Erosion: der Abtrag der Verfeinerung legte über
// glatte Wände einen gleichmäßigen Kamm aus Runsen (Befund „Fels, Wände und
// Schnee“); die LIC hängt den Abstand an die Gesteinsgeometrie.
//
// Stetigkeit: die Gewichte der Abgriffe sind stetig in der Position, und wo
// das Gefälle ausläuft (Talboden, Kuppe), klingt die Stromlinie über einen
// laufenden Faktor ab, statt hart abzubrechen. Eine kleine Änderung der
// Sim-Höhe verschiebt die Stromlinien wenig, das Ergebnis also auch.
//
// Ausgabe (RGBA16F, 2n²): r gemittelte Schwäche, g Wand oberhalb (0…1, wie
// steil es die Stromlinie hinauf war, mit dem Abstand abklingend), b
// Gefälle der geglätteten Fläche, a Wand unterhalb (ebenso, hinab).
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D dir_tex;    // linear, n²
layout(set = 0, binding = 1) uniform sampler2D weak_tex;   // linear, 2n²
layout(set = 0, binding = 2, rgba16f) uniform writeonly image2D dst_lic;
layout(push_constant, std430) uniform Params {
	vec4 size;   // xy Größe (2n), z Sim-Gitter n, w Schrittweite (Sim-Zellen)
	vec4 lic;    // x Schritte je Richtung, yz Gefälle, zwischen dem eine Wand beginnt
} pc;

vec2 grad_at(vec2 cell, float n) {
	return textureLod(dir_tex, (cell + 0.5) / n, 0.0).xy;
}

float weak_at(vec2 cell, float n) {
	return textureLod(weak_tex, (cell + 0.5) / n, 0.0).r;
}

// Ein Schritt entlang der Falllinie (Mittelpunktregel), `dir` −1 hinab,
// +1 hinauf. Gibt die neue Position, in `s` das Gefälle dort.
vec2 advance(vec2 q, float dir, float h, float n, out float s) {
	vec2 g = grad_at(q, n);
	float gl = max(length(g), 1e-5);
	vec2 mid = q + g / gl * (dir * h * 0.5);
	vec2 g2 = grad_at(mid, n);
	s = length(g2);
	return q + g2 / max(s, 1e-5) * (dir * h);
}

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	if (p.x >= int(pc.size.x) || p.y >= int(pc.size.y)) {
		return;
	}
	float n = pc.size.z;
	float h = pc.size.w;
	int steps = int(pc.lic.x);
	vec2 cell = (vec2(p) + 0.5) * 0.5 - 0.5;
	float s0 = length(grad_at(cell, n));
	float acc = weak_at(cell, n);
	float wsum = 1.0;
	float wall_up = 0.0;
	float wall_down = 0.0;
	for (int side = 0; side < 2; side++) {
		float dir = side == 0 ? -1.0 : 1.0;
		vec2 q = cell;
		float alive = smoothstep(0.03, 0.12, s0);
		for (int i = 1; i <= steps; i++) {
			float s;
			q = advance(q, dir, h, n, s);
			alive *= smoothstep(0.03, 0.12, s);
			float t = float(i) / float(steps + 1);
			// Dreieck: ferne Abgriffe zählen weniger, das Feld bleibt glatt.
			float w = (1.0 - t) * alive;
			acc += w * weak_at(q, n);
			wsum += w;
			float wall = smoothstep(pc.lic.y, pc.lic.z, s) * alive * (1.0 - t);
			if (side == 1) {
				wall_up = max(wall_up, wall);
			} else {
				wall_down = max(wall_down, wall);
			}
		}
	}
	imageStore(dst_lic, p, vec4(acc / wsum, wall_up, s0, wall_down));
}
