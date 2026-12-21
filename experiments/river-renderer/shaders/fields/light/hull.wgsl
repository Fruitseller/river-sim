// Höhe, mit der das Gelände Licht verdeckt: DER Leseweg von Sonnenschatten,
// Horizonten und Abpraller. Heute das Höhenfeld. Die Fels-Verschiebung (Bänke, bis
// 0,42 Einheiten waagerecht) steckt nicht darin; liefert das Gelände ein Feld
// der verschobenen Hüllhöhe, wird es NUR hier gelesen.
#import "common/surface.wgsl"

fn hull_height(xz: vec2<f32>, lod: f32) -> f32 {
    return surface_height_lod(xz, lod);
}
