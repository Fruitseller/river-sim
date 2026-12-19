// Wertrauschen 0 … 1 der Wasser-Oberflächen (Issue #264: EINE Quelle für
// Ozean und Fluss-Bänder). Die Hash-Konstanten sind keine Kalibrierung.
#ifndef VALUE_NOISE_GDSHADERINC
#define VALUE_NOISE_GDSHADERINC

float hash21(vec2 p) {
	p = fract(p * vec2(123.34, 345.45));
	p += dot(p, p + 34.345);
	return fract(p.x * p.y);
}

float noise2(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash21(i), hash21(i + vec2(1.0, 0.0)), u.x),
	           mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0)), u.x), u.y);
}

#endif
