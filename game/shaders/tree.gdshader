// Einzelbäume (#236). WO ein Baum steht, wie groß und welcher Art er ist,
// schreibt der Compute-Pass `tree_place.glsl` jedes Bild in die Instanzdaten
// (Transform mit Standort, Drehung und Größe; INSTANCE_CUSTOM = Nadelbaum-
// Anteil, +2 für Gebüsch, und Laubfarbe). Hier nur die Form: das Mesh trägt
// Nadelbaum (VERTEX/NORMAL) und Laubbaum (CUSTOM0/CUSTOM1) mit derselben
// Topologie (TreeMesh.gd), gemischt nach dem Anteil.
//
// #341: Laubkronen aus Büscheln (COLOR.b > 0, Mitte in UV/UV2) verschieben
// und skalieren ihre Büschel je Baum (Saat aus dem Standort), Gebüsch zieht
// die Krone bis zum Boden; Kronenbasis und Büschel-Unterseiten dunkel, die
// Kuppe hell, damit die Formen im Streiflicht lesen.
shader_type spatial;
// Die Instanz skaliert ungleichmäßig (schlanke Nadelbäume): Normalen über
// die inverse Transponierte.
render_mode cull_back, depth_draw_opaque, ensure_correct_normals;

#define SUN_BAKE_BACKLIGHT
#include "res://shaders/sun_bake.gdshaderinc"

varying vec3 v_tint;
varying float v_shade;
varying float v_crown;
// Form-Raum (Höhe 1) samt Saat: Laubpartien je Baum verschieden.
varying vec3 v_obj;

float tree_hash(float x) {
	return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

float tree_hash3(vec3 p) {
	p = fract(p * vec3(0.1031, 0.1030, 0.0973));
	p += dot(p, p.yxz + 33.33);
	return fract((p.x + p.y) * p.z);
}

// Wertrauschen 3D: Laubpartien auf der Krone (dunkle Lücken, helle Büschel).
float leaf_noise(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	float a = mix(mix(tree_hash3(i), tree_hash3(i + vec3(1, 0, 0)), f.x),
		mix(tree_hash3(i + vec3(0, 1, 0)), tree_hash3(i + vec3(1, 1, 0)), f.x), f.y);
	float b = mix(mix(tree_hash3(i + vec3(0, 0, 1)), tree_hash3(i + vec3(1, 0, 1)), f.x),
		mix(tree_hash3(i + vec3(0, 1, 1)), tree_hash3(i + vec3(1, 1, 1)), f.x), f.y);
	return mix(a, b, f.z);
}

void vertex() {
	float shrub = step(1.5, INSTANCE_CUSTOM.x);
	float con = INSTANCE_CUSTOM.x - 2.0 * shrub;
	vec3 v = mix(CUSTOM0.xyz, VERTEX, con);
	vec3 nrm = mix(CUSTOM1.xyz, NORMAL, con);
	// Saat je Baum aus dem Standort: stabil über Bilder, egal in welcher
	// Reihenfolge der Pass die Instanzen schreibt.
	vec2 org = MODEL_MATRIX[3].xz;
	float seed = fract(sin(dot(org, vec2(12.9898, 78.233))) * 43758.5453);
	if (COLOR.b > 0.0) {
		float bi = COLOR.b * 16.0;
		vec3 c = vec3(UV.x, UV2.x, UV.y);
		float h1 = tree_hash(seed * 61.3 + bi * 7.17);
		float h2 = tree_hash(seed * 17.9 + bi * 3.31);
		float h3 = tree_hash(seed * 29.1 + bi * 11.7);
		float h4 = tree_hash(seed * 43.7 + bi * 5.93);
		// Büschel fehlen teils (Lücken in der Krone), andere quellen auf.
		float sc = mix(0.6, 1.25, h1);
		vec3 off = (vec3(h2, h3, h4) - 0.5) * vec3(0.16, 0.10, 0.16);
		v = c + off + (v - c) * sc;
	}
	if (shrub > 0.5) {
		// Busch: Krone bis zum Boden, der Stamm verschwindet darunter.
		v.y = (v.y - 0.27) / 0.73;
	}
	VERTEX = v;
	NORMAL = normalize(nrm);
	v_obj = v + vec3(seed * 37.0, 0.0, seed * 91.0);
	v_tint = INSTANCE_CUSTOM.yzw;
	v_shade = COLOR.r;
	v_crown = COLOR.g;
}

void fragment() {
	vec3 bark = vec3(0.065, 0.048, 0.034);
	// Kronenbasis tief im Schatten, Kuppe im Licht.
	float ao = v_shade * v_shade;
	// Laubpartien: zwei Oktaven auf der Krone, Lücken dunkel; blendet über
	// die Pixelgröße aus, wenn die Partien kleiner als ein Pixel werden.
	float lf = leaf_noise(v_obj * 14.0) * 0.65 + leaf_noise(v_obj * 31.0) * 0.35;
	float px = length(fwidth(v_obj)) * 14.0;
	float clump = mix(1.0, mix(0.55, 1.2, smoothstep(0.25, 0.75, lf)), 1.0 - smoothstep(0.4, 1.2, px));
	vec3 leaf = v_tint * mix(0.38, 1.35, ao) * clump;
	ALBEDO = mix(bark, leaf, v_crown);
	ROUGHNESS = 0.85;
	SPECULAR = 0.25;
	// Laub lässt Licht durch: Gegenlicht leuchtet die Kronenränder grün an.
	BACKLIGHT = v_tint * 0.35 * v_crown;
	SUN_BAKE_FRAGMENT((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz)
}
