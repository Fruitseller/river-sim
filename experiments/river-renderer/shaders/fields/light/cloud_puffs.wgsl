// Was die Abstandsfelder der Kumuli und der Wolkentürme teilen (cloud_shape.wgsl, tower_shape.wgsl).
#import "common/noise.wgsl"

fn rnd(p: vec3<i32>) -> vec3<f32> {
    return vec3<f32>(pcg3(p + 65536) >> vec3<u32>(8u)) / 16777215.0;
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn wrap(i: vec2<i32>, n: i32) -> vec2<i32> {
    return ((i % n) + n) % n;
}

fn worley(x: vec3<f32>, period: vec3<i32>) -> f32 {
    let i = vec3<i32>(floor(x));
    var best = 1.0;
    for (var k = 0; k < 27; k++) {
        let c = i + vec3<i32>(k % 3, (k / 3) % 3, k / 9) - 1;
        let w = ((c % period) + period) % period;
        best = min(best, distance(vec3<f32>(c) + rnd(w + vec3<i32>(0, 0, 900)), x));
    }
    return 1.0 - best;
}
