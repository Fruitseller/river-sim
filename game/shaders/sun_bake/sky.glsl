// Himmelskarte des Geländes (experimentelle Variante „Licht und Luft", #341,
// scripts/SkyBake.gd): einmal je Gelände-Update statt eines überall gleichen
// Umgebungslichts. Je Texel
//   A    Anteil des Himmelslichts, der die Fläche erreicht (0 … 1), gegen
//        das, was Godots Umgebungslicht für dieselbe Normale ohne Nachbarn
//        annimmt. Täler, Schluchten und Wandfüße sind dunkler als Grate.
//   RGB  Streulicht des Geländes, das den verdeckten Teil des Himmels
//        einnimmt: Farbe der Nachbarhänge mal ihrer Besonnung. Ein Tal
//        gegenüber einer Sonnenwand wird warm aufgehellt.
// Verfahren: Horizontwinkel in DIRS Richtungen (Max/Stewart, „horizon
// mapping"), je Richtung mit wachsender Schrittweite über die Sim-Höhe; das
// kosinusgewichtete Integral je Richtung geschlossen wie bei GTAO (Jimenez
// 2016), hier um die Senkrechte statt um den Blickstrahl.
// Empfänger: shaders/sun_bake.gdshaderinc.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

// SkyBake.gd `_push` schreibt dieselbe Reihenfolge (acht Floats, 32 Byte).
layout(push_constant, std430) uniform Params {
	vec3 sun;        // Einheitsvektor zur Sonne
	float base;      // Grundlicht der Werfer (Himmelslicht auf dem Nachbarhang)
	float hscale;
	float grid_n;
	float world;     // Kantenlänge der Welt
	float sea_y;     // Meeresspiegel in Welt-Y
} p;

layout(set = 0, binding = 0, rgba16f) uniform restrict writeonly image2D dst;
layout(set = 0, binding = 1) uniform sampler2D height_tex;
layout(set = 0, binding = 2) uniform sampler2D color_tex;

const int DIRS = 16;
const int STEPS = 17;
// Schrittweiten in Texeln der Karte: nah dicht, fern grob (bis ~40 Welteinheiten).
const float RADII[STEPS] = float[STEPS](1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 11.0, 15.0, 20.0, 27.0,
	36.0, 48.0, 64.0, 86.0, 115.0, 154.0, 205.0);
const float PI = 3.14159265;

vec2 grid_uv(vec2 uv) {
	float n = max(p.grid_n, 2.0);
	return (uv * (n - 1.0) + 0.5) / n;
}

// Fläche, über der der Himmel steht: Gelände, über dem Meer der Meeresspiegel.
float surface(vec2 uv) {
	return max(textureLod(height_tex, grid_uv(uv), 0.0).r * p.hscale, p.sea_y);
}

vec3 normal_at(vec2 uv, float texel_uv, float texel_world) {
	float l = surface(uv - vec2(texel_uv, 0.0));
	float r = surface(uv + vec2(texel_uv, 0.0));
	float d = surface(uv - vec2(0.0, texel_uv));
	float u = surface(uv + vec2(0.0, texel_uv));
	return normalize(vec3(l - r, 2.0 * texel_world, d - u));
}

// ∫₀^θ (n_e·sin t + n_y·cos t)·sin t dt: kosinusgewichteter Himmel in einer
// Richtung, vom Zenit bis zum Winkel θ.
float slice(float n_e, float n_y, float theta) {
	return n_e * (0.5 * theta - 0.25 * sin(2.0 * theta)) + n_y * 0.5 * sin(theta) * sin(theta);
}

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = imageSize(dst);
	if (c.x >= size.x || c.y >= size.y) {
		return;
	}
	float texel_uv = 1.0 / float(size.x);
	float texel_world = p.world * texel_uv;
	vec2 uv = (vec2(c) + 0.5) * texel_uv;
	float y0 = surface(uv);
	vec3 n = normal_at(uv, texel_uv, texel_world);

	float open = 0.0;     // Himmel mit Nachbarn
	float flat_ = 0.0;    // Himmel ohne Nachbarn (Godots Annahme)
	vec3 bounce = vec3(0.0);
	for (int i = 0; i < DIRS; i++) {
		float phi = (float(i) + 0.5) * 2.0 * PI / float(DIRS);
		vec2 e = vec2(cos(phi), sin(phi));
		// Höchster Horizont in dieser Richtung und wo er steht.
		float tan_h = 0.0;
		vec2 at = uv;
		for (int k = 0; k < STEPS; k++) {
			vec2 q = uv + e * RADII[k] * texel_uv;
			if (any(lessThan(q, vec2(0.0))) || any(greaterThan(q, vec2(1.0)))) {
				break;
			}
			float t = (surface(q) - y0) / (RADII[k] * texel_world);
			if (t > tan_h) {
				tan_h = t;
				at = q;
			}
		}
		float n_e = dot(n.xz, e);
		// Die eigene Fläche begrenzt den Himmel zur Bergseite hin.
		float limit = n_e < 0.0 ? atan(n.y, -n_e) : 0.5 * PI;
		float flat_i = slice(n_e, n.y, limit);
		float open_i = slice(n_e, n.y, min(limit, 0.5 * PI - atan(tan_h)));
		flat_ += flat_i;
		open += open_i;
		float w = flat_i - open_i;
		if (w > 1e-3) {
			// Der Werfer streut, was ihn trifft: Sonne nach seiner Neigung
			// plus Grundlicht. Farbe aus der Makrofarbe (sRGB → linear).
			vec3 albedo = pow(textureLod(color_tex, grid_uv(at), 0.0).rgb, vec3(2.2));
			float lit = max(dot(normal_at(at, texel_uv, texel_world), p.sun), 0.0);
			bounce += w * albedo * (lit + p.base);
		}
	}
	float norm = 2.0 / float(DIRS);
	imageStore(dst, c, vec4(bounce * norm, clamp(open / max(flat_, 1e-4), 0.0, 1.0)));
}
