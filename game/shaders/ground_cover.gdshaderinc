// „Wiese und Boden" (#341, Standard, `RS_GROUND=0` aus): Boden außerhalb
// des Waldes als Flickenteppich statt einer gleichmäßigen Grünfläche.
//
// Nur im Build mit `#define GROUND_V2` (Main.gd stellt es mit
// RenderingDevice vor die Quelle von terrain.gdshader, außer bei
// `RS_GROUND=0`); ohne die Definition kompiliert davon nichts, der Shader
// bleibt Zeichen für Zeichen die Wiese davor (kein zusätzlicher
// Registerdruck in Compatibility und headless).
//
// Was es rechnet, in Weltkoordinaten (1 Einheit ≈ 100 m), je Pixel:
//  - Bestände: eine Feuchtezahl aus Abfluss, Mulde/Rücken, Sonnenlage,
//    Neigung und Talboden, dazu die Flecken der Rauschkarte (~150 m, ~45 m,
//    ~14 m) und fein das Korn des Wiesen-Scans. Schwellen darauf ergeben
//    scharf begrenzte Bestände: Trockenrasen, Fettwiese (drei Spielarten),
//    Feuchtwiese, Ried; im oberen Vegetationsband alpiner Rasen und
//    Zwergstrauchheide; offener Boden auf steilen, trockenen Stellen.
//  - Gestrüpp in Gruppen mit ausgefranstem Rand, Blöcke einzeln je
//    Rasterzelle (6 m). Beide werfen Schlagschatten zur sonnenabgewandten
//    Seite (`lit`, terrain.gdshader dunkelt damit den Boden ab). Einzelne
//    Büsche und Bäume im Offenland setzt weiter tree_place.glsl.
// Das Rauschen steht in einer weltfesten Karte (`ground_noise_tex`,
// scripts/GroundNoise.gd, shaders/ground/noise.glsl); je Pixel gerechnet
// kostete es in der Nahsicht gemessen ~3 ms je Bild. Mit der Mip-Kette der
// Karte gehen die Flecken in der Ferne in ihren Mittelwert über.
#ifdef GROUND_V2

uniform sampler2D ground_noise_tex : filter_linear_mipmap, repeat_disable;

// Weiche Stufe mit Kantenbreite nach Pixelgröße: `w` ist die halbe Breite
// im Wert, `aa` die Änderung des Werts über ein Pixel.
float gc_step(float edge, float w, float aa, float x) {
	float h = w + aa;
	return smoothstep(edge - h, edge + h, x);
}

struct GroundCover {
	vec3 col;    // Albedo des Bewuchses (linear), vor Scan-Korn
	vec3 bump;   // tangentiale Neigung der Normalen (Blöcke)
	float lit;   // 1 ohne, darunter im Schlagschatten von Gestrüpp und Block
};

// Bodenbedeckung am Pixel. `wet_in` 0 … 1 (Abfluss, Mulde), `sunlit`
// Sonnenlage der Normale, `alt` Lage im Vegetationsband 0 … 1, `px`
// Pixelgröße in Welteinheiten, `dpdx`/`dpdy` Bildschirm-Ableitungen der
// Weltposition (Abgriff hinter Verzweigungen), `sun_shift` Welt-xz je
// Einheit Höhe zur Sonne (cloud_sun_shift), `grain` Helligkeit des
// Wiesen-Scans (Mittel 1).
GroundCover ground_cover(vec2 wp, float px, vec3 dpdx, vec3 dpdy, float slope, float cavity,
		float valley, float wet_in, float sunlit, float alt, vec2 sun_shift, float grain) {
	GroundCover g;
	vec2 uv = wp / world_size;
	vec2 gx = dpdx.xz / world_size;
	vec2 gy = dpdy.xz / world_size;
	vec4 gm = textureGrad(ground_noise_tex, uv, gx, gy);
	float patches = gm.r - 0.5;
	float n_v = gm.g;
	float group = gm.b;
	float scrub_n = gm.a;
	// Das Korn des Scans franst die Grenzen im Meter-Maßstab aus.
	float fray = clamp(grain - 1.0, -0.6, 0.6);

	// Feuchtezahl: hoch in Mulden und an Abflussbahnen, niedrig auf
	// Rücken, in Sonnenlage und auf steilen Hängen.
	float convex = clamp(cavity, 0.0, 1.0);
	float moist = 0.50 + wet_in * 0.40 - convex * 0.25 - (sunlit - 0.55) * 0.30
	            - smoothstep(0.25, 0.9, slope) * 0.08 + valley * 0.06 + patches + fray * 0.06;
	// Änderung über ein Pixel (Kantenbreite der Bestandsgrenzen).
	float aa = px * 0.8;

	// Grundfarben (linear, mittlere Helligkeit; das Scan-Korn kommt dazu).
	// Alle Bestände in der Familie sonniger Grüntöne: Bewerter lasen
	// Oliv und Braun als stumpf und trocken (Runde 1).
	const vec3 C_DRY = vec3(0.155, 0.155, 0.032);     // Trockenrasen, golden
	const vec3 C_STRAW = vec3(0.178, 0.168, 0.052);   // sehr trocken, Sonnenhang
	const vec3 C_FRESH = vec3(0.100, 0.165, 0.018);   // Fettwiese
	const vec3 C_HERB = vec3(0.140, 0.165, 0.018);    // kräuterreich, Blüte
	const vec3 C_LEY = vec3(0.075, 0.155, 0.028);     // bläulich-frisch
	const vec3 C_WET = vec3(0.052, 0.118, 0.022);     // Feuchtwiese
	const vec3 C_SEDGE = vec3(0.060, 0.100, 0.035);   // Ried, Seggen
	const vec3 C_ALPINE = vec3(0.105, 0.120, 0.050);  // alpiner Rasen
	const vec3 C_HEATH = vec3(0.090, 0.075, 0.040);   // Zwergstrauchheide
	const vec3 C_SOIL = vec3(0.115, 0.108, 0.088);    // offener Boden

	// Fettwiese in drei Spielarten, eigene Flecken (~30 m).
	float v1 = gc_step(0.40, 0.015, aa, n_v + fray * 0.05);
	float v2 = gc_step(0.64, 0.015, aa, n_v + fray * 0.05);
	vec3 fresh = mix(mix(C_LEY, C_FRESH, v1), C_HERB, v2);
	vec3 col = mix(C_STRAW, C_DRY, gc_step(0.16, 0.015, aa, moist));
	col = mix(col, fresh, gc_step(0.36, 0.015, aa, moist));
	float wet_m = gc_step(0.70, 0.015, aa, moist);
	col = mix(col, C_WET, wet_m);
	col = mix(col, C_SEDGE, gc_step(0.92, 0.03, aa, moist) * gc_step(0.5, 0.05, aa, scrub_n));
	// Oberes Vegetationsband: alpiner Rasen, auf trockenen Stellen Heide.
	vec3 alpine = mix(C_HEATH, C_ALPINE, gc_step(0.34, 0.04, aa, moist + (n_v - 0.5) * 0.2));
	col = mix(col, mix(alpine, C_WET * 1.1, gc_step(0.74, 0.03, aa, moist)), smoothstep(0.25, 0.75, alt));
	// Offener Boden: steil, trocken, Rücken (Tritt, Rutschung).
	float soil = gc_step(0.92, 0.04, aa, (1.0 - moist) * 0.6 + smoothstep(0.3, 0.9, slope) * 0.25
	                     + convex * 0.25 + (n_v - 0.5) * 0.4 + fray * 0.3) * (1.0 - valley);
	col = mix(col, C_SOIL, soil * 0.8);
	// Leise Tonstreuung je Fleck, damit gleiche Bestände nicht gleich sind.
	col *= 0.80 + 0.40 * (patches + 0.5);
	// Bulten: nass dunkler zwischen den hellen Köpfen des Korns.
	col *= 1.0 - wet_m * (1.0 - alt) * 0.25 * smoothstep(1.0, 0.7, grain);
	g.bump = vec3(0.0);

	// Gestrüpp in Gruppen (~60 m): an Hängen, nass (Weiden) und im oberen
	// Band (Zwergsträucher), selten im Talboden. Etwa 1,5 m hoch: wirft
	// Schatten auf die Wiese daneben (`lit`).
	float d_scrub = smoothstep(0.46, 0.66, group)
	              * clamp(0.20 + 0.9 * smoothstep(0.15, 0.6, slope) + smoothstep(0.5, 0.9, wet_in) * 0.5
	                      + alt * 0.3, 0.0, 1.0) * (1.0 - valley * 0.7);
	float sc_thr = 1.0 - d_scrub * 0.55;
	// Fern (Flecken unter ~2 Pixeln) nur ihr Flächenanteil.
	float sc_far = smoothstep(0.2, 0.5, px * 9.0);
	float sc_frac = 1.0 - smoothstep(0.30, 0.70, sc_thr);
	float scrub = mix(gc_step(sc_thr, 0.02, aa, scrub_n + fray * 0.10), sc_frac, sc_far);
	float scrub_sun_n = textureGrad(ground_noise_tex, uv + sun_shift * (0.015 / world_size), gx, gy).a;
	float scrub_sun = gc_step(sc_thr, 0.02, aa, scrub_sun_n + fray * 0.10) * (1.0 - sc_far);
	vec3 scrub_col = mix(vec3(0.030, 0.060, 0.020), vec3(0.042, 0.048, 0.026), smoothstep(0.4, 0.8, alt + n_v * 0.3));
	scrub_col *= mix(1.0, clamp(grain, 0.6, 1.4), 0.8);
	col = mix(col, scrub_col, scrub);
	g.lit = 1.0 - scrub_sun * (1.0 - scrub) * 0.8;

	// Blöcke, nach Lage: Hänge, Rücken, oberes Band, gehäuft (~30 m); kaum
	// im Talboden. Je Zelle höchstens einer, ganz in ihr (eine Abfrage statt
	// vier). Ob die Zelle einen trägt, wirkt als Faktor statt als Zweig je
	// Zelle: als Zweig kostete der Block in der Nahsicht gemessen ~0,6 ms.
	float d_stone = clamp(smoothstep(0.6, 0.9, 1.0 - group) * 0.06 + smoothstep(0.35, 1.0, slope) * 0.30
	                      + alt * 0.15 + convex * 0.18, 0.0, 0.5)
	              * mix(0.3, 1.6, n_v) * (1.0 - valley * 0.85) * (1.0 - scrub);
	const float CS = 0.06; // Rastermaß 6 m
	float detail = 1.0 - smoothstep(0.35, 0.7, px / CS);
	vec3 stone_col = vec3(0.20, 0.195, 0.18);
	if (detail > 0.0 && d_stone > 0.02) {
		vec2 cell = floor(wp / CS);
		float present = step(vhash(cell + vec2(7.31, 1.77)) * 0.5 + 0.5, d_stone) * detail;
		vec2 jit = vec2(vhash(cell + vec2(3.17, 9.41)), vhash(cell + vec2(11.9, 5.23))) * 0.5 + 0.5;
		float hr = vhash(cell + vec2(5.71, 13.3)) * 0.5 + 0.5;
		// Radius 0,6 … 1,7 m, wenige große.
		float r = mix(0.10, 0.28, hr * hr);
		vec2 d = wp / CS - (cell + r + jit * (1.0 - 2.0 * r));
		float paa = px / CS * 0.7;
		float cov = (1.0 - smoothstep(r - paa, r + paa, length(d))) * present;
		// Schatten: der Punkt zur Sonne hin (Blockhöhe ~0,9 m) trifft ihn.
		float sh = (1.0 - smoothstep(r * 0.9 - paa, r * 0.9 + paa, length(d + sun_shift * (0.009 / CS))))
		         * present * (1.0 - cov);
		col = mix(col, stone_col * mix(0.75, 1.15, hr), cov);
		g.bump = vec3(d.x, 0.0, d.y) / r * 1.6 * cov;
		g.lit *= 1.0 - sh * 0.85;
	}
	col = mix(col, stone_col, d_stone * 0.06 * (1.0 - detail));
	g.col = col;
	return g;
}

#endif
