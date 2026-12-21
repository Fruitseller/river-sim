use super::raster::half_bits;
use super::station::monotone_downstream;

#[test]
fn water_never_climbs() {
    let h = [5.0, 5.2, 4.0, 4.5, 4.4, 1.0, 1.0, 1.5];
    let m = monotone_downstream(&h);
    assert!(m.windows(2).all(|w| w[1] <= w[0]), "{m:?}");
    assert!((m.iter().sum::<f32>() - h.iter().sum::<f32>()).abs() < 1e-4, "Mittel bleibt");
}

#[test]
fn half_floats_match_reference_values() {
    for (x, bits) in [(0.0, 0), (1.0, 0x3c00), (-2.0, 0xc000), (0.5, 0x3800), (65504.0, 0x7bff), (1e9, 0x7bff), (5.960_464_5e-8, 1)] {
        assert_eq!(half_bits(x), bits, "{x}");
    }
}
