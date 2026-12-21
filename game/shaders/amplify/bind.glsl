// Bindung an die Sim (#238): aus dem verfeinerten Zustand wird die
// Abweichung von der bilinearen Sim-Fläche, und zwar
//  - ohne das Mittel (Korrekturfeld aus mean_solve.glsl, bilinear),
//  - in fester Schranke (weich gedeckelt),
//  - null an Wasser, Flussbändern und ihrem Saum (Schutzmaske #154) und am
//    Küstensaum (mask.glsl): die Küstenlinie bleibt, Bänder werden nicht
//    verschüttet,
//  - wo Wasser steht, nie über dem Wasserspiegel.
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D src_height;
layout(set = 0, binding = 1) uniform sampler2D sim_height;  // linear
layout(set = 0, binding = 2) uniform sampler2D sim_filled;  // linear
layout(set = 0, binding = 3) uniform sampler2D cell_mask;   // linear, aus mask.glsl
layout(set = 0, binding = 4) uniform sampler2D cell_mean;   // linear
layout(set = 0, binding = 5, rg16f) uniform writeonly image2D dst_offset;  // r Abweichung, g Maske
layout(set = 0, binding = 6) uniform sampler2D src_flux;    // a Gefälle der Sim-Fläche
layout(push_constant, std430) uniform Params {
	vec4 size;    // xy Größe, z Überhöhung, w Meeresspiegel (Sim-Höhe)
	vec4 bound;   // x Schranke nach unten, y nach oben (Welteinheiten), z Stärke,
	              // w Tümpeltiefe (Sim-Höhe)
	vec4 steep;   // x Stärke an Steilwänden, yz Gefälle von … bis, w Wellenlänge der
	              // Gebiete in Sim-Zellen
	vec4 region;  // x Stärke in den ruhigen Gebieten (Anteil), y Sim-Gitter n
} pc;

// Felsplatten (#341): Voronoi-Blöcke von ~2,2 Sim-Zellen (≈ 35 m), jeder mit
// eigener Höhe und Neigung, dazwischen Fugen. Gibt die Abweichung in
// Welteinheiten zurück (Mittel ≈ 0). Auf Steilhängen kräftig, auf Grashängen
// als flache Felsköpfe. Rauschen nur aus der Position: gleicher Eingang,
// gleicher Ausgang.
float crag(vec2 cell, float slope) {
	// Gebietsweise: manche Hänge glatter Rasen, andere felsdurchsetzt.
	float region = smoothstep(0.3, 0.7, vnoise(cell / 14.0 + 7.7));
	float amp = 0.012 * region + 0.11 * smoothstep(0.35, 1.4, slope) * mix(0.55, 1.0, region);
	vec2 q = cell / 2.2;
	ivec2 qi = ivec2(floor(q));
	vec2 qf = fract(q);
	float d1 = 9.0;
	float d2 = 9.0;
	float top = 0.0;
	for (int y = -1; y <= 1; y++) {
		for (int x = -1; x <= 1; x++) {
			ivec2 c = qi + ivec2(x, y);
			vec2 o = vec2(hash21(c + ivec2(1031, 77)), hash21(c + ivec2(57, 1113)));
			vec2 r = vec2(float(x), float(y)) + o - qf;
			float d = dot(r, r);
			if (d < d1) {
				d2 = d1;
				d1 = d;
				// Block: Grundhöhe plus Kippung über die Fläche.
				vec2 tilt = vec2(hash21(c + ivec2(9, 31)), hash21(c + ivec2(71, 5))) - 0.5;
				top = hash21(c + ivec2(313, 919)) + dot(r, tilt) * 1.2;
			} else if (d < d2) {
				d2 = d;
			}
		}
	}
	float edge = sqrt(d2) - sqrt(d1);
	float groove = 1.0 - smoothstep(0.0, 0.22, edge);
	// Zweite, feinere Klüftung (½ Maßstab) für gebrochene Kanten.
	float fine = vnoise(cell * 1.7 + 13.1) - 0.5;
	return amp * ((top - 0.5) * 1.0 - groove * 0.7 + fine * 0.35 + 0.2);
}

void main() {
	ivec2 p = ivec2(gl_GlobalInvocationID.xy);
	ivec2 size = ivec2(pc.size.xy);
	if (p.x >= size.x || p.y >= size.y) {
		return;
	}
	vec2 uv = (vec2(p) + 0.5) / vec2(size);
	float hs = textureLod(sim_height, uv, 0.0).r;
	float off = texelFetch(src_height, p, 0).r - hs * pc.size.z;
	// Erst das Mittel abziehen, dann die Schranke. Umgekehrt (zuerst gebaut)
	// lag die rohe Abweichung am Steilhang schon weit in der Sättigung: der
	// Abtrag senkt dort alles gleichmäßig um 30 bis 60 m, und die weiche
	// Schranke drückte die Rinnen darauf platt, die Felswände blieben glatt.
	off = shaped(off - textureLod(cell_mean, uv, 0.0).r, texelFetch(src_flux, p, 0).a,
		pc.bound, pc.steep);
	// Nicht jeder Hang gleich zerfurcht: ein grobes Rauschen aus der Position
	// (Wellenlänge `steep.w` Zellen) lässt die Form gebietsweise bis auf
	// `region.x` zurücktreten. Überall gleich stark las das Gelände in der
	// Totalen als gekämmt.
	vec2 cell = (vec2(p) + 0.5) / (pc.size.x / pc.region.y) - 0.5;
	float patch_noise = vnoise(cell / pc.steep.w + 31.7) * 0.65 + vnoise(cell / pc.steep.w * 2.3 + 5.2) * 0.35;
	off *= mix(pc.region.x, 1.0, smoothstep(0.35, 0.65, patch_noise));
	// Felsplatten obendrauf (#341), nach der Schranke: sie sind gewollte Form.
	float sim_slope = texelFetch(src_flux, p, 0).a;
	off += crag(cell, sim_slope);
	// Felsbänder an Wänden (#341): die Höhe wird je Band (~22 m, gewellt)
	// zur Bandmitte gezogen. Es entstehen flache Absätze und steile Stufen,
	// statt dass die Wand als glatter Vorhang mit Runsen hängt.
	float wall = smoothstep(0.9, 2.4, sim_slope);
	if (wall > 0.0) {
		float h = hs * pc.size.z + off;
		const float band = 0.30;
		float warp = (vnoise(cell * 0.35 + 3.3) - 0.5) * 0.35 + (vnoise(cell * 1.3 + 8.1) - 0.5) * 0.08;
		float saw = fract((h + warp) / band) - 0.5;
		off -= saw * band * 0.95 * wall;
	}
	// Schutzmaske und Küstensaum halten die Sim-Höhe (mask.glsl).
	// Der Küstensaum zusätzlich je Texel: unter ihm ist die Abweichung exakt
	// null, die Küstenlinie bleibt, wo die Sim sie hat.
	float sea = pc.size.w;
	float w = textureLod(cell_mask, uv, 0.0).r * smoothstep(sea + 0.008, sea + 0.04, hs);
	off *= w;
	// Steht Wasser in der Zelle, hebt die Verfeinerung sie nie über den
	// Spiegel. „Wasser“ ab der Tiefe, ab der der Terrain-Shader einen Tümpel
	// zeigt (`bound.w`, WaterRender.pondContourLo); die gefüllte Fläche der
	// Sim liegt fast überall um Zentimeter über dem Gelände, eine harte
	// Schwelle bei null verböte das Anheben auf zwei Dritteln des Landes.
	float depth = textureLod(sim_filled, uv, 0.0).r - hs;
	if (off > 0.0) {
		off *= 1.0 - smoothstep(pc.bound.w * 0.5, pc.bound.w, depth);
	}
	imageStore(dst_offset, p, vec4(off, w, 0.0, 0.0));
}
