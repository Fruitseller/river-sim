// Himmel der experimentellen Variante „Licht und Luft" (#341,
// `RS_EXPERIMENT=1`): dieselbe Streuung wie die Luftperspektive
// (air_model.gdshaderinc), über den ganzen Strahl gerechnet, statt eines
// gemalten Verlaufs. Zenit tiefblau, Horizont hell, zur Sonne hin der warme
// Hof des Dunsts, dazu die Sonnenscheibe.
//
// Godot rechnet aus diesem Shader auch das Umgebungslicht und die
// Spiegelungen (Radiance-Würfel). Er liest deshalb weder TIME noch POSITION:
// der Würfel entsteht einmal und nicht je Bild. Werte setzt ausschließlich
// game/scripts/Lighting.gd.
shader_type sky;

#include "res://shaders/air_model.gdshaderinc"

uniform vec4 air_beta_r;   // xyz Rayleigh, w Skalenhöhe
uniform vec4 air_beta_m;   // xyz Mie, w Skalenhöhe
uniform vec4 air_sun;      // xyz Bestrahlung der Luft, w Anisotropie
uniform vec3 air_fill;
uniform vec3 air_sun_dir;  // Einheitsvektor ZUR Sonne
// Sonnenscheibe: Strahldichte und Kosinus von Rand und weichem Saum.
uniform vec3 air_disc;
uniform vec2 air_disc_cos;
// Untere Halbkugel im Radiance-Würfel: was eine senkrechte Wand statt Himmel
// sieht (mittleres Gelände in der Sonne). Das farbige Streulicht der
// Umgebung kommt aus der Himmelskarte (sun_bake.gdshaderinc), nicht von hier.
uniform vec3 air_ground;

void sky() {
	Air a = Air(air_beta_r.xyz, air_beta_r.w, air_beta_m.xyz, air_beta_m.w,
		air_sun.xyz, air_sun.w, air_fill, 0.0);
	vec3 dir = EYEDIR;
	// Unter dem Horizont liegt im Bild das Meer davor; hinter dessen Rand
	// steht die Luft des Horizonts (air/pass.glsl blendet das Meer dorthin).
	vec3 up_dir = normalize(vec3(dir.x, max(dir.y, 0.0), dir.z));
	vec3 col = air_sky(a, up_dir, air_sun_dir);
	if (AT_CUBEMAP_PASS) {
		col = mix(col, air_ground, smoothstep(0.0, -0.15, dir.y));
	} else {
		float mu = dot(dir, air_sun_dir);
		float disc = smoothstep(air_disc_cos.y, air_disc_cos.x, mu);
		col += air_disc * disc * step(0.0, dir.y);
	}
	COLOR = col;
}
