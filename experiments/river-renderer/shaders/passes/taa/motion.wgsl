// Bewegung eines Bildpixels für alles, was über Bilder hinweg vergleicht
// (TAAU, Flimmer-Messung). Forward-Flächen (Wasser) stehen nicht im G-Buffer:
// sie liegen vor der opaken Tiefe, ihre Bewegung folgt aus Tiefe und Kamera.
#import "common/gbuffer_read.wgsl"

fn visible_motion(pix: vec2<i32>, forward: bool) -> vec2<f32> {
    if (forward) {
        let p = world_at(pix);
        return motion_between(p, p);
    }
    return motion_at(pix);
}
