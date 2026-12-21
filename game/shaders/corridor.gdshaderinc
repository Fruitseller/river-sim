// Ufer und Bett des Fluss-Korridors (Look E, Issue #239). Eingebunden von
// corridor.gdshader (aktueller Band-Stand, trockenes Ufer, schreibt Tiefe),
// corridor_wet.gdshader (aktueller Stand, Bett unter Wasser, ohne Tiefe) und
// corridor_outgoing.gdshader (voriger Stand in der Zeitraffer-Blende, ohne
// Tiefe — sonst verdeckte der ausblendende Stand den neuen).
//
// Vertex-Vertrag (RiverCorridorMesh, SimNode `corridor_*`):
//   COLOR.rg = Band-Tangente (·0,5 + 0,5), COLOR.b = Rang/6, COLOR.a = Deckkraft
//   UV.x = Querlage −1 … +1 (Uferkante links … rechts), UV.y = Bogenlänge (Welt)
//   UV2.x = signierte Bogenstärke, UV2.y = Gleithang-Anteil (Kiesbank)
//   CUSTOM0 = (Tiefe unter Wasser, Deckel-Höhe, Querversatz, Wasser-Halbbreite),
//             alles in Welt-Einheiten.
// Das Mesh liegt im Ursprung (MODEL_MATRIX = Einheit), Main.gd setzt nichts anderes.

uniform float u_time = 0.0;
uniform float ribbon_blend = 1.0;
uniform bool ribbon_outgoing = false;
uniform sampler2D height_tex : filter_linear, repeat_disable;
uniform sampler2D height_prev_tex : filter_linear, repeat_disable;
uniform sampler2D color_tex : filter_linear, repeat_disable;
uniform sampler2D color_prev_tex : filter_linear, repeat_disable;
uniform float height_blend = 1.0;
uniform float overlay_blend = 1.0;
uniform float world_size = 100.0;
uniform float grid_n = 256.0;

// Wasser-Kalibrierung über die Brücke (Main.apply_calibration, Gruppe
// `water`), default-frei wie in water.gdshader: das Bett unter dem Band ist
// DASSELBE Bett wie unter Raster-Wasser und Seen (water_bed_color), die
// Uferlinie dieselbe, an der das Band endet (CorridorProfile).
uniform vec3 water_bed_color;
uniform float water_corridor_shore;
uniform float water_corridor_shore_bend;
uniform float water_corridor_shore_inner;
// Thalweg und Bett-Schelf des Querprofils (CorridorProfile, #341).
uniform float water_corridor_thalweg_shift;
uniform float water_corridor_bed_shelf_base;
uniform float water_corridor_bed_shelf_bend;
// Deckel über dem Gelände an verbreiterten Kanten (CorridorProfile.lidClearance).
uniform float water_corridor_lid_clearance;

#include "res://shaders/corridor_common.gdshaderinc"
#include "res://shaders/clouds.gdshaderinc"
#include "res://shaders/sun_bake.gdshaderinc"

// Geschmackswerte des Korridors.
const vec3 BANK_SOIL = vec3(0.20, 0.145, 0.095);    // Böschung, Prallhang (Erde)
const vec3 BANK_SOIL_DARK = vec3(0.075, 0.058, 0.042); // Prallhang: nasse, beschattete Erde (#341)
const vec3 BANK_ROCK = vec3(0.21, 0.20, 0.18);      // Prallhang: Fels- und Geröllbänder (#341)
// Kiesbank am Gleithang (#341, Vorlage f): reicht ab der Uferlinie über
// diesen Anteil des Wegs zum Fuß — schmal ohne Krümmung, bis zum Fuß im
// Bogenscheitel (v_bar, CorridorSections.barWeights), längs verrauscht.
const float BAR_REACH_LO = 0.22;
const float BAR_REACH_HI = 0.85;
const float BAR_GREEN = 0.9;                        // Bewuchsflecken im hinteren Teil der Bank
const float BAR_WET_SHARE = 0.22;                   // nasser Kies ab der Uferlinie (Anteil des Wegs)
const float WET_RIM_SHARE = 0.25;                   // nasser Saum jenseits der Uferlinie (Anteil der Wasser-Halbbreite) …
const float WET_RIM_MIN = 0.012;                    // … mindestens (Welt) …
const float WET_RIM_MAX = 0.05;                     // … höchstens (Welt)
const float WET_RIM_HEIGHT = 0.03;                  // … und nur bis so hoch über dem Wasser (Welt-Y)
const float BED_SHALLOW = 0.03;                     // bis zu dieser Tiefe scheint der Kies durch (Welt-Y)
const float EDGE_FADE = 0.2;                        // Uferkante blendet ins Gelände (Anteil Querlage)
const float FADE_CAP = 0.98;

varying vec3 v_world;
varying float v_lid;
varying float v_depth;
varying float v_alpha;
varying float v_bend;
varying float v_bar;
varying vec2 v_dir;
varying float v_off;
varying float v_water_half;

// Wertrauschen aus derselben Quelle wie Ozean und Bänder (Issue #264).
#include "res://shaders/value_noise.gdshaderinc"
#include "res://shaders/river_gravel.gdshaderinc"

void vertex() {
	vec3 p = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	vec2 t = COLOR.rg * 2.0 - 1.0;
	vec2 perp = vec2(-t.y, t.x);
	float lid = CUSTOM0.y;
	vec3 cam = INV_VIEW_MATRIX[3].xyz;
	float f = corridor_widen(p, CUSTOM0.w, COLOR.a, cam, PROJECTION_MATRIX);
	if (f > 1.001) {
		vec2 center = p.xz - perp * CUSTOM0.z;
		p.xz = center + perp * corridor_widened_offset(CUSTOM0.z, CUSTOM0.w, f);
		float yt = corridor_terrain_y(p.xz);
		// Ufer über Wasser legen sich auf das Gelände der neuen Lage.
		if (CUSTOM0.x < 0.0) {
			p.y = mix(p.y, max(p.y, yt), clamp((f - 1.0) * 2.0, 0.0, 1.0));
		}
		lid = max(lid, yt + water_corridor_lid_clearance);
	}
	VERTEX = p;
	v_world = p;
	v_lid = lid;
	// Reichweite des Deckelpunkts am Wasserspiegel über dem Bett (s. corridor_common).
	POSITION = corridor_clip_ref(p, lid, cam, VIEW_MATRIX, PROJECTION_MATRIX, p.y + max(CUSTOM0.x, 0.0));
	v_depth = CUSTOM0.x;
	v_alpha = COLOR.a;
	v_bend = UV2.x;
	v_bar = UV2.y;
	v_dir = t;
	v_off = CUSTOM0.z;
	v_water_half = CUSTOM0.w;
}

void fragment() {
	vec2 guv = grid_uv(v_world.xz);
	vec3 terrain_col = texture(color_tex, guv).rgb;
	if (overlay_blend < 1.0) {
		terrain_col = mix(texture(color_prev_tex, guv).rgb, terrain_col, overlay_blend);
	}
	float across = abs(UV.x);
	float footprint = length(fwidth(v_world.xz));
	vec3 n_ws = normalize((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).xyz);
	if (n_ws.y < 0.0) {
		n_ws = -n_ws;
	}
	float steep = 1.0 - n_ws.y;

	// Ufer (#341, Vorlage f): Grundton ist das Gelände daneben. Am
	// Gleithang liegt eine breite, unregelmäßige Kiesbank ab der Uferlinie,
	// am Prallhang eine dunkle Erd- und Felswand. Die trockene Bank malt
	// seit #341 der Korridor selbst (vorher das Gelände über
	// SimRender.BarMaterial, dort aber nur als schmaler Saum junger Bank).
	float above = max(-v_depth, 0.0);
	float top = smoothstep(1.0 - 2.0 * EDGE_FADE, 1.0, across);
	float side = sign(v_off);
	float gamma = -side * clamp(v_bend, -1.0, 1.0);    // +1 Prallhang, −1 Gleithang
	float shore = v_water_half * corridor_shore_share(gamma);
	// Weg von der Uferlinie (0) zum Fuß (1): UV.x läuft linear im
	// Querversatz, der Fuß liegt bei |UV.x| = 1.
	float foot = abs(v_off) / max(across, 1e-3);
	float b = clamp((abs(v_off) - shore) / max(foot - shore, 1e-5), 0.0, 1.0);
	float edge_n = noise2(vec2(UV.y * 1.4, side * 4.0 + 2.0)) * 0.55 + noise2(v_world.xz * 5.0 + 7.0) * 0.45;
	float bar_reach = mix(BAR_REACH_LO, BAR_REACH_HI, clamp(v_bar, 0.0, 1.0)) * mix(0.4, 1.15, edge_n)
		+ (noise2(v_world.xz * 18.0 + 5.0) - 0.5) * 0.14;
	float bar = smoothstep(0.08, 0.4, max(-gamma, 0.0)) * (1.0 - smoothstep(bar_reach - 0.08, bar_reach, b))
		* (1.0 - smoothstep(0.45, 0.75, steep));
	// Nässe fällt ab der Uferlinie stetig: der Saum im Band davor ist ganz
	// nass (1), hier höchstens 0,85 — sonst lag ein dunklerer Streifen
	// mitten auf der Bank.
	float gravel_wet = 0.85 * (1.0 - smoothstep(0.0, BAR_WET_SHARE, b));
	vec3 gravel = river_gravel(v_world.xz, gravel_wet, footprint);
	// Rippen der Bank längs des Laufs (frühere Uferlinien) und Bewuchs-
	// flecken im hinteren Teil: die Bank franst ins Grün aus.
	float ridge = noise2(vec2(UV.y * 1.5 + side * 9.0, b * 9.0));
	gravel *= mix(0.86, 1.06, smoothstep(0.2, 0.8, ridge));
	float green = smoothstep(0.36, 0.56, noise2(v_world.xz * 4.5 + 13.0) * 0.65 + noise2(v_world.xz * 16.0) * 0.35)
		* smoothstep(0.15, 0.6, b / max(bar_reach, 1e-3)) * BAR_GREEN;
	gravel = mix(gravel, terrain_col * 0.85, green);
	// Erde nur auf Flächen, die zum Fluss schauen: die Außenflanke eines
	// Uferwalls (Kante über flacher Aue) ist keine Prallhang-Wand.
	vec2 outward_dir = vec2(-v_dir.y, v_dir.x) * sign(UV.x);
	float facing_in = smoothstep(0.0, 0.15, -dot(n_ws.xz, outward_dir));
	float cut = smoothstep(0.12, 0.42, steep) * (1.0 - top * 0.5) * facing_in
		* mix(0.55, 1.0, smoothstep(0.0, 0.5, gamma)) * (1.0 - bar);
	// Wand: Erde mit liegenden Bändern aus Fels und Geröll, zum Wasser hin
	// nass und dunkel.
	float strata = noise2(vec2(v_world.y * 70.0, UV.y * 0.9 + side * 3.0));
	vec3 soil = mix(BANK_SOIL, BANK_ROCK, smoothstep(0.55, 0.75, strata));
	soil *= mix(0.75, 1.15, noise2(v_world.xz * 30.0));
	soil = mix(soil, BANK_SOIL_DARK, (1.0 - smoothstep(0.0, 0.06, above)) * 0.8);
	vec3 bank = terrain_col * mix(1.0, 0.72, 1.0 - top);
	bank = mix(bank, gravel, bar);
	bank = mix(bank, soil, cut);
	// Nasser Saum über den QUERVERSATZ zur Uferlinie (dieselbe wie im Band),
	// nicht als Höhenfenster: auf flacher Aue steigt das Ufer kaum, ein
	// Höhenfenster deckte dort die ganze Böschung (README Look E, verworfen).
	float rim = clamp(WET_RIM_SHARE * v_water_half, WET_RIM_MIN, WET_RIM_MAX);
	float wet = (1.0 - smoothstep(0.0, rim, abs(v_off) - shore))
		* (1.0 - smoothstep(0.5 * WET_RIM_HEIGHT, WET_RIM_HEIGHT, above)) * (1.0 - bar);
	// 0,75 statt 0,6: der dunkle Saum las sich als Konturring (Gremium 3, 2e).
	bank *= mix(1.0, 0.75, wet);

	// Bett unter Wasser: das gemeinsame Bett (water_bed_color), im
	// Flachwasser am Gleithang Kies. Den Wasserkörper malt das Band darüber
	// mit der gemeinsamen Deckkraft-Rampe; der frühere eigene Beer-Lambert
	// hier färbte den Thalweg fast schwarz und den Rand hell.
	float d = max(v_depth, 0.0);
	// Kies unter Wasser gedämpft (0,5 statt 0,8): hell durchscheinend las er
	// sich als zweite, innere Rinne (Gremium 4, Befund 4).
	vec3 under = mix(river_gravel(v_world.xz, 1.0, footprint), water_bed_color, smoothstep(0.0, BED_SHALLOW, d));
	// Ab Tiefe 0, nicht schon darunter: trockene Spalten tragen Tiefe ≤ 0
	// (CorridorProfile), ein Fuß unter dem Wasserspiegel genau 0. Mit
	// smoothstep(−0,002, …) war er dort zu 26 % „unter Wasser“ und zeichnete
	// die Außenflanke des Uferwalls deckend in Bettfarbe mit Deckel-Tiefe:
	// der Sägezahn am Außenbogen (Gremium 3/4, Befund 1).
	float submerged = smoothstep(0.0005, 0.004, v_depth);
	vec3 col = mix(bank, under, submerged);
	col *= cloud_light(v_world, u_time);

	ALBEDO = col;
	ROUGHNESS = mix(mix(mix(0.92, 0.55, gravel_wet * bar), 0.45, wet), 1.0, submerged);
	SPECULAR = mix(mix(0.3, 0.5, max(wet, gravel_wet * bar)), 0.0, submerged);
	// Kiesel als Normalen-Rauschen auf der Bank, nur wo sie Pixel tragen.
	float near = 1.0 - smoothstep(0.01, 0.04, footprint);
	vec2 pg = vec2(noise2(v_world.xz * 140.0 + 3.1), noise2(v_world.xz * 140.0 + 7.7)) - 0.5;
	vec3 n2 = normalize(n_ws + vec3(pg.x, 0.0, pg.y) * 0.35 * bar * near * (1.0 - submerged));
	NORMAL = normalize(mat3(VIEW_MATRIX) * n2);

	float a = clamp(v_alpha, 0.0, 1.0);
	// Ufer und Bett erst bei fast voller Sichtbarkeit (Gremium 4, Befund 2b):
	// einwachsende und versiegende Arme bekamen sonst schon als dünner Faden
	// eine Böschung samt Erd-Wand.
	float presence = smoothstep(CORRIDOR_PRESENCE_LO, CORRIDOR_PRESENCE_HI, a);
	float edge = 1.0 - smoothstep(1.0 - EDGE_FADE, 1.0, across);
	// Über Wasser deckt der Korridor nur, wo er etwas zeigt: Wand am
	// Prallhang, nasser Saum. Sonst scheint das Gelände durch (es liegt dort
	// ohnehin fast auf der Böschung, samt Sand der Bank); die Makrofarbe
	// allein ist nicht das fertig schattierte Gelände und las sich grau.
	float shows = max(max(cut, wet * 0.85), bar);
	float alpha = presence * edge * mix(shows, 1.0, submerged);
	float share = ribbon_outgoing ? 1.0 - ribbon_blend : ribbon_blend;
	if (share < 1.0) {
		alpha = 1.0 - pow(1.0 - clamp(alpha, 0.0, FADE_CAP), max(share, 0.0));
	}
	// Unsichtbares schreibt keine Tiefe: sonst schnitte der einblendende
	// Stand (Blende 0) das ausblendende Wasser ab (Review Neon Nr. 4).
	// Der aktuelle Stand teilt sich in Ufer (mit Tiefe) und Bett (ohne).
#ifdef CORRIDOR_DRY
	alpha *= step(submerged, 0.5);
#endif
#ifdef CORRIDOR_WET
	alpha *= step(0.5, submerged);
#endif
	if (alpha < 0.01) {
		discard;
	}
	ALPHA = alpha;

	vec3 cam = CAMERA_POSITION_WORLD;
	vec3 lid_w = corridor_lid_point_ref(v_world, v_lid, cam, v_world.y + max(v_depth, 0.0));
	LIGHT_VERTEX = (VIEW_MATRIX * vec4(lid_w, 1.0)).xyz;
	SUN_BAKE_FRAGMENT(lid_w)
}
