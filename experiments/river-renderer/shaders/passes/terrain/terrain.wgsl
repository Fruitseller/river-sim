// Gelände: Instanz = Blatt der Zerlegung (renderer/src/passes/terrain/lod.rs).
//
// Fels steht im RAUM: der Vertex rückt entlang der Falllinie waagrecht nach
// außen (`rock_form`), auf Graten nach oben. Entlang der Falllinie steigt die geglättete Fläche
// monoton, das Profil kann also überhängen, aber sich nicht selbst schneiden.
// Das Fragment rechnet die Normale der verschobenen Fläche aus der Ableitung
// derselben Funktion und geht für die Feinform ein Stück in die Schale hinein.
#import "common/surface.wgsl"
#import "common/gbuffer_write.wgsl"
#import "passes/terrain/fields.wgsl"
#import "passes/terrain/material.wgsl"

// Ganzzahl-Einheiten je Weltkante (lod::UNITS).
override LOD_UNITS: f32 = 1.0;
override LOD_SEG: f32 = 16.0;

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

struct TerrainPoint {
    world: vec3<f32>,
    base: vec3<f32>,
}

// Fläche an einem Gitterpunkt (LOD-Einheiten). Hängt nur am Ort, nicht am Blatt:
// auf gemeinsamen Kanten liefern alle Blätter bitgleich dasselbe.
fn terrain_point(q: vec2<f32>) -> TerrainPoint {
    let xz = frame.grid.xy + q * ((frame.world.w - 1.0) * frame.world.z / LOD_UNITS);
    let h0 = surface_height_lod(xz, 2.0);
    let dist = distance(frame.camera_pos.xyz, vec3<f32>(xz.x, h0, xz.y));
    let spacing = dist * pixel_angle() * sw(SW_TERRAIN_PX) * 0.7;
    var o: TerrainPoint;
    o.base = vec3<f32>(xz.x, surface_height_lod(xz, surface_level(spacing) - 0.5), xz.y);
    o.world = o.base;
    let lie = lie_at(xz);
    if (lie.rocky > 0.5 && sw_on(SW_SURFACE_ROCK)) {
        let site = rock_site(xz);
        let amount = rock_amount(xz, o.base.y, lie.rocky, site) * wall_amount(lie.rocky) * dry_foot(xz, o.base.y);
        if (amount > 0.0) {
            o.world += lie.out_dir * (rock_form(o.base, site, spacing).d * amount);
        }
    }
    return o;
}

// `morph`: x Fortschritt, y Schenkel der Elter-Nachbarn (lod.rs `Leaf::morph`).
@vertex
fn vs_main(@location(0) ab: vec2<f32>, @location(1) v0: vec2<f32>, @location(2) v1: vec2<f32>,
           @location(3) v2: vec2<f32>, @location(4) morph: vec2<f32>, @builtin(instance_index) leaf: u32) -> VsOut {
    let q = v0 + ab.x * (v1 - v0) + ab.y * (v2 - v0);
    var p = terrain_point(q);
    let odd = (u32(round((ab.x + ab.y) * LOD_SEG)) & 1u) == 1u;
    if (odd && morph.x < 1.0 && sw_on(SW_TERRAIN_MORPH)) {
        // Neuer Vertex: von der Sehne des Elter-Dreiecks auf die Fläche.
        let step_ = select(v1 - v0, v2 - v0, morph.y > 0.5) / LOD_SEG;
        let a = terrain_point(q - step_);
        let b = terrain_point(q + step_);
        p.world = mix(0.5 * (a.world + b.world), p.world, morph.x);
        p.base = mix(0.5 * (a.base + b.base), p.base, morph.x);
    }
    var o: VsOut;
    o.world = p.world;
    o.base = p.base;
    o.leaf = leaf;
    o.pos = frame.view_proj * vec4<f32>(o.world, 1.0);
    return o;
}

// Strahl durch die Schale: äußere Fläche = gezeichnetes Dreieck mit Normale n,
// die Feinform liegt `rock_fine` darunter. Liefert den Versatz des Treffpunkts.
fn shell_march(p: vec3<f32>, n: vec3<f32>, soft: f32) -> vec3<f32> {
    let v = normalize(p - frame.camera_pos.xyz);
    let down = max(-dot(v, n), 0.25);
    let steps = 6;
    var before = 0.0;
    var gap_before = rock_fine_depth(p, soft);
    for (var i = 1; i <= steps; i++) {
        let depth = ROCK_SHELL * f32(i) / f32(steps);
        let gap = rock_fine_depth(p + v * (depth / down), soft) - depth;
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
    // Pixel, wie das TAAU sie auflöst: danach richten sich Mip-Stufen und Feinheiten.
    let sharper = exp2(lod_bias());
    let px = dist * pixel_angle() * sharper;
    cloud_px = px;
    let xz = in.base.xz;
    let base_dx = dpdx(in.base.xz);
    let base_dy = dpdy(in.base.xz);

    // Normale der Geländefläche. In der Aufsicht ist ein Pixel an der Wand
    // schmal: feiner lesen als seine lange Kante.
    let footprint = max(length(base_dx), length(base_dy));
    let n0 = surface_normal_lod(xz, surface_lod(footprint) + lod_bias() - 0.8);
    let lie = lie_at(xz);

    var g: GroundPoint;
    g.world = in.world;
    g.base = in.base;
    g.at = in.world;
    g.px = px;
    g.dx = dpdx(in.world) * sharper;
    g.dy = dpdy(in.world) * sharper;
    g.slope = lie.slope;
    g.n = n0;
    g.rock = 0.0;
    g.form = RockForm(0.0, vec3<f32>(0.0), 0.5, 0.5, 0.5, 0.0, 0.5);
    g.fine = 0.0;
    g.site = rock_site(xz);

    if (lie.rocky > 0.3) {
        g.rock = rock_amount(xz, in.base.y, lie.rocky, g.site);
    }
    if (g.rock > 0.0 && sw_on(SW_SURFACE_ROCK)) {
        let soft = 1.5 * px;
        let amount = g.rock * wall_amount(lie.rocky) * dry_foot(xz, in.base.y);
        g.form = rock_form(in.base, g.site, soft);
        // Fläche F(p) = p + o·d(p): Normalen gehen mit der inversen
        // Transponierten der Ableitung über.
        let dg = g.form.g * amount;
        g.n = normalize(n0 * max(1.0 + dot(dg, lie.out_dir), 0.2) - dg * dot(lie.out_dir, n0));
        if (sw_on(SW_SURFACE_SHELL) && px < 0.03) {
            // Der Strahl lohnt, solange die Schale einige Pixel dick ist.
            var p = in.world;
            let deep = g.rock * smoothstep(0.014, 0.008, px);
            if (deep > 0.0) {
                p += shell_march(p, g.n, soft) * deep;
            }
            let f = rock_fine(p, soft);
            g.fine = f.w / ROCK_SHELL;
            // Nach innen: Normale kippt mit der Ableitung der Tiefe.
            g.n = normalize(g.n + (f.xyz - g.n * dot(f.xyz, g.n)) * g.rock);
            g.at = p;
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
