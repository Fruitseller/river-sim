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

#include "res://shaders/air_cloud_cover.gdshaderinc"

// gl_compatibility: kein RenderingDevice, also keine Karte (und das
// Sampler-Budget des Terrain-Shaders ist dort voll, #336). Dort bleibt
// Godots eigene Lichtformel.
#if CURRENT_RENDERER == RENDERER_COMPATIBILITY
#define SUN_BAKE_FRAGMENT(world_pos)
#else
#define SUN_BAKE_FRAGMENT(world_pos) { float air_cl = air_cloud_lit(world_pos, CAMERA_POSITION_WORLD); v_sun_lit = sun_bake_lit(world_pos) * air_cl; v_sun_spec = SPECULAR; SPECULAR *= mix(1.0, air_cl, air_cloud_sky); if (sky_bake_enabled) { vec4 sky_fill = sky_bake_at(world_pos); AO = pow(sky_fill.a, sky_bake_power) * mix(1.0, air_cl, air_cloud_sky); EMISSION += ALBEDO * sky_fill.rgb * sky_bake_gain; } }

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

// Experimentelle Variante „Licht und Luft" (#341, scripts/Air.gd,
// SkyBake.gd): Himmelskarte des Geländes. A ist der Anteil des Himmels, den
// die Stelle sieht (nimmt Godots Umgebungslicht über `AO` zurück), RGB das
// Streulicht der Nachbarhänge je Einheit Sonnenlicht (kommt als `EMISSION`
// mal Albedo dazu). Ohne Karte bleibt beides unberührt.
uniform bool sky_bake_enabled = false;
uniform sampler2D sky_bake_tex : filter_linear, repeat_disable, hint_default_white;
uniform sampler2D sky_bake_prev_tex : filter_linear, repeat_disable, hint_default_white;
uniform float sky_bake_blend = 1.0;
uniform vec3 sky_bake_gain = vec3(0.0);
// Betonung der Himmelssicht (Exponent): im Diorama-Maßstab liest sich der
// gerechnete Wert zu schwach.
uniform float sky_bake_power = 1.0;

vec4 sky_bake_at(vec3 world_pos) {
	vec2 uv = world_pos.xz / sun_bake_world + 0.5;
	if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) {
		return vec4(0.0, 0.0, 0.0, 1.0);
	}
	vec4 s = textureLod(sky_bake_tex, uv, 0.0);
	if (sky_bake_blend < 1.0) {
		s = mix(textureLod(sky_bake_prev_tex, uv, 0.0), s, sky_bake_blend);
	}
	return s;
}

// Schatten der Kumuli (shaders/air/pass.glsl zeichnet die Körper aus
// derselben Karte): als Sonnenschatten, das Himmelslicht bleibt. Der Punkt
// liest die Deckung dort, wo sein Strahl zur Sonne die Schicht kreuzt, auf
// einer groben Mip-Stufe (die Wolke ist dick, ihr Schatten weich).
// `air_cloud_v2` (Standard, `RS_SKYSEA=0` nimmt E3, air/pass_skysea.glsl): dichte Kumuli, der
// Schatten folgt dem Körper, Gelände an der Wolkenbasis und Nahwolken
// löschen ihn (README § Wolken und offenes Meer).
uniform bool air_clouds = false;
uniform bool air_cloud_v2 = false;
uniform sampler2D air_cloud_map : filter_linear_mipmap, repeat_enable, hint_default_black;
uniform vec4 air_cloud_alt = vec4(0.0, 1.0, 1.0, 0.0);   // Basis, Dicke, Kachel, Bedeckung
uniform vec4 air_cloud_shape = vec4(0.0, 1.0, 1.0, 0.0); // Radien der ausgedünnten Zone, Rest, Stärke
uniform vec2 air_cloud_drift = vec2(0.0);
uniform vec2 air_cloud_sun_shift = vec2(0.0);
// Anteil des Wolkenschattens, der auch das Himmelslicht nimmt (die Wolke
// verdeckt ein Stück Himmel).
uniform float air_cloud_sky = 0.0;

float air_cloud_lit_v2(vec3 world_pos, vec3 cam) {
	float mid = air_cloud_alt.x + air_cloud_alt.y * 0.35;
	if (world_pos.y >= mid) {
		return 1.0;
	}
	vec2 at = world_pos.xz + air_cloud_sun_shift * (mid - world_pos.y);
	float v = textureLod(air_cloud_map, air_cloud_uv(at, air_cloud_drift, air_cloud_alt.z), 1.0).r;
	float cover = air_cloud_cover(v, at, air_cloud_alt.w, air_cloud_shape.xy, air_cloud_shape.z);
	// Wie der Körper (air/pass_skysea.glsl `ground_clear`): wo das Gelände an
	// die Wolkenbasis reicht, gibt es keine Wolke und keinen Schatten.
	vec2 uv = at / sun_bake_world + 0.5;
	if (sun_bake_enabled && all(greaterThan(uv, vec2(0.0))) && all(lessThan(uv, vec2(1.0)))) {
		vec2 e = vec2(4.0, -4.0) / sun_bake_world;
		float g = 0.25 * (textureLod(sun_bake_tex, uv + e.xx, 0.0).r + textureLod(sun_bake_tex, uv + e.xy, 0.0).r
		                + textureLod(sun_bake_tex, uv + e.yx, 0.0).r + textureLod(sun_bake_tex, uv + e.yy, 0.0).r);
		vec2 edge = min(uv, 1.0 - uv);
		g = mix(-1e3, g, smoothstep(0.0, 0.03, min(edge.x, edge.y)));
		cover *= 1.0 - smoothstep(air_cloud_alt.x - 6.0, air_cloud_alt.x - 1.5, g);
	}
	float fade = 1.0 - smoothstep(air_cloud_alt.x - 0.8, mid, world_pos.y);
	fade *= smoothstep(AIR_CLOUD_NEAR.x, AIR_CLOUD_NEAR.y, length(vec3(at.x, mid, at.y) - cam));
	// Der Körper liegt innerhalb des Grundrisses (Rand eingezogen und
	// angefressen): der Schatten beginnt erst bei etwas Deckung.
	return 1.0 - smoothstep(0.2, 0.5, cover) * air_cloud_shape.w * fade;
}

float air_cloud_lit(vec3 world_pos, vec3 cam) {
	if (!air_clouds) {
		return 1.0;
	}
	if (air_cloud_v2) {
		return air_cloud_lit_v2(world_pos, cam);
	}
	float mid = air_cloud_alt.x + air_cloud_alt.y * 0.3;
	if (world_pos.y >= mid) {
		return 1.0;
	}
	vec2 at = world_pos.xz + air_cloud_sun_shift * (mid - world_pos.y);
	float v = textureLod(air_cloud_map, (at + air_cloud_drift) / air_cloud_alt.z, 2.5).r;
	float cover = air_cloud_cover(v, at, air_cloud_alt.w, air_cloud_shape.xy, air_cloud_shape.z);
	float fade = 1.0 - smoothstep(air_cloud_alt.x - 0.8, mid, world_pos.y);
	return 1.0 - smoothstep(0.0, 0.6, cover) * air_cloud_shape.w * fade;
}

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
	float lit = 1.0 - smoothstep(-w, w, hd.r - sun_bake_soft.x - world_pos.y);
	// Am Rand des Quadrats endet die Karte: lange Schatten (tiefe Sonne)
	// laufen dort aus, statt an einer Geraden abzubrechen.
	vec2 edge = min(uv, 1.0 - uv);
	lit = mix(1.0, lit, smoothstep(0.0, 0.05, min(edge.x, edge.y)));
	return lit;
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
