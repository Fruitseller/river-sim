// Gemeinsame Bausteine des Fluss-Korridors (Look E, Issue #239), gelesen von
// corridor.gdshaderinc (Ufer und Bett) und water.gdshader (Wasserfläche).
//
// Erwartet vom einbindenden Shader die Felder height_tex/height_prev_tex,
// height_blend, world_size und grid_n (dieselben, die Main.gd für Band und
// Terrain spiegelt) sowie die Uniform corridor_hscale. Den Deckel-Abstand
// (water_corridor_lid_clearance, Kalibrier-Register) deklarieren und lesen
// die einbindenden Shader selbst.
//
// Zwei Kunstgriffe, beide nur Darstellung:
//
// 1. DECKEL-TIEFE: Ufer und Bett liegen unter der sichtbaren Geländefläche.
//    Statt das Gelände abzusenken (dessen Naht läge auf dem Zellgitter),
//    schreiben Korridor und Wasser als Tiefe die ihres Strahls auf dem Deckel
//    (`lid`, RiverCorridor.swift: höchste Geländehöhe im Querschnitt, gekappt
//    auf Wasserspiegel + `lidMaxAboveWater`, + Abstand). Gegen das Gelände darunter gewinnen sie, Hügel davor verdecken
//    sie. Ein Rest `CORRIDOR_DEPTH_KEEP` der wahren Tiefe hält die Reihenfolge
//    der Korridor-Flächen untereinander (Wasser vor Bett, nahes Ufer vor dem
//    fernen). Licht und Schatten liest der Korridor am Deckelpunkt
//    (LIGHT_VERTEX): das Gelände, das er ersetzt, wirft keinen Schatten auf ihn.
//    Die Projektion selbst steht in corridor_lid.gdshaderinc (ohne Uniforms),
//    damit auch die Gischt (spray.gdshader) dieselbe Tiefe schreibt.
//
// 2. MINDESTBREITE: in der Totalen wird ein Lauf schmaler als ein paar
//    Bildpunkte und verschwindet. Das Band wächst dann quer mit dem
//    Kameraabstand (Kartografen-Regel: Flüsse breiter zeichnen, als sie sind).

uniform float corridor_hscale;  // RenderContract.heightScale, setzen Main.gd und RiverCorridor.gd (default-frei, #269)
// Richtung ZUR Sonne (Lighting.sun_direction), fürs Glitzern.
uniform vec3 corridor_sun_dir = vec3(0.0, 1.0, 0.0);
// Höhe des Viewports in Bildpunkten (RiverCorridor.advance). VIEWPORT_SIZE
// ist im Vertex-Shader nicht verlässlich (gemessen: Verbreiterung griff auch
// in der Nahsicht voll).
uniform float corridor_viewport_h = 1080.0;

#include "res://shaders/corridor_lid.gdshaderinc"

// Geschmackswerte (Entscheidung des Eigners: Konstanten neben ihrem Code).
const float CORRIDOR_MIN_WATER_PX = 5.0;   // Wasserbreite in der Totalen, Bildpunkte
const float CORRIDOR_MAX_WIDEN = 3.5;      // höchstens so viel breiter als echt
const float CORRIDOR_PRESENCE_LO = 0.35;  // Korridor blendet ab dieser Band-Deckkraft ein …
const float CORRIDOR_PRESENCE_HI = 0.85;  // … voll ab dieser

// Welt → Textur wie Terrain, Bänder und Ozean (Issue #264).
#include "res://shaders/grid.gdshaderinc"

// Sichtbare Geländehöhe (Welt-Y), bilinear: nur für die verbreiterten
// Kanten in der Totalen, wo die Triangulierung keine Rolle mehr spielt.
float corridor_terrain_y(vec2 xz) {
	vec2 uv = grid_uv(xz);
	float h = textureLod(height_tex, uv, 0.0).r;
	if (height_blend < 1.0) {
		h = mix(textureLod(height_prev_tex, uv, 0.0).r, h, height_blend);
	}
	return h * corridor_hscale;
}

// Uferlinie je Seite als Anteil der Wasser-Halbbreite, `gamma` = +1 am
// Prallhang, −1 am Gleithang (−Seite × Bogenstärke). Spiegel von
// WaterRender.corridorShoreShare; die drei Uniforms deklarieren die
// einbindenden Shader (Kalibrier-Register, Gruppe `water`).
float corridor_shore_share(float gamma) {
	return water_corridor_shore
		+ (gamma > 0.0 ? water_corridor_shore_bend : water_corridor_shore_inner) * gamma;
}

// Lage des Thalwegs und Bett-Schelf (Spiegel von CorridorProfile.thalwegShift
// und .bedShelf, #341): die Wasserfläche färbt nach demselben Querprofil,
// das der Korridor als Geometrie baut. Entwurfsphase, noch nicht im Register.
// Abweichung: steht am Prallhang eine Wand innerhalb der Band-Halbbreite,
// rückt der Thalweg nur im Mesh zur Mitte (CorridorProfile.thalwegWallSteps).
const float CORRIDOR_THALWEG_SHIFT = 0.5;
const float CORRIDOR_BED_SHELF_BASE = 0.6;
const float CORRIDOR_BED_SHELF_BEND = 0.35;

// Relative Tiefe 0 (Uferlinie) … 1 (Thalweg) am signierten Querversatz `s`
// (Welt, + rechts = UV.x 1) eines Wassers der Halbbreite `ww` mit
// Bogenstärke `beta` (+ = Prallhang links): stückweise linear wie das
// Querprofil des Korridors, danach geglättet (breiter seichter Saum, breite
// tiefe Rinne).
float corridor_relative_depth(float s, float ww, float beta) {
	float sl = ww * corridor_shore_share(beta);
	float sr = ww * corridor_shore_share(-beta);
	float st = -CORRIDOR_THALWEG_SHIFT * beta * ww;
	float t;
	float shelf;
	if (s < st) {
		t = clamp((s + sl) / max(st + sl, 1e-5), 0.0, 1.0);
		shelf = CORRIDOR_BED_SHELF_BASE + CORRIDOR_BED_SHELF_BEND * beta;
	} else {
		t = clamp((sr - s) / max(sr - st, 1e-5), 0.0, 1.0);
		shelf = CORRIDOR_BED_SHELF_BASE - CORRIDOR_BED_SHELF_BEND * beta;
	}
	float d = t < 0.5 ? shelf * 2.0 * t : mix(shelf, 1.0, 2.0 * t - 1.0);
	return d * d * (3.0 - 2.0 * d);
}

// Verbreiterungs-Faktor ≥ 1 für ein Wasser der Halbbreite `water_half`
// (Welt) am Weltpunkt `p`. `presence` (0 … 1) blendet ihn an Bandenden aus.
float corridor_widen(vec3 p, float water_half, float presence, vec3 cam, mat4 proj) {
	float dist = length(cam - p);
	float px = 2.0 * dist / max(abs(proj[1][1]) * corridor_viewport_h, 1e-4);
	float f = clamp(CORRIDOR_MIN_WATER_PX * px / max(2.0 * water_half, 1e-4), 1.0, CORRIDOR_MAX_WIDEN);
	return mix(1.0, f, smoothstep(0.1, 0.5, presence));
}

// Querversatz nach der Verbreiterung: nur das Wasser wächst um `f`, Ufer und
// Böschung jenseits der Wasser-Halbbreite behalten ihre Breite (sonst lagen
// in der Totalen breite helle Ufer wie Straßen neben dem Lauf).
float corridor_widened_offset(float off, float water_half, float f) {
	return off + sign(off) * min(abs(off), water_half) * (f - 1.0);
}
