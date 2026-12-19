// Gebackener Sonnenschatten des Geländes: Empfänger-Seite zu
// shaders/sun_bake/bake.glsl und scripts/SunBake.gd. `sun_bake_tex` trägt je
// Texel die Schattenhöhe (R, Welt-Y) und den Abstand zum Werfer (G); ein
// Punkt liegt im Schatten, wenn er unter der Schattenhöhe liegt.
//
// Godot gibt einem Shader keinen Haken, um nur den Schatten der Sonne zu
// ergänzen: light() ersetzt die ganze Lichtformel. Sie steht hier deshalb als
// Abschrift von Godots Standard (Lambert-Diffus, Schlick-GGX,
// scene_forward_lights_inc.glsl, 4.7.2); ohne Schattenkarte rechnet sie
// dasselbe Bild wie ohne light() (gemessen: docs/perf-measurements.md § XXI).
// Wer die Godot-Version hebt, vergleicht die Formel dort neu.
// Die Schatten der Bäume kommen weiter aus Godots Kaskaden (ATTENUATION).
//
// Einbinder rufen am ENDE von fragment() `SUN_BAKE_FRAGMENT(<Weltposition>)`.
// Vor dem Einbinden `#define SUN_BAKE_BACKLIGHT`, wenn der Shader BACKLIGHT
// schreibt.
#ifndef SUN_BAKE_GDSHADERINC
#define SUN_BAKE_GDSHADERINC

// gl_compatibility: kein RenderingDevice, also keine Karte (und das
// Sampler-Budget des Terrain-Shaders ist dort voll, #336). Dort bleibt
// Godots eigene Lichtformel.
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
#define SUN_BAKE_FRAGMENT(world_pos)
#else
#define SUN_BAKE_FRAGMENT(world_pos) v_sun_lit = sun_bake_lit(world_pos); v_sun_spec = SPECULAR;

varying float v_sun_lit;
varying float v_sun_spec;

uniform bool sun_bake_enabled = false;
uniform sampler2D sun_bake_tex : filter_linear, repeat_disable, hint_default_black;
uniform sampler2D sun_bake_prev_tex : filter_linear, repeat_disable, hint_default_black;
uniform float sun_bake_blend = 1.0;
uniform float sun_bake_world = 100.0;
// x Bias (Welt-Y), y halbe Breite der Kante, z Halbschatten je Welteinheit
// Abstand zum Werfer.
uniform vec3 sun_bake_soft = vec3(0.03, 0.03, 0.012);

float sun_bake_lit(vec3 world_pos) {
	vec2 uv = world_pos.xz / sun_bake_world + 0.5;
	// Außerhalb des Gelände-Quadrats (das Meer reicht bis zum Horizont) gibt
	// es keine Karte; der geklemmte Randtexel zöge sonst Schattenstreifen.
	if (!sun_bake_enabled || any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return 1.0;
	}
	vec2 hd = textureLod(sun_bake_tex, uv, 0.0).rg;
	if (sun_bake_blend < 1.0) {
		hd = mix(textureLod(sun_bake_prev_tex, uv, 0.0).rg, hd, sun_bake_blend);
	}
	float w = sun_bake_soft.y + hd.g * sun_bake_soft.z;
	return 1.0 - smoothstep(-w, w, hd.r - sun_bake_soft.x - world_pos.y);
}

float sun_bake_schlick(float u) {
	float m = 1.0 - u;
	float m2 = m * m;
	return m2 * m2 * m;
}

void light() {
	float lit = ATTENUATION * v_sun_lit;
	vec3 half_v = normalize(VIEW + LIGHT);
	float n_l = min(dot(NORMAL, LIGHT), 1.0);
	float c_nl = max(n_l, 0.0);
	float c_nv = max(dot(NORMAL, VIEW), 1e-4);
	float c_nh = clamp(dot(NORMAL, half_v), 0.0, 1.0);
	float c_lh = clamp(dot(LIGHT, half_v), 0.0, 1.0);
	if (METALLIC < 1.0) {
		float diffuse = c_nl * (1.0 / PI);
		DIFFUSE_LIGHT += LIGHT_COLOR * diffuse * lit;
#ifdef SUN_BAKE_BACKLIGHT
		DIFFUSE_LIGHT += LIGHT_COLOR * (vec3(1.0 / PI) - diffuse) * BACKLIGHT * lit;
#endif
	}
	if (ROUGHNESS > 0.0) {
		float alpha = ROUGHNESS * ROUGHNESS;
		float a = c_nh * alpha;
		float k = alpha / (1.0 - c_nh * c_nh + a * a);
		float d = k * k * (1.0 / PI);
		float g = 0.5 / mix(2.0 * c_nl * c_nv, c_nl + c_nv, alpha);
		vec3 f0 = mix(vec3(0.16 * v_sun_spec * v_sun_spec), ALBEDO, vec3(METALLIC));
		float f90 = clamp(50.0 * f0.g, 0.0, 1.0);
		vec3 fresnel = f0 + (f90 - f0) * sun_bake_schlick(c_lh);
		SPECULAR_LIGHT += c_nl * d * fresnel * g * LIGHT_COLOR * lit * SPECULAR_AMOUNT;
	}
}
#endif

#endif
