// Atmosphärenmodell der experimentellen Variante „Licht und Luft" (#341,
// `RS_EXPERIMENT=1`): EINE Formel für Himmel (air_sky.gdshader), Luftperspektive
// und Wolken (air/pass.glsl) und die Wolkenschatten der Materialien
// (sun_bake.gdshaderinc). Der Himmel ist dieselbe Streuung wie die Luft vor
// dem Gelände, nur über den ganzen Strahl: so geht die Ferne ohne Kante in
// den Himmel über.
//
// Einfachstreuung an zwei Gasen mit exponentieller Dichte über dem Meer
// (Rayleigh: Luftmoleküle, Skalenhöhe 8 km; Mie: Dunst, bodennah), nach
// Nishita/Bruneton vereinfacht: statt das Streuintegral zu marschieren, nimmt
// es die mittlere Dichte auf dem Strahl (optische Tiefe geschlossen
// integriert) und rechnet die Strecke als homogene Schicht. Mehrfachstreuung
// ist ein isotroper Zuschlag (`fill`).
//
// Die Datei ist bewusst der gemeinsame Teil von Godot-Shadersprache und GLSL
// (keine Uniforms, keine Sampler): scripts/Air.gd setzt sie als Text vor den
// Compute-Shader, die .gdshader-Dateien binden sie ein. Einheiten: 1
// Welteinheit ≈ 100 m; Höhen relativ zum Meeresspiegel.
#ifndef AIR_MODEL_GDSHADERINC
#define AIR_MODEL_GDSHADERINC

const float AIR_PI = 3.14159265;
const float AIR_SELF_SHADE = 0.05;

struct Air {
	vec3 beta_r;   // Rayleigh-Streuung je Welteinheit auf Meereshöhe
	float h_r;     // Skalenhöhe Rayleigh (Welteinheiten)
	vec3 beta_m;   // Mie-Streuung je Welteinheit auf Meereshöhe
	float h_m;     // Skalenhöhe Mie
	vec3 sun;      // Bestrahlung der Luft durch die Sonne (Farbe × Energie)
	float g;       // Mie-Anisotropie (Henyey-Greenstein)
	vec3 fill;     // isotroper Zuschlag: Mehrfachstreuung und Bodenlicht
	float sea_y;   // Meeresspiegel in Welt-Y
};

float air_phase_r(float mu) {
	return 3.0 / (16.0 * AIR_PI) * (1.0 + mu * mu);
}

float air_phase_m(float mu, float g) {
	float g2 = g * g;
	return (1.0 - g2) / (4.0 * AIR_PI * pow(max(1.0 + g2 - 2.0 * g * mu, 1e-4), 1.5));
}

// ∫₀ᵈ exp(−(y0 + dy·t)/h) dt: Luftsäule auf einem Strahl der Länge d, der in
// Höhe y0 über dem Meer beginnt und je Einheit um dy steigt.
float air_column(float y0, float dy, float d, float h) {
	float k = dy / h;
	float kd = k * d;
	float len = abs(kd) < 1e-3 ? d * (1.0 - 0.5 * kd) : (1.0 - exp(-kd)) / k;
	return exp(-max(y0, 0.0) / h) * len;
}

// Relative Luftmasse zum Rand der Atmosphäre (Kasten/Young 1989): 1 im Zenit,
// 38 am Horizont statt der Polstelle der flachen Erde.
float air_mass(float up) {
	float e = degrees(asin(clamp(up, 0.0, 1.0)));
	return 1.0 / (max(up, 0.0) + 0.50572 * pow(6.07995 + e, -1.6364));
}

// Aus den Säulen beider Gase: Durchlass `trans` und eingestreutes Licht
// `scatter` in Blickrichtung `dir`. `sun_vis` ist der Anteil der Strecke in
// der Sonne (1 = frei); im Schatten bleibt nur der isotrope Zuschlag.
void air_from_columns(Air a, float col_r, float col_m, vec3 dir, vec3 sun_dir, float sun_vis,
		out vec3 trans, out vec3 scatter) {
	vec3 tau_r = a.beta_r * col_r;
	vec3 tau_m = a.beta_m * col_m;
	// Dunst absorbiert auch etwas (Einfachstreu-Albedo 0,9).
	vec3 tau = tau_r + tau_m * 1.11;
	trans = exp(-tau);
	float mu = dot(dir, sun_dir);
	vec3 src = a.sun * sun_vis * (tau_r * air_phase_r(mu) + tau_m * air_phase_m(mu, a.g))
	         + a.fill * (tau_r + tau_m);
	// Auf langen Wegen (Horizont) erreicht die Sonne die Luft selbst nur
	// gedämpft: ohne das wäre der Horizont so hell wie eine weiße Wand.
	scatter = src / max(tau, vec3(1e-6)) * (1.0 - trans) / (1.0 + AIR_SELF_SHADE * tau);
}

// Luft zwischen `origin` und dem Punkt `d` Einheiten weiter in Richtung `dir`.
void air_segment(Air a, vec3 origin, vec3 dir, float d, vec3 sun_dir, float sun_vis,
		out vec3 trans, out vec3 scatter) {
	float y0 = origin.y - a.sea_y;
	air_from_columns(a, air_column(y0, dir.y, d, a.h_r), air_column(y0, dir.y, d, a.h_m),
		dir, sun_dir, sun_vis, trans, scatter);
}

// Himmel: der ganze Strahl ab Meereshöhe bis zum Rand der Atmosphäre.
// Unter dem Horizont die Luft am Horizont (der Aufrufer legt dort Meer davor).
vec3 air_sky(Air a, vec3 dir, vec3 sun_dir) {
	float m = air_mass(dir.y);
	vec3 trans;
	vec3 scatter;
	air_from_columns(a, a.h_r * m, a.h_m * m, dir, sun_dir, 1.0, trans, scatter);
	return scatter;
}

// ---------------------------------------------------------------- Wolken
// Kumulus als Feld über der ganzen Welt: die Wolkenkarte (air/cloud_map.glsl)
// trägt die Deckung als kachelbares Rauschen, sie driftet mit dem Wind; über
// der Insel dünnt eine feste Maske sie aus (Kumulus-Inseln über dem Meer, das
// Land bleibt sichtbar). Körper (air/pass.glsl) und Schatten
// (sun_bake.gdshaderinc) lesen dieselbe Deckung.

// Kartenwert (0 … 1) → Deckung 0 … 1 an `xz` (Weltmitte als Ursprung).
// `amount` 0 … 1 ist der Bedeckungsgrad, `clear` (x innen, y außen) der
// Radius der ausgedünnten Zone, `keep` was dort an Bedeckung bleibt.
float air_cloud_cover(float map_value, vec2 xz, float amount, vec2 clear, float keep) {
	float outside = smoothstep(clear.x, clear.y, length(xz));
	float a = amount * mix(keep, 1.0, outside);
	// Je weniger Bedeckung, desto höher die Schwelle: nur die Kerne bleiben.
	return clamp((map_value - (1.0 - a)) / max(a, 1e-3), 0.0, 1.0);
}

#endif
