// Gischt an Stufen und Kaskaden der Fluss-Bänder (Issue #293).
//
// Ein Partikel je MultiMesh-Instanz (game/scripts/RiverSpray.gd). Die Bahn
// rechnet dieser Shader geschlossen aus der Zeit: Wurf stromab an der Kante,
// freier Fall bis auf den Wasserspiegel unter der Stufe (Fallhöhe aus
// SimRender.RiverSpray), danach quillt der Sprühnebel kurz auf und löst sich
// auf. Kein Partikel-Zustand, kein Prozess-Pass: dieselbe Darstellung in
// Forward+ und Compatibility, ein Draw-Call für alle Quellen.
//
// Je Instanz:
//   Ursprung (MODEL_MATRIX)  Wasserfläche an der Kante (Welt)
//   INSTANCE_CUSTOM          Fallrichtung (Winkel, atan2(z, x)); Fallhöhe;
//                            Bandbreite; Abstand des Band-Deckels über dem
//                            Wasser an der Kante
//   COLOR                    Phase, Querlage (0…1), Wurf-Streuung,
//                            Rang für das Ausdünnen nach Kameraabstand
//
// Tiefe wie das Band darunter auf dem Deckel (corridor_lid.gdshaderinc):
// das Band liegt im Gelände und gewinnt nur über den Deckel gegen es. Mit der
// wahren Tiefe verdeckte dasselbe Gelände die fallende Gischt, und ihre
// Unterkante lief als Zackenlinie quer über den Fluss. Der Deckel liegt je
// Partikel so weit über ihm wie der des Bands über dessen Wasser an der
// Kante: mit dem festen Deckel der Kante gewann der Nebel am Fuß, eine
// Fallhöhe tiefer, bei flachem Blick auch gegen das Ufer davor.
//
// Alle Zahlen kommen aus dem Kalibrier-Register (Gruppe `spray`,
// SimCore.SprayRender) und sind deshalb ohne Default deklariert.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled;

#include "res://shaders/corridor_lid.gdshaderinc"

uniform float spray_gravity;
uniform float spray_throw_speed;
uniform float spray_lateral_spread;
uniform float spray_billow;
// Anteil der Lebenszeit nach dem Aufschlag (Aufquellen und Auflösen),
// bezogen auf die Fallzeit der Bahnform.
uniform float spray_after_impact;
// Feste Zyklusdauer (s) jedes Partikels. Die Phase hängt nur an ihr und an
// der Zeit, nicht an der Fallhöhe: ein Band-Bau mit leicht anderer
// Fallhöhe würfelt die Phasen nicht neu (Review #302).
uniform float spray_cycle_seconds;
uniform float spray_size_start;
uniform float spray_size_end;
uniform float spray_opacity;
uniform float spray_fade_near;
uniform float spray_fade_far;
uniform vec3 spray_color;
uniform float u_time = 0.0;

varying float v_alpha;

void vertex() {
	vec3 origin = MODEL_MATRIX[3].xyz;
	vec2 dir = vec2(cos(INSTANCE_CUSTOM.x), sin(INSTANCE_CUSTOM.x));
	float drop = max(INSTANCE_CUSTOM.y, 0.0);
	float width = INSTANCE_CUSTOM.z;
	float lid_above = max(INSTANCE_CUSTOM.w, 0.0);
	float lateral = COLOR.g * 2.0 - 1.0;
	float jitter = COLOR.b;
	float fall = sqrt(2.0 * drop / max(spray_gravity, 1e-4));
	float life = max(fall * (1.0 + spray_after_impact), 1e-3);
	// Phase aus dem festen Zyklus: die ganze Bahn läuft in
	// `spray_cycle_seconds` ab, für jede Fallhöhe gleich schnell. `fall` und
	// `life` (aus der Schwerkraft) bestimmen nur die FORM der Bahn: Wurfweite
	// und Weg des Aufquellens.
	float u = fract(u_time / max(spray_cycle_seconds, 1e-3) + COLOR.r);
	float t = u * life;
	float tf = min(t, fall);
	float after = max(t - fall, 0.0);

	vec3 down = vec3(dir.x, 0.0, dir.y);
	vec3 side = vec3(-dir.y, 0.0, dir.x);
	float v0 = spray_throw_speed * (0.5 + 0.5 * jitter);
	vec3 p = origin
		+ side * lateral * 0.5 * width * spray_lateral_spread
		+ down * v0 * tf;
	p.y -= 0.5 * spray_gravity * tf * tf;
	// Unten: der Nebel quillt auf und treibt auseinander.
	p += vec3(0.0, spray_billow * after, 0.0) + (down + side * lateral) * spray_billow * after;

	float size = mix(spray_size_start, spray_size_end, smoothstep(0.0, 1.0, u));
	// Totale: dünnt nach Kameraabstand aus (Rang gegen Anteil) und fehlt
	// jenseits von `spray_fade_far` ganz.
	vec3 cam = INV_VIEW_MATRIX[3].xyz;
	float keep = 1.0 - smoothstep(spray_fade_near, max(spray_fade_far, spray_fade_near + 1e-3),
		distance(cam, origin));
	float visible = step(COLOR.a, keep);
	v_alpha = spray_opacity * smoothstep(0.0, 0.08, u) * (1.0 - smoothstep(1.0 / (1.0 + spray_after_impact), 1.0, u))
		* smoothstep(0.0, 0.35, keep) * visible;

	// Billboard zur Kamera; unsichtbare Partikel fallen auf einen Punkt.
	vec3 right = INV_VIEW_MATRIX[0].xyz;
	vec3 up = INV_VIEW_MATRIX[1].xyz;
	vec3 world = p + (right * VERTEX.x + up * VERTEX.y) * size * visible;
	POSITION = corridor_clip(world, p.y + lid_above, cam, VIEW_MATRIX, PROJECTION_MATRIX);
}

void fragment() {
	float d = length(UV - 0.5) * 2.0;
	float a = (1.0 - smoothstep(0.0, 1.0, d)) * v_alpha;
	if (a <= 0.002) {
		discard;
	}
	ALBEDO = spray_color;
	ALPHA = a;
}
