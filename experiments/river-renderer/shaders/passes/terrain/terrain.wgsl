// Gelände: Instanz = Blatt der Zerlegung (renderer/src/passes/terrain/lod.rs).
//
// Fels steht im RAUM: der Vertex rückt entlang der Falllinie waagrecht nach
// außen (`rock_form`). Entlang der Falllinie steigt die geglättete Fläche
// monoton, das Profil kann also überhängen, aber sich nicht selbst schneiden.
// Das Fragment rechnet die Normale der verschobenen Fläche aus der Ableitung
// derselben Funktion und geht für die Feinform ein Stück in die Schale hinein.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"
#import "passes/terrain/fields.wgsl"
#import "passes/terrain/material.wgsl"

// Ganzzahl-Einheiten je Weltkante (lod::UNITS).
override LOD_UNITS: f32 = 1.0;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) base: vec3<f32>,   // unverschobener Punkt: Ort der Gesteinsfunktionen
    @location(2) @interpolate(flat) leaf: u32,
}

// Winkel eines Pixels: Pixelgröße in Welt = Abstand · Winkel.
fn pixel_angle() -> f32 {
    return 2.0 * tan(frame.camera.y * 0.5) * frame.viewport.w;
}

@vertex
fn vs_main(@location(0) ab: vec2<f32>, @location(1) v0: vec2<f32>, @location(2) v1: vec2<f32>,
           @location(3) v2: vec2<f32>, @builtin(instance_index) leaf: u32) -> VsOut {
    // Ganzzahlig, also auf gemeinsamen Kanten bitgleich.
    let q = v0 + ab.x * (v1 - v0) + ab.y * (v2 - v0);
    let xz = frame.grid.xy + q * ((frame.world.w - 1.0) * frame.world.z / LOD_UNITS);
    let h0 = surface_height_lod(xz, 2.0);
    let dist = distance(frame.camera_pos.xyz, vec3<f32>(xz.x, h0, xz.y));
    // Hängt nur am Ort, nicht am Blatt: Nachbarblätter verschieben gleich.
    let spacing = dist * pixel_angle() * sw(SW_TERRAIN_PX) * 0.7;
    let base = vec3<f32>(xz.x, surface_height_lod(xz, surface_lod(spacing) - 0.5), xz.y);
    var o: VsOut;
    o.world = base;
    o.base = base;
    o.leaf = leaf;
    let grad = smooth_grad(xz);
    let slope = length(grad);
    if (slope > 0.5 && sw_on(SW_SURFACE_ROCK)) {
        let site = rock_site(xz);
        let amount = rock_amount(xz, base.y, slope, site) * wall_amount(slope);
        if (amount > 0.0) {
            let form = rock_form(base, site, spacing);
            let out_dir = -grad / slope;
            o.world += vec3<f32>(out_dir.x, 0.0, out_dir.y) * (form.d * amount);
        }
    }
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

// Strahl durch die Schale: äußere Fläche = gezeichnetes Dreieck mit Normale n,
// die Feinform liegt `rock_fine` darunter. Liefert den Versatz des Treffpunkts.
fn shell_march(p: vec3<f32>, n: vec3<f32>, soft: f32) -> vec3<f32> {
    let v = normalize(p - frame.camera_pos.xyz);
    let down = max(-dot(v, n), 0.25);
    let steps = 10;
    var before = 0.0;
    var gap_before = rock_fine(p, soft).w;
    for (var i = 1; i <= steps; i++) {
        let depth = ROCK_SHELL * f32(i) / f32(steps);
        let gap = rock_fine(p + v * (depth / down), soft).w - depth;
        if (gap <= 0.0) {
            let t = mix(before, depth, gap_before / max(gap_before - gap, 1e-5));
            return v * (t / down);
        }
        before = depth;
        gap_before = gap;
    }
    return v * (ROCK_SHELL / down);
}

@fragment
fn fs_main(in: VsOut) -> GBufferOut {
    let dist = distance(frame.camera_pos.xyz, in.world);
    let px = dist * pixel_angle();
    let xz = in.base.xz;
    let dx = dpdx(in.base);
    let dy = dpdy(in.base);

    // Normale der Geländefläche. In der Aufsicht ist ein Pixel an der Wand
    // schmal: feiner lesen als seine lange Kante.
    let footprint = max(length(dx.xz), length(dy.xz));
    let n0 = surface_normal_lod(xz, surface_lod(footprint) - 0.8);
    let grad = smooth_grad(xz);
    let slope = length(grad);

    var g: GroundPoint;
    g.world = in.world;
    g.base = in.base;
    g.px = px;
    g.dx = dx;
    g.dy = dy;
    g.slope = slope;
    g.surface_n = n0;
    g.n = n0;
    g.rock = 0.0;
    g.form = RockForm(0.0, vec3<f32>(0.0), 0.5, 0.5, 0.5, 0.0);
    g.fine = 0.0;
    g.site = rock_site(xz);

    if (slope > 0.3) {
        g.rock = rock_amount(xz, in.base.y, slope, g.site);
    }
    if (g.rock > 0.0 && sw_on(SW_SURFACE_ROCK)) {
        let soft = 1.5 * px;
        let amount = g.rock * wall_amount(slope);
        g.form = rock_form(in.base, g.site, soft);
        let out_dir = vec3<f32>(-grad.x, 0.0, -grad.y) / max(slope, 1e-3);
        // Fläche F(p) = p + o·d(p): Normalen gehen mit der inversen
        // Transponierten der Ableitung über.
        let dg = form_grad(g.form) * amount;
        g.n = normalize(n0 * max(1.0 + dot(dg, out_dir), 0.2) - dg * dot(out_dir, n0));
        if (sw_on(SW_SURFACE_SHELL) && px < 0.02) {
            var p = in.base;
            p += shell_march(p, g.n, soft) * amount;
            let f = rock_fine(p, soft);
            g.fine = f.w / ROCK_SHELL;
            // Nach innen: Normale kippt mit der Ableitung der Tiefe.
            g.n = normalize(g.n + (f.xyz - g.n * dot(f.xyz, g.n)) * g.rock);
            g.base = p;
        }
    }
    let m = ground_material(g);
    var s = geo_surface(in.world, m.normal, m.albedo, m.roughness, select(CLASS_TERRAIN, CLASS_ROCK, m.rock > 0.5));
    s.flags = m.flags;
    if (u32(sw(SW_SURFACE_DEBUG)) == 5u) {
        s.albedo = 0.1 + 0.8 * hash33(vec3<i32>(i32(in.leaf), 1, 2));
    }
    return gbuffer_pack(s);
}

fn form_grad(f: RockForm) -> vec3<f32> {
    return f.g;
}
