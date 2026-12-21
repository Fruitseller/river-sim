// Gesteinsgeometrie (#341, Fels und Wände): EINE Quelle für die Form in der
// Gelände-Verfeinerung (shaders/amplify/*.glsl, TerrainAmplifier.gd hängt
// diese Datei als Text vor jeden Compute-Pass) und für Ton und Fugen im
// Terrain-Shader (#include). Deshalb nur die gemeinsame Teilmenge von GLSL
// und Godot-Shadersprache, alle Namen mit `geo_`.
//
// Befund E1: Felsbänder folgten Isohöhen (die Bank hing allein an der Höhe),
// Wände zeigten weder Klüfte noch Blöcke. Hier liegt die Schichtung als
// verbogene, geneigte Fläche im Raum: Schichtkoordinate = Höhe + ein
// großräumiges Potential G(x, z), dessen Gradient das Einfallen ist (10° bis
// 30°, Richtung wechselt über Kilometer, dazu Falten). Die Bänke schneiden
// Wände damit schräg, biegen um Rücken und laufen über Grate hinweg. Klüfte
// zerlegen jede Bank in Blöcke (Voronoi in der Aufsicht, je Bank versetzt
// wie Mauerwerk).
//
// Einheiten: Welteinheiten (1 ≈ 100 m). `xz` ist die Weltposition ab der
// Kartenecke (0 … world_size), `h` die Höhe in Welteinheiten (Sim-Höhe ×
// Überhöhung). Rauschen nur aus der Position, rein Float (Begründung bei
// `vhash` im Terrain-Shader): gleicher Ort, gleicher Wert, in beiden Pfaden.

// Mächtigkeit einer Bank (≈ 24 m) und eines Schichtpakets aus mehreren
// Bänken (Wandstufe, ≈ 85 m).
const float GEO_BED = 0.24;
const float GEO_MEMBER = 0.85;
// Kluftabstand in der Aufsicht (≈ 38 m) und Pfeilerabstand der Pakete (≈ 90 m).
const float GEO_JOINT = 0.38;
const float GEO_PILLAR = 0.9;
// Hauptklüfte (≈ 240 m): an ihnen wittern die großen Rinnen einer Wand aus
// (Felsform der Verfeinerung, shaders/amplify/crag_noise.glsl).
const float GEO_MAJOR = 2.4;
// Feine Klüftung (≈ 9 m Blöcke): nur im Bild, auf allem Fels.
const float GEO_FINE_JOINT = 0.09;

float geo_hash(vec2 c) {
	vec2 k = vec2(0.3183099, 0.3678794);
	vec2 x = fract(c * k) * 17.0 + k.yx;
	return fract(16.0 * k.x * fract(x.x * x.y * (x.x + x.y)));
}

float geo_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(geo_hash(i), geo_hash(i + vec2(1.0, 0.0)), u.x),
	           mix(geo_hash(i + vec2(0.0, 1.0)), geo_hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

// Schichtpotential: wie hoch eine Schichtfläche an (x, z) über ihrer Lage
// am Bezugsort liegt. Großräumiges Einfallen (Wellenlänge ≈ 14 km der Welt,
// Gradient bis ≈ 0,45), Falten (≈ 4 km, bis ≈ 0,35) und kleine Unruhe.
float geo_dip(vec2 xz) {
	return (geo_noise(xz * 0.071 + vec2(1.3, 7.1)) - 0.5) * 4.2
	     + (geo_noise(xz * 0.23 + vec2(5.2, 2.9)) - 0.5) * 1.05
	     + (geo_noise(xz * 1.1 + vec2(9.4, 4.4)) - 0.5) * 0.06;
}

// Schichtkoordinate in Bänken (ganzzahliger Teil = Bank).
float geo_strata(vec2 xz, float h) {
	return (h + geo_dip(xz)) / GEO_BED;
}

// Härte einer Bank (0 weich … 1 hart): Bänke im Paket ähnlich, Pakete
// unterschiedlich. Harte Bänke bilden Wandstufen, weiche Bänder und Absätze.
float geo_bed_hardness(float bed) {
	float member = floor(bed * GEO_BED / GEO_MEMBER + geo_hash(vec2(3.3, 1.7)));
	return clamp(geo_hash(vec2(member, 41.0)) * 0.7 + geo_hash(vec2(bed, 11.0)) * 0.45 - 0.08, 0.0, 1.0);
}

// Klüfte: Voronoi in der Aufsicht, je Bank (bzw. Paket) versetzt.
// `cell` Zellgröße in Welteinheiten, `layer` Bank- oder Paketindex.
// x Abstand zur nächsten Kluft (Anteil der Zellgröße), y Zufall je Block,
// zw Richtung von der Blockmitte weg (für die Kippung).
vec4 geo_blocks(vec2 xz, float cell, float layer) {
	vec2 q = xz / cell + vec2(geo_hash(vec2(layer, 3.1)), geo_hash(vec2(7.7, layer))) * 13.0;
	vec2 qi = floor(q);
	vec2 qf = q - qi;
	float d1 = 9.0;
	float d2 = 9.0;
	float id = 0.0;
	vec2 r1 = vec2(0.0);
	for (int y = -1; y <= 1; y++) {
		for (int x = -1; x <= 1; x++) {
			vec2 c = qi + vec2(float(x), float(y));
			vec2 o = vec2(geo_hash(c + vec2(0.0, layer * 0.37)), geo_hash(c + vec2(19.19, 5.3)));
			vec2 r = vec2(float(x), float(y)) + 0.1 + o * 0.8 - qf;
			float d = dot(r, r);
			if (d < d1) {
				d2 = d1;
				d1 = d;
				id = geo_hash(c + vec2(31.7, layer));
				r1 = r;
			} else if (d < d2) {
				d2 = d;
			}
		}
	}
	return vec4(sqrt(d2) - sqrt(d1), id, -r1);
}
