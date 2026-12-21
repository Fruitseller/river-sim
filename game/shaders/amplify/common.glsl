// Gemeinsame Bausteine der Gelände-Verfeinerung (#238). Wird von
// TerrainAmplifier.gd vor jeden Pass gesetzt (kein Godot-Import: der Ordner
// trägt `.gdignore`, die Shader werden zur Laufzeit übersetzt).
//
// Zustand je Texel in zwei Texturen:
//  - Höhe (RG32F): r Höhe in Welteinheiten (Sim-Höhe × Überhöhung), g die
//    Höhe einen Schritt davor. Aus g rechnet step.glsl die Abfluss-Anteile,
//    passend zur Normierung im Fluss-Feld (s. dort).
//  - Fluss (RGBA16F): r Abfluss DURCH das Texel (die Einzugsfläche oberhalb,
//    gezählt in Texeln der feinsten Stufe; ein Durchfluss, s. refine.glsl),
//    g Kehrwert der Abfluss-Normierung zu den Höhen in Höhe.g, b Sediment in
//    Transport, a Gefälle der Sim-Fläche an dieser Stelle (fest je Auftrag).
// Begleitfeld (RGBA16F): r abgetragen, g abgelagert, b Schutt (thermisch
// erhalten), a Härte-Rauschen aus der Position (0…1).

// Größter Abfluss, den das Halb-Float-Feld trägt.
const float STREAM_MAX = 60000.0;

const ivec2 NB[8] = ivec2[8](
	ivec2(0, 1), ivec2(1, 1), ivec2(1, 0), ivec2(1, -1),
	ivec2(0, -1), ivec2(-1, -1), ivec2(-1, 0), ivec2(-1, 1));
const float NB_DIST[8] = float[8](1.0, 1.41421356, 1.0, 1.41421356,
	1.0, 1.41421356, 1.0, 1.41421356);

// Ganzzahl-Hash (PCG): Rauschen NUR aus der Position, damit gleicher Eingang
// gleichen Ausgang gibt und Rinnen an ihrem Ort bleiben.
uint pcg(uint v) {
	uint s = v * 747796405u + 2891336453u;
	uint w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
	return (w >> 22u) ^ w;
}
float hash21(ivec2 p) {
	return float(pcg(uint(p.x) + pcg(uint(p.y)))) * (1.0 / 4294967295.0);
}
float vnoise(vec2 p) {
	ivec2 i = ivec2(floor(p));
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash21(i), hash21(i + ivec2(1, 0)), u.x),
	           mix(hash21(i + ivec2(0, 1)), hash21(i + ivec2(1, 1)), u.x), u.y);
}
// Härte 0…1 an einer Weltposition (Einheit: Sim-Zellen), Frequenzen und
// Gewichte je Oktave vom Aufrufer. Bricht die Symmetrie glatter Hänge an
// festen Orten, statt sie dem Takt-Rauschen der Sim zu überlassen: weiche
// Stellen tragen schneller ab, dort sammelt sich der Abfluss, und darunter
// wächst die Rinne.
//
// Große Klüfte (#341, Fels und Wände): `joint` x Sim-Zellweite in
// Welteinheiten, y Schwächung entlang der Klüfte (0 = aus). Entlang der
// Klüfte der gemeinsamen Gesteinsgeometrie ist das Gestein weich: der
// Abfluss sammelt sich dort, die Rinnen einer Wand folgen den Klüften in
// unregelmäßigem Abstand, statt als gleichmäßiger Kamm zu wachsen.
float hardness_at(vec2 cell, vec3 freq, vec3 weight, vec2 joint) {
	float h = vnoise(cell * freq.x + 17.3) * weight.x + vnoise(cell * freq.y + 4.1) * weight.y
	        + vnoise(cell * freq.z + 91.7) * weight.z;
	if (joint.y > 0.0) {
		vec4 b = geo_blocks(cell * joint.x, GEO_PILLAR, 0.0);
		h *= 1.0 - joint.y * (1.0 - smoothstep(0.0, 0.22, b.x));
	}
	return h;
}

// Catmull-Rom-Gewichte (interpolierend, C1).
vec4 cubic_weights(float t) {
	float t2 = t * t;
	float t3 = t2 * t;
	return vec4(-0.5 * t3 + t2 - 0.5 * t,
	             1.5 * t3 - 2.5 * t2 + 1.0,
	            -1.5 * t3 + 2.0 * t2 + 0.5 * t,
	             0.5 * t3 - 0.5 * t2);
}

// Weiche Schranke um die Sim-Höhe: `down` nach unten, `up` nach oben.
float soft_bound(float off, float down, float up) {
	return off < 0.0 ? -down * tanh(-off / down) : up * tanh(off / up);
}

// Ableitung der Catmull-Rom-Gewichte nach t.
vec4 cubic_slopes(float t) {
	float t2 = t * t;
	return vec4(-1.5 * t2 + 2.0 * t - 0.5,
	             4.5 * t2 - 5.0 * t,
	            -4.5 * t2 + 4.0 * t + 0.5,
	             1.5 * t2 - t);
}

// Abweichung in der Schranke, an Steilwänden überhöht. `bound`: x Schranke
// nach unten, y nach oben, z Stärke im sanften Gelände. `steep`: x Stärke an
// Steilwänden, yz Gefälle der Sim-Fläche, zwischen dem die Stärke anwächst.
// Ohne die Überhöhung bleibt eine Felswand in der Totalen glatt: der Abtrag
// formt dort Rinnen von wenigen Metern, die Wand selbst ist hunderte hoch.
float shaped(float raw, float sim_slope, vec4 bound, vec4 steep) {
	float gain = mix(bound.z, steep.x, smoothstep(steep.y, max(steep.z, steep.y + 1e-6), sim_slope));
	return soft_bound(raw * gain, bound.x, bound.y);
}

// Felsplatten (#341): Voronoi-Blöcke von ~2,2 Sim-Zellen (≈ 35 m), jeder mit
// eigener Höhe und Neigung, dazwischen Fugen. Gibt die Abweichung in
// Welteinheiten zurück (Mittel ≈ 0). Auf Steilhängen kräftig, auf Grashängen
// als flache Felsköpfe. Rauschen nur aus der Position: gleicher Eingang,
// gleicher Ausgang.
float crag(vec2 cell, float slope) {
	// Gebietsweise: manche Hänge glatter Rasen, andere felsdurchsetzt.
	float region = smoothstep(0.3, 0.7, vnoise(cell / 14.0 + 7.7));
	float amp = 0.012 * region + 0.11 * smoothstep(0.35, 1.4, slope) * mix(0.55, 1.0, region);
	vec2 q = cell / 2.2;
	ivec2 qi = ivec2(floor(q));
	vec2 qf = fract(q);
	float d1 = 9.0;
	float d2 = 9.0;
	float top = 0.0;
	for (int y = -1; y <= 1; y++) {
		for (int x = -1; x <= 1; x++) {
			ivec2 c = qi + ivec2(x, y);
			vec2 o = vec2(hash21(c + ivec2(1031, 77)), hash21(c + ivec2(57, 1113)));
			vec2 r = vec2(float(x), float(y)) + o - qf;
			float d = dot(r, r);
			if (d < d1) {
				d2 = d1;
				d1 = d;
				// Block: Grundhöhe plus Kippung über die Fläche.
				vec2 tilt = vec2(hash21(c + ivec2(9, 31)), hash21(c + ivec2(71, 5))) - 0.5;
				top = hash21(c + ivec2(313, 919)) + dot(r, tilt) * 1.2;
			} else if (d < d2) {
				d2 = d;
			}
		}
	}
	float edge = sqrt(d2) - sqrt(d1);
	float groove = 1.0 - smoothstep(0.0, 0.22, edge);
	// Zweite, feinere Klüftung (½ Maßstab) für gebrochene Kanten.
	float fine = vnoise(cell * 1.7 + 13.1) - 0.5;
	return amp * ((top - 0.5) * 1.0 - groove * 0.7 + fine * 0.35 + 0.2);
}

// Felsbänder an Wänden (#341): die Höhe wird je Band (Höhe `band`, gewellt)
// zur Bandmitte gezogen. Es entstehen flache Absätze und steile Stufen, statt
// dass die Wand als glatter Vorhang mit Runsen hängt. `onset`: Gefälle der
// Sim-Fläche, ab dem die Bänder einsetzen (voll bei 2,4).
float strata(vec2 cell, float slope, float h, float band, float onset) {
	float wall = smoothstep(onset, 2.4, slope);
	if (wall <= 0.0) {
		return 0.0;
	}
	float warp = (vnoise(cell * 0.35 + 3.3) - 0.5) * 0.35 + (vnoise(cell * 1.3 + 8.1) - 0.5) * 0.08;
	float saw = fract((h + warp) / band) - 0.5;
	return -saw * band * 0.95 * wall;
}

// Krümmung der Sim-Fläche (Welteinheiten): Höhe minus Mittel der vier
// Nachbarn im Abstand `reach` (UV). Positiv auf Graten und Rücken, negativ in
// Rinnen und Tälern. Bilinear gelesen, also stetig über die Zellgrenzen.
float sim_crest(sampler2D sim, vec2 uv, float reach, float hscale) {
	float c = textureLod(sim, uv, 0.0).r;
	float ring = textureLod(sim, uv + vec2(reach, 0.0), 0.0).r + textureLod(sim, uv - vec2(reach, 0.0), 0.0).r
	           + textureLod(sim, uv + vec2(0.0, reach), 0.0).r + textureLod(sim, uv - vec2(0.0, reach), 0.0).r;
	return (c - ring * 0.25) * hscale;
}

// Felsform der Verfeinerung (#341) an Sim-Zelle `cell` (Zellmaß), Gefälle der
// Sim-Fläche `slope` und feiner Höhe `h` (Welteinheiten). mean.glsl und
// bind.glsl addieren sie VOR Mittel und Schranke, beide mit denselben
// Eingängen: so geht sie ins Zellmittel ein und wird mit abgezogen.
// Stellwerte des Landschaftsentwurfs (`rock`, TerrainAmplifier.params):
// x Stärke von Platten und Bändern (`rock_gain`), y Gratschärfe, z Bandhöhe
// (Welteinheiten), w Gefälle, ab dem die Bänder einsetzen. `crest` ist die
// Krümmung der Sim-Fläche (sim_crest), nur für die Gratschärfe gelesen.
// Standard (1, 0, 0, –) ist Entwurf 1 (Bandhöhe 0 = 0,30 ab Gefälle 0,9).
// Gesteinsform an Wänden (#341, Fels und Wände): Schichtpakete der
// gemeinsamen Gesteinsgeometrie (rock_geology.gdshaderinc) als Wandstufen,
// geneigt und gefaltet statt nach der Höhe, dazu Pfeiler und Nischen
// zwischen den großen Klüften. `xz` Weltposition, `hs` Höhe der Sim-Fläche
// (Welteinheiten, bilinear: der Terrain-Shader rechnet dieselbe Koordinate
// aus derselben Fläche, Ton und Stufe liegen beieinander). `geo`: x Stärke
// (0 = Entwurf-1-Form), y Stärke der Stufen, z Rückversatz der Pfeiler
// (Welteinheiten), w Gefälle, ab dem die Wand beginnt.
float rock_geo_form(vec2 xz, float slope, float hs, vec4 geo) {
	float wall = smoothstep(geo.w, geo.w + 1.3, slope);
	if (wall <= 0.0) {
		return 0.0;
	}
	float s = geo_strata(xz, hs);
	float m = s * GEO_BED / GEO_MEMBER;
	float mi = floor(m);
	float mf = m - mi;
	float hard = geo_bed_hardness(floor(s));
	float hard_m = geo_hash(vec2(mi, 41.0));
	// Stufe: im Paket zur Mitte gezogen, harte Pakete schärfer. Oben ein
	// Absatz, darunter die Wand. Der Sprung zum nächsten Paket steigt über
	// das oberste Viertel stetig an: als harter Sägezahn lag er zwischen zwei
	// Texeln, und die Kanten der Türme zackten im Bild wie Treppen.
	const float RISE = 0.28;
	float saw = mf < 1.0 - RISE ? mf - 0.5
	          : mix(0.5 - RISE, -0.5, smoothstep(0.0, 1.0, (mf - 1.0 + RISE) / RISE));
	float step_ = -saw * GEO_MEMBER * geo.y * mix(0.35, 1.0, hard_m);
	// Pfeiler und Nischen: das Paket zerfällt entlang der Wand in Blöcke, die
	// verschieden weit zurückwittern; an den Klüften Kerben. Rückversatz
	// waagrecht, als Höhe an der Wand mal Gefälle (gedeckelt).
	vec4 pil = geo_blocks(xz, GEO_PILLAR, mi);
	float recess = geo.z * (0.45 * (1.0 - hard) + 0.9 * pil.y
	             + 0.3 * (1.0 - smoothstep(0.0, 0.2, pil.x)));
	return (step_ - recess * min(slope, 2.6)) * wall * geo.x;
}

// Härte des Schichtpakets an (xz, Höhe der Sim-Fläche `hs`), 0…1, über die
// Paketgrenze stetig (dieselbe Rampe wie die Stufe in rock_geo_form): als
// Sprung zöge sie entlang jeder Paketgrenze eine Kante durch die Felsform,
// die mit der Sim-Höhe wanderte (crag_form.glsl).
float geo_member_hardness(vec2 xz, float hs) {
	float m = geo_strata(xz, hs) * GEO_BED / GEO_MEMBER;
	float mi = floor(m);
	float t = smoothstep(0.72, 1.0, m - mi);
	return mix(geo_hash(vec2(mi, 41.0)), geo_hash(vec2(mi + 1.0, 41.0)), t);
}

// Abtrag der Verfeinerung an Wänden gedämpft (#341): sie legte dort einen
// gleichmäßigen Kamm aus Runsen über die Wand. `ero` Anteil an Wänden.
float wall_erosion(float fine, float hs, float slope, vec4 geo, float ero) {
	if (geo.x <= 0.0) {
		return fine;
	}
	return hs + (fine - hs) * mix(1.0, ero, smoothstep(geo.w, geo.w + 1.3, slope) * geo.x);
}

float rock_detail(vec2 cell, float slope, float h, vec4 rock, float crest, vec4 geo, vec2 xz, float hs) {
	// Mit Gesteinsform treten die Platten auf Wänden zurück: in der Aufsicht
	// gesetzt, zogen sie dort senkrechte Streifen.
	float c = crag(cell, slope) * rock.x * (1.0 - geo.x * smoothstep(geo.w, geo.w + 1.0, slope));
	if (geo.x > 0.0) {
		// Bänder nach der Höhe entfallen: die Gesteinsform trägt die Stufen.
		float d = c + rock_geo_form(xz, slope, hs, geo);
		if (rock.y > 0.0) {
			d += rock.y * smoothstep(0.5, 1.6, slope) * max(crest, 0.0);
		}
		return d;
	}
	// Bandhöhe 0 = Entwurf 1. Dessen Werte stehen dann als Literale im
	// Aufruf: der Compiler faltet sie wie vor den Stellwerten, und die Sägezahn-
	// Kanten der Bänder bleiben Texel für Texel, wo sie waren.
	float s = rock.z > 0.0 ? strata(cell, slope, h + c, rock.z, rock.w)
	                       : strata(cell, slope, h + c, 0.30, 0.9);
	float d = c + s * rock.x;
	if (rock.y > 0.0) {
		// Grate schärfen: konvexe Rücken im Gebirge heben, je steiler, desto
		// mehr. Das Zellmittel zieht die Flanken daneben entsprechend ab, aus
		// dem runden Rücken wird ein Grat (Arête).
		float steep = smoothstep(0.5, 1.6, slope);
		d += rock.y * steep * max(crest, 0.0);
	}
	return d;
}
