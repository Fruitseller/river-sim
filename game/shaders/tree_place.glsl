#[compute]
#version 450
// Platzierung der Einzelbäume (#236), jedes Bild auf der GPU. Schreibt nur
// die Bäume, die gerade stehen und im Bild (oder im Schattenbereich) liegen,
// in vier indirekte MultiMeshes (game/scripts/ForestTrees.gd):
//   conifer — Nadelbaum in voller Form, im Bild, näher als `lod_dist`
//   broad   — Laubbaum in voller Form, ebenso
//   far     — grobe Mischform, im Bild, weiter weg
//   shadow  — grobe Mischform, nur Schatten, näher als `shadow_range`
// Je Baum: Standort auf einem festen, verwackelten Gitter je Stufe; Höhe und
// Verschiebung wie das Gelände (terrain.gdshader, vertex()); Kartensymbol
// k(d) und Ausdünnung nach Rang; Waldmaske unter der ganzen Krone; Art nach
// Höhe und Bestands-Rauschen.
//
// Bestandsstruktur (#341): der Wald ist kein Teppich, der der Maske folgt.
// Grobes Rauschen schneidet Lichtungen, feines lichtet den Bestand und
// verwackelt den Rand; jeder Baum zieht eine Größenklasse (Gebüsch,
// Jungwuchs, Mittelschicht, Überhälter), deren Anteile ein Bestandsalter-
// Rauschen gruppiert. Außerhalb der Waldmaske stehen auf bewachsenem, nicht
// zu steilem Land lockere Einzelbäume, Gruppen und Büsche (Offenland), dicht
// am Waldrand als Vorwald; nie auf Schutzmaske (Wasser, Bänder, Seen samt
// Saum), Fels, Schnee, Sand oder Rohboden. Was hier nicht steht, rechnet nichts: die CPU
// schreibt keinen Transform, sie startet nur diesen Pass.
//
// Hangwald (#341, Entwurf `kueste`, `cloak` > 0): ein Entwurf kann den Wald
// über die Waldmaske hinaus an die Hänge legen, bis an Grate und Schneegrenze
// (Regenwald-Gebirge: der Wald hängt an jeder Flanke, die ihn trägt). Er folgt
// der Steigung statt den Materialgewichten: flacher Talboden bleibt Wiese,
// Wände über `cloak_slope` bleiben Fels, dazwischen reißen Rutschbahnen
// (grobes Rauschen, an steilen Flanken breiter) den Bestand auf. Schutzmaske,
// Schnee, Sand und Rohboden gelten weiter.
//
// Ein Durchlauf je Stufe (push constant `level` ≥ 0) über das Fenster der
// Stufe um die Kamera; danach EIN Faden mit `level` < 0, der die Zähler in
// die Kommando-Puffer der MultiMeshes schreibt (gedeckelt auf die Kapazität).

layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(set = 0, binding = 0) uniform sampler2D height_tex;
layout(set = 0, binding = 1) uniform sampler2D height_prev_tex;
layout(set = 0, binding = 2) uniform sampler2D forest_tex;
layout(set = 0, binding = 3) uniform sampler2D forest_prev_tex;
layout(set = 0, binding = 4) uniform sampler2D relief_tex;
layout(set = 0, binding = 5) uniform sampler2D relief_prev_tex;
layout(set = 0, binding = 6, std430) restrict writeonly buffer ConBuf { vec4 v[]; } con_buf;
layout(set = 0, binding = 7, std430) restrict writeonly buffer BroadBuf { vec4 v[]; } broad_buf;
layout(set = 0, binding = 8, std430) restrict writeonly buffer FarBuf { vec4 v[]; } far_buf;
layout(set = 0, binding = 9, std430) restrict writeonly buffer ShadowBuf { vec4 v[]; } shadow_buf;
layout(set = 0, binding = 10, std430) restrict buffer Counts { uint n[4]; } counts;
layout(set = 0, binding = 11, std430) restrict buffer ConCmd { uint c[5]; } con_cmd;
layout(set = 0, binding = 12, std430) restrict buffer BroadCmd { uint c[5]; } broad_cmd;
layout(set = 0, binding = 13, std430) restrict buffer FarCmd { uint c[5]; } far_cmd;
layout(set = 0, binding = 14, std430) restrict buffer ShadowCmd { uint c[5]; } shadow_cmd;
// Offenland (#341): Materialgewichte (R Vegetation, G Fels, B Schnee/Eis) samt
// Vorgänger, Schutzmaske (binär, Wasser + Bänder + Saum), Makrofarbe (A Sand)
// und Bodenbedeckung (R Schutthalde, B Rohboden). Bindungen 16 … 20.
layout(set = 0, binding = 16) uniform sampler2D surface_tex;
layout(set = 0, binding = 17) uniform sampler2D surface_prev_tex;
layout(set = 0, binding = 18) uniform sampler2D protect_tex;
layout(set = 0, binding = 19) uniform sampler2D color_tex;
layout(set = 0, binding = 20) uniform sampler2D cover_tex;
// Skalare Felder in Byte-Reihenfolge (std140: je 4 Byte, `planes` ab Byte
// 144). ForestTrees.gd baut den Block über PARAMS in derselben Reihenfolge,
// Wächter: SimCoreTests/TreePlaceParamsTests.swift (#265).
layout(set = 0, binding = 15, std140) uniform Params {
	float eye_x;
	float eye_y;
	float eye_z;
	float hscale;
	float height_blend;
	float overlay_blend;
	float bake_blend;
	float relief_on;          // 1/0
	float relief_height_code;
	float relief_geometry_age;
	float sim_year;
	float world_size;
	float grid_n;
	float conifer_lo;
	float conifer_hi;
	float sea_level;
	float k_near;
	float d_near;
	float k_exp;
	float k_max;
	float thin_exp;
	float tree_height;
	float crown_reach;
	float mask_lo;
	float mask_spread;
	float lod_dist;
	float shadow_range;
	float shadow_margin;
	float cap_conifer;        // Instanzen je MultiMesh
	float cap_broad;
	float cap_far;
	float cap_shadow;
	float open_density;       // Offenland: Dichte in Gruppen (Anteil der Plätze)
	float clear_cut;          // Lichtungs-Rauschen darunter: kein Wald
	float shrub_share;        // Grundanteil Gebüsch im Bestand
	float fray;               // Randverwackelung der Waldmaske
	// Stellwerte der Landschaftsentwürfe (#341, scripts/LookPreset.gd); die
	// Standardwerte in ForestTrees.gd lassen jede Formel unten unverändert.
	float cloak;              // Hangwald außerhalb der Waldmaske (0 = keiner)
	float cloak_slope;        // Steigung, ab der auch der Hangwald endet (Wand)
	float canopy_close;       // 0 … 1: schließt lichte Stellen, weniger Gebüsch
	float tree_scale;         // Baumhöhe ×
	float gold_share;         // Gold-Akzente ×
	float leaf_tone;          // Helligkeit des Laubs ×
	float leaf_cool;          // 0 … 1: Laub zum kühlen, dunklen Immergrün
	float stunt;              // Krummholz: Bäume schrumpfen zur Baumgrenze hin
	float cloak_flat;         // Auwald: Anteil des Hangwalds auf flachem Land
	float wood;               // 1/0: Experiment „Wald" (RS_EXPERIMENT=1, s. unten)
	float pad1;
	float pad2;
	vec4 planes[6]; // Frustum, Normale nach außen: xyz·p − w > 0 heißt außen
} p;

layout(push_constant, std430) uniform Level {
	ivec2 origin;  // erste Gitterzelle des Fensters
	ivec2 size;    // Fenstergröße in Zellen
	float spacing;
	float rank_lo;
	float rank_hi;
	int level;     // < 0: Zähler abschließen
} lv;

vec2 world_uv(vec2 xz) {
	float n = max(p.grid_n, 2.0);
	return ((xz / p.world_size + 0.5) * (n - 1.0) + 0.5) / n;
}

float height_at(vec2 uv) {
	float h = textureLod(height_tex, uv, 0.0).r;
	return p.height_blend < 1.0 ? mix(textureLod(height_prev_tex, uv, 0.0).r, h, p.height_blend) : h;
}

float forest_at(vec2 uv) {
	float f = textureLod(forest_tex, uv, 0.0).r;
	return p.overlay_blend < 1.0 ? mix(textureLod(forest_prev_tex, uv, 0.0).r, f, p.overlay_blend) : f;
}

// Wie terrain.gdshader `relief_lift`.
float relief_lift(vec2 uv) {
	if (p.relief_on < 0.5) {
		return 0.0;
	}
	vec4 cur = textureLod(relief_tex, uv, 0.0);
	if (p.bake_blend < 1.0) {
		cur = mix(textureLod(relief_prev_tex, uv, 0.0), cur, p.bake_blend);
	}
	return (cur.r - 0.5) / max(p.relief_height_code, 1e-6) * smoothstep(0.0, p.relief_geometry_age, p.sim_year);
}

// pcg3d (Jarzynski & Olano 2020), vier Werte 0 … 1.
vec4 hash4(ivec2 c, uint salt) {
	uvec3 v = uvec3(uvec2(c + ivec2(65536)), salt);
	v = v * 1664525u + 1013904223u;
	v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
	v ^= v >> 16u;
	v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
	uint w = v.x ^ v.y ^ v.z;
	return vec4(vec3(v), float(w)) / 4294967295.0;
}

// Wertrauschen wie im Terrain-Shader (`vnoise`), für Bestände; die Körper
// hält MaterialTests.testTreePlacementUsesTheTerrainValueNoise gleich (#264).
float vhash(vec2 c) {
	const vec2 k = vec2(0.3183099, 0.3678794);
	vec2 x = fract(c * k) * 17.0 + k.yx;
	return fract(16.0 * k.x * fract(x.x * x.y * (x.x + x.y))) * 2.0 - 1.0;
}

float vnoise(vec2 q) {
	vec2 i = floor(q);
	vec2 f = fract(q);
	vec2 u = f * f * (3.0 - 2.0 * f);
	float a = vhash(i);
	float b = vhash(i + vec2(1.0, 0.0));
	float c = vhash(i + vec2(0.0, 1.0));
	float d = vhash(i + vec2(1.0, 1.0));
	return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 0.5 + 0.5;
}

// Zwei Oktaven (Bestandsstruktur), 0 … 1, Mittel ≈ 0,5.
float fbm2(vec2 q) {
	return vnoise(q) * 0.62 + vnoise(q * 2.07 + vec2(5.3, 1.7)) * 0.38;
}

// Hangwald (#341): Streifenrauschen quer (`across`) und entlang (`along`) der
// Falllinie `dir`. Auf 16 feste Richtungen gerastet und zwischen den zwei
// nächsten überblendet: mit der stetig drehenden Richtung selbst zerfiele
// das Muster. Gleich in tree_place.glsl (Bäume) und terrain.gdshader
// (Unterwuchs darunter); wer eine Seite ändert, zieht die andere mit.
float cloak_stripes(vec2 q, vec2 dir, float across, float along) {
	float t = atan(dir.y, dir.x) / 0.3926991 + 16.0;
	float i0 = floor(t);
	float a0 = i0 * 0.3926991;
	float a1 = a0 + 0.3926991;
	vec2 d0 = vec2(cos(a0), sin(a0));
	vec2 d1 = vec2(cos(a1), sin(a1));
	float n0 = vnoise(vec2(dot(q, vec2(-d0.y, d0.x)) * across, dot(q, d0) * along) + vec2(9.1, 3.3));
	float n1 = vnoise(vec2(dot(q, vec2(-d1.y, d1.x)) * across, dot(q, d1) * along) + vec2(9.1, 3.3));
	return mix(n0, n1, smoothstep(0.25, 0.75, t - i0));
}

// Bestand am Hang, 0 … 1: ab leichter Neigung (der Talboden bleibt Wiese) bis
// zur Wand `wall`. Rutschungen (~200 m und ~600 m) reißen ihn auf, an steilen
// Flanken Lawinenbahnen entlang der Falllinie.
float cloak_stand(vec2 q, vec2 dir, float slope, float gap, float wall) {
	float steep = smoothstep(0.6, wall, slope);
	float slip = fbm2(q * 0.50 + vec2(47.0, 13.0)) * 0.5 + vnoise(q * 0.17 + vec2(3.0, 29.0)) * 0.3 + gap * 0.2;
	float tex = mix(slip, cloak_stripes(q, dir, 1.1, 0.16) * 0.65 + slip * 0.35, smoothstep(0.5, 1.1, slope));
	return smoothstep(0.16, 0.38, slope) * (1.0 - smoothstep(wall * 0.8, wall, slope))
		* smoothstep(mix(0.24, 0.44, steep), mix(0.36, 0.56, steep), tex);
}

// Wandbewuchs, 0 … 1: Gebüsch auf Bändern quer zur Falllinie, in der Wand
// oberhalb von `wall`.
float cloak_ledge(vec2 q, vec2 dir, float slope, float wall) {
	return smoothstep(wall * 0.8, wall, slope) * (1.0 - smoothstep(wall * 1.35, wall * 1.8, slope))
		* smoothstep(0.50, 0.64, cloak_stripes(q, dir, 0.35, 2.4));
}

// Auwald, 0 … 1: auf flachem Land schließt der Wald bis auf große Lichtungen
// (~400 m, auf der Talboden-Wiese `valley`, Bodenbedeckung A, etwas mehr) und
// lichte Stellen (`gap`).
float cloak_flat(vec2 q, float slope, float gap, float valley) {
	float open = fbm2(q * 0.22 + vec2(61.0, 7.0)) - 0.06 * clamp(valley, 0.0, 1.0);
	return (1.0 - smoothstep(0.16, 0.38, slope)) * smoothstep(0.33, 0.43, open)
		* mix(0.55, 1.0, smoothstep(0.36, 0.50, gap));
}

vec4 surface_at(vec2 uv) {
	vec4 s = textureLod(surface_tex, uv, 0.0);
	return p.overlay_blend < 1.0 ? mix(textureLod(surface_prev_tex, uv, 0.0), s, p.overlay_blend) : s;
}

// Kugel gegen das Frustum, `grow` weitet es (Schattenwerfer außerhalb).
bool in_frustum(vec3 c, float r, float grow) {
	for (int i = 0; i < 6; i++) {
		if (dot(p.planes[i].xyz, c) - p.planes[i].w > r + grow) {
			return false;
		}
	}
	return true;
}

// Instanz: 3×4-Transform zeilenweise (Godots MultiMesh-Format), dann
// INSTANCE_CUSTOM (Nadelbaum-Anteil, Laubfarbe).
void write_con(uint i, vec4 r0, vec4 r1, vec4 r2, vec4 cu) {
	con_buf.v[i * 4u] = r0; con_buf.v[i * 4u + 1u] = r1;
	con_buf.v[i * 4u + 2u] = r2; con_buf.v[i * 4u + 3u] = cu;
}
void write_broad(uint i, vec4 r0, vec4 r1, vec4 r2, vec4 cu) {
	broad_buf.v[i * 4u] = r0; broad_buf.v[i * 4u + 1u] = r1;
	broad_buf.v[i * 4u + 2u] = r2; broad_buf.v[i * 4u + 3u] = cu;
}
void write_far(uint i, vec4 r0, vec4 r1, vec4 r2, vec4 cu) {
	far_buf.v[i * 4u] = r0; far_buf.v[i * 4u + 1u] = r1;
	far_buf.v[i * 4u + 2u] = r2; far_buf.v[i * 4u + 3u] = cu;
}
void write_shadow(uint i, vec4 r0, vec4 r1, vec4 r2, vec4 cu) {
	shadow_buf.v[i * 4u] = r0; shadow_buf.v[i * 4u + 1u] = r1;
	shadow_buf.v[i * 4u + 2u] = r2; shadow_buf.v[i * 4u + 3u] = cu;
}

void main() {
	if (lv.level < 0) {
		if (gl_LocalInvocationIndex != 0u) {
			return;
		}
		con_cmd.c[1] = min(counts.n[0], uint(p.cap_conifer));
		broad_cmd.c[1] = min(counts.n[1], uint(p.cap_broad));
		far_cmd.c[1] = min(counts.n[2], uint(p.cap_far));
		shadow_cmd.c[1] = min(counts.n[3], uint(p.cap_shadow));
		return;
	}
	ivec2 cell = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(cell, lv.size))) {
		return;
	}
	ivec2 g = lv.origin + cell;
	uint salt = uint(lv.level) * 7919u + 236u;
	vec4 r = hash4(g, salt);
	float world = p.world_size;
	vec2 xz = (vec2(g) + 0.15 + r.xy * 0.7) * lv.spacing - world * 0.5;
	vec2 uv = world_uv(xz);
	if (any(lessThanEqual(uv, vec2(0.0))) || any(greaterThanEqual(uv, vec2(1.0)))) {
		return;
	}
	// Billige Abbrüche zuerst: Rang (eine Höhe), dann Bestand bzw. Offenland.
	float hraw = height_at(uv);
	if (hraw <= p.sea_level) {
		return;
	}
	vec3 base = vec3(xz.x, hraw * p.hscale, xz.y);
	float d = max(distance(vec3(p.eye_x, p.eye_y, p.eye_z), base), 1e-3);
	float k = clamp(p.k_near * pow(d / p.d_near, p.k_exp), 1.0, p.k_max);
	vec2 swp = xz + world * 0.5;
	vec4 r2 = hash4(g, salt + 1u);
	vec4 r3 = hash4(g, salt + 2u);
	// Nadelbaum-Anteil wie im Kronendach (`canopy()`), mit mehr Nadelbäumen
	// (Vorbild f, e): Höhe plus zwei Bestands-Rauschskalen.
	float stand = vnoise(swp * 0.55 + vec2(3.7, 11.3));
	float region = vnoise(swp * 0.13 + vec2(19.1, 5.4));
	float alt = clamp((hraw - p.conifer_lo) / max(p.conifer_hi - p.conifer_lo, 1e-6), 0.0, 1.0);
	float share = clamp(alt * 0.9 + (region - 0.5) * 1.4 + (stand - 0.5) * 0.6 + 0.3, 0.05, 0.95);
	// Experiment „Wald": Nadelbäume in Gruppen (~40 m) statt einzeln
	// gestreut. Das Rauschen verschiebt den Zufall nur symmetrisch, der Anteil
	// bleibt also; einzelne Nadelbäume im Laubwald bleiben.
	float c_pick = p.wood > 0.5 ? r2.y + (vnoise(swp * 2.4 + vec2(5.1, 8.7)) - 0.5) * 0.9 : r2.y;
	float con = 1.0 - smoothstep(share - 0.04, share + 0.04, c_pick);
	// Schlanke Nadelbäume decken je Baum nur gut ein Drittel der Fläche eines
	// Laubbaums: sie stehen dichter (halber Rang, bleiben also bis zum
	// doppelten Kartensymbol-Ausdünnungsgrad), sonst verlöre der Nadelwald an
	// den Hängen seine Masse.
	float rank = mix(lv.rank_lo, lv.rank_hi, r.z) * mix(1.0, 0.5, con);
	float vis = 1.0 - smoothstep(0.7, 1.0, rank * pow(k, p.thin_exp));
	if (vis <= 0.0) {
		return;
	}

	// Bestandsstruktur: Lichtungen (~250 m), lichte Stellen und Randbuchten
	// (~90 m). Die Waldmaske wird am Rand verwackelt; die Dichte sinkt in
	// Lichtungen auf 0 und an lichten Stellen auf ein Fünftel, im
	// geschlossenen Kern (volle Maske) bleibt der Bestand dicht.
	float clear = fbm2(swp * 0.40 + vec2(31.7, 4.1));
	float gap = fbm2(swp * 1.1 + vec2(7.3, 23.9));
	float f = forest_at(uv);
	float fe = f + (gap - 0.5) * p.fray;
	// Unter der Symbolgröße (Übersicht) liest sich die feine Struktur nur
	// als Ausdünnung: dort trägt der Bestand nur noch die großen Lichtungen.
	float far = smoothstep(2.2, 4.5, k);
	float core = max(max(smoothstep(0.50, 0.85, f), far), p.canopy_close);
	float thin = mix(0.20, 1.0, smoothstep(0.42, 0.54, gap));
	if (p.wood > 0.5) {
		// Experiment „Wald": Horste statt Teppich. Wo die Waldmaske nur
		// mittel trägt, öffnen sich Wiesen (~40 m) ganz, dazwischen schließt
		// der Bestand; der volle Wald bleibt geschlossen. Gleich im Waldboden
		// (terrain.gdshader, `tree_wood`).
		core = max(max(smoothstep(0.65, 0.95, f), far), p.canopy_close);
		thin = smoothstep(0.45, 0.52, gap);
	}
	float dens = smoothstep(0.20, 0.50, fe)
		* smoothstep(p.clear_cut, p.clear_cut + 0.07, clear)
		* mix(thin, 1.0, core);
	// Weich: der Baum wächst ein, während die Dichte seine Schwelle passiert
	// (Zeitraffer), statt aufzuspringen.
	float grow = smoothstep(r.w, r.w + 0.10, dens);
	bool open_land = grow <= 0.01;
	// Nah am Bestand (Maske im Umkreis ~40 m): Vorwald und Gebüschgürtel.
	float near_forest = 0.0;
	// Dichte des Hangwalds an diesem Platz (0 ohne `cloak`), Anteil Wandbewuchs.
	float cloak_d = 0.0;
	float on_wall = 0.0;
	// Höhe über der Nadelwald-Obergrenze, in Bandbreiten (Krummholz, Hangwald).
	float above = (hraw - p.conifer_hi) / max(p.conifer_hi - p.conifer_lo, 1e-6);
	if (open_land) {
		// Offenland: bewachsen, kein Fels, Schnee, Sand oder Rohboden.
		vec4 su = surface_at(uv);
		float no_snow = 1.0 - smoothstep(0.04, 0.18, su.b);
		// Wiesen tragen gemessen 0,15 … 0,25 Vegetationsgewicht, Bergflanken
		// 0,08 … 0,15, Fels darunter (Seed 1337, Jahr 20.000).
		float soil = smoothstep(0.09, 0.22, su.r) * (1.0 - smoothstep(0.12, 0.30, su.g));
		float veg = soil * no_snow;
		// Der Hangwald fragt nicht nach Vegetations- oder Felsgewicht.
		float cloak_veg = p.cloak * no_snow;
		if (veg <= 0.0 && cloak_veg <= 0.0) {
			return;
		}
		float sand = textureLod(color_tex, uv, 0.0).a;
		vec4 cov = textureLod(cover_tex, uv, 0.0);
		float no_sand = 1.0 - smoothstep(0.05, 0.2, sand);
		float no_raw = 1.0 - smoothstep(0.1, 0.35, cov.b);
		veg *= no_sand * (1.0 - smoothstep(0.1, 0.35, cov.r)) * no_raw;
		// Auf Schutthalden steht der Hangwald nur schütter.
		cloak_veg *= no_sand * no_raw * mix(1.0, 0.25, smoothstep(0.1, 0.5, cov.r));
		// Steigung über ±1 Zelle, Welt-Einheiten: an Steilhängen kein Bewuchs.
		float t = 1.0 / max(p.grid_n, 2.0);
		float cs = world / max(p.grid_n - 1.0, 1.0);
		vec2 dh = vec2(height_at(uv + vec2(t, 0.0)) - height_at(uv - vec2(t, 0.0)),
			height_at(uv + vec2(0.0, t)) - height_at(uv - vec2(0.0, t)));
		float slope = length(dh) * p.hscale / (2.0 * cs);
		veg *= 1.0 - smoothstep(0.55, 1.0, slope);
		if (cloak_veg > 0.0) {
			vec2 dir = dh / max(length(dh), 1e-9);
			// Der Auwald steht nur auf bewachsenem Boden, der Hangwald überall.
			float st = max(cloak_stand(swp, dir, slope, gap, p.cloak_slope),
				p.cloak_flat * smoothstep(0.05, 0.12, su.r) * (1.0 - smoothstep(0.12, 0.30, su.g))
					* cloak_flat(swp, slope, gap, cov.a));
			float le = cloak_ledge(swp, dir, slope, p.cloak_slope) * 0.8;
			cloak_d = cloak_veg * max(st, le);
			on_wall = le > st ? 1.0 : 0.0;
		}
		if (veg <= 0.0 && cloak_d <= 0.0) {
			return;
		}
		float o = 0.40 / world;
		near_forest = clamp((forest_at(uv + vec2(o, 0.0)) + forest_at(uv - vec2(o, 0.0))
			+ forest_at(uv + vec2(0.0, o)) + forest_at(uv - vec2(0.0, o))) * 0.5, 0.0, 1.0);
		// Gruppen (~60 m) plus seltene Einzelbäume überall; am Waldrand dichter.
		// Einzelbäume treten mit dem Kartensymbol zurück: vergrößert lesen sie
		// sich in der Übersicht als Rauschen statt als Bestand.
		float grp = fbm2(swp * 1.6 + vec2(13.1, 2.9));
		float singles = 0.14 * mix(1.0, 0.3, smoothstep(1.6, 4.0, k));
		float openp = p.open_density * (singles + 0.86 * smoothstep(0.52, 0.64, grp)) * mix(1.0, 0.5, far)
			+ near_forest * 0.35 * smoothstep(0.35, 0.6, gap);
		openp = max(openp * veg, cloak_d);
		grow = smoothstep(r3.w, r3.w + 0.04, openp);
		if (grow <= 0.01) {
			return;
		}
	}

	// Größenklasse, gruppiert über das Bestandsalter (~120 m): junge Bestände
	// mit viel Gebüsch und Jungwuchs, alte mit Überhältern. Im Offenland und
	// am lichten Rand überwiegt Gebüsch.
	float age = fbm2(swp * 0.85 + vec2(2.2, 17.7));
	float edge = 1.0 - smoothstep(0.35, 0.9, open_land ? cloak_d : dens);
	// In der Übersicht (großes Kartensymbol) trägt Gebüsch nur Punkte bei und
	// lichtet den Bestand: dort werden aus Büschen Bäume.
	float p_shrub = clamp(p.shrub_share + (0.5 - age) * 0.5 + edge * 0.30, 0.05, 0.75)
		* mix(1.0, 0.35, smoothstep(1.8, 4.5, k)) * (1.0 - 0.6 * p.canopy_close);
	float p_stand_over = mix(0.03, 0.26, smoothstep(0.35, 0.7, age)) * (1.0 - edge * 0.6)
		+ 0.10 * p.canopy_close;
	float p_over = open_land ? mix(0.05, p_stand_over, cloak_d) : p_stand_over;
	float u = r3.x;
	float shrub = 0.0;
	float hm;   // Höhe relativ zum Baum
	float wm;   // Breite relativ zur Höhe
	// In der Wand nur Gebüsch und Kümmerwuchs.
	p_shrub = mix(p_shrub, 0.7, on_wall);
	if (u < p_shrub) {
		shrub = 1.0;
		hm = mix(0.20, 0.45, r3.y);
		wm = mix(1.35, 1.9, r3.z);
	} else if (u > 1.0 - p_over) {
		hm = mix(1.30, 1.70, r3.y);
		wm = mix(0.80, 1.05, r3.z);
	} else {
		hm = mix(0.62, 1.10, r3.y) * mix(0.85, 1.12, age);
		wm = mix(0.85, 1.15, r3.z);
		if (p.wood > 0.5) {
			// Experiment „Wald": Höhe und Kronenbreite streuen unabhängig.
			hm = mix(0.50, 1.18, r3.y * r3.y * (3.0 - 2.0 * r3.y)) * mix(0.85, 1.12, age);
			wm = mix(0.78, 1.32, fract(r3.z * 7.13));
		}
	}

	hm *= mix(1.0, 0.55, on_wall);
	// Gebüsch ist Laub.
	con *= 1.0 - shrub;

	// Farbe: Laub mittleres Grün mit Streuung je Baum, Nadel dunkel blaugrün,
	// Gebüsch olivgrün. Gold-Akzente (~7 % des Laubs) gruppiert.
	float gold_n = vnoise(swp * 1.3 + vec2(41.0, 9.0));
	float gold = step(r2.z, (0.02 + 0.18 * smoothstep(0.64, 0.80, gold_n)) * p.gold_share) * (1.0 - con)
		* (1.0 - shrub * 0.6);
	float lime = smoothstep(0.55, 0.85, stand) * (1.0 - share);
	vec3 decid = mix(vec3(0.052, 0.112, 0.026), vec3(0.085, 0.135, 0.028), lime);
	decid = mix(decid, vec3(0.030, 0.062, 0.026), r2.w * 0.6);
	// Immergrüner Regenwald: kühles, dunkles Grün statt Sommerlaub.
	// Bestände wechseln zwischen dunklem Altholz und hellerem Farngrün.
	vec3 ever = mix(vec3(0.020, 0.052, 0.027), vec3(0.050, 0.096, 0.032), smoothstep(0.35, 0.75, stand));
	decid = mix(decid, ever * mix(0.85, 1.15, r2.x), p.leaf_cool);
	vec3 golden = mix(vec3(0.200, 0.175, 0.030), vec3(0.150, 0.160, 0.036), r2.x);
	if (p.wood > 0.5) {
		// Experiment „Wald": Gold seltener und nur als Stich ins Laub statt
		// als gelber Ball; dafür streut der Ton je Baum zwischen Gelb- und
		// Blaugrün.
		gold *= 0.8;
		golden = mix(decid, golden, 0.75);
		decid = mix(decid, vec3(0.036, 0.088, 0.046), fract(r2.w * 3.71) * 0.55 * (1.0 - lime));
	}
	decid = mix(decid, golden, gold);
	vec3 bush = mix(vec3(0.036, 0.060, 0.018), vec3(0.050, 0.070, 0.020), r2.w);
	decid = mix(decid, bush, shrub * (1.0 - gold));
	vec3 conif = mix(vec3(0.012, 0.034, 0.030), vec3(0.020, 0.046, 0.032), r2.x);
	vec3 tint = mix(decid, conif, con) * mix(0.8, 1.2, fract(r2.w * 7.31)) * p.leaf_tone;
	if (p.wood > 0.5) {
		// Experiment „Wald": jede Krone hebt sich im Ton von der Nachbarin ab.
		tint *= mix(0.88, 1.14, fract(r2.w * 13.7));
	}

	float size = vis * grow;
	// Volle Größe; `size` skaliert erst nach der Prüfung unter der Krone.
	// Krummholz: über der Nadelwald-Obergrenze schrumpfen die Bäume.
	float h = p.tree_height * k * hm * mix(1.0, 1.32, con) * p.tree_scale
		* (1.0 - p.stunt * smoothstep(0.0, 1.0, above));
	// Nadelbäume schlank (Breite ~0,28 der Höhe mit dem Mesh). In der
	// Übersicht alle Kronen breiter: dort zählt die Deckung, nicht der Umriss.
	float w = h * mix(wm, mix(0.50, 0.66, r3.z), con) * mix(1.0, 1.3, far);

	// Krone über sicherem Grund: im Bestand die Waldmaske unter der Krone
	// (Mitte, acht Punkte am Rand, vier auf halbem Weg; die halben fangen
	// schmale Flüsse und Wände), im Offenland die Schutzmaske.
	// Wie vor #341 nur der innere Teil der Krone (crown_reach / tree_height).
	float reach = w * size * (p.crown_reach / max(p.tree_height, 1e-6)) / world;
	const vec2 dirs[8] = vec2[8](vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0),
		vec2(0.7071, 0.7071), vec2(-0.7071, 0.7071), vec2(0.7071, -0.7071), vec2(-0.7071, -0.7071));
	if (!open_land) {
		float fm = f;
		for (int i = 0; i < 8; i++) {
			fm = min(fm, forest_at(uv + dirs[i] * reach));
		}
		for (int i = 0; i < 4; i++) {
			fm = min(fm, forest_at(uv + dirs[i] * reach * 0.5));
		}
		size *= smoothstep(0.05, 0.14, fm);
	} else {
		float pm = textureLod(protect_tex, uv, 0.0).r;
		for (int i = 0; i < 8; i++) {
			pm = max(pm, textureLod(protect_tex, uv + dirs[i] * (reach + 0.5 / max(p.grid_n, 2.0)), 0.0).r);
		}
		size *= 1.0 - smoothstep(0.0, 0.02, pm);
		size *= smoothstep(p.sea_level + 0.012, p.sea_level + 0.03, hraw);
	}
	if (size <= 0.01) {
		return;
	}
	if (p.wood > 0.5 && !open_land) {
		// Experiment „Wald": im dichten Bestand breitere Laubkronen, sie
		// greifen ineinander (Kronendach statt Einzelkugeln).
		w *= mix(1.0, mix(1.06, 1.03, con), smoothstep(0.45, 0.9, dens));
	}
	h *= size;
	w *= size;
	base.y += relief_lift(uv);

	float a = r2.z * 6.2831853;
	float ca = cos(a);
	float sa = sin(a);
	vec4 row0 = vec4(ca * w, 0.0, -sa * w, base.x);
	vec4 row1 = vec4(0.0, h, 0.0, base.y);
	vec4 row2 = vec4(sa * w, 0.0, ca * w, base.z);
	// x: Nadelbaum-Anteil, +2 für Gebüsch (tree.gdshader trennt beides).
	vec4 cu = vec4(con + 2.0 * shrub, tint);

	vec3 centre = base + vec3(0.0, h * 0.5, 0.0);
	float radius = max(h, w) * 0.7;
	if (in_frustum(centre, radius, 0.0)) {
		// Nah die eigene Form je Art (die Mischform nur für Grob und
		// Schatten); der Formwechsel je Baum gestreut, keine Kante im Bild.
		if (d < p.lod_dist * mix(0.85, 1.15, fract(r.z * 13.0))) {
			if (con >= 0.5) {
				uint i = atomicAdd(counts.n[0], 1u);
				if (i < uint(p.cap_conifer)) {
					write_con(i, row0, row1, row2, cu);
				}
			} else {
				uint i = atomicAdd(counts.n[1], 1u);
				if (i < uint(p.cap_broad)) {
					write_broad(i, row0, row1, row2, cu);
				}
			}
		} else {
			uint i = atomicAdd(counts.n[2], 1u);
			if (i < uint(p.cap_far)) {
				write_far(i, row0, row1, row2, cu);
			}
		}
	}
	if (d < p.shadow_range && in_frustum(centre, radius, p.shadow_margin)) {
		uint i = atomicAdd(counts.n[3], 1u);
		if (i < uint(p.cap_shadow)) {
			write_shadow(i, row0, row1, row2, cu);
		}
	}
}
