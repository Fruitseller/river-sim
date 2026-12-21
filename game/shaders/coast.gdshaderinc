// Abstandsfeld der Küste (#341 Küste und Meer): Leseseite zu
// shaders/coast/field.glsl und scripts/CoastField.gd. `coast_tex` trägt je
// Texel den Abstand zur Küstenlinie in Welteinheiten, positiv im Meer,
// negativ an Land, gekappt auf `coast_reach`. Das Feld deckt das
// Gelände-Quadrat (Welt-xz / world_size + 0,5); außerhalb gilt offenes Meer.
//
// Ohne Feld (gl_compatibility, `RS_COAST=0`, vor dem ersten Pass) ist
// `coast_enabled` aus und die Einbinder zeichnen ihren alten Weg.
#ifndef COAST_GDSHADERINC
#define COAST_GDSHADERINC

// Takt der Dünung (Kämme je Zeiteinheit `u_time`); Meer und Strand teilen
// ihn, damit der Spülsaum an Land mit jedem ankommenden Kamm aufläuft.
const float COAST_SWELL_FREQ = 0.11;

// Wertrauschen aus der gemeinsamen Quelle (#264).
#include "res://shaders/value_noise.gdshaderinc"

float coast_noise(vec2 p) {
	return noise2(p);
}

// Phase der Dünung an der Küstenlinie (in Kämmen): Zeit plus eine Störung
// längs der Küste, damit die Kämme nicht überall gleichzeitig ankommen.
float coast_shore_phase(vec2 xz, float t) {
	return t * COAST_SWELL_FREQ + 1.3 * coast_noise(xz * 0.22 + vec2(3.1, 1.7))
	     + 0.9 * (coast_noise(xz * 0.9 + vec2(7.7, 3.3)) - 0.5);
}

// Aufbranden 0…1: voll, wenn ein Kamm die Küste erreicht, fällt bis zum nächsten.
float coast_surge(vec2 xz, float t) {
	float s = 1.0 - fract(coast_shore_phase(xz, t));
	return s * s;
}

#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
const bool coast_enabled = false;
const float coast_hscale = 24.0;
const float coast_reach = 16.0;
float coast_distance(vec2 xz) { return 1.0e3; }
vec2 coast_gradient(vec2 xz, float e) { return vec2(0.0, 1.0); }
vec2 coast_seaward(vec2 xz, float e) { return vec2(0.0, 1.0); }
#else
uniform bool coast_enabled = false;
uniform sampler2D coast_tex : filter_linear, repeat_disable, hint_default_black;
uniform sampler2D coast_prev_tex : filter_linear, repeat_disable, hint_default_black;
uniform float coast_blend = 1.0;
uniform float coast_reach = 16.0;
// Überhöhung (RenderContract.heightScale): Sim-Höhe → Welt-Y, für Wassertiefen.
uniform float coast_hscale = 24.0;

float coast_sample(vec2 uv) {
	float d = textureLod(coast_tex, uv, 0.0).r;
	return coast_blend < 1.0 ? mix(textureLod(coast_prev_tex, uv, 0.0).r, d, coast_blend) : d;
}

// Abstand zur Küstenlinie (Welteinheiten) am Punkt `xz`.
float coast_distance(vec2 xz) {
	vec2 uv = xz / world_size + 0.5;
	vec2 inside = clamp(uv, vec2(0.0), vec2(1.0));
	// Außerhalb stetig fortgesetzt (Randwert plus Weg bis zum Rand): ein
	// Sprung auf `coast_reach` stünde über fwidth als Linie im Meer.
	return min(coast_sample(inside) + length(uv - inside) * world_size, coast_reach);
}

// Einheitsvektor von der Küste weg (Richtung steigenden Abstands), als
// Mittendifferenz über ±`e` Welteinheiten: ein größeres `e` glättet die
// Knicke des Felds an Mittelachsen von Buchten und Landzungen.
// Gradient des Abstands (Mittendifferenz über ±e). Ein Abstandsfeld hat
// Betrag 1; auf seiner Mittelachse (zwischen zwei Küsten, vor Landspitzen)
// mittelt die Differenz über den Knick und der Betrag fällt darunter.
vec2 coast_gradient(vec2 xz, float e) {
	return vec2(coast_distance(xz + vec2(e, 0.0)) - coast_distance(xz - vec2(e, 0.0)),
	            coast_distance(xz + vec2(0.0, e)) - coast_distance(xz - vec2(0.0, e))) / (2.0 * e);
}

vec2 coast_seaward(vec2 xz, float e) {
	vec2 g = coast_gradient(xz, e);
	float l = length(g);
	return l > 1e-5 ? g / l : vec2(0.0, 1.0);
}
#endif

#endif
