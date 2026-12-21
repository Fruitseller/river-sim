// Rauschkarte der Bodenbedeckung (Experiment „Wiese und Boden", #341,
// scripts/GroundNoise.gd): einmal beim Start, weltfest über die ganze Karte.
// Das Rauschen hängt nur an der Weltposition; je Pixel gerechnet kostete es
// in der Nahsicht gemessen ~3 ms je Bild, aus der Karte zwei Abgriffe.
// Je Texel (alles 0 … 1, Weltkoordinaten in Einheiten ≈ 100 m):
//   R  Flecken der Bestände: verzogenes Rauschen ~150 m, ~45 m, ~14 m,
//      um 0,5 (geht in die Feuchtezahl ein)
//   G  Spielart der Fettwiese, ~30 m
//   B  Gruppen von Gestrüpp und Blöcken, ~60 m
//   A  Umriss des Gestrüpps, ~11 m und ~6 m
// Empfänger: shaders/ground_cover.gdshaderinc.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0, rgba8) uniform restrict writeonly image2D dst;
layout(push_constant, std430) uniform Params {
	vec4 size;   // x Kantenlänge in Texeln, y Weltgröße
} p;

// Dasselbe Wertrauschen wie terrain.gdshader (`vhash`, `vnoise`).
float vhash(vec2 c) {
	const vec2 k = vec2(0.3183099, 0.3678794);
	vec2 x = fract(c * k) * 17.0 + k.yx;
	return fract(16.0 * k.x * fract(x.x * x.y * (x.x + x.y))) * 2.0 - 1.0;
}

float vnoise(vec2 q) {
	vec2 i = floor(q);
	vec2 f = fract(q);
	vec2 u = f * f * (3.0 - 2.0 * f);
	float a = vhash(i);
	float b = vhash(i + vec2(1.0, 0.0));
	float c = vhash(i + vec2(0.0, 1.0));
	float d = vhash(i + vec2(1.0, 1.0));
	return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 0.5 + 0.5;
}

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(c, ivec2(p.size.xx)))) {
		return;
	}
	vec2 wp = (vec2(c) + 0.5) / p.size.x * p.size.y;
	// Verzogene Lage: die Flecken folgen keinem Raster.
	vec2 q = wp + vec2(vnoise(wp * 1.7 + vec2(3.1, 8.2)), vnoise(wp * 1.7 + vec2(9.4, 1.3))) * 0.22;
	float patches = (vnoise(q * 0.65 + vec2(13.0, 2.0)) - 0.5) * 0.55
	              + (vnoise(q * 2.2 + vec2(4.0, 21.0)) - 0.5) * 0.42
	              + (vnoise(q * 7.0 + vec2(17.0, 5.0)) - 0.5) * 0.22;
	float variant = vnoise(q * 3.1 + vec2(29.0, 11.0));
	float group = vnoise(wp * 1.6 + vec2(41.0, 3.0)) * 0.7 + vnoise(q * 7.0 + vec2(17.0, 5.0)) * 0.3;
	float scrub = vnoise(wp * 9.0 + vec2(1.3, 27.0)) * 0.62 + vnoise(wp * 16.0 + vec2(8.1, 3.3)) * 0.38;
	imageStore(dst, c, clamp(vec4(patches + 0.5, variant, group, scrub), 0.0, 1.0));
}
