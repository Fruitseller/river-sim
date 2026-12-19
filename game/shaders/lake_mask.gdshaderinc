// Überblendete Lesezugriffe auf Höhe, Seespiegel und Raster-Wasser plus die
// See-Maske daraus (Issue #264): Terrain und Fluss-Bänder lesen DIESELBE
// Funktion. Was das Terrain als See malt, blendet das Band aus; wichen beide
// ab, malten Band und Raster-See doppelt oder gar nicht.
// Erwartet beim Einbinder: height_tex/height_prev_tex/height_blend,
// hf_tex/hf_prev_tex, water_tex/water_prev_tex, overlay_blend, sea_level,
// water_pond_contour_lo/hi und water_lake_gate_lo/hi.
#ifndef LAKE_MASK_GDSHADERINC
#define LAKE_MASK_GDSHADERINC

#include "res://shaders/calib.gdshaderinc"

// Lesezugriffe auf die überblendeten Felder (#172). Ohne laufende Blende
// genau ein Texturzugriff wie vorher.
float height_at(vec2 uv) {
	float h = texture(height_tex, uv).r;
	return height_blend < 1.0 ? mix(texture(height_prev_tex, uv).r, h, height_blend) : h;
}

float hf_at(vec2 uv) {
	float h = texture(hf_tex, uv).r;
	return overlay_blend < 1.0 ? mix(texture(hf_prev_tex, uv).r, h, overlay_blend) : h;
}

// Raster-Wasser (#174): die EWMA (`water_blend`) glättet nur von Upload zu
// Upload; dazwischen sprang das Feld je Overlay-Upload (gemessen bei 60 J/s:
// je Upload ~10 % der nassen Zellen um mehr als 0,1 Sichtbarkeit).
vec4 water_at(vec2 uv) {
	vec4 w = texture(water_tex, uv);
	return overlay_blend < 1.0 ? mix(texture(water_prev_tex, uv), w, overlay_blend) : w;
}

// Wassersäule des ratenbegrenzten Seespiegels über dem Terrain (0 = trocken;
// das Meer hat seine eigene Wasserebene). height_tex/hf_tex sind das VOLLE
// Sim-Gitter, bilinear gefiltert — die Null-Linie dieses Felds ist damit eine
// glatte Kontur auf dem Sim-Gitter (Shader-Äquivalent von Marching Squares),
// nicht die Treppe des Render-Gitters (Issue #32). hf = waterLevel → die
// Kontur erbt das Anti-Sägezahn-Verhalten.
float pond_of(float hf_val, float h_val) {
	return max(hf_val - h_val, 0.0) * step(sea_level, hf_val);
}

float pond_at(vec2 uv, float h_val) {
	return pond_of(hf_at(uv), h_val);
}

// Sichtbarkeits-Gate der Seen (water_tex.g: Komponenten-Fade, geblurt) — WO
// Wasser gemalt/gehoben wird; die FORM macht pond_at. Das Fenster lässt den
// Blur-Halo am Ufer durch und schaltet ab WaterRender.lakeGateHi voll
// (Kalibrier-Herleitung: WaterFieldRenderer, fadeLo/HiCells).
float lake_gate_at(vec2 uv) {
	return calib_window(water_lake_gate_lo, water_lake_gate_hi, water_at(uv).g);
}

// Kontur-Fenster der Wassersäule (WaterRender.pondContour*): See-Maske und
// Trockenanteil des Terrains lesen DIESELBE Kontur.
float pond_contour(float pond) {
	return calib_window(water_pond_contour_lo, water_pond_contour_hi, pond);
}

// See-Maske aus Wassersäule und Gate (beide Fenster aus WaterRender).
float lake_mask_of(float pond, float lake_gate) {
	return pond_contour(pond) * calib_window(water_lake_gate_lo, water_lake_gate_hi, lake_gate);
}

float lake_mask_at(vec2 uv) {
	return lake_mask_of(pond_at(uv, height_at(uv)), water_at(uv).g);
}

#endif
