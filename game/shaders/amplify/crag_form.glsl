// Fels als Geometrie (#341), Schritt 4 von 4: die Felsform je feinem Texel
// (Welteinheiten, vor Mittel und Bindung), aus dem Falllinien-Feld
// (crag_lic.glsl), Gefälle und Wölbung (crag_dir.glsl) und der
// Gesteinsgeometrie (rock_geology.gdshaderinc):
//
//  - Rinnen und Pfeiler quer zur Wand: wo das Gestein entlang der Falllinie
//    weich ist, wittert die Wand waagrecht um bis zu `form.x` zurück
//    (Couloir), dazwischen bleiben Pfeiler stehen. Harte Pakete tiefer und
//    schärfer. Als Höhe: Rückversatz mal Gefälle der Sim-Fläche (gedeckelt),
//    so bleibt der Versatz an jeder Wand waagrecht gleich groß.
//  - Schuttkegel unter den Rinnen: dieselbe Stromlinie läuft über den
//    Wandfuß hinaus; wo oberhalb Wand war und das Gelände flacher wird,
//    liegt Schutt, unter einer Rinne mehr als unter einem Pfeiler.
//  - Bänder und Blöcke: die Schichtpakete der Gesteinsgeometrie als
//    Wandstufen (weiche Pakete mit Absatz, harte als glatte Stufe) und je
//    Paket versetzte Pfeilerblöcke, die verschieden weit zurückwittern
//    (Mauerwerk im Großen). Mit Felsform übernimmt das die Stufen und den
//    Pfeiler-Rückversatz von `rock_geo_form` (dort dann aus), ohne die weiche
//    Schranke, die sie bis dahin platt drückte.
//  - Felsköpfe und Zacken auf Graten und Rücken: Kegel an festen Orten
//    (Voronoi), je Ort eigene Höhe, nach der Wölbung der Sim-Fläche und der
//    Steilheit der Flanken gewichtet. Das Maximum über die Nachbarn hält die
//    Fläche stetig.
//
// mean.glsl zählt das Ergebnis ins Zellmittel (eigener Kanal), bind.glsl
// zieht dieses Mittel ab: die Form ist nullmittelnd im selben Fenster wie
// die übrige Verfeinerung, die Bindung an die Sim bleibt.
//
// Ausgabe (RG32F, 4n²): r Felsform (Welteinheiten), g Schutt (0…1, für die
// Karte `amplify_tex.a`).
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D lic_tex;     // linear, 2n²
layout(set = 0, binding = 1) uniform sampler2D dir_tex;     // linear, n²
layout(set = 0, binding = 2) uniform sampler2D sim_height;  // linear, n²
layout(set = 0, binding = 3, rg32f) uniform writeonly image2D dst_form;
layout(push_constant, std430) uniform Params {
	vec4 size;    // xy Größe (4n), z Sim-Gitter n, w Überhöhung
	vec4 form;    // x Rückversatz der Rinnen (Welteinheiten, waagrecht), y Deckel des Gefälles,
	              // z Wand ab Gefälle, w Wand voll ab Gefälle
	vec4 shape;   // x Mitte der Schwäche, y Kontrast, z Kegelhöhe, w Höhe der Felsköpfe
	vec4 tower;   // x Abstand der Felsköpfe (Welteinheiten), y Wölbung, ab der ein Grat zählt,
	              // z bei der er voll zählt, w Stärke (0 = aus)
	vec4 world;   // x Sim-Zellweite (Welteinheiten), y Stärke (0 = aus, dann überall null),
	              // z Stufe der Bänder (Anteil der Pakethöhe), w Rückversatz der Blöcke (Welteinheiten)
} pc;

// Felsköpfe: Kegel an Voronoi-Punkten, je Punkt Höhe 0,25…1 und eigener
// Fußradius; Maximum über die Nachbarn (stetig, Zacken mit Scharten
// dazwischen).
float towers(vec2 xz, float cell) {
	vec2 q = xz / cell;
	ivec2 qi = ivec2(floor(q));
	vec2 qf = fract(q);
	float top = 0.0;
	for (int y = -1; y <= 1; y++) {
		for (int x = -1; x <= 1; x++) {
			ivec2 c = qi + ivec2(x, y);
			vec2 o = vec2(hash21(c + ivec2(401, 17)), hash21(c + ivec2(29, 733)));
			vec2 r = vec2(float(x), float(y)) + o - qf;
			float height = 0.25 + 0.75 * hash21(c + ivec2(907, 311));
			float radius = 0.55 + 0.35 * hash21(c + ivec2(61, 1201));
			// Kegel mit leicht gewölbter Flanke: spitz oben, breit am Fuß.
			float cone = max(1.0 - length(r) / radius, 0.0);
			top = max(top, height * cone * (0.6 + 0.4 * cone));
		}
	}
	return top;
}

// Rückversatz eines Pfeilerblocks im Paket `layer`, −0,5 … 0,5; an den
// Klüften stetig auf null (die Kante bleibt scharf, springt aber nicht).
float block_at(vec2 xz, float layer) {
	vec4 b = geo_blocks(xz, GEO_PILLAR, layer);
	return (b.y - 0.5) * smoothstep(0.0, 0.14, b.x);
}

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = ivec2(pc.size.xy);
	if (p.x >= size.x || p.y >= size.y) {
		return;
	}
	float n = pc.size.z;
	vec2 uv = (vec2(p) + 0.5) / vec2(size);
	vec2 cell = uv * n - 0.5;
	vec2 xz = cell * pc.world.x;
	vec4 lic = textureLod(lic_tex, uv, 0.0);
	vec4 dir = textureLod(dir_tex, uv, 0.0);
	float s = length(dir.xy);
	float hs = textureLod(sim_height, uv, 0.0).r * pc.size.w;

	// Härte des Pakets an dieser Stelle, über die Paketgrenze stetig.
	float hard = geo_member_hardness(xz, hs);
	float m = geo_strata(xz, hs) * GEO_BED / GEO_MEMBER;
	float mi = floor(m);
	float mf = m - mi;
	const float RISE = 0.28;
	float t = smoothstep(1.0 - RISE, 1.0, mf);   // Übergang ins nächste Paket

	// Rinnen und Pfeiler.
	float c = (lic.r - pc.shape.x) * pc.shape.y;
	// Steile Flanken zwischen Pfeiler und Rinne (dort fällt der Schatten),
	// im Kern der Rinne ein V.
	float gully = smoothstep(-0.2, 0.6, c);            // 0 Pfeiler … 1 Rinne
	float core = smoothstep(0.5, 1.8, c);              // Kern der Rinne (V)
	float wall = smoothstep(pc.form.z, pc.form.w, s);
	float crest = smoothstep(pc.tower.y, pc.tower.z, dir.z);
	float recess = pc.form.x * mix(0.65, 1.3, hard) * (gully * 0.6 + core * 0.55);
	float couloir = -recess * min(s, pc.form.y) * wall * (1.0 - 0.8 * crest);

	// Bänder: im Paket gegen das Gefälle gezogen, über das oberste Viertel
	// stetig zur nächsten Stufe. Weiche Pakete (etwa jedes dritte) werden
	// zum Absatz, auf dem Schnee und Bewuchs liegen bleiben (Gefälle dort
	// das Gefälle der Wand mal 1 − Stufe), harte bleiben fast glatte Wand.
	float saw = mf < 1.0 - RISE ? mf - 0.5
	          : mix(0.5 - RISE, -0.5, smoothstep(0.0, 1.0, (mf - 1.0 + RISE) / RISE));
	float soft = mix(1.0 - geo_hash(vec2(mi, 41.0)), 1.0 - geo_hash(vec2(mi + 1.0, 41.0)), t);
	float band = -saw * GEO_MEMBER * pc.world.z * mix(0.12, 1.0, smoothstep(0.35, 0.6, soft)) * wall;
	// Blöcke: je Paket eigenes Kluftnetz, waagrecht versetzt.
	float blk = mix(block_at(xz, mi), block_at(xz, mi + 1.0), t);
	float blocks = -blk * pc.world.w * min(s, pc.form.y) * wall * (1.0 - 0.6 * gully);

	// Schuttkegel: unter einer Wand (Stromlinie hinauf steil), wo das
	// Gelände selbst keine Wand mehr ist.
	float foot = lic.g * lic.g * (1.0 - wall) * smoothstep(0.08, 0.35, s);
	float fan = smoothstep(-0.2, 1.2, c);
	float cone = pc.shape.z * foot * (0.35 + 0.65 * fan);

	// Felsköpfe auf Graten und Rücken, je steiler die Flanken, desto höher.
	float tower = 0.0;
	if (pc.tower.w > 0.0 && crest > 0.0) {
		float r = 2.0 / n;
		float steep = max(max(length(textureLod(dir_tex, uv + vec2(r, 0.0), 0.0).xy),
		                      length(textureLod(dir_tex, uv - vec2(r, 0.0), 0.0).xy)),
		                  max(length(textureLod(dir_tex, uv + vec2(0.0, r), 0.0).xy),
		                      length(textureLod(dir_tex, uv - vec2(0.0, r), 0.0).xy)));
		float alpine = smoothstep(0.35, 1.8, steep);
		tower = pc.shape.w * pc.tower.w * crest * alpine * mix(0.7, 1.2, hard)
		      * towers(xz, pc.tower.x);
	}
	float scree = clamp(foot * (0.3 + 0.7 * fan), 0.0, 1.0);
	imageStore(dst_form, p, vec4(couloir + band + blocks + cone + tower, scree, 0.0, 0.0) * pc.world.y);
}
