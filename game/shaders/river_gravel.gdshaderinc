// Kies der Flussbänke und des Flussbetts (#341, Vorlage f): EINE Quelle für
// die Kiesbank des Korridors (corridor.gdshaderinc, trocken über Wasser),
// den freiliegenden Saum im Band (water.gdshader, zwischen der verrauschten
// Wasserlinie und der Uferlinie des Korridors) und das Bett, das im
// Flachwasser durchscheint. Gleiche Farbe auf beiden Seiten der Wasserlinie,
// sonst läse sich die Kante als Naht zwischen zwei Meshes.
//
// Erwartet `noise2` (value_noise.gdshaderinc) vor dem Einbinden.
//
// Geschmackswerte der Entwurfsphase (#341), noch nicht im Kalibrier-Register.
const vec3 RIVER_GRAVEL_DRY = vec3(0.47, 0.46, 0.40);   // trockener Kies, hell grau mit wenig Beige
const vec3 RIVER_GRAVEL_SAND = vec3(0.60, 0.56, 0.44);  // Sandlinsen auf der Bank
const vec3 RIVER_GRAVEL_COARSE = vec3(0.30, 0.29, 0.26); // grobe, dunkle Gerölle
const vec3 RIVER_GRAVEL_WET_TINT = vec3(0.46, 0.47, 0.48); // nass: dunkler, kaum farbverschoben

// Albedo des Kieses am Weltpunkt `xz`; `wetness` 0 trocken … 1 nass,
// `footprint` = Bildpunkt in Welt (feines Korn blendet in der Ferne aus,
// sonst flimmert es).
vec3 river_gravel(vec2 xz, float wetness, float footprint) {
	float near = 1.0 - smoothstep(0.01, 0.04, footprint);
	float mid = 1.0 - smoothstep(0.04, 0.15, footprint);
	// Großflecken: Sandlinsen und Geröllfelder (~0,15 Welt).
	float n_patch = noise2(xz * 6.0 + 1.7) * 0.65 + noise2(xz * 15.0 + 4.1) * 0.35;
	vec3 c = mix(RIVER_GRAVEL_DRY, RIVER_GRAVEL_SAND, smoothstep(0.55, 0.8, n_patch) * mid);
	c = mix(c, RIVER_GRAVEL_COARSE, smoothstep(0.6, 0.85, 1.0 - n_patch) * 0.6 * mid);
	// Korn: Geröllnester und einzelne Kiesel, hell und dunkel; zwei Größen,
	// damit die Bank auch bei ~2 px je Kiesel noch körnig liest.
	float n_cob = noise2(xz * 24.0 + 3.7);
	float n_peb = noise2(xz * 62.0 + 9.1);
	c *= mix(1.0, mix(0.62, 1.18, smoothstep(0.15, 0.85, n_cob)), mid * 0.8);
	c *= mix(1.0, mix(0.78, 1.16, n_peb), near);
	return mix(c, c * RIVER_GRAVEL_WET_TINT, clamp(wetness, 0.0, 1.0));
}
