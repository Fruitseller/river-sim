// Luft-Pass der experimentellen Variante „Licht und Luft" (#341,
// scripts/AirEffect.gd): EIN Compute-Pass über Farbe und Tiefe des fertigen
// 3D-Bilds (nach den transparenten Flächen, vor Tiefenschärfe und
// Tonemapping, in interner Auflösung). Er ersetzt Godots exponentiellen Nebel
// und die Wolken-Ebenen über dem Kamm:
//   1. Luftperspektive: Durchlass und eingestreutes Licht der Luft zwischen
//      Kamera und Fläche (air_model.gdshaderinc, dieselbe Formel wie der
//      Himmel). Die Sonne streut nur, wo die Luft in der Sonne steht: der
//      Strahl wird gegen die Schattenkarte des Geländes (SunBake) geprüft.
//   2. Kumulus als Volumen: ein Strahl durch die Wolkenschicht, Dichte aus
//      der Wolkenkarte (cloud_map.glsl) mal Höhenprofil, angefressen vom
//      Detailrauschen; Licht nach Beer mit einigen Abgriffen zur Sonne.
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
	vec4 cloud_drift;  // xy Drift der Karte, z Detailskala, w Stärke des Details
	vec4 cloud_sun;    // rgb Sonnenlicht auf den Wolken, w Reichweite (Welteinheiten)
	vec4 cloud_amb;    // rgb Himmelslicht auf den Wolken, w Schritte
} p;

// Kleinster Schritt durch eine Wolke (Welteinheiten) und Zuwachs je Einheit
// Abstand zur Kamera. Ohne Versatz je Pixel: der Eintritt in die Wolke wird
// eingekreist (s. main), ein Versatz stünde als Korn im Bild.
const float CLOUD_STEP_MIN = 0.12;
const float CLOUD_STEP_GROW = 0.006;
// Außerhalb einer Wolke: Vielfaches des Schritts.
const float CLOUD_SKIP = 5.0;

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

// `margin` hebt den Kartenwert an (vorsichtige Vorprüfung auf groben Stufen).
float cover_at(vec2 xz, float lod, float margin) {
	float v = textureLod(cloud_map, (xz + p.cloud_drift.xy) / p.cloud_alt.z, lod).r + margin;
	return air_cloud_cover(v, xz, p.cloud_alt.w, p.cloud_shape.xy, p.cloud_shape.z);
}

// Dichte an `pos`; `detail` nimmt das 3D-Rauschen dazu (für die Abgriffe
// zur Sonne reicht die grobe Form). `rel` ist die Höhe relativ zur Kuppe über
// dieser Stelle (0 Basis, 1 Kuppe).
float cloud_density(vec3 pos, float lod, float step_len, bool detail, out float rel) {
	rel = 0.0;
	float h = (pos.y - p.cloud_alt.x) / p.cloud_alt.y;
	if (h <= 0.0 || h >= 1.0) {
		return 0.0;
	}
	float cov = cover_at(pos.xz, lod, 0.0);
	if (cov <= 0.0) {
		return 0.0;
	}
	// Das Detailrauschen verschiebt die Oberfläche (Quellkuppen): es nimmt
	// der Deckung am Rand etwas und drückt die Kuppe ein, wo es dünn ist. Die
	// Abgriffe zur Sonne lesen sein Mittel.
	float n = 0.55;
	if (detail) {
		vec3 q = (pos + vec3(p.cloud_drift.x, 0.0, p.cloud_drift.y)) * p.cloud_drift.z;
		n = textureLod(cloud_noise, q, 0.0).r * 0.65 + textureLod(cloud_noise, q * 2.7 + 0.37, 0.0).r * 0.35;
		// Schritte, die gröber sind als das Rauschen, lesen sein Mittel.
		n = mix(n, 0.55, clamp(step_len * p.cloud_drift.z * 2.0 - 0.5, 0.0, 1.0));
	}
	float bump = (1.0 - n) * p.cloud_drift.w;
	cov -= bump * 0.24;
	if (cov <= 0.0) {
		return 0.0;
	}
	// Flache Basis; die Kuppe ist so hoch, wie die Deckung trägt. Die Karte
	// ist damit die Oberseite der Wolke: jede Zelle des Rauschens ein Turm.
	float top = mix(0.12, 1.0, cov);
	rel = h / top;
	float shell = rel + bump * 0.38 * smoothstep(0.1, 0.5, rel);
	float d = smoothstep(0.0, 0.06, h) * (1.0 - smoothstep(0.82, 1.0, shell)) * smoothstep(0.0, 0.25, cov);
	return d * p.cloud_shape.w;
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
				lit += sun_lit(origin + dir * dist * (1.0 - t * t));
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
				if (cover_at(pos.xz, min(lod + 2.0, 4.0), 0.08) <= 0.0) {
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
					ts += dt * 0.5;
					pos = origin + dir * ts;
					d = cloud_density(pos, lod, dt, true, rel);
					inside = true;
				}
				t = ts + dt;
				if (d <= 0.0) {
					continue;
				}
				// Optische Tiefe zur Sonne: vier Abgriffe mit wachsendem Abstand.
				float od = 0.0;
				float s = 0.45;
				vec3 lp = pos;
				for (int k = 0; k < 4; k++) {
					lp += sun * s;
					float unused;
					od += cloud_density(lp, lod + float(k) * 0.5, dt, false, unused) * s;
					s *= 2.0;
				}
				// Beer plus ein flacherer Anteil für die Mehrfachstreuung im
				// Inneren (Wrenninge 2013, zwei Oktaven).
				float beer = exp(-od) * 0.82 + exp(-od * 0.25) * 0.18;
				// Himmelslicht: am Bauch weniger als auf der Kuppe. Furchen
				// zwischen den Türmen: wo die Karte fein gelesen unter ihrem
				// groben Mittel liegt, sieht die Stelle weniger Himmel und
				// weniger Sonne.
				float pit = clamp((cover_at(pos.xz, lod + 2.5, 0.0) - cover_at(pos.xz, lod, 0.0)) * 3.5, 0.0, 1.0);
				vec3 light = (p.cloud_sun.rgb * beer * phase + p.cloud_amb.rgb * mix(0.3, 1.0, rel * rel))
					* (1.0 - 0.55 * pit);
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
				float opacity = (1.0 - trans) * (1.0 - smoothstep(p.cloud_sun.w * 0.5, p.cloud_sun.w * 0.95, t_cloud));
				vec3 cloud = lum / max(1.0 - trans, 1e-4) * air_t + air_s;
				col = mix(col, cloud, opacity);
			}
		}
	}
	imageStore(color_image, c, vec4(col, color.a));
}
