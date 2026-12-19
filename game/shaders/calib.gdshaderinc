// Kalibrier-Fenster, total auch mit Null-Uniforms (Editor-Vorschau ohne
// SimNode: die Kalibrier-Uniforms sind default-frei, s. CalibrationRegistry):
// das Epsilon ist KEINE Kalibrier-Kopie, nur eine Mindest-Fensterbreite gegen
// GLSL-undefiniertes smoothstep (edge0 >= edge1); mit gesetzten Werten
// (hi > lo) ändert das max() nichts. Gemeinsam für Terrain, Bänder und Ozean
// (Issue #264).
#ifndef CALIB_GDSHADERINC
#define CALIB_GDSHADERINC

float calib_window(float lo, float hi, float x) {
	return smoothstep(lo, max(hi, lo + 1e-6), x);
}

#endif
