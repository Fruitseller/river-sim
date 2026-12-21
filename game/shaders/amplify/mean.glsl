// Zellmittel der rohen Abweichung (fein − bilineare Sim-Höhe) je Sim-Zelle.
// mean_solve.glsl macht daraus das Korrekturfeld, bind.glsl zieht es ab: die
// Verfeinerung erhält das Mittel. Zweiter Kanal: das Zellmittel der
// Felsform (crag_form.glsl, #341), getrennt, weil bind.glsl sie NACH der
// weichen Schranke addiert.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D src_height;
layout(set = 0, binding = 1) uniform sampler2D sim_height;  // linear
layout(set = 0, binding = 2, rg32f) uniform writeonly image2D dst_mean;
layout(set = 0, binding = 3) uniform sampler2D src_flux;    // a Gefälle der Sim-Fläche
layout(set = 0, binding = 4) uniform sampler2D src_crag;    // r Felsform (crag_form.glsl)
layout(push_constant, std430) uniform Params {
	vec4 size;   // x Sim-Gitter n, y Texel je Zelle, z Überhöhung
	vec4 rock;   // Stellwerte der Felsform (common.glsl, rock_detail)
	vec4 geo;    // Gesteinsform (common.glsl, rock_geo_form)
	vec4 world;  // x Sim-Zellweite in Welteinheiten, y Abtrag an Wänden
} pc;

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	int n = int(pc.size.x);
	if (p.x >= n || p.y >= n) {
		return;
	}
	int k = int(pc.size.y);
	float fine_n = float(n * k);
	float sum = 0.0;
	float crag = 0.0;
	for (int b = 0; b < k; b++) {
		for (int a = 0; a < k; a++) {
			ivec2 q = p * k + ivec2(a, b);
			vec2 uv = (vec2(q) + 0.5) / fine_n;
			// Mit der Felsform (#341), genau wie bind.glsl sie addiert.
			vec2 cell = (vec2(q) + 0.5) / float(k) - 0.5;
			float fine = texelFetch(src_height, q, 0).r;
			float crest = pc.rock.y > 0.0 ? sim_crest(sim_height, uv, 1.5 / float(n), pc.size.z) : 0.0;
			float hs = textureLod(sim_height, uv, 0.0).r * pc.size.z;
			float slope = texelFetch(src_flux, q, 0).a;
			fine = wall_erosion(fine, hs, slope, pc.geo, pc.world.y);
			fine += rock_detail(cell, slope, fine, pc.rock, crest, pc.geo, cell * pc.world.x, hs);
			sum += fine - hs;
			crag += texelFetch(src_crag, q, 0).r;
		}
	}
	imageStore(dst_mean, p, vec4(sum, crag, 0.0, 0.0) / float(k * k));
}
