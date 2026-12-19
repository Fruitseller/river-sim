// Gebackener Sonnenschatten des Geländes (scripts/SunBake.gd, Messung in
// docs/perf-measurements.md § XXI). Die Sonne steht fest (Lighting.gd), das
// Gelände ändert sich höchstens im Sim-Takt: statt es je Bild in vier
// Schattenkaskaden zu zeichnen, rechnet dieser Pass einmal je Gelände-Update
// eine SCHATTENHÖHE je Texel: die Welt-Y, unter der ein Punkt über diesem
// Texel im Schatten liegt,
//   H(p) = max über k ≥ 1 von  S(p + k·e) − k·drop,
// mit S = sichtbare Geländehöhe, e = ein Texel zur Sonne hin, drop = Abfall
// des Sonnenstrahls je Texel. Jeder Empfänger (Gelände, Wasser, Bäume)
// vergleicht nur seine Welt-Höhe mit H (sun_bake.gdshaderinc).
//
// Zwei Fassungen aus EINER Datei (SunBake.gd setzt `#define INIT` davor):
//   INIT  k = 1 aus den Höhentexturen
//   sonst Verdopplung: H_2m(p) = max(H_m(p), H_m(p + m·e) − m·drop);
//         nach P Pässen reicht der Schatten 2^P Texel weit.
// G trägt den Abstand zum Werfer (Welteinheiten) für den Halbschatten.

layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

// SunBake.gd `_push` schreibt dieselbe Reihenfolge.
layout(push_constant, std430) uniform Params {
	vec2 step_uv;       // m·e in UV der Schattenkarte
	float drop;         // Abfall des Sonnenstrahls über diesen Schritt (Welt-Y)
	float dist;         // Länge dieses Schritts (Welteinheiten)
	float hscale;
	float relief_scale; // Welteinheiten je Code-Einheit der Verschiebung, 0 = aus
	float relief_lod;
	float grid_n;
} p;

layout(set = 0, binding = 0, rg32f) uniform restrict writeonly image2D dst;

#ifdef INIT
layout(set = 0, binding = 1) uniform sampler2D height_tex;
layout(set = 0, binding = 2) uniform sampler2D relief_tex;

// Welt-UV (0 … 1 über die Insel) → Texturkoordinate des Sim-Gitters, wie
// grid.gdshaderinc.
vec2 grid_uv(vec2 uv) {
	float n = max(p.grid_n, 2.0);
	return (uv * (n - 1.0) + 0.5) / n;
}

// Sichtbare Geländehöhe wie terrain.gdshader vertex(), ohne Seespiegel (eine
// Seefläche wirft auf nichts Schatten) und im ZIEL-Stand der Blenden.
float surface(vec2 uv) {
	vec2 g = grid_uv(uv);
	return textureLod(height_tex, g, 0.0).r * p.hscale
	     + (textureLod(relief_tex, g, p.relief_lod).r - 0.5) * p.relief_scale;
}

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = imageSize(dst);
	if (c.x >= size.x || c.y >= size.y) {
		return;
	}
	vec2 uv = (vec2(c) + 0.5) / vec2(size);
	imageStore(dst, c, vec4(surface(uv + p.step_uv) - p.drop, p.dist, 0.0, 0.0));
}
#else
layout(set = 0, binding = 1) uniform sampler2D src;

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = imageSize(dst);
	if (c.x >= size.x || c.y >= size.y) {
		return;
	}
	vec2 uv = (vec2(c) + 0.5) / vec2(size);
	vec2 near = textureLod(src, uv, 0.0).rg;
	vec2 far = textureLod(src, uv + p.step_uv, 0.0).rg;
	far.r -= p.drop;
	far.g += p.dist;
	imageStore(dst, c, vec4(far.r > near.r ? far : near, 0.0, 0.0));
}
#endif
