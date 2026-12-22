// Verdeckung durch das Relief unterhalb der Lichtfelder: Fugen, Klüfte, Leisten,
// Unterseiten von Überhängen. Das Gelände (Klassen `terrain` und `rock`) legt sie
// in die 24 Instanz-Bits des G-Buffers, der Licht-Pass liest sie von dort.
#import "generated/classes.wgsl"

const RELIEF_SHADE_VALID: u32 = 0x10000u;

// Himmelssicht und Sonnensicht, je 0…1.
fn relief_shade_pack(sky: f32, sun: f32) -> u32 {
    return RELIEF_SHADE_VALID | (u32(clamp(sky, 0.0, 1.0) * 255.0 + 0.5) << 8u) | u32(clamp(sun, 0.0, 1.0) * 255.0 + 0.5);
}

// x: Faktor auf Himmel und Abpraller, y: Faktor auf die Sonne. Andere Klassen: 1.
fn relief_shade(class_id: u32, instance: u32) -> vec2<f32> {
    if ((class_id != CLASS_TERRAIN && class_id != CLASS_ROCK) || (instance & RELIEF_SHADE_VALID) == 0u) {
        return vec2<f32>(1.0);
    }
    return vec2<f32>(f32((instance >> 8u) & 255u), f32(instance & 255u)) / 255.0;
}

// Bodenfeuchte 0…1 in den Bits 17–23, mit ODER dazu: Senken und Altarme der Aue.
fn relief_moist_pack(moist: f32) -> u32 {
    return u32(clamp(moist, 0.0, 1.0) * 127.0 + 0.5) << 17u;
}

fn relief_moisture(class_id: u32, instance: u32) -> f32 {
    if (class_id != CLASS_TERRAIN || (instance & RELIEF_SHADE_VALID) == 0u) {
        return 0.0;
    }
    return f32((instance >> 17u) & 127u) / 127.0;
}
