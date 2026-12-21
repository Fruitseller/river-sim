// Küstennebel (#341, Entwurf `kueste`): eine Nebelbank, die vor der Küste auf
// dem Meer liegt, den Küstenstreifen verschleiert und in flache Täler zieht.
// Der Hangnebel (mist_wisps.gdshader) hängt als einzelne Schwaden an Flanken;
// als Bank über dem Meer lasen sich dieselben Karten wie ein flacher Aufdruck
// (erste Fassung von `mist_coast`). Hier deshalb eine Schicht mit Körper.
//
// Bauform: wenige waagerechte Lagen knapp über dem Meer (Atmosphere.gd). WO die
// Bank liegt, entscheidet großflächiges, langsam treibendes Rauschen und die
// Küstennähe: das Mittel der Geländehöhe über dem Meer in der Umgebung (aus
// dem Vertex-Shader) hält sie auf dem Meer und dem flachen Küstenland, das
// Hinterland bleibt frei. Körper bekommt sie aus drei Dingen: die Deckung
// wächst mit der Luftschicht zwischen Lage und Gelände dahinter (Tiefenpuffer;
// Ufer und Hügel tauchen weich auf), obere Lagen zeigen nur den dichten Kern
// (wattige Oberseite), und die Dichte zur Sonne hin schattet die Kuppen.
// Unbeleuchtet wie der übrige Nebel. Kein CPU-Anteil, kein Sim-Zugriff.
shader_type spatial;
render_mode unshaded, blend_mix, depth_draw_never, cull_disabled, shadows_disabled, fog_disabled;

uniform sampler2D height_tex : filter_linear, repeat_disable, hint_default_black;
uniform sampler2D depth_tex : hint_depth_texture, filter_nearest;
uniform float world_size;
uniform float grid_n;
uniform float hscale;
uniform float sea_y;
uniform float u_time;
uniform vec3 fog_color;
// 0 … 1 je Lage (unten → oben).
uniform float fog_layer;
// Stärke des Entwurfs (0 = aus) und Oberkante der Bank über dem Meer.
uniform float coast_fog;
uniform float coast_fog_top;
// Schwellen der Bank im großflächigen Rauschen.
uniform vec2 coast_fog_bank;
// Halbe Kantenlänge der Ebene (Kantenblende) und xz der Richtung zur Sonne.
uniform float fog_half_size;
uniform vec2 sun_xz;

// Geschmackswerte (Welteinheiten ≈ 100 m).
const float RING = 5.0;            // Umgebung für die Küstennähe
const float INLAND_LO = 0.03;      // mittlere Höhe über dem Meer: Bank voll
const float INLAND_HI = 1.1;       // … und zu Ende
const float BANK_SCALE = 0.021;    // Bänke ~4–5 km
const float PUFF_SCALE = 0.26;     // Kuppen ~400 m
const float DEPTH_RATE = 1.5;      // Deckung je Einheit Luftschicht
const float OPACITY = 0.80;
const float SELF_SHADOW_DIST = 1.1;
const float SELF_SHADOW_GAIN = 0.9;
const float EDGE_FADE_LO = 0.70;
const float EDGE_FADE_HI = 0.97;

varying vec3 v_world;
varying float v_inland;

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

// Geländehöhe über dem Meer (Welt-Y), außerhalb der Karte offenes Meer.
float above_sea(vec2 xz) {
	vec2 uv = grid_uv(xz);
	float inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
	return max(textureLod(height_tex, clamp(uv, vec2(0.0), vec2(1.0)), 0.0).r * hscale * inside - sea_y, 0.0);
}

// Kuppen der Bank, 0 … 1; treibt langsam mit.
float puffs(vec2 xz) {
	vec2 q = xz * PUFF_SCALE + vec2(u_time * 0.006, u_time * 0.0025);
	return noise(q) * 0.58 + noise(q * 2.3 + 4.0) * 0.30 + noise(q * 5.3 + 9.0) * 0.12;
}

void vertex() {
	vec3 w = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	w.y = sea_y + coast_fog_top * mix(0.4, 1.0, fog_layer);
	// Küstennähe: Mittel der Höhe über dem Meer, Mitte und zwei Ringe.
	float sum = above_sea(w.xz);
	for (int k = 0; k < 8; k++) {
		float a = float(k) * 0.785398;
		vec2 dir = vec2(cos(a), sin(a));
		sum += above_sea(w.xz + dir * RING) + above_sea(w.xz + dir * RING * 0.5);
	}
	v_inland = sum / 17.0;
	VERTEX = (inverse(MODEL_MATRIX) * vec4(w, 1.0)).xyz;
	v_world = w;
}

void fragment() {
	vec2 drift = vec2(u_time * 0.0016, u_time * 0.0007);
	float b = noise(v_world.xz * BANK_SCALE + vec2(3.6, 17.5) + drift) * 0.7
		+ noise(v_world.xz * BANK_SCALE * 2.6 + vec2(11.0, 5.0) + drift * 1.7) * 0.3;
	float where = coast_fog * smoothstep(coast_fog_bank.x, coast_fog_bank.y, b)
		* (1.0 - smoothstep(INLAND_LO, INLAND_HI, v_inland));
	float edge = max(abs(v_world.x), abs(v_world.z)) / max(fog_half_size, 1e-4);
	where *= 1.0 - smoothstep(EDGE_FADE_LO, EDGE_FADE_HI, edge);
	if (where < 0.004) {
		discard;
	}
	// Obere Lagen nur im dichten Kern; am Rand der Bank dünnen die Kuppen aus.
	float n = puffs(v_world.xz);
	float lift = mix(0.16, 0.46, fog_layer) + (1.0 - where) * 0.30;
	float body = smoothstep(lift, lift + 0.30, n);
	// Luftschicht zwischen Lage und Szene dahinter.
	float scene = texture(depth_tex, SCREEN_UV).r;
	vec4 sp = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, scene, 1.0);
	float air = max(-sp.z / sp.w + VERTEX.z, 0.0);
	float thick = 1.0 - exp(-air * DEPTH_RATE);
	// Nahe der Kamera aus (die Lage stünde sonst als Fläche vor dem Bild).
	float near = smoothstep(3.0, 9.0, -VERTEX.z);
	ALPHA = body * thick * where * OPACITY * near;
	// Selbstschatten: dichter zur Sonne hin heißt Schattenseite einer Kuppe.
	float lit = clamp(1.0 + (n - puffs(v_world.xz + sun_xz * SELF_SHADOW_DIST)) * SELF_SHADOW_GAIN, 0.72, 1.08);
	ALBEDO = fog_color * lit * mix(0.90, 1.0, fog_layer);
}
