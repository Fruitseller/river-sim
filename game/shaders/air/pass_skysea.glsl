// Luft-Pass von „Licht und Luft" mit den Wolken aus „Wolken und offenes
// Meer" (#341, `RS_SKYSEA=1`, docs/look-hillclimb/341-gen/README.md; ohne
// den Schalter läuft pass.glsl; ausgeführt von scripts/AirEffect.gd):
// EIN Compute-Pass über Farbe und Tiefe des fertigen
// 3D-Bilds (nach den transparenten Flächen, vor Tiefenschärfe und
// Tonemapping, in interner Auflösung). Er ersetzt Godots exponentiellen Nebel
// und die Wolken-Ebenen über dem Kamm:
//   1. Luftperspektive: Durchlass und eingestreutes Licht der Luft zwischen
//      Kamera und Fläche (air_model.gdshaderinc, dieselbe Formel wie der
//      Himmel). Die Sonne streut nur, wo die Luft in der Sonne steht: der
//      Strahl wird gegen die Schattenkarte des Geländes (SunBake) geprüft.
//   2. Kumulus als Volumen: ein Strahl durch die Wolkenschicht. Die
//      Wolkenkarte (cloud_map_skysea.glsl) gibt Grundriss und Höhe jedes Turms,
//      flache Basis; ein 3D-Rauschen wölbt Seiten und Kuppe zu Quellkuppen
//      und franst den Rand aus. Dicht wie echter Kumulus (der Rand ist eine
//      Fläche, kein Nebel); Licht nach Beer mit Abgriffen zur Sonne, die die
//      Kuppen einander beschatten lassen.
//   3. Wolkenschatten in der Luft: wo eine Wolke die Sonne nimmt, streut die
//      Luft darunter kein Sonnenlicht (Schattensäulen über dem Meer).
// Air.gd setzt `#version` und air_model.gdshaderinc davor.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(set = 0, binding = 0, rgba16f) uniform restrict image2D color_image;
layout(set = 0, binding = 1) uniform sampler2D depth_tex;
layout(set = 0, binding = 2) uniform sampler2D cloud_map;     // kachelnd, mit Mips
layout(set = 0, binding = 3) uniform sampler3D cloud_noise;   // kachelnd
layout(set = 0, binding = 4) uniform sampler2D shadow_tex;    // SunBake: R Schattenhöhe

// AirEffect.gd `_render_callback` schreibt dieselbe Reihenfolge (std140, nur
// mat4 und vec4).
layout(set = 0, binding = 5, std140) uniform Params {
	mat4 cam;          // Kamera → Welt
	vec4 proj;         // x tan(fov/2)·Seitenverhältnis, y tan(fov/2), z near, w far
	vec4 size;         // xy interne Bildgröße, zw Kehrwert
	vec4 sun_dir;      // xyz zur Sonne, w Schattenkarte gültig (0/1)
	vec4 beta_r;       // xyz Rayleigh, w Skalenhöhe
	vec4 beta_m;       // xyz Mie, w Skalenhöhe
	vec4 air_sun;      // xyz Bestrahlung der Luft, w Anisotropie
	vec4 fill;         // xyz isotroper Zuschlag, w Meeresspiegel (Welt-Y)
	vec4 far_fade;     // x Beginn, y Ende der Blende zum Horizont, z Weltgröße, w Schatten-Abgriffe
	vec4 cloud_alt;    // x Basis (Welt-Y), y Dicke, z Kachelgröße der Karte, w Bedeckung
	vec4 cloud_shape;  // xy Radius der ausgedünnten Zone, z Rest dort, w Dichte
	vec4 cloud_drift;  // xy Drift der Karte, z Detailskala, w frei
	vec4 cloud_sun;    // rgb Sonnenlicht auf den Wolken, w Reichweite (Welteinheiten)
	vec4 cloud_amb;    // rgb Himmelslicht auf den Wolken, w Schritte
	vec4 cloud_form;   // x Randtiefe, y Quellkuppen, z Fransen (Welteinheiten), w Wolkenschatten
} p;

// Kleinster Schritt durch eine Wolke (Welteinheiten) und Zuwachs je Einheit
// Abstand zur Kamera. Ohne Versatz je Pixel: der Eintritt in die Wolke wird
// eingekreist (s. main), ein Versatz stünde als Korn im Bild.
const float CLOUD_STEP_MIN = 0.12;
const float CLOUD_STEP_GROW = 0.008;
// Außerhalb einer Wolke: Vielfaches des Schritts.
const float CLOUD_SKIP = 5.0;
// Strecke (Welteinheiten) vor dem Gelände, auf der eine Wolke ausdünnt.
const float CLOUD_CONTACT = 2.0;


Air air() {
	return Air(p.beta_r.xyz, p.beta_r.w, p.beta_m.xyz, p.beta_m.w, p.air_sun.xyz, p.air_sun.w,
		p.fill.xyz, p.fill.w);
}

// Festes Rauschen je Pixel (Jimenez 2014): versetzt die Abgriffe gegen die
// Schattenkarte, steht im Bild still.
float ign(vec2 px) {
	return fract(52.9829189 * fract(dot(px, vec2(0.06711056, 0.00583715))));
}

// Anteil in der Sonne an `pos` (Geländeschatten aus der Schattenkarte).
// Weich statt Ja/Nein: mit wenigen Abgriffen je Strahl zeichnete der harte
// Test jeden Grat als scharfen Strahl über das Meer (Gegenlicht, #341). Am
// Rand des Quadrats endet die Karte, dort laufen die Schatten aus.
float sun_lit(vec3 pos) {
	vec2 uv = pos.xz / p.far_fade.z + 0.5;
	if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return 1.0;
	}
	float lit = smoothstep(-0.6, 0.6, pos.y + 0.05 - textureLod(shadow_tex, uv, 0.0).r);
	vec2 edge = min(uv, 1.0 - uv);
	return mix(1.0, lit, smoothstep(0.0, 0.05, min(edge.x, edge.y)));
}

// Im Schatten der Luft bleibt Licht, das andere Luft schon gestreut hat
// (Mehrfachstreuung); die Einfachstreuung allein machte ihn zu dunkel.
const float AIR_SHADOW_FLOOR = 0.35;

// Karte an `xz`: x Deckung (0 … 1), y Zellen der Quelltürme. `margin` hebt
// den Kartenwert an (vorsichtige Vorprüfung auf groben Stufen).
vec2 cover_at(vec2 xz, float lod, float margin) {
	vec2 m = textureLod(cloud_map, air_cloud_uv(xz, p.cloud_drift.xy, p.cloud_alt.z), lod).rg;
	return vec2(air_cloud_cover(m.x + margin, xz, p.cloud_alt.w, p.cloud_shape.xy, p.cloud_shape.z), m.y);
}

// Wo das Gelände bis an die Wolkenbasis reicht, löst sich die Wolke auf:
// sonst klebten dichte Kumuli als weiße Keile an den Berghängen. Gelesen
// wird die Schattenhöhe von SunBake (mindestens die Geländehöhe), über
// einige Einheiten gemittelt, damit der Schnitt nicht der Höhenlinie folgt.
float ground_clear(vec2 xz) {
	if (p.sun_dir.w < 0.5) {
		return 1.0;
	}
	vec2 uv = xz / p.far_fade.z + 0.5;
	vec2 e = vec2(4.0, -4.0) / p.far_fade.z;
	float g = 0.25 * (textureLod(shadow_tex, uv + e.xx, 0.0).r + textureLod(shadow_tex, uv + e.xy, 0.0).r
	                + textureLod(shadow_tex, uv + e.yx, 0.0).r + textureLod(shadow_tex, uv + e.yy, 0.0).r);
	vec2 edge = min(uv, 1.0 - uv);
	g = mix(-1e3, g, smoothstep(0.0, 0.03, min(edge.x, edge.y)));
	return 1.0 - smoothstep(p.cloud_alt.x - 6.0, p.cloud_alt.x - 1.5, g);
}

// Höhe der Kuppe über der Basis (Anteil der Schichtdicke): wächst mit der
// Deckung schnell an (steile Flanken statt Watte-Kuppeln), die Zellen der
// Karte heben einzelne Türme über ihre Nachbarn.
float cloud_top(vec2 m) {
	return (0.26 + 0.74 * pow(m.x, 0.5)) * (0.5 + 0.5 * smoothstep(0.35, 0.85, m.y));
}

// Dichte an `pos`; `detail` nimmt das 3D-Rauschen dazu (für die fernen
// Abgriffe zur Sonne reicht die grobe Form). `rel` ist die Höhe relativ zur
// Kuppe über dieser Stelle (0 Basis, 1 Kuppe).
//
// Die Form als Abstand: `inside` ist, wie tief (Welteinheiten) der Punkt in
// der Wolke steckt, gemessen zur Kuppe, zur Basis und zum Rand des
// Grundrisses. Das Rauschen verschiebt diese Fläche: Quellkuppen an Seiten
// und Kuppe (nicht an der Basis, die bleibt flach), Fransen nur am Rand.
float cloud_density(vec3 pos, float lod, float step_len, bool detail, out float rel) {
	rel = 0.0;
	float h = (pos.y - p.cloud_alt.x) / p.cloud_alt.y;
	if (h <= 0.0 || h >= 1.0) {
		return 0.0;
	}
	vec2 m = cover_at(pos.xz, lod, 0.0);
	if (m.x <= 0.0) {
		return 0.0;
	}
	if (detail) {
		m.x *= ground_clear(pos.xz);
		if (m.x <= 0.0) {
			return 0.0;
		}
	}
	float top = cloud_top(m);
	rel = h / top;
	if (rel >= 1.35) {
		return 0.0;
	}
	float thick = p.cloud_alt.y;
	// Die Basis ist schmaler als der Bauch: an der Unterkante zieht der Rand
	// ein, darüber wölben sich die Flanken vor (sonst lag jede Wolke als
	// flache Scheibe mit glatter Unterkante auf dem Meer).
	float tuck = (1.0 - smoothstep(0.0, 0.3, rel)) * 0.45 * p.cloud_form.x;
	float inside = min(min(m.x * p.cloud_form.x - tuck, (top - h) * thick), h * thick * 4.0);
	float up = smoothstep(0.03, 0.3, rel);
	if (detail) {
		vec3 q = (pos + vec3(p.cloud_drift.x, 0.0, p.cloud_drift.y)) * p.cloud_drift.z;
		vec2 n = textureLod(cloud_noise, q, 0.0).rg;
		// Schritte, die gröber sind als das Rauschen, lesen sein Mittel.
		float coarse = clamp(step_len * p.cloud_drift.z * 4.0 - 0.5, 0.0, 1.0);
		float billow = mix(n.x, 0.5, coarse);
		// Nur nach innen: nach außen gewölbt stieße die Kuppe an den Rand des
		// Grundrisses (Deckung 0) und stünde dort als Wand.
		inside -= (1.0 - billow) * p.cloud_form.y * up;
		if (inside < p.cloud_form.z * 1.5) {
			float w = textureLod(cloud_noise, q * 3.1 + 0.37, 0.0).g;
			w = mix(w, 0.5, clamp(step_len * p.cloud_drift.z * 12.0 - 0.5, 0.0, 1.0));
			inside -= (1.0 - w) * p.cloud_form.z * (1.0 - smoothstep(0.0, p.cloud_form.z * 1.5, inside));
		}
	} else {
		inside -= 0.45 * p.cloud_form.y * up;
	}
	// Dünner Saum statt weicher Watte: die Dichte steigt auf einem Bruchteil
	// einer Welteinheit voll an.
	return smoothstep(0.0, 0.25, inside) * p.cloud_shape.w;
}

// Sonnenlicht nach der Wolkenschicht an `pos` (unter der Basis): 1 frei,
// klein im Wolkenschatten. Grob gelesen wie der Schatten auf dem Gelände.
float cloud_shadow(vec3 pos) {
	float mid = p.cloud_alt.x + p.cloud_alt.y * 0.35;
	if (pos.y >= mid || p.cloud_amb.w <= 0.0) {
		return 1.0;
	}
	vec2 at = pos.xz + p.sun_dir.xz / max(p.sun_dir.y, 0.05) * (mid - pos.y);
	float cov = cover_at(at, 2.0, 0.0).x;
	float near = smoothstep(AIR_CLOUD_NEAR.x, AIR_CLOUD_NEAR.y, length(vec3(at.x, mid, at.y) - p.cam[3].xyz));
	// Schwächer als auf dem Boden: die Luft unter der Wolke bekommt
	// Streulicht aus der besonnten Luft daneben. Voll gerechnet zog die
	// schräg durchblickte Schattensäule jeden Wolkenschatten auf dem Meer
	// zu einem großen, weichen Fleck aus (Bewerter: „wie Schmutz“).
	return 1.0 - smoothstep(0.2, 0.5, cov) * p.cloud_form.w * 0.35 * near;
}

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	if (c.x >= int(p.size.x) || c.y >= int(p.size.y)) {
		return;
	}
	vec4 color = imageLoad(color_image, c);
	vec3 col = color.rgb;
	float depth = texelFetch(depth_tex, c, 0).r;
	vec2 ndc = (vec2(c) + 0.5) * p.size.zw * 2.0 - 1.0;
	vec3 ray = vec3(ndc.x * p.proj.x, -ndc.y * p.proj.y, -1.0);
	vec3 dir = normalize(mat3(p.cam) * ray);
	vec3 origin = p.cam[3].xyz;
	vec3 sun = p.sun_dir.xyz;
	Air a = air();
	float jitter = ign(vec2(c));

	// Tiefe 0 = Himmel (umgekehrtes Z); sonst Abstand zur Fläche.
	bool is_sky = depth <= 0.0;
	float dist = 1e6;
	if (!is_sky) {
		float zv = p.proj.z * p.proj.w / (depth * (p.proj.w - p.proj.z) + p.proj.z);
		dist = zv * length(ray);
		// Anteil der Strecke in der Sonne: wenige Abgriffe gegen die
		// Schattenkarte, dichter zur Fläche hin (dort liegt die dichte Luft).
		float lit = 1.0;
		int taps = int(p.far_fade.w);
		if (taps > 0 && p.sun_dir.w > 0.5) {
			lit = 0.0;
			for (int i = 0; i < taps; i++) {
				float t = 1.0 - (float(i) + jitter) / float(taps);
				vec3 tap = origin + dir * dist * (1.0 - t * t);
				lit += sun_lit(tap) * cloud_shadow(tap);
			}
			lit = mix(AIR_SHADOW_FLOOR, 1.0, lit / float(taps));
		}
		vec3 trans;
		vec3 scatter;
		air_segment(a, origin, dir, dist, sun, lit, trans, scatter);
		col = col * trans + scatter;
		// Das Meer endet an der fernen Schnittebene; bis dorthin blendet es in
		// die Luft des Horizonts, die der Himmel dahinter zeigt.
		float far = smoothstep(p.far_fade.x, p.far_fade.y, dist);
		if (far > 0.0) {
			col = mix(col, air_sky(a, normalize(vec3(dir.x, 0.0, dir.z)), sun), far);
		}
	}

	// Wolkenschicht.
	float max_steps = p.cloud_amb.w;
	if (max_steps > 0.0 && abs(dir.y) > 1e-4) {
		float base = p.cloud_alt.x;
		float t0 = (base - origin.y) / dir.y;
		float t1 = (base + p.cloud_alt.y - origin.y) / dir.y;
		float enter = max(min(t0, t1), 0.0);
		float leave = min(max(t0, t1), min(dist, p.cloud_sun.w));
		if (leave > enter) {
			float texel = p.cloud_alt.z / float(textureSize(cloud_map, 0).x);
			float trans = 1.0;
			vec3 lum = vec3(0.0);
			float t_mean = 0.0;
			float t_weight = 0.0;
			float mu = dot(dir, sun);
			// Vorwärtsstreuung hellt den Rand zur Sonne hin auf.
			float phase = 0.8 + 1.2 * air_phase_m(mu, 0.55);
			// Schrittweite wächst mit dem Abstand; in der Wolke so fein, dass
			// ein Schritt nur einen Teil des Lichts schluckt, außerhalb weit.
			// Auch aus großer Höhe mindestens ein Dutzend Abgriffe in der Schicht.
			float span = (leave - enter) / 14.0;
			float t = enter;
			float t_free = enter;
			bool inside = false;
			for (float i = 0.0; i < max_steps && t < leave && trans > 0.02; i += 1.0) {
				float dt = min(max(CLOUD_STEP_MIN, CLOUD_STEP_GROW * t), span);
				vec3 pos = origin + dir * t;
				float lod = clamp(log2(dt / texel), 0.0, 2.5);
				// Keine Wolke über dieser Stelle (grob gelesen, mit Rand):
				// weit springen.
				if (cover_at(pos.xz, min(lod + 2.0, 4.0), 0.08).x <= 0.0) {
					t_free = t;
					inside = false;
					t += dt * CLOUD_SKIP;
					continue;
				}
				float rel;
				float d = cloud_density(pos, lod, dt, true, rel);
				if (d <= 0.0) {
					t_free = t;
					inside = false;
					t += dt;
					continue;
				}
				float ts = t;
				if (!inside) {
					// Eintritt: die Oberfläche zwischen dem letzten freien
					// Abgriff und diesem einkreisen. Alle Pixel beginnen damit
					// AN der Wolke statt auf ihrem Schrittraster; das nimmt
					// Höhenlinien und Korn aus dem Bild.
					float lo = t_free;
					for (int k = 0; k < 5; k++) {
						float mid = 0.5 * (lo + ts);
						float r2;
						if (cloud_density(origin + dir * mid, lod, dt, true, r2) > 0.0) {
							ts = mid;
						} else {
							lo = mid;
						}
					}
					// Erster Abgriff knapp hinter der Oberfläche: die Wolke ist so
					// dicht, dass ihr Licht aus der äußersten Schicht kommt.
					ts += min(dt * 0.5, 0.12);
					pos = origin + dir * ts;
					d = cloud_density(pos, lod, dt, true, rel);
					inside = true;
				}
				t = ts + dt;
				if (d <= 0.0) {
					continue;
				}
				// Optische Tiefe zur Sonne: fünf Abgriffe mit wachsendem Abstand,
				// die ersten beiden mit dem Detailrauschen: so werfen die
				// Quellkuppen Schatten aufeinander (Blumenkohl statt Watte).
				float od = 0.0;
				float s = 0.18;
				vec3 lp = pos;
				for (int k = 0; k < 5; k++) {
					lp += sun * s;
					float unused;
					od += cloud_density(lp, lod + float(k) * 0.4, s, k < 2, unused) * s;
					s *= 1.9;
				}
				// Beer plus flachere Anteile für die Mehrfachstreuung im Inneren
				// (Wrenninge 2013, drei Oktaven): die Schattenseite bleibt grau,
				// nicht schwarz.
				float beer = exp(-od) * 0.55 + exp(-od * 0.15) * 0.30 + exp(-od * 0.04) * 0.15;
				// Himmelslicht: von oben; an der Basis sieht die Wolke das
				// dunkle Meer, auf der Kuppe den Himmel.
				float sky = mix(0.3, 1.15, clamp(rel, 0.0, 1.0));
				// Wolken im Bergschatten (Täler, Leeseiten) bekommen keine Sonne.
				float terrain_lit = p.sun_dir.w > 0.5 ? sun_lit(pos) : 1.0;
				vec3 light = p.cloud_sun.rgb * beer * phase * terrain_lit + p.cloud_amb.rgb * sky;
				// Weicher Kontakt: kurz vor dem Gelände (Gipfel in der Wolke)
				// dünnt sie aus, statt als harter Keil am Hang zu kleben.
				d *= smoothstep(0.0, CLOUD_CONTACT, dist - ts);
				float absorb = 1.0 - exp(-d * dt);
				lum += trans * absorb * light;
				t_mean += trans * absorb * ts;
				t_weight += trans * absorb;
				trans *= 1.0 - absorb;
			}
			if (t_weight > 0.0) {
				// Luft vor der Wolke, am mittleren Abstand ihres Lichts.
				float t_cloud = t_mean / t_weight;
				vec3 air_t;
				vec3 air_s;
				air_segment(a, origin, dir, t_cloud, sun, 1.0, air_t, air_s);
				// Ferne Wolken gehen in den Horizont über wie das Meer.
				// Nahe Wolken blenden aus: eine Kamera in der Wolkenschicht
				// (Tal-Ansicht) sähe sonst eine Wand aus Watte vor der Küste.
				float opacity = (1.0 - trans) * (1.0 - smoothstep(p.cloud_sun.w * 0.5, p.cloud_sun.w * 0.95, t_cloud))
					* smoothstep(AIR_CLOUD_NEAR.x, AIR_CLOUD_NEAR.y, t_cloud);
				vec3 cloud = lum / max(1.0 - trans, 1e-4) * air_t + air_s;
				col = mix(col, cloud, opacity);
			}
		}
	}
	imageStore(color_image, c, vec4(col, color.a));
}
