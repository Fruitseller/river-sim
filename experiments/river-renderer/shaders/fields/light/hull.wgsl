// Höhe, mit der das Gelände Licht verdeckt: DER Leseweg von Sonnenschatten,
// Horizonten und Abpraller. Feld `surface_top` (renderer/src/fields/relief/): die
// höchste Fläche über jedem Ort NACH der Fels-Verschiebung, Raster und Mips wie
// `height`. `surface_top=0` nimmt zum Vergleich das Höhenfeld.
#import "common/surface.wgsl"

@group(3) @binding(10) var surface_top: texture_2d<f32>;

fn hull_height(xz: vec2<f32>, lod: f32) -> f32 {
    if (!sw_on(SW_SURFACE_TOP)) {
        return surface_height_lod(xz, lod);
    }
    return textureSampleLevel(surface_top, samp_linear, sim_uv(xz), lod).r;
}
