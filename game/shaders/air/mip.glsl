// Nächste Mip-Stufe der Wolkenkarte als 2×2-Mittel (scripts/Air.gd).
// Air.gd setzt `#define MAP_FORMAT` davor: rg8 (Standard) oder r8 (E3, `RS_SKYSEA=0`).
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;
layout(set = 0, binding = 0) uniform sampler2D src;   // linear, genau eine Stufe
layout(set = 0, binding = 1, MAP_FORMAT) uniform restrict writeonly image2D dst;
layout(push_constant, std430) uniform Params {
	vec4 size;   // xy Zielgröße
} p;

void main() {
	ivec2 c = ivec2(gl_GlobalInvocationID.xy);
	if (any(greaterThanEqual(c, ivec2(p.size.xy)))) {
		return;
	}
	imageStore(dst, c, textureLod(src, (vec2(c) + 0.5) / p.size.xy, 0.0));
}
