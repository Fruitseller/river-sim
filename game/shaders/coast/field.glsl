// Abstandsfeld der Küste (scripts/CoastField.gd, #341 Küste und Meer).
//
// Die Küstenlinie ist die Höhenlinie `sea_level` der BILINEAR gelesenen
// Sim-Höhe, genau die Linie, an der ocean.gdshader das Meer ausschneidet.
// Brandung, Flachwasser und nasser Sand lasen bis E1 die Wassertiefe der
// Zelle und deren Neigung; beides springt an Zellgrenzen, und das 720er
// Raster stand als Treppe und Kamm in den Schaumbändern. Dieses Feld trägt
// stattdessen je Texel den euklidischen Abstand zur Küstenlinie in
// Welteinheiten (positiv im Meer, negativ an Land), aus SUBTEXEL-genauen
// Saatpunkten: weich interpoliert, ohne Rasterkanten, und seine Isolinien
// laufen wie Wellenkämme um Landspitzen und in Buchten.
//
// Verfahren: Jump Flooding (Rong und Tan 2006) mit einem Nachpass der
// Schrittweite 1 („JFA+1"). Drei Fassungen aus EINER Datei (CoastField.gd
// setzt das `#define` davor):
//   INIT   Saat: je Texel der nächste Schnittpunkt der Küstenlinie mit den
//          Strecken zu den acht Nachbarn, per Newton-Schritt auf die Linie
//          gezogen; sonst keine Saat.
//   STEP   Sprungpass mit Schrittweite `pc.a.w` Texel über 3×3 Nachbarn.
//   FINAL  Abstand zur Saat, Vorzeichen aus der Höhe, gekappt auf `cap`.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

// CoastField.gd `_push` schreibt dieselbe Reihenfolge.
layout(push_constant, std430) uniform Params {
	vec4 a;   // x Feldgröße S, y Sim-Gitter n, z Seespiegel (Sim-Höhe), w Sprungweite (Texel)
	vec4 b;   // x Kappung (Texel), y Welteinheiten je Texel
} pc;

const float NO_SEED = -1.0e6;

layout(set = 0, binding = 0, rg32f) uniform restrict writeonly image2D dst;
#if defined(STEP) || defined(FINAL)
layout(set = 0, binding = 1, rg32f) uniform restrict readonly image2D seeds;
#endif
#if defined(INIT) || defined(FINAL)
layout(set = 0, binding = 2) uniform sampler2D height_tex;

// Sim-Höhe minus Seespiegel, bilinear wie die Textur-Abfrage des Meeres
// (grid.gdshaderinc: Feldpunkt → Sim-Koordinate (u·(n−1)), Zellmitten auf
// ganzen Zahlen). `x` in Texeln des Feldes.
float sea_height(vec2 x) {
	float n = pc.a.y;
	vec2 g = clamp(x / pc.a.x * (n - 1.0), vec2(0.0), vec2(n - 1.0));
	ivec2 i = min(ivec2(floor(g)), ivec2(int(n) - 2));
	vec2 f = g - vec2(i);
	float h00 = texelFetch(height_tex, i, 0).r;
	float h10 = texelFetch(height_tex, i + ivec2(1, 0), 0).r;
	float h01 = texelFetch(height_tex, i + ivec2(0, 1), 0).r;
	float h11 = texelFetch(height_tex, i + ivec2(1, 1), 0).r;
	return mix(mix(h00, h10, f.x), mix(h01, h11, f.x), f.y) - pc.a.z;
}
#endif

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	int size = int(pc.a.x);
	if (c.x >= size || c.y >= size) {
		return;
	}
	vec2 p = vec2(c) + 0.5;
#ifdef INIT
	float f0 = sea_height(p);
	vec2 seed = vec2(NO_SEED);
	float best = 1.0e9;
	for (int j = -1; j <= 1; j++) {
		for (int i = -1; i <= 1; i++) {
			if (i == 0 && j == 0) {
				continue;
			}
			vec2 o = vec2(float(i), float(j));
			float f1 = sea_height(p + o);
			if ((f0 > 0.0) == (f1 > 0.0)) {
				continue;
			}
			float t = f0 / (f0 - f1);
			vec2 x = p + t * o;
			// Newton-Schritt auf die bilineare Linie (die Strecke schneidet
			// sie nur näherungsweise, bilinear ist längs der Diagonale quadratisch).
			float fx = sea_height(x);
			vec2 gr = vec2(sea_height(x + vec2(0.25, 0.0)) - sea_height(x - vec2(0.25, 0.0)),
			               sea_height(x + vec2(0.0, 0.25)) - sea_height(x - vec2(0.0, 0.25))) * 2.0;
			float g2 = dot(gr, gr);
			if (g2 > 1.0e-20) {
				vec2 xn = x - fx * gr / g2;
				if (distance(xn, x) < 1.0) {
					x = xn;
				}
			}
			float d = distance(x, p);
			if (d < best) {
				best = d;
				seed = x;
			}
		}
	}
	imageStore(dst, c, vec4(seed, 0.0, 0.0));
#else
	vec2 seed = vec2(NO_SEED);
	float best = 1.0e18;
#ifdef STEP
	int k = int(pc.a.w);
#else
	int k = 1;   // Nachpass: der letzte Schritt sieht noch einmal die Nachbarn
#endif
	for (int j = -1; j <= 1; j++) {
		for (int i = -1; i <= 1; i++) {
			ivec2 q = c + ivec2(i, j) * k;
			if (q.x < 0 || q.y < 0 || q.x >= size || q.y >= size) {
				continue;
			}
			vec2 s = imageLoad(seeds, q).xy;
			if (s.x <= NO_SEED * 0.5) {
				continue;
			}
			vec2 dv = s - p;
			float d2 = dot(dv, dv);
			if (d2 < best) {
				best = d2;
				seed = s;
			}
		}
	}
#ifdef STEP
	imageStore(dst, c, vec4(seed, 0.0, 0.0));
#else
	float dist = seed.x <= NO_SEED * 0.5 ? pc.b.x : min(sqrt(best), pc.b.x);
	float sgn = sea_height(p) > 0.0 ? -1.0 : 1.0;
	imageStore(dst, c, vec4(sgn * dist * pc.b.y, 0.0, 0.0, 0.0));
#endif
#endif
}
