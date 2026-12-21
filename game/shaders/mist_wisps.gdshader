// Hangnebel (#341): Schwaden, die an Bergflanken hängen (Vorlagen d und f),
// nicht auf dem Talboden. Der Talnebel (valley_fog.gdshader) liegt flach über
// den Senken; diese Karten stehen auf halber Flankenhöhe und verdecken einen
// Teil der Wand, wie Wolkenfetzen am Gebirge.
//
// Bauform: ein festes Raster von Karten über der Welt (MultiMesh, je Instanz
// ein Quad). WO eine Karte sichtbar ist, entscheidet allein der Vertex-Shader
// aus der Höhe: relative Lage zwischen tiefstem und höchstem Gelände der
// Umgebung (Flanke statt Tal oder Grat), Relief der Umgebung (nur Gebirge)
// und ein langsam treibendes Rauschen, das die Schwaden zu Bänken bündelt.
// Alle Größen sind stetig in der Höhe: im Zeitraffer blenden Schwaden weich
// ein und aus, nichts springt. Kein CPU-Anteil, kein Sim-Zugriff.
//
// Weiche Kante am Gelände über den Tiefenpuffer (sonst schnitte die Flanke die
// Karte als harte Linie). Unbeleuchtet wie der Talnebel: Dunst streut das
// Sonnenlicht auch im Schatten.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

uniform sampler2D height_tex : filter_linear, repeat_disable, hint_default_black;
uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;
uniform float world_size;
uniform float grid_n;
uniform float hscale;
uniform float sea_y;
uniform float u_time;
uniform vec3 mist_color;
uniform float mist_strength;
// Abstand der Kartenmitten (Welteinheiten), aus Atmosphere.gd.
uniform float mist_spacing;
// Stellwerte des Landschaftsentwurfs (Atmosphere.gd, scripts/LookPreset.gd):
// Flankenband zwischen Tal (0) und Grat (1), Schwellen der Bänke im Rauschen,
// Kartengröße, Deckkraft und Küstennebel (0 = keiner, 1 = Bänke über dem
// Küstenstreifen und dem Meer davor).
uniform vec2 mist_band;
uniform vec2 mist_bank;
uniform float mist_size;
uniform float mist_opacity;
uniform float mist_coast;

// Geschmackswerte (Welteinheiten ≈ 100 m).
const float RING = 4.5;            // Radius der Umgebung für Tal/Grat
const float RELIEF_MIN = 2.2;      // ab diesem Relief der Umgebung Gebirge
const float RELIEF_FULL = 5.0;
const float WIDTH = 4.2;           // Kartengröße bei mist_size 1
const float HEIGHT = 1.5;
const float COAST_REACH = 4.0;     // Küstennebel bis zu dieser Höhe über dem Meer
const float ABOVE = 0.35;          // Kartenmitte über dem Gelände
const float SOFT_DEPTH = 0.9;      // weiche Kante am Gelände

varying float v_weight;
varying vec2 v_uv;
varying float v_seed;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), u.x),
	           mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), u.x), u.y);
}

#include "res://shaders/grid.gdshaderinc"

// Sim-Höhe (Welt-Y) am Weltpunkt, außerhalb der Karte Meer; leicht geglättet
// (Mip 1,5), die Schwaden brauchen nur die Großform.
float mist_ground(vec2 xz) {
	vec2 uv = grid_uv(xz);
	float inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
	return max(textureLod(height_tex, clamp(uv, vec2(0.0), vec2(1.0)), 1.5).r * hscale * inside, sea_y);
}

void vertex() {
	// Instanzmitte im Raster, je Instanz verschoben, damit kein Gitter sichtbar wird.
	vec3 c = (MODEL_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
	vec2 cell = floor(c.xz / max(mist_spacing, 1e-3));
	float r1 = hash12(cell + 0.37);
	float r2 = hash12(cell + 7.1);
	v_seed = hash12(cell + 3.3);
	c.xz += (vec2(r1, r2) - 0.5) * mist_spacing * 0.9;
	// Langsames Treiben entlang einer festen Richtung.
	vec2 drift = vec2(0.6, 0.25) * u_time * 0.004;
	c.xz += drift * mist_spacing;

	float h = mist_ground(c.xz);
	float lo = h;
	float hi = h;
	for (int k = 0; k < 8; k++) {
		float a = float(k) * 0.785398;
		float s = mist_ground(c.xz + vec2(cos(a), sin(a)) * RING);
		lo = min(lo, s);
		hi = max(hi, s);
	}
	float relief = hi - lo;
	float rel = (h - lo) / max(relief, 1e-3);
	float flank = smoothstep(mist_band.x, mist_band.x + 0.12, rel) * (1.0 - smoothstep(mist_band.y - 0.12, mist_band.y, rel));
	float mountain = smoothstep(RELIEF_MIN, RELIEF_FULL, relief);
	float land = smoothstep(sea_y + 0.3, sea_y + 1.5, h);
	// Bänke: großflächiges Rauschen, treibt mit.
	float bank = noise(c.xz * 0.06 + vec2(13.0, 5.0) - drift * 0.5);
	bank = smoothstep(mist_bank.x, mist_bank.y, bank);
	// Küstennebel: wo die Umgebung das Meer berührt und das Gelände niedrig
	// bleibt, auch über dem Wasser davor.
	float coast = mist_coast * (1.0 - smoothstep(sea_y + 0.05, sea_y + 0.6, lo))
		* (1.0 - smoothstep(sea_y + 1.0, sea_y + COAST_REACH, h));
	v_weight = max(flank * mountain * land, coast) * bank * mist_strength;

	// Karte zur Kamera gedreht, breit statt hoch.
	vec3 right = normalize(INV_VIEW_MATRIX[0].xyz);
	vec3 up = normalize(INV_VIEW_MATRIX[1].xyz);
	float size = mix(0.75, 1.25, v_seed) * mist_size;
	vec3 w = vec3(c.x, h + ABOVE, c.z)
		+ right * VERTEX.x * WIDTH * size
		+ up * VERTEX.y * HEIGHT * size;
	v_uv = VERTEX.xy + 0.5;
	if (v_weight < 0.01) {
		// Unsichtbare Karten kosten keine Fläche.
		POSITION = vec4(2.0, 2.0, 2.0, 1.0);
	} else {
		POSITION = PROJECTION_MATRIX * VIEW_MATRIX * vec4(w, 1.0);
	}
}

void fragment() {
	// Weiche Ellipse, ausgefranst durch Rauschen, das langsam durchzieht.
	vec2 q = v_uv * 2.0 - 1.0;
	float ell = 1.0 - smoothstep(0.35, 1.0, length(q * vec2(1.0, 1.15)));
	vec2 p = v_uv * vec2(3.2, 1.4) + v_seed * 17.0 + vec2(u_time * 0.01, 0.0);
	float n = noise(p) * 0.55 + noise(p * 2.3 + 4.0) * 0.3 + noise(p * 5.1 + 9.0) * 0.15;
	float wisp = smoothstep(0.38, 0.75, n) * ell;
	// Am Gelände weich auslaufen.
	float scene = texture(depth_tex, SCREEN_UV).r;
	vec4 sp = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, scene, 1.0);
	float scene_d = -sp.z / sp.w;
	float frag_d = -VERTEX.z;
	float soft = smoothstep(0.0, SOFT_DEPTH, scene_d - frag_d);
	// Nahe der Kamera aus (die Karte stünde sonst als Fläche vor dem Bild).
	float near = smoothstep(4.0, 10.0, frag_d);
	ALPHA = wisp * soft * near * v_weight * mist_opacity;
	// Unterseite etwas grauer: der Schwaden hat Körper.
	ALBEDO = mist_color * mix(0.82, 1.0, v_uv.y);
}
