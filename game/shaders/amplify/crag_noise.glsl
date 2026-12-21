// Fels als Geometrie (#341), Schritt 2 von 4: Schwächefeld des Gesteins in
// der Aufsicht, auf doppelter Sim-Auflösung. crag_lic.glsl mittelt es
// entlang der Falllinie: wo eine Kluft der gemeinsamen Gesteinsgeometrie
// (rock_geology.gdshaderinc) ungefähr in Fallrichtung läuft, sammelt sich
// Schwäche über die ganze Wandhöhe: dort liegt eine Rinne. Eine Kluft quer
// zur Wand mittelt sich weg. Die Hauptklüfte (`GEO_MAJOR`) geben die großen
// Rinnen, die Pfeilerklüfte (`GEO_PILLAR`, dieselben, die `hardness_at` für
// die Erosion schwächt) die kleinen dazwischen; ein Rauschen in der
// Wellenlänge der Hauptklüfte, damit der Abstand nicht nur am Netz hängt.
//
// Wert 0…1, 1 = weich (Rinne). Nur aus der Position: gleicher Ort, gleicher
// Wert, unabhängig vom Sim-Stand.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0, r16f) uniform writeonly image2D dst_noise;
layout(push_constant, std430) uniform Params {
	vec4 size;   // xy Größe (2n), z Sim-Zellweite (Welteinheiten), w Wellenlänge der Rinnen (Welteinheiten)
	vec4 mix_;   // x Anteil der Hauptklüfte, y Breite ihrer Schwäche (Anteil der Kluftzelle),
	             // z Anteil der Pfeilerklüfte
} pc;

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	if (p.x >= int(pc.size.x) || p.y >= int(pc.size.y)) {
		return;
	}
	vec2 cell = (vec2(p) + 0.5) * 0.5 - 0.5;
	vec2 xz = cell * pc.size.z;
	float major = 1.0 - smoothstep(0.0, pc.mix_.y, geo_blocks(xz, GEO_MAJOR, 0.0).x);
	float minor = 1.0 - smoothstep(0.0, 0.25, geo_blocks(xz, GEO_PILLAR, 0.0).x);
	// Gebietsweise enger oder weiter: zwei Rauschfelder verschiedener
	// Wellenlänge, gemischt nach einem dritten (km-Maßstab).
	float wave = pc.size.w;
	float wide = vnoise(xz / wave + vec2(11.3, 5.7)) * 0.7 + vnoise(xz / (wave * 0.45) + vec2(2.1, 9.9)) * 0.3;
	float tight = vnoise(xz / (wave * 0.6) + vec2(7.4, 1.2)) * 0.7 + vnoise(xz / (wave * 0.27) + vec2(4.4, 3.3)) * 0.3;
	float region = smoothstep(0.3, 0.7, vnoise(xz / (wave * 9.0) + vec2(3.9, 8.1)));
	float band = mix(wide, tight, region);
	float joint = major * pc.mix_.x + minor * pc.mix_.z;
	imageStore(dst_noise, p, vec4(band * (1.0 - pc.mix_.x - pc.mix_.z) + joint));
}
