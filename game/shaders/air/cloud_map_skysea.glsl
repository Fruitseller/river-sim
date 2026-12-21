// Wolkenkarte von „Wolken und offenes Meer" (#341, `RS_SKYSEA=1`, ohne den
// Schalter cloud_map.glsl; scripts/Air.gd): einmal beim
// Start gerechnet, kachelbar. Körper (pass_skysea.glsl) und Schatten
// (sun_bake.gdshaderinc) lesen dieselbe Karte; sie driftet nur als Ganzes.
//
// Zwei Fassungen aus EINER Datei (Air.gd setzt `#define VOLUME` davor):
//   ohne  2D-Karte, R Quellwert der Deckung, G Zellen der Quelltürme.
//   VOLUME 3D-Detailrauschen, R Quellkuppen (Blumenkohl), G feine Fransen.
//
// Was die erste Fassung künstlich machte (Watte-Tupfen, alle gleich groß):
// EINE Zellgröße des Zellrauschens bestimmte jede Wolke. Jetzt entscheidet
// ein grobes, verzogenes Wertrauschen (fünf Oktaven) über Größe und Lage:
// geschwellt ergibt es Felder von wenigen Zellen bis zu Haufen von einigen
// Kilometern, dazwischen kleine Fetzen. Das Zellrauschen frisst nur noch den
// Rand an (Perlin-Worley nach Schneider 2015): blumenkohlförmige Umrisse
// statt runder Tupfen. Die Zellen sind längs der Karten-x-Achse gestreckt;
// air_cloud_cover.gdshaderinc dreht diese Achse in die Windrichtung
// (Wolkenstraßen).
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(push_constant, std430) uniform Params {
	vec4 size;   // xyz Kantenlänge in Texeln, w frei
} p;

vec3 hash3(vec3 q) {
	q = fract(q * vec3(0.1031, 0.1030, 0.0973));
	q += dot(q, q.yxz + 33.33);
	return fract((q.xxy + q.yxx) * q.zyx);
}

// Zellrauschen mit Periode `period` (Zellen je Kachel und Achse): 1 im
// Zellkern, 0 am Rand.
float worley(vec3 x, vec3 period) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	float best = 1.0;
	for (int dz = -1; dz <= 1; dz++) {
		for (int dy = -1; dy <= 1; dy++) {
			for (int dx = -1; dx <= 1; dx++) {
				vec3 o = vec3(dx, dy, dz);
				vec3 c = hash3(mod(i + o, period)) + o - f;
				best = min(best, dot(c, c));
			}
		}
	}
	return 1.0 - clamp(sqrt(best), 0.0, 1.0);
}

float value(vec3 x, vec3 period, float seed) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	vec3 u = f * f * (3.0 - 2.0 * f);
	float r = 0.0;
	for (int k = 0; k < 8; k++) {
		vec3 o = vec3(k & 1, (k >> 1) & 1, (k >> 2) & 1);
		vec3 w = mix(1.0 - u, u, o);
		r += hash3(mod(i + o, period) + seed).x * w.x * w.y * w.z;
	}
	return r;
}

#ifdef VOLUME
layout(set = 0, binding = 0, rg8) uniform restrict writeonly image3D dst;

void main() {
	ivec3 c = ivec3(gl_GlobalInvocationID);
	if (any(greaterThanEqual(c, ivec3(p.size.xyz)))) {
		return;
	}
	vec3 x = (vec3(c) + 0.5) / p.size.xyz;
	// Quellkuppen: drei Oktaven Zellkerne (rund, nach außen gewölbt).
	float billow = worley(x * 4.0, vec3(4.0)) * 0.55 + worley(x * 8.0, vec3(8.0)) * 0.30
	             + worley(x * 16.0, vec3(16.0)) * 0.15;
	// Fransen: feinere Zellwände, frisst den Rand in Fetzen.
	float wisp = worley(x * 16.0 + 0.37, vec3(16.0)) * 0.5 + worley(x * 32.0, vec3(32.0)) * 0.3
	           + worley(x * 64.0, vec3(64.0)) * 0.2;
	imageStore(dst, c, vec4(billow, wisp, 0.0, 0.0));
}
#else
layout(set = 0, binding = 0, rg8) uniform restrict writeonly image2D dst;

// Wertrauschen in fünf Oktaven über eine anisotrope Grundperiode.
float fbm(vec2 x, vec2 period, float seed) {
	float r = 0.0;
	float a = 1.0;
	float t = 0.0;
	for (int o = 0; o < 5; o++) {
		r += a * value(vec3(x * period, 0.5), vec3(period, 64.0), seed + float(o) * 7.0);
		t += a;
		a *= 0.55;
		period *= 2.0;
	}
	return r / t;
}

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(c, ivec2(p.size.xy)))) {
		return;
	}
	vec2 x = (vec2(c) + 0.5) / p.size.xy;
	// Verzug: die Haufen sind keine Ellipsen.
	vec2 warp = vec2(fbm(x, vec2(5.0, 8.0), 10.0), fbm(x, vec2(5.0, 8.0), 20.0)) - 0.5;
	x += warp * 0.06;
	// Wo und wie groß: geschwellt ergibt das grobe Rauschen Wolkenfelder
	// aller Größen (Normierung auf seinen gemessenen Wertebereich).
	float field = clamp((fbm(x, vec2(8.0, 13.0), 1.0) - 0.30) / 0.44, 0.0, 1.0);
	// Quelltürme: Zellkerne in vier Oktaven, längs gestreckt wie das Feld.
	float cells = worley(vec3(x * vec2(64.0, 90.0), 0.5), vec3(64.0, 90.0, 64.0)) * 0.50
	            + worley(vec3(x * vec2(128.0, 180.0), 1.5), vec3(128.0, 180.0, 64.0)) * 0.28
	            + worley(vec3(x * vec2(256.0, 360.0), 2.5), vec3(256.0, 360.0, 64.0)) * 0.14
	            + worley(vec3(x * vec2(512.0, 720.0), 3.5), vec3(512.0, 720.0, 64.0)) * 0.08;
	// Perlin-Worley: die Zellwände fressen das Feld am Rand an.
	float k = (1.0 - cells) * 0.65;
	float v = clamp((field - k) / (1.0 - k), 0.0, 1.0);
	imageStore(dst, c, vec4(v, cells, 0.0, 0.0));
}
#endif
