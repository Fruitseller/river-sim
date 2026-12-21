// Schichtfolge der Sim im Raum. `sim_lithBed` (Sim-Höhe der Schichtebene,
// geneigt und gefaltet) und `sim_lithProvince` sind 2D-Felder; zusammen mit der
// Höhe eines Punkts ergeben sie das Gestein an JEDEM Raumpunkt, auch mitten in
// einer Wand, die in der Aufsicht nur eine Zelle breit ist. Gleiche Formel wie
// `Terrain.updateLithology` (Harte Lagen an den ganzen Zahlen der
// Schichtkoordinate, weiche dazwischen).
#import "common/frame.wgsl"

// SimConfig.lithLayerThickness und lithProvinceMix (Produktionswerte; stehen im
// Manifest unter sim.config, hier fest, bis der Loader sie durchreicht).
const STRATA_THICKNESS: f32 = 0.06;
const STRATA_PROVINCE_MIX: f32 = 0.35;

// Schichtkoordinate an Welt-Y `y`; `bed` = sim_lithBed am Ort (Sim-Höhe).
fn strata_layer(y: f32, bed: f32) -> f32 {
    return (y / frame.world.x - bed) / STRATA_THICKNESS;
}

// Mächtigkeit eines Schichtpakets in Welt-Y.
fn strata_period() -> f32 {
    return STRATA_THICKNESS * frame.world.x;
}

// Härte −1 weich … +1 hart.
fn strata_hardness(layer: f32, province: f32) -> f32 {
    let tri = abs(2.0 * fract(layer) - 1.0);
    let wave = 2.0 * tri * tri * (3.0 - 2.0 * tri) - 1.0;
    return clamp((1.0 - STRATA_PROVINCE_MIX) * wave + STRATA_PROVINCE_MIX * province, -1.0, 1.0);
}
