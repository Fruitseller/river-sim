// Wolken je Pixel (halbe oder volle Auflösung, `cloud_quality`): Kumuli durch
// das Abstandsfeld, Hangwolken entlang des Geländes. Schreibt Streulicht und
// Durchlass samt der Luft davor; `composite.wgsl` legt sie über das Bild.
#import "common/gbuffer_read.wgsl"
#import "common/light.wgsl"
#import "common/air.wgsl"
#import "passes/clouds/subpixel.wgsl"

@group(3) @binding(0) var cloud_out: texture_storage_2d<rgba16float, write>;
@group(3) @binding(1) var dist_out: texture_storage_2d<rg32float, write>;   // Szene, Wolke

const CLOUD_FAR: f32 = 1400.0;

struct Layer {
    light: vec3<f32>,
    transmit: f32,
    dist: f32,          // mittlere Entfernung des Gesehenen, 0 = nichts
}

// Was von unten in die Wolke scheint: Abstrahlung der Insel, sonst das Meer.
fn ground_glow(xz: vec2<f32>) -> vec3<f32> {
    let sea = vec3<f32>(0.03, 0.05, 0.07) * sky_irradiance(vec3<f32>(0.0, 1.0, 0.0)) + 0.06 * sky_average();
    // Die Unterseite sieht einen Kreis so weit wie ihre Höhe: gröbste Stufen.
    return mix(sea, rad_at(sim_uv(xz), 7.5).rgb, light_field_weight(xz)) * shower_ground(vec3<f32>(xz.x, frame.grid.w, xz.y));
}

// Außennormale der Wolkenoberfläche samt Quellkuppen.
fn cloud_normal(p: vec3<f32>, e: f32) -> vec3<f32> {
    let k = vec2<f32>(1.0, -1.0);
    let a = p + k.xyy * e;
    let b = p + k.yyx * e;
    let c = p + k.yxy * e;
    let d = p + k.xxx * e;
    let g = k.xyy * cloud_inside(a, cloud_distance(a), 0.0) + k.yyx * cloud_inside(b, cloud_distance(b), 0.0)
        + k.yxy * cloud_inside(c, cloud_distance(c), 0.0) + k.xxx * cloud_inside(d, cloud_distance(d), 0.0);
    return -normalize(g + vec3<f32>(1e-5));
}

fn cumulus(origin: vec3<f32>, dir: vec3<f32>, limit: f32, offset: f32) -> Layer {
    var out = Layer(vec3<f32>(0.0), 1.0, 0.0);
    let base = cloud_base();
    let top = base + CLOUD_THICK;
    var enter = 0.0;
    var leave = limit;
    if (abs(dir.y) > 1e-4) {
        let a = (base - origin.y) / dir.y;
        let b = (top - origin.y) / dir.y;
        enter = max(min(a, b), 0.0);
        leave = min(max(a, b), limit);
    } else if (origin.y < base || origin.y > top) {
        return out;
    }
    if (leave <= enter) {
        return out;
    }
    let pixel = 2.0 * tan(0.5 * frame.camera.y) / f32(textureDimensions(cloud_out).y);
    let mu = dot(dir, frame.sun_dir.xyz);
    let sigma = sw(SW_CLOUD_DENSITY);
    let sun = sun_light(base + 3.0) * PI;
    var t = enter;
    var seen = 0.0;
    var weight = 0.0;
    var solid = false;
    var n = vec3<f32>(0.0, 1.0, 0.0);
    var source = vec3<f32>(0.0);
    for (var k = 0; k < 200 && t < leave; k++) {
        let p = origin + dir * t;
        let fine_step = max(0.12, 1.7 * pixel * t);
        let d = cloud_distance(p);
        if (d > CLOUD_DETAIL + 0.3) {
            // Schrumpfen und Wachsen stören den Abstand: nicht die volle Strecke.
            let wide = select(0.85, 0.55, light_field_weight(p.xz) > 0.0);
            t += max(wide * (d - CLOUD_DETAIL), fine_step);
            solid = false;
            continue;
        }
        // Rauschen, das kleiner ist als der Schritt, fällt weg.
        let fine = 1.0 - smoothstep(0.25, 0.9, fine_step);
        var density = cloud_density(p, d, max(fine, 0.02));
        if (density <= 0.0) {
            t += max(0.35 * max(d, 0.0), fine_step);
            solid = false;
            continue;
        }
        var at = t;
        if (!solid) {
            // Eintritt einkreisen: alle Pixel beginnen an der Oberfläche statt auf
            // ihrem Schrittraster, das nimmt Höhenlinien und Korn.
            var lo = t - fine_step;
            for (var j = 0; j < 3; j++) {
                let mid = 0.5 * (lo + at);
                let q = origin + dir * mid;
                if (cloud_density(q, cloud_distance(q), max(fine, 0.02)) > 0.0) {
                    at = mid;
                } else {
                    lo = mid;
                }
            }
            solid = true;
            at += 0.25 * fine_step;
            n = cloud_normal(origin + dir * at, max(0.22, 1.5 * fine_step));
        }
        let q = origin + dir * at;
        let dq = cloud_distance(q);
        density = max(cloud_density(q, dq, max(fine, 0.02)), 0.02);
        let dt = min(fine_step * (1.0 + 2.0 * clamp(-dq, 0.0, 2.0)), leave - at);
        // Das Licht der äußersten Schicht macht fast das ganze Bild: tiefer drin
        // gilt das letzte weiter.
        if (out.transmit > 0.45) {
            // Zur Sonne: drei nahe Abgriffe mit Rauschen (die Kuppen beschatten
            // einander), dahinter die vorgerechnete Tiefe.
            let s = frame.sun_dir.xyz;
            var near = 0.0;
            var step = 0.2;
            var reach = 0.0;
            for (var j = 0; j < 3; j++) {
                reach += step;
                let l = q + s * (reach - 0.5 * step);
                near += cloud_density(l, cloud_distance(l), 0.0) * step;
                step *= 2.2;
            }
            let depth = near * sigma + cloud_sun_depth(q + s * (reach + 0.5));
            let h = clamp((q.y - base) / CLOUD_THICK, 0.0, 1.0);
            // Himmel und Boden nach der Normale der Kuppe, in Kerben weniger. Über der
            // Insel ersetzt ihr Schein von unten das Meer.
            let open = mix(0.4, 1.0, exp(-0.7 * max(-dq, 0.0)));
            let down = clamp(0.5 - 0.5 * n.y, 0.0, 1.0);
            let glow = ground_glow(q.xz) * down * light_field_weight(q.xz);
            let around = (sky_irradiance(n) + glow) * open * 0.8;
            // Puder: dünne Ränder streuen das Licht nur einmal und wirken dunkler,
            // außer man blickt zur Sonne.
            let powder = mix(1.0 - 0.55 * exp(-2.2 * (near * sigma + density)), 1.0, smoothstep(-0.2, 0.9, mu));
            // Mehrfach gestreutes Licht folgt dem Fluss durch die Oberfläche: der
            // Sonne zugewandte Kuppen hell, streifend getroffene grau. In den
            // Kerben zwischen ihnen kommt weniger an.
            let flux = mix(0.3, 1.3, smoothstep(-0.3, 0.95, dot(n, s)));
            let crevice = mix(0.45, 1.0, smoothstep(-1.4, 0.1, dq));
            let light = scatter_sun(depth, mu, flux * crevice) * powder * sw(SW_CLOUD_LIGHT);
            source = sun * light + around;
        }
        let through = exp(-density * sigma * dt);
        let w = out.transmit * (1.0 - through);
        out.light += source * w;
        seen += at * w;
        weight += w;
        out.transmit *= through;
        t = at + dt;
        if (out.transmit < 0.03) {
            // Den Rest der undurchsichtigen Wolke auffüllen.
            out.light /= 1.0 - out.transmit;
            out.transmit = 0.0;
            break;
        }
    }
    if (weight > 0.0) {
        let mid = seen / weight;
        out.dist = mid;
        let a = air_between(origin + dir * mid);
        // Zum Horizont verschwinden die Wolken im Dunst.
        let fade = 1.0 - smoothstep(0.6 * CLOUD_FAR, CLOUD_FAR, mid);
        let cover = (1.0 - out.transmit) * fade;
        out.light = (out.light * a.transmit) * fade + a.scatter * cover;
        out.transmit = 1.0 - cover;
    }
    return out;
}

fn banks(origin: vec3<f32>, dir: vec3<f32>, limit: f32, offset: f32) -> Layer {
    var out = Layer(vec3<f32>(0.0), 1.0, 0.0);
    // Quader über der Insel, in dem Hangwolken liegen können.
    let lo = vec3<f32>(frame.field_rect.x, frame.grid.w + 2.0, frame.field_rect.y);
    let hi = vec3<f32>(lo.x + frame.field_rect.w, frame.grid.w + 13.0, lo.z + frame.field_rect.w);
    let inv = 1.0 / select(dir, vec3<f32>(1e-6), abs(dir) < vec3<f32>(1e-6));
    let a = (lo - origin) * inv;
    let b = (hi - origin) * inv;
    let near = min(a, b);
    let far = max(a, b);
    let enter = max(max(near.x, near.y), max(near.z, 0.0));
    let leave = min(min(far.x, far.y), min(far.z, limit));
    if (leave <= enter) {
        return out;
    }
    let mu = dot(dir, frame.sun_dir.xyz);
    let s = frame.sun_dir.xyz;
    var t = enter;
    var seen = 0.0;
    var weight = 0.0;
    for (var k = 0; k < 140 && t < leave; k++) {
        let p = origin + dir * t;
        // Weit über dem Boden liegt nichts: große Schritte.
        let above = p.y - surface_height_lod(p.xz, 6.0);
        let bank = textureSampleLevel(cloud_bank, samp_linear, sim_uv(p.xz), 2.0);
        var dt = clamp(0.35 * (above - 3.5), max(0.15, 0.0036 * t), 6.0);
        // Kein Kondensat in der Nähe oder unter bzw. über dem Wolkenniveau.
        let off = max(bank.g - 1.2 - p.y, p.y - bank.g - 5.2);
        if (bank.r < 0.02 || off > 0.0) {
            t += max(dt, max(0.7, 0.8 * off));
            continue;
        }
        let q = p + dir * dt * offset;
        let density = bank_density(q, true);
        if (density > 0.001) {
            // Selbstschatten grob, dazu Berge und Kumuli.
            let shade = (bank_density(q + s * 0.4, false) * 0.8 + bank_density(q + s * 1.2, false) * 1.2);
            let v = sun_visibility_lod(q, 2.0) * cloud_sun_transmit(q);
            let source = sun_light(q.y) * PI * v * scatter_sun(shade, mu, 1.0) * sw(SW_CLOUD_LIGHT) * 0.75 + weather_average(q) * 0.7
                + ground_glow(q.xz) * 0.4;
            let through = exp(-density * dt);
            let w = out.transmit * (1.0 - through);
            out.light += source * w;
            seen += t * w;
            weight += w;
            out.transmit *= through;
            if (out.transmit < 0.02) {
                break;
            }
        }
        t += dt;
    }
    if (weight > 0.0) {
        out.dist = seen / weight;
        let a2 = air_between(origin + dir * out.dist);
        out.light = out.light * a2.transmit + a2.scatter * (1.0 - out.transmit);
    }
    return out;
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(cloud_out);
    if (any(id.xy >= size)) {
        return;
    }
    let scale = i32(round(frame.viewport.x / f32(size.x)));
    let pix = min(vec2<i32>(id.xy) * scale + cloud_subpixel(scale), vec2<i32>(frame.viewport.xy) - 1);
    let depth = depth_at(pix);
    let ray = view_ray(pixel_uv(pix));
    let origin = frame.camera_pos.xyz;
    var limit = CLOUD_FAR;
    if (depth > 0.0) {
        limit = distance(world_at(pix), origin);
    }
    // 2×2-Muster: das bilineare Hochskalieren mittelt es wieder heraus.
    let offset = fract(f32((id.x & 1u) * 2u + ((id.x ^ id.y) & 1u)) * 0.25 + 0.125 + 0.618034 * frame.time.w);
    var c = Layer(vec3<f32>(0.0), 1.0, 0.0);
    if (sw_on(SW_CLOUDS)) {
        c = cumulus(origin, ray, limit, offset);
    }
    var b = Layer(vec3<f32>(0.0), 1.0, 0.0);
    if (sw_on(SW_CLOUD_BANKS)) {
        b = banks(origin, ray, limit, offset);
    }
    // Von oben gesehen liegen die Kumuli vor den Hangwolken, von unten dahinter.
    var light = b.light + b.transmit * c.light;
    if (origin.y > cloud_base()) {
        light = c.light + c.transmit * b.light;
    }
    textureStore(cloud_out, id.xy, vec4<f32>(light, b.transmit * c.transmit));
    let far = select(CLOUD_FAR, limit, depth > 0.0);
    let dist = select(select(far, b.dist, b.dist > 0.0), c.dist, c.dist > 0.0 && 1.0 - c.transmit > 0.3);
    textureStore(dist_out, id.xy, vec4<f32>(min(far, CLOUD_FAR), min(dist, CLOUD_FAR), 0.0, 0.0));
}
