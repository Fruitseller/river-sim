//! Stützpunkte aller Gerinne nahe einem Weltpunkt: `cargo run --release -p scene --example stations -- <export> x z radius`.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let scene = scene::Scene::load(&a[0]).expect("Export");
    let v: Vec<f32> = a[1..4].iter().map(|s| s.parse().expect("Zahl")).collect();
    let rivers = scene::channel::rivers(&scene, &Default::default()).expect("Gerinne");
    for (k, r) in rivers.iter().enumerate() {
        for s in r.iter().filter(|s| (s.pos[0] - v[0]).hypot(s.pos[1] - v[1]) < v[2]) {
            println!(
                "Lauf {k:3} s {:6.2} x {:6.2} z {:6.2} W {:6.2} Gefälle {:5.2} Halbbreiten {:.2}/{:.2} Tiefe {:.2} Q {:6.0} Bogen {:5.2} v {:.2} Schaum {:.2}",
                s.s,
                s.pos[0],
                s.pos[1],
                s.level,
                s.slope,
                s.half[0],
                s.half[1],
                s.depth,
                s.discharge,
                s.bend,
                s.speed,
                s.foam
            );
        }
    }
}
