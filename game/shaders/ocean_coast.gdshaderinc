// Offenes Meer und Küste aus dem Abstandsfeld (#341 Küste und Meer).
// Eingebunden NUR von ocean.gdshader (braucht dessen Uniforms und Helfer);
// läuft, solange `coast_enabled` (scripts/CoastField.gd hat ein Feld).
//
// Was bis E1 sofort künstlich wirkte und hier die Ursache verliert:
// - Brandung als Treppe und Kamm: Abstand und Neigung kamen aus der Zelle.
//   Jetzt liest alles den euklidischen Abstand zur Küstenlinie (coast_tex),
//   jede Schwelle ist über fwidth geglättet.
// - Gleichförmige Schaumbänder: die Brecher sind Kämme einer Dünung, deren
//   Phase den Isolinien des Abstands folgt. Sie laufen zur Küste, ziehen sich
//   im Flachen zusammen, brechen erst im Flachen und hinterlassen Schaum,
//   der als Geflecht (Zellwände) zerfällt.
// - Türkiser Leuchtrand: Wasserfarbe aus Absorption über einem sichtbaren
//   Meeresgrund (Sand, Seegras, Fels, Sandriffe) statt aus einer Farbrampe.
// - Totes Meer: was die Windsee unter der Pixelgröße verliert, geht als
//   Rauheit weiter (der Glanz bleibt bis zum Horizont), dazu Böenflecken.
//
// Alle Werte hier sind Geschmack (Darstellung), keine Sim-Kalibrierung.

// Dünung: Kammabstand an der Küste und Weite, über die er sich verdoppelt.
const float SWELL_SPACING = 0.27;
const float SWELL_SPAN = 2.2;
const float SWELL_SLOPE = 0.04;      // Neigung der Dünung an der Küste
// Brandungszone: Breite (Welteinheiten) bei offener Küste.
// Sechs Richtungen im Abstand von 60° für den Abgriff der Exposition.
const vec2 EXPOSURE_DIRS[6] = vec2[](vec2(1.0, 0.0), vec2(0.5, 0.8660254), vec2(-0.5, 0.8660254),
                                     vec2(-1.0, 0.0), vec2(-0.5, -0.8660254), vec2(0.5, -0.8660254));
const float SURF_WIDTH = 1.2;
const float SWASH_WIDTH = 0.05;
// Wasser: Extinktion je Welteinheit Lichtweg (R, G, B) und Eigenfarbe.
const vec3 SEA_EXTINCTION = vec3(4.6, 0.72, 0.42);
const vec3 SEA_BODY = vec3(0.005, 0.034, 0.058);
const vec3 SEA_SHALLOW_TINT = vec3(0.020, 0.200, 0.235);
const vec3 BED_SAND = vec3(0.64, 0.60, 0.44);
const vec3 BED_GRASS = vec3(0.050, 0.072, 0.040);
const vec3 BED_ROCK = vec3(0.20, 0.19, 0.17);
const vec3 BED_MUD = vec3(0.075, 0.085, 0.060);
const vec3 FOAM_COLOR = vec3(0.92, 0.94, 0.94);

// Debug-Ansicht (RS_COAST_DEBUG): 1 Abstand, 2 Brechen, 3 Schaum, 4 Tiefe.
uniform int coast_debug = 0;

struct OceanDerivs {
	float d;      // Abstand zur Küste (Welteinheiten)
	float fw_d;   // dessen Änderung je Pixel
};

struct OceanSurface {
	vec3 albedo;
	vec3 normal_vs;
	float roughness;
	float specular;
};

OceanDerivs ocean_coast_derivs(vec2 p) {
	OceanDerivs o;
	o.d = coast_distance(p);
	o.fw_d = max(fwidth(o.d), 1e-5);
	return o;
}

vec2 sea_hash22(vec2 p) {
	return vec2(hash21(p), hash21(p + vec2(17.31, 5.17)));
}

// Schaumgeflecht: Wände eines Zellmusters (F2 − F1 nach Worley), 1 auf der
// Wand, 0 im Loch. Gebrochener Schaum zerreißt genau so in ein Netz.
float foam_cells(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	float f1 = 8.0;
	float f2 = 8.0;
	for (int y = -1; y <= 1; y++) {
		for (int x = -1; x <= 1; x++) {
			vec2 o = vec2(float(x), float(y));
			vec2 r = o + 0.1 + 0.8 * sea_hash22(i + o) - f;
			float dd = dot(r, r);
			if (dd < f1) {
				f2 = f1;
				f1 = dd;
			} else if (dd < f2) {
				f2 = dd;
			}
		}
	}
	return 1.0 - smoothstep(0.0, 0.32, sqrt(f2) - sqrt(f1));
}

// Geflecht, mit der Strömung `flow` (Welteinheiten je Phase) verfrachtet:
// zwei um eine halbe Periode versetzte Abgriffe überblenden (Flow-Map-
// Verfahren), sonst verzerrte die Verfrachtung das Muster ohne Ende. Unter
// der Pixelgröße geht es in seinen Mittelwert über.
float foam_lace(vec2 p, vec2 flow, float t, float scale, float footprint) {
	float fade = smoothstep(0.25, 0.7, footprint * scale);
	if (fade >= 1.0) {
		return 0.42;
	}
	float ph0 = fract(t);
	float ph1 = fract(t + 0.5);
	float a = foam_cells((p - flow * ph0) * scale);
	float b = foam_cells((p - flow * ph1) * scale + vec2(7.3, 2.1));
	float w = 1.0 - abs(2.0 * ph0 - 1.0);
	float lace = mix(b, a, w);
	// Feinere zweite Lage, nur wo sie noch aufgelöst wird.
	float fine_fade = smoothstep(0.25, 0.7, footprint * scale * 2.3);
	if (fine_fade < 1.0) {
		float c = foam_cells((p - flow * ph0) * scale * 2.3 + vec2(3.1, 9.4));
		float e = foam_cells((p - flow * ph1) * scale * 2.3 + vec2(1.7, 4.2));
		lace = mix(lace, lace * mix(e, c, w) * 1.6, 0.5 * (1.0 - fine_fade));
	}
	return mix(clamp(lace, 0.0, 1.0), 0.42, fade);
}

// Windsee: die Rausch-Oktaven des alten Wegs (ocean_wave_grad, lesen sich
// als unregelmäßige, in der Perspektive gestreckte Wellenfelder), dazu Böen.
// Was eine Oktave unter der Pixelgröße verliert, geht als Neigungsvarianz in
// `lost` und von dort in die Rauheit: der Glanz bleibt bis zum Horizont.
vec2 sea_wind_grad(vec2 p, float footprint, float t, out float lost) {
	vec2 g = ocean_wave_grad(p, footprint, t);
	lost = 0.0;
	float freq = water_ocean_wave_frequency;
	float amp = water_ocean_wave_amplitude;
	for (int o = 0; o < 4; o++) {
		float fade = calib_window(water_ocean_wave_fade_lo, water_ocean_wave_fade_hi, footprint * freq);
		lost += amp * amp * fade * 2.0;
		freq *= water_ocean_wave_lacunarity;
		amp *= water_ocean_wave_gain;
	}
	float gust = 0.6 + 0.8 * noise2(p * 0.045 + vec2(t * 0.004, 0.0));
	lost *= gust * gust;
	return g * gust;
}

float sea_fbm(vec2 p) {
	return 0.55 * noise2(p) + 0.30 * noise2(p * 2.13 + 7.1) + 0.15 * noise2(p * 4.37 + 3.3);
}

OceanSurface ocean_coast(vec2 p, float h_shelf, float footprint, OceanDerivs od,
		mat4 view_matrix, vec3 view, bool inside) {
	float t = u_time;
	float d = max(od.d, 0.0);
	vec2 g_coast = coast_gradient(p, 0.2);
	vec2 seaward = length(g_coast) > 1e-5 ? normalize(g_coast) : vec2(0.0, 1.0);
	// Auf der Mittelachse des Feldes springt die Richtung zur Küste: dort
	// knicken die Kämme. Ihre Neigung und ihr Schaum blenden dort aus, sonst
	// steht ein dunkler Keil vor jeder Landspitze.
	float ridge_clean = smoothstep(0.55, 0.9, length(g_coast));
	// Geglättete Richtung für alles, was entlang der Küste weich bleiben muss:
	// die feine springt an den Mittelachsen von Buchten (Voronoi-Kanten des
	// Felds), und was an ihr nachschlägt, zöge dort gerade Keile ins Wasser.
	vec2 g_soft = coast_gradient(p, 1.2);
	vec2 seaward_soft = length(g_soft) > 1e-5 ? normalize(g_soft) : vec2(0.0, 1.0);
	// Verlässlichkeit dieser Richtung: auf der Mittelachse zeigt sie ins Leere.
	float soft_conf = smoothstep(0.3, 0.75, length(g_soft));
	// Wie offen die Küste liegt: wächst der Abstand in irgendeiner Richtung
	// über 2,5 Einheiten voll mit, liegt offene See davor; in Buchten und vor
	// Gegenufern nicht. Das Maximum über feste Richtungen ist stetig; ein
	// Abgriff entlang der Seewärts-Richtung sprang an deren Mittelachsen und
	// zog dunkle Keile ins Flachwasser. Jenseits der Brandung (d > 5) unnötig.
	float exposure = 1.0;
	if (d < 5.0) {
		exposure = 0.0;
		for (int k = 0; k < 6; k++) {
			float ahead = coast_distance(p + EXPOSURE_DIRS[k] * 2.5);
			exposure = max(exposure, (ahead - d) / 2.5);
		}
		exposure = smoothstep(0.15, 0.85, clamp(exposure, 0.0, 1.0));
	}
	float near = 1.0 - smoothstep(1.2, 5.0, d);

	// Wassertiefe (Welteinheiten) über dem geglätteten Schelf.
	float depth = max(sea_level - h_shelf, 0.0) * coast_hscale;
	float depth_raw = depth;
	// Unregelmäßiger Schelf: Rinnen und Untiefen, damit das Flachwasser
	// nicht als gleich breiter Saum um jede Küste liegt.
	float deep_ref = water_ocean_depth_span * coast_hscale;
	float relief = sea_fbm(p * 0.13 + vec2(2.0, 7.0));
	depth *= mix(1.0, 0.35 + 1.3 * relief,
	             smoothstep(0.1, 1.0, d) * (1.0 - smoothstep(0.25, 0.7, depth / deep_ref)));
	// Die geglättete Schelfhöhe liegt an der Küste selbst noch über dem
	// Spiegel; ohne Mindestneigung stünde dort ein Band mit Tiefe null, durch
	// das der Grund ungefiltert als grauer Saum durchscheint.
	depth = max(depth, d * mix(0.22, 0.45, coast_noise(p * 0.6 + vec2(1.0, 8.0))));
	// Ab der Tiefe des offenen Meers (außerhalb des Gelände-Quadrats gilt
	// genau sie) nur noch Wasserkörper: sonst stünde der Rand des Quadrats
	// als Kante im Meer.
	float open_sea = smoothstep(0.55, 0.95, depth / deep_ref);
	// Mittlere Neigung des Schelfs zur Küste: Steilküste oder flacher Strand.
	float shelf = depth / (d + 0.8);
	float gentle = 1.0 - smoothstep(0.10, 0.35, shelf);

	// --- Dünung: Phase entlang der Isolinien des Abstands -----------------
	float along = coast_noise(p * 0.22 + vec2(3.1, 1.7));
	float dd = SWELL_SPAN * log(1.0 + d / SWELL_SPAN);     // gestauchter Abstand
	float dprime = 1.0 / (1.0 + d / SWELL_SPAN);
	// Phase: Isolinien plus Störung auf zwei Skalen, damit die Kämme nicht
	// als parallele Höhenlinien um die Küste liegen.
	float phase = dd / SWELL_SPACING + coast_shore_phase(p, t);
	float u = fract(phase);
	float fw_ph = od.fw_d * dprime / SWELL_SPACING + 1e-4;
	// Sätze: die Dünung kommt in Gruppen, Kämme sind nicht gleich hoch.
	float sets = 0.1 + 0.9 * noise2(vec2(phase * 0.6, along * 2.0));
	// Kämme brechen abschnittsweise: Peaks an verschiedenen Stellen der Linie.
	float segments = smoothstep(0.32, 0.62, noise2(p * 1.6 + vec2(floor(phase) * 3.17, 0.0)));
	float swell_amp = SWELL_SLOPE * near * mix(0.35, 1.0, exposure) * sets * mix(0.3, 1.0, segments)
	                * (1.0 + 1.2 * exp(-d / 0.9));
	float swell_fade = 1.0 - smoothstep(0.15, 0.45, fw_ph);
	// Steile Front, flacher Rücken: Neigung als Ableitung eines schiefen Profils.
	float s_front = smoothstep(0.78, 1.0, u);
	float profile_slope = mix(-0.5, 1.8, s_front) * (1.0 - smoothstep(0.985, 1.0, u));
	vec2 swell_grad = seaward * swell_amp * profile_slope * swell_fade * ridge_clean;

	// --- Windsee ------------------------------------------------------------
	float lost;
	vec2 wind_grad = sea_wind_grad(p, footprint, t, lost);
	// Im Schutz der Küste kleinere Windsee (Lee, Brandungszone).
	wind_grad *= mix(0.85, 1.0, smoothstep(0.0, 1.0, d));
	vec2 grad = wind_grad + swell_grad;

	// --- Brandung -----------------------------------------------------------
	float surf_w = SURF_WIDTH * mix(0.55, 1.2, gentle) * mix(0.3, 1.0, exposure)
	             * (0.65 + 0.7 * noise2(p * 0.15 + vec2(9.2, 4.4)));
	// Brechen beginnt am äußeren Rand der Zone und ist zur Küste hin voll.
	float breaking = 1.0 - smoothstep(0.35 * surf_w, surf_w, d);
	// Auch draußen über Untiefen (Sandbänke, Riffe) bricht die Dünung.
	breaking = max(breaking, (1.0 - smoothstep(0.03, 0.09, depth_raw)) * smoothstep(0.3, 0.8, d)
	                         * near * exposure);
	// Kammschaum: scharfe Vorderkante (u → 1), Schaum dahinter klingt ab.
	float behind = fract(phase + 0.02);
	float edge = smoothstep(0.0, 2.0 * fw_ph, behind);
	// Kern: geschlossenes Weiß direkt hinter der Front; Schleppe: Geflecht,
	// das mit dem Abstand zum Kamm ausdünnt. Zur Küste hin (gebrochene
	// Walze) werden beide breiter.
	float core = exp(-behind * mix(8.0, 2.6, breaking)) * edge;
	float trail = exp(-behind * mix(3.5, 1.1, breaking)) * edge;
	vec2 flow = -seaward * SWELL_SPACING;
	vec2 warp = vec2(noise2(p * 2.1), noise2(p * 2.1 + 5.3)) - 0.5;
	float lace = foam_lace(p + warp * 0.22, flow, phase, 13.0, footprint);
	float patches = smoothstep(0.25, 0.65, noise2(p * 1.3 + vec2(t * 0.05, 0.0)));
	// Gebrochene Walzen sind fleckig: große Löcher im Weißwasser.
	float holes = smoothstep(0.30, 0.55, noise2(p * 3.3 + vec2(floor(phase) * 5.1, t * 0.02)));
	core *= mix(1.0, 0.35 + 0.65 * holes, breaking);
	float crest_foam = max(core, trail * smoothstep(0.25, 0.75, lace + 0.25 * trail))
	                 * smoothstep(0.0, 0.35, breaking)
	                 * mix(segments * patches, 1.0, smoothstep(0.3, 0.9, breaking));
	// Jeder Kamm bricht nur abschnittsweise: unterbrochene Linien statt eines
	// geschlossenen Rings um die Küste.
	crest_foam *= mix(0.15, 1.0, segments);
	// Aus der Ferne (wenige Pixel je Kammabstand) wird jedes Kamm-Muster zum
	// grauen Mittelwert. Im Luftbild bleibt dort jede Brecherlinie eine
	// scharfe, unterbrochene weiße Linie: also nur die Vorderkante, gut ein
	// Pixel breit, ohne Schleppe und Geflecht.
	float far = smoothstep(0.03, 0.09, fw_ph);
	// Kurze Abschnitte statt durchgehender Ringe: ein geschlossener Kamm um
	// die Küste liest sich als Höhenlinie. Je Kamm und Ort eigenes Rauschen;
	// in der Mitte eines Abschnitts ist die Walze am breitesten.
	float dash_n = noise2(p * 1.9 + vec2(floor(phase) * 3.17, 1.0));
	float dash = smoothstep(0.38, 0.58, dash_n);
	float line_w = max(0.06, fw_ph * (1.0 + 4.0 * smoothstep(0.5, 0.95, dash_n)));
	// Weiß an der Front, nach hinten auslaufend (Schaum hinter der Walze).
	float crest_line = clamp(1.4 * exp(-behind / line_w) - 0.15, 0.0, 1.0) * edge * dash
	                 * smoothstep(0.0, 0.35, breaking) * mix(0.3, 1.0, breaking);
	crest_foam = mix(crest_foam, crest_line, far) * mix(0.25, 1.0, ridge_clean);
	// Erst wo selbst die Linien ineinanderlaufen, ihr Flächenanteil.
	float crest_mean = breaking * breaking * 0.3 * (0.45 + 0.55 * patches);
	crest_foam = mix(crest_foam, crest_mean, smoothstep(0.45, 0.8, fw_ph));
	// Restschaum über der ganzen Zone und knapp davor, als Geflecht; aus der
	// Ferne weg (er wäre nur noch ein grauer Schleier).
	float residual = lace * 0.42 * (1.0 - smoothstep(0.3 * surf_w, 1.3 * surf_w, d))
	               * smoothstep(0.45, 0.8, noise2(p * 0.9 + vec2(1.3, t * 0.03)))
	               * (1.0 - far);
	// Spülsaum: mit jedem Kamm aufbrandend, an der Linie selbst geschlossen.
	float swash = SWASH_WIDTH * (0.45 + 0.9 * coast_surge(p, t))
	            * mix(0.5, 1.2, gentle) * mix(0.6, 1.0, exposure);
	// Mindestens gut ein Pixel breit: aus der Ferne bleibt die Brandung eine
	// scharfe helle Linie am Ufer statt eines grauen Mittelwert-Bands.
	swash = max(swash, 1.3 * od.fw_d);
	float wash = 1.0 - smoothstep(swash - 0.5 * od.fw_d, swash + 0.5 * od.fw_d, d);
	// Längs der Küste wechselt die Brandung: offene Strände voll, geschützte
	// Buchten und Felsküsten nur stellenweise.
	float shore_var = smoothstep(0.2, 0.75, coast_noise(p * 0.35 + vec2(5.5, 2.2)));
	float shore_gain = mix(0.25, 1.0, exposure) * mix(0.45, 1.0, max(shore_var, gentle * exposure));
	wash *= mix(lace * 1.1 + 0.25, 1.0, 1.0 - smoothstep(0.0, swash * 0.6 + od.fw_d, d));
	wash *= mix(0.35, 1.0, shore_gain);
	float foam = clamp(max(max(crest_foam * shore_gain, residual), wash), 0.0, 1.0);
	// Kein Schaum, wo die Sedimentfahne das Wasser trübt (Mündung).
	float plume = inside ? sediment_plume(p) : 0.0;
	foam *= clamp(1.0 - plume * water_ocean_surf_plume_cut, 0.0, 1.0);

	// --- Normale, Rauheit -----------------------------------------------------
	grad *= 1.0 - 0.7 * foam;
	vec3 n_ws = normalize(vec3(-grad.x, 1.0, -grad.y));
	vec3 n_vs = normalize(mat3(view_matrix) * n_ws);
	float ndv = clamp(dot(n_vs, view), 0.0, 1.0);

	// --- Wasserkörper über dem Grund ---------------------------------------
	// Grund: Sand an der Küste und auf Riffen parallel zu ihr, Seegraswiesen
	// in Flecken weiter draußen, Fels an Steilküsten.
	float bars = smoothstep(0.25, 0.75, noise2(vec2(d * 2.0 / (0.9 + 0.5 * along), along * 4.0)));
	bars *= smoothstep(0.15, 0.6, d) * (1.0 - smoothstep(3.0, 5.5, d)) * (0.4 + 0.6 * gentle)
	      * smoothstep(0.3, 0.6, coast_noise(p * 0.4 + vec2(9.0, 1.0)));
	float grass = smoothstep(0.44, 0.60, sea_fbm(p * 0.30 + vec2(11.0, 2.0)))
	            * smoothstep(0.35, 1.2, d) * (1.0 - 0.8 * bars);
	float rock = smoothstep(0.25, 0.7, shelf) * (1.0 - smoothstep(0.4, 2.5, d))
	           * smoothstep(0.35, 0.6, sea_fbm(p * 1.1 + vec2(5.0, 8.0)));
	// Sand nur vor Stränden: das Sandgewicht am nächsten Küstenpunkt an Land.
	// Nur nah an der Küste, und dort weich: zwei Abgriffe längs der Küste.
	float beach = 0.0;
	if (inside && d < 0.9) {
		vec2 c = p - seaward_soft * (d + 0.12);
		vec2 along_dir = vec2(-seaward_soft.y, seaward_soft.x) * 0.25;
		beach = 0.5 * (texture(color_tex, grid_uv(c + along_dir)).a
		             + texture(color_tex, grid_uv(c - along_dir)).a);
	}
	beach = smoothstep(0.05, 0.5, beach);
	// Wo die Richtung zur Küste nicht trägt, griffe der Abgriff ins Wasser
	// oder ins Hinterland: dort ein neutraler Grund statt eines Schlammkeils.
	beach = mix(0.55, beach, soft_conf);
	float sandy = mix(0.55, beach, 1.0 - smoothstep(0.15, 0.9, d));
	vec3 bed = mix(BED_MUD, BED_SAND, sandy);
	bed = mix(bed, BED_GRASS, grass);
	bed = mix(bed, BED_ROCK, rock);
	bed *= 0.85 + 0.3 * noise2(p * 3.1);
	// Im Spülbereich nasser, dunklerer Sand.
	bed *= mix(0.72, 1.0, smoothstep(0.0, 0.5, d));
	float bed_depth = depth * (1.0 - 0.6 * bars);
	// Lichtweg: hinab und zurück, schräg gesehen länger.
	float path = (bed_depth + 0.04) * (1.0 + 1.0 / max(ndv, 0.25));
	vec3 trans = exp(-SEA_EXTINCTION * path) * (1.0 - open_sea);
	vec3 inscatter = mix(SEA_BODY, SEA_SHALLOW_TINT, exp(-depth * 1.3) * (1.0 - open_sea));
	vec3 water = bed * trans + inscatter * (1.0 - trans);
	// Sedimentfahne wie im alten Weg.
	if (plume > 0.0) {
		float streaks = noise2(p * water_ocean_shoal_scale * vec2(1.5, 3.0));
		water = mix(water, water_ocean_plume_color,
		            clamp(plume * (0.55 + 0.45 * streaks) * water_ocean_plume_opacity, 0.0, 1.0));
	}
	// Wellenfront vor dem Brechen: durchscheinend, heller Saum.
	water *= 1.0 + 0.18 * s_front * breaking * ridge_clean * (1.0 - smoothstep(0.3, 0.5, fw_ph));
	float fresnel = pow(1.0 - ndv, 5.0);
	water *= 1.0 - fresnel;
	// Schaum: gealterter Schaum ist dünner und lässt das Wasser durch.
	vec3 albedo = mix(water, FOAM_COLOR, foam);

	if (coast_debug == 1) {
		albedo = vec3(fract(d), fract(d * 0.1), od.d < 0.0 ? 1.0 : 0.0);
	} else if (coast_debug == 2) {
		albedo = vec3(breaking, surf_w, gentle);
	} else if (coast_debug == 3) {
		albedo = vec3(crest_foam, residual, wash);
	} else if (coast_debug == 4) {
		albedo = vec3(depth, shelf, exposure);
	} else if (coast_debug == 5) {
		albedo = vec3(ridge_clean, beach, 0.5 + 0.5 * seaward.x);
	} else if (coast_debug == 6) {
		albedo = vec3(0.5 + 0.5 * n_ws.x * 8.0, 0.5 + 0.5 * n_ws.z * 8.0, ndv);
	}
	OceanSurface o;
	o.albedo = albedo;
	o.normal_vs = n_vs;
	float r0 = 0.045;
	o.roughness = mix(sqrt(r0 * r0 + lost * 2.2), 0.55, foam);
	o.specular = mix(0.5, 0.25, foam);
	return o;
}
