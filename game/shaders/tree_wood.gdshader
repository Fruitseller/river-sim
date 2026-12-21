// Experiment „Wald" (#341, `RS_EXPERIMENT=1`, ForestTrees.gd): Laubkronen
// der Nahsicht aus Laubbüscheln statt aus Kugelflächen. Nur für die Liste
// der nahen Laubbäume (Mesh TreeMesh.build_broadleaf_clumps); Nadelbäume,
// ferne Mischform und Schattenkarte zeichnen weiter mit tree.gdshader.
//
// - Jedes Büschel ist eine Scheibe zur Kamera (alle Scheiben liegen parallel
//   zur Bildebene, sie schneiden sich also nie, sie verdecken sich nur nach
//   der Tiefe). Ein Kern und sechs Blattballen ringsum ergeben den gelappten
//   Umriss, Rauschen in Blattgröße franst ihn aus (Alpha-Schnitt): die Krone
//   hat keine glatte Silhouette mehr.
// - Licht: Wölbung des Blattballens im Sichtraum, gemischt mit der Richtung
//   von der Kronenmitte (NORMAL aus dem Mesh). So hat die ganze Krone eine
//   Licht- und eine Schattenseite und jedes Büschel seine eigene.
// - Kehlen zwischen den Ballen, Büschel innen und unten in der Krone dunkel
//   (COLOR.r): zwischen den Büscheln sieht man in die Krone.
// - Ton je Büschel und je Baum gestreut (die Bäume selbst streut
//   tree_place.glsl mit `wood`).
shader_type spatial;
// Die Büschel stellt vertex() selbst zur Kamera, also im Sichtraum.
render_mode cull_back, depth_draw_opaque, skip_vertex_transform;

#define SUN_BAKE_BACKLIGHT
#include "res://shaders/sun_bake.gdshaderinc"

varying vec3 v_tint;
varying float v_shade;
varying float v_crown;
// Ecke −1 … 1 und Kennung des Büschels (1 … 2); 0 am Stamm.
varying vec2 v_uv;
varying flat float v_clump;

float tree_hash(float x) {
	return fract(sin(x * 127.1 + 311.7) * 43758.5453);
}

float leaf_hash(vec2 p) {
	vec3 q = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
	q += dot(q, q.yzx + 33.33);
	return fract((q.x + q.y) * q.z);
}

// Wertrauschen 2D (Blattrand und Korn).
float leaf_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(leaf_hash(i), leaf_hash(i + vec2(1.0, 0.0)), f.x),
		mix(leaf_hash(i + vec2(0.0, 1.0)), leaf_hash(i + vec2(1.0, 1.0)), f.x), f.y);
}

void vertex() {
	float shrub = step(1.5, INSTANCE_CUSTOM.x);
	vec2 org = MODEL_MATRIX[3].xz;
	float seed = fract(sin(dot(org, vec2(12.9898, 78.233))) * 43758.5453);
	v_tint = INSTANCE_CUSTOM.yzw;
	v_shade = COLOR.r;
	v_crown = COLOR.g;
	v_uv = vec2(0.0);
	v_clump = 0.0;
	if (COLOR.a > 0.5) {
		// Büschel: Mitte je Baum verwackelt, Größe gestreut, einzelne fehlen
		// (Lücken in der Krone); dann als Scheibe zur Kamera.
		float ci = UV2.y * 64.0;
		float h1 = tree_hash(seed * 61.3 + ci * 7.17);
		float h2 = tree_hash(seed * 17.9 + ci * 3.31);
		float h3 = tree_hash(seed * 29.1 + ci * 11.7);
		float h4 = tree_hash(seed * 43.7 + ci * 5.93);
		float h5 = tree_hash(seed * 71.9 + ci * 2.71);
		vec3 c = VERTEX + (vec3(h2, h3, h4) - 0.5) * vec3(0.12, 0.08, 0.12);
		float r = UV2.x * mix(0.75, 1.3, h1) * step(0.07, h5);
		if (shrub > 0.5) {
			// Busch: Krone bis zum Boden.
			c.y = (c.y - 0.27) / 0.73;
		}
		float s = sqrt(length(MODEL_MATRIX[0].xyz) * length(MODEL_MATRIX[1].xyz));
		VERTEX = (MODELVIEW_MATRIX * vec4(c, 1.0)).xyz + vec3(UV * r * s, 0.0);
		v_uv = UV;
		v_clump = 1.0 + fract(seed * 13.7 + ci * 0.618) * 0.999;
	} else {
		vec3 v = VERTEX;
		if (shrub > 0.5) {
			v.y = (v.y - 0.27) / 0.73;
		}
		VERTEX = (MODELVIEW_MATRIX * vec4(v, 1.0)).xyz;
	}
	NORMAL = normalize(MODELVIEW_NORMAL_MATRIX * NORMAL);
}

void fragment() {
	vec3 bark = vec3(0.065, 0.048, 0.034);
	float ao = v_shade * v_shade;
	vec3 leaf = v_tint * mix(0.38, 1.35, ao);
	vec3 nv = NORMAL;
	float alpha = 1.0;
	if (v_clump > 0.5) {
		float cid = v_clump * 41.0;
		// Je Büschel gedreht, damit Lappen und Rauschgitter nicht gleich liegen.
		float ang = v_clump * 23.0;
		mat2 rot = mat2(vec2(cos(ang), sin(ang)), vec2(-sin(ang), cos(ang)));
		vec2 uv = rot * v_uv;
		// Gelappter Ballen: ein Kern und sechs Blattballen ringsum, jeder mit
		// eigener Wölbung. Der Punkt gehört zum Ballen, in dem er am weitesten
		// innen liegt; zwischen den Ballen bleibt eine dunkle Kehle.
		float best = length(uv) / 0.52;
		vec2 lc = vec2(0.0);
		float lr = 0.52;
		for (int k = 1; k < 7; k++) {
			float fk = float(k);
			float hk = fract(v_clump * 7.13 + fk * 0.618);
			float hk2 = fract(hk * 7.13 + 0.31);
			vec2 c = vec2(cos(fk * 1.0472 + hk), sin(fk * 1.0472 + hk)) * mix(0.36, 0.56, hk2);
			float r = mix(0.26, 0.40, hk);
			float d = length(uv - c) / r;
			if (d < best) {
				best = d;
				lc = c;
				lr = r;
			}
		}
		float n3 = leaf_noise(uv * 13.0 + cid);
		float n4 = leaf_noise(uv * 27.0 - cid);
		float rim = best + (n3 - 0.5) * 0.35 + (n4 - 0.5) * 0.22;
		alpha = 1.0 - smoothstep(0.90, 0.98, rim);
		// Wölbung des Ballens (zurückgedreht in den Sichtraum), dazu das Korn
		// der Blätter, dann mit der Kronenrichtung gemischt.
		vec2 lv = (uv - lc) / lr;
		float lz = sqrt(max(1.0 - dot(lv, lv), 0.0));
		vec2 lv_v = transpose(rot) * lv;
		vec3 sn = normalize(vec3(lv_v * 0.75 + v_uv * 0.35 + (vec2(n3, n4) - 0.5) * 0.5, lz + 0.25));
		nv = normalize(mix(NORMAL, sn, 0.45));
		// Kehlen zwischen den Ballen und der Rand des Büschels dunkel.
		float body = mix(0.55, 1.0, 1.0 - smoothstep(0.35, 0.95, best))
			* mix(0.70, 1.0, 1.0 - smoothstep(0.35, 0.9, length(v_uv)));
		float grain = mix(0.80, 1.12, n4);
		float tone_id = fract(v_clump * 7.31);
		vec3 tone = mix(vec3(0.84, 0.86, 0.92), vec3(1.12, 1.14, 0.94), tone_id);
		leaf *= tone * grain * body * 1.06;
	}
	ALBEDO = mix(bark, leaf, v_crown);
	NORMAL = nv;
	ALPHA = alpha;
	ALPHA_SCISSOR_THRESHOLD = 0.5;
	ROUGHNESS = 0.85;
	SPECULAR = 0.25;
	// Laub lässt Licht durch: Gegenlicht leuchtet die Büschelränder an.
	BACKLIGHT = v_tint * 0.45 * v_crown;
	SUN_BAKE_FRAGMENT((INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz)
}
