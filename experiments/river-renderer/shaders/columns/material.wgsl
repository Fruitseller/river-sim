// Oberfläche aus Feldern: Gestein nach Schichtung, Bewuchs nach Hang und
// Feuchte, Kies und Sand nach dem Fluss. Alles gefiltert auf den Fußabdruck.
#import "trace.wgsl"

@bind var surface: texture_2d<f32>;   // Bewuchs, freier Fels, Schnee, Härte
@bind var cover: texture_2d<f32>;     // Schutt, Eis, Nähe zu stehendem Wasser, Talwiese
@bind var bio: texture_2d<f32>;       // Wald, Vegetation, Flussnähe, Sand
@bind var hydro: texture_2d<f32>;     // Regen, Bankalter, log2 Abfluss, Fahne
@bind var river_a: texture_2d<f32>;   // Fließrichtung, Gewicht, Kiesbank
@bind var river_s: texture_2d<f32>;   // Abstand zur Uferlinie
@bind var noise2: texture_2d<f32>;

struct Mat {
    albedo: vec3f,
    rough: f32,
    bump: vec3f,     // Zuschlag zur Normalen
    rock: f32,
    snow: f32,
    wet: f32,
};

// Rauschen auf Wellenlänge 1/freq, gefiltert auf den Fußabdruck fw (Welt).
fn n2(xz: vec2f, freq: f32, fw: f32) -> vec4f {
    let k = freq / 6.0;
    return textureSampleLevel(noise2, rep, xz * k, log2(max(fw * k * 1024.0, 1e-3)));
}
fn rock_color(p: vec3f, uv: vec2f, fw: f32, g: vec4f, hard: f32) -> vec3f {
    let w = n3(p, 0.9, fw);
    let q = strata_coord(p, g.x) + 0.10 * (w.x - 0.5);
    // Bänke: grobe Folge plus feine Lagen, als 1D-Schnitt durchs Rauschen.
    let k = fw / 1.44;
    let band = textureSampleLevel(noise2, rep, vec2f(q * 0.55, 0.13), log2(max(k * 0.55 * 1024.0, 1e-3))).x;
    let fine = textureSampleLevel(noise2, rep, vec2f(q * 2.9, 0.61), log2(max(k * 2.9 * 1024.0, 1e-3))).x;
    let lime = vec3f(0.275, 0.258, 0.228);
    let sandst = vec3f(0.300, 0.222, 0.158);
    let slate = vec3f(0.140, 0.140, 0.142);
    var c = mix(sandst, lime, smoothstep(0.35, 0.65, band + 0.3 * g.y));
    c = mix(c, slate, smoothstep(0.56, 0.74, fine + 0.25 * (0.5 - hard)) * 0.75);
    // Verwitterung: Laufspuren senkrecht, Flecken, Flechten.
    let run = n3(p * vec3f(1.0, 0.10, 1.0), 5.0, fw).x;
    c *= mix(0.62, 1.28, smoothstep(0.25, 0.75, run));
    let spot = n3(p, 7.0, fw);
    c *= mix(0.80, 1.18, spot.x);
    c = mix(c, vec3f(0.17, 0.165, 0.09), 0.35 * smoothstep(0.55, 0.75, spot.w) * smoothstep(0.4, 0.7, w.w));
    // Bruchflächen und Splitt.
    let chip = n3(p, 19.0, fw);
    c *= mix(0.70, 1.26, smoothstep(0.25, 0.75, chip.x)) * mix(0.72, 1.10, smoothstep(0.02, 0.22, chip.z));
    return c;
}

fn material(p: vec3f, uv: vec2f, lod: f32, n: vec3f) -> Mat {
    let fw = W.d * exp2(lod);
    let s = textureSampleLevel(surface, lin, uv, 0.0);
    let cv = textureSampleLevel(cover, lin, uv, 0.0);
    let b = textureSampleLevel(bio, lin, uv, 0.0);
    let g = textureSampleLevel(geo, lin, uv, 0.0);
    let hy = textureSampleLevel(hydro, lin, uv, 0.0);
    let ra = textureSampleLevel(river_a, lin, uv, 0.0);
    let shore = textureSampleLevel(river_s, lin, uv, 0.0).x;
    let wl = water_h(uv);

    let a = n2(p.xz, 0.55, fw);
    let m = n2(p.xz + 7.3, 2.6, fw);
    let f = n2(p.xz + 3.1, 11.0, fw);
    let t = n2(p.xz * 1.07 + 1.7, 23.0, fw);
    let slope = sqrt(max(1.0 - n.y * n.y, 0.0)) / max(n.y, 0.05);
    // Mulde (+) oder Rücken (−) auf der Skala der Rinnen.
    let hollow = (bed_h(uv, max(lod, 0.0) + 3.0) - p.y) / (W.d * 8.0);
    let hol = clamp(hollow, -1.0, 1.0);

    // Wiese, Matte, Heide.
    let alpine = smoothstep(7.5, 1.0, g.w);
    let moist = sat(0.15 + 0.55 * b.z + 0.45 * hol + 0.35 * cv.w + 0.8 * (a.x - 0.5) + 0.25 * hy.x);
    let lush = vec3f(0.070, 0.100, 0.024);
    let dry = vec3f(0.205, 0.165, 0.058);
    let heath = vec3f(0.110, 0.088, 0.050);
    var grass = mix(dry, lush, smoothstep(0.18, 0.72, moist + 0.35 * (m.x - 0.5)));
    grass = mix(grass, heath, alpine * smoothstep(0.35, 0.65, m.x + 0.25 * a.w) * 0.85);
    // Horste und Büschel: dunkle Kerne mit hellem Rand, darunter feines Korn.
    let tuft = smoothstep(0.10, 0.62, t.y);
    grass *= mix(0.80, 1.20, f.x) * mix(0.58, 1.22, tuft) * mix(0.80, 1.20, f.z);
    grass = mix(grass, lush * 0.55, smoothstep(0.60, 0.78, f.w + 0.4 * (moist - 0.4)) * 0.55);
    let soil = vec3f(0.135, 0.098, 0.062) * mix(0.8, 1.2, f.z);
    let floor_ = vec3f(0.040, 0.034, 0.017) * mix(0.7, 1.4, f.x);
    var c = mix(grass, soil, smoothstep(0.52, 0.25, s.x * 1.3 + 0.35 * m.x + b.y * 0.4) * 0.8);
    c = mix(c, floor_, smoothstep(0.35, 0.8, b.x) * 0.85);
    var rough = 0.95;

    // Fels tritt hervor, wo es steil ist oder die Sim ihn freilegt; Bewuchs hält sich auf Absätzen.
    let rock = smoothstep(0.92, 1.18, slope * 0.95 + 0.75 * s.y + 0.55 * (m.w - 0.45) + 0.25 * (f.x - 0.5) - 0.30 * hol - 0.25 * cv.w);
    let rc = rock_color(p, uv, fw, g, s.w);
    // Schutt am Wandfuß und in Rinnen.
    let scree = sat(cv.x * 1.2 + smoothstep(0.55, 0.85, slope) * s.y * smoothstep(-0.1, 0.5, hol)) * (1.0 - smoothstep(1.0, 1.35, slope));
    let sc = mix(rc, vec3f(lum(rc)), 0.35) * mix(0.75, 1.35, f.y) * mix(0.85, 1.1, f.z) * 1.12;
    c = mix(c, rc, rock);
    c = mix(c, sc, scree * smoothstep(0.25, 0.6, scree + 0.4 * (m.x - 0.5)));
    rough = mix(rough, 0.82, rock);

    // Kiesbank und Flussbett, Strand.
    let river = smoothstep(0.02, 0.18, ra.z);
    // Kies nur am Gleithang breit; am Außenufer reicht der Bewuchs bis ans Wasser.
    let reach = 0.030 + 0.42 * ra.w + 0.10 * (m.x - 0.5) + 0.05 * (f.x - 0.5);
    let gravel_w = river * smoothstep(reach + 0.05, reach - 0.02, shore) * (1.0 - 0.7 * rock);
    var gravel = mix(vec3f(0.225, 0.208, 0.180), vec3f(0.345, 0.330, 0.300), f.y);
    let cob = smoothstep(0.08, 0.55, t.y);
    gravel *= mix(0.62, 1.30, f.z) * mix(0.75, 1.2, m.x) * mix(0.55, 1.18, cob);
    // Scroll-Bänder: Lagen gröberen und feineren Kieses längs des Ufers.
    gravel *= mix(0.80, 1.12, smoothstep(0.35, 0.65, n2(vec2f(shore * 2.0, 0.3) + 0.05 * p.xz, 9.0, fw).x));
    gravel = mix(gravel, vec3f(0.30, 0.255, 0.185), smoothstep(0.5, 0.7, m.w) * 0.6);
    c = mix(c, gravel, gravel_w);
    let above = p.y - max(wl, -50.0);
    let sea_near = smoothstep(0.30, 0.05, p.y - W.sea) * step(slope, 0.9);
    let warp = (vec2f(a.x, a.w) - 0.5) * 0.010 + (vec2f(m.x, m.w) - 0.5) * 0.003;
    let sb = textureSampleLevel(bio, lin, uv + warp, 0.0).w;
    let low = smoothstep(0.42, 0.16, p.y - W.sea + 0.25 * (a.x - 0.5));
    let sand_w = max(smoothstep(0.30, 0.65, sb * low + 0.25 * (m.x - 0.5)), sea_near * (1.0 - rock));
    let sand = mix(vec3f(0.50, 0.41, 0.27), vec3f(0.62, 0.53, 0.38), m.x) * mix(0.9, 1.1, f.z);
    c = mix(c, sand, sand_w * (1.0 - rock) * (1.0 - gravel_w));

    // Ufersaum stehender Gewässer: Schlick und Sand, dahinter Ried. Nach der
    // geglätteten Nähe; das Spiegelfeld selbst endet an Zellkanten.
    let near = (cv.z + 0.16 * (m.x - 0.5) + 0.10 * (f.x - 0.5)) * smoothstep(0.02, 0.0, ra.z) * smoothstep(0.05, 0.12, p.y - W.sea);
    c = mix(c, vec3f(0.115, 0.125, 0.040) * mix(0.7, 1.3, f.x), smoothstep(0.08, 0.24, near) * 0.75 * (1.0 - rock));
    c = mix(c, vec3f(0.26, 0.225, 0.155) * mix(0.8, 1.15, f.z), smoothstep(0.33, 0.42, near) * (1.0 - 0.7 * rock));

    // Schnee: gleitet von Steilem ab, hält sich in Mulden.
    let snow = smoothstep(0.42, 0.58, s.z * 1.25 + 0.30 * hol + 0.22 * (m.x - 0.5) - 0.34 * max(slope - 0.55, 0.0));
    c = mix(c, vec3f(0.80, 0.84, 0.90) * mix(0.94, 1.03, f.x), snow);
    rough = mix(rough, 0.6, snow);
    // Blankes Eis: blau, streifig.
    let ice = smoothstep(0.4, 0.7, cv.y) * (1.0 - snow);
    c = mix(c, mix(vec3f(0.32, 0.47, 0.56), vec3f(0.55, 0.66, 0.72), m.x), ice);
    rough = mix(rough, 0.35, ice);

    // Nasser Saum über dem Spiegel und alles darunter.
    var wet = 0.0;
    if (wl > -50.0) { wet = 1.0 - smoothstep(0.004, 0.035, above + 0.02 * (m.x - 0.5)); }
    // Am Fluss nach dem Uferabstand: der ist stetig, das Spiegelfeld endet am Raster.
    if (ra.z > 0.02) { wet = smoothstep(0.075, 0.015, shore + 0.05 * (m.x - 0.5)); }
    c *= mix(1.0, 0.50, wet);
    // Unter Wasser Algenbelag, je tiefer desto dichter.
    if (wl > -50.0) { c = mix(c, vec3f(0.060, 0.064, 0.036), smoothstep(-0.01, -0.12, above) * (1.0 - sea_near) * 0.6); }
    rough = mix(rough, 0.35, wet * 0.8);

    // Rinnen dunkler und feuchter, Rücken ausgeblichen.
    c *= 1.0 - 0.28 * hol * (1.0 - snow) * (1.0 - wet);

    var o: Mat;
    o.albedo = clamp(c, vec3f(0.005), vec3f(0.92));
    o.rough = rough;
    o.rock = rock * (1.0 - snow);
    o.snow = snow;
    o.wet = wet;
    // Kleinrelief: Steigung des feinen Rauschens.
    let e = max(0.5 * fw, 0.005);
    let amp = mix(0.0075, 0.016, max(rock, max(scree, gravel_w))) * (1.0 - 0.7 * snow) * (1.0 - 0.6 * sand_w);
    let tx = n2((p.xz + vec2f(e, 0.0)) * 1.07 + 1.7, 23.0, fw);
    let tz = n2((p.xz + vec2f(0.0, e)) * 1.07 + 1.7, 23.0, fw);
    // Höhe des Büschels = Umkehrung des Zellabstands.
    o.bump = vec3f(tx.y - t.y + t.x - tx.x, 0.0, tz.y - t.y + t.x - tz.x) * amp / e * smoothstep(0.08, 0.02, fw);
    return o;
}
