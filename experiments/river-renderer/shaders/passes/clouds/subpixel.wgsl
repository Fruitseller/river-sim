// Was Marsch und Hochskalieren der Wolken teilen.
#import "common/frame.wgsl"

const CLOUD_FAR: f32 = 1400.0;   // so weit reicht der Strahl, auch wo nichts steht

// Welches Pixel jedes 2×2-Blocks dieses Bild marschiert (halbe Auflösung).
fn cloud_subpixel(scale: i32) -> vec2<i32> {
    if (scale < 2) {
        return vec2<i32>(0);
    }
    // Gemittelte Referenzbilder zählen ihre eigenen Bilder.
    let k = i32(frame.time.z + frame.time.w) & 3;
    return vec2<i32>(select(0, 1, k == 0 || k == 3), select(0, 1, k == 1 || k == 3));
}
