//! Das Lichtfeld: Himmels-Tabellen, Sonnenschatten, Himmelslicht nach
//! Verdeckung und farbiger Abpraller als Weltfelder. Alle Pässe lesen sie über
//! `common/light.wgsl` und `common/sky.wgsl` (Gruppe 4, `Layouts::light`).
//!
//! | Feld | Größe | Format | Inhalt |
//! | --- | --- | --- | --- |
//! | `sun_h` | 4096² Sonnenraum, 5 Mips | Rgba16Unorm über `SUN_H` | Schattenhöhe (Welt-Y) für vier Höhen auf der Sonnenscheibe; je Stand eine eigene, die des vorigen bleibt gebunden |
//! | `horizon` | 2048² | Rgba32Uint | 16 Horizontwinkel à 8 Bit (unabhängig von der Sonne) |
//! | `irr_sky_*` | 2048² | 3 × Rgba16Float | SH L1 des sichtbaren Himmels je Farbkanal |
//! | `irr_gi_*` | 1024² | 3 × Rgba16Float | SH L1 der Abstrahlung sichtbarer Hänge |
//! | `rad` | 2048², Mips | Rgba16Float | Abstrahlung (Leuchtdichte), A = Wasser |
//! | `crown` | 4096², Mips | Rgba16Float | Kronenbasis, -dach, Dichte, Deckung (Erzeuger: `passes/vegetation`, je Bild) |
//! | `cloud_shape` | 768² × 40 | R32Float 3D | Kachel Kumuli als Abstandsfeld (384² × 7 Einheiten) |
//! | `cloud_od` | 640² × 40 | R32Float 3D | optische Tiefe der Kumuli zur Sonne, geschert |
//! | `tower_shape` | 384² × 64 | R32Float 3D | Kachel Wolkentürme als Abstandsfeld (1152² × 72 Einheiten) |
//! | `tower_od` | 320² × 24 | R32Float 3D | ihre optische Tiefe zur Sonne, geschert |
//! | `cloud_bank` | 512² | Rgba16Float | Hangwolken: Kondensat, Niveau, Feuchte, Gelände |
//! | `shower_map` | 1024 × 256, 7 Mips | Rgba16Float | Schauer im Windsystem: Sonne, Trocknung, Nachlauf, Regen; nur mit `shower` |
//! | `air_scatter`, `air_transmit` | Bild/9 × 128 Scheiben | 2 × Rgba16Float 3D | Luft vor der Kamera, je Bild |
//!
//! Gerechnet wird einmal je Weltstand; bei einem Schalter nur, was daran hängt
//! (`STAGES`). Die Luft rechnet jedes Bild.
//! Ein Erzeuger schreibt Felder, die er über Gruppe 4 zugleich lesen könnte;
//! deshalb bindet jeder Schritt eine Gruppe 4, in der seine Ziele durch eine
//! 1×1-Textur ersetzt sind (`Bank::group`).

pub mod atmosphere;
mod indirect;
mod tree_shadow;

use crate::memory::Tracked;
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use glam::{Vec2, Vec3, Vec4};

use crate::fields::fade::Fade;
use crate::fields::rest::GroundCarry;
use crate::fields::{Dirty, Field, world_rect};
use crate::frame::{self, ALL, FrameCtx, FrameUniforms, PassInit, storage_entry};
use crate::switches::{Switch, Switches};
use indirect::{Indirect, Job};

pub const SWITCHES: &[Switch] = &[
    Switch { name: "sun_elevation", default: 19.0, doc: "Sonnenhöhe in Grad, -1 = Export" },
    Switch { name: "sun_azimuth", default: -15.0, doc: "Sonnenazimut, Grad zusätzlich zum Export" },
    Switch { name: "sun_radius", default: 0.35, doc: "Winkelradius der Sonne in Grad (physikalisch 0.267)" },
    Switch { name: "sun_glow", default: 1.0, doc: "Hof um die Sonnenscheibe (Stärke), 0 = aus" },
    Switch { name: "sun_penumbra", default: 1.0, doc: "Halbschatten über die Sonnenscheibe, 0 = harte Kante" },
    Switch { name: "sun_res", default: 4096.0, doc: "Kantenlänge der Schattenhöhen (1024…8192), wirkt nach R" },
    Switch { name: "air_haze", default: 0.08, doc: "Optische Dicke des Dunsts bei 550 nm (klar 0.05, dunstig 0.3)" },
    Switch {
        name: "camera_kelvin",
        default: 6250.0,
        doc: "Weißabgleich der Kamera (Sonne 5800, Tageslicht 6500, bewölkt 7000), höher = wärmer, Himmel grauer",
    },
    Switch { name: "air_ap", default: 0.05, doc: "Luft vor dem Gelände: Dichte relativ zum Himmel, 0 = aus" },
    Switch {
        name: "air_far",
        default: 2.6,
        doc: "Zusätzliche Dichte der Luft hinter der Insel: das Meer verläuft in den Himmel",
    },
    Switch { name: "air_shafts", default: 1.0, doc: "Bergschatten in der Luft (Lichtschächte)" },
    Switch { name: "air_mist", default: 0.35, doc: "Talnebel in Kaltluftseen (Dichte), 0 = aus" },
    Switch { name: "air_river", default: 0.4, doc: "Dünner Dampf über den Flüssen (Dichte), 0 = aus" },
    Switch { name: "air_mist_lie", default: 0.05, doc: "Talnebel auch in der Sonne und mächtiger (Morgen), 0…1" },
    Switch {
        name: "air_layer",
        default: 0.0005,
        doc: "Dunstschicht unter der Inversion (Extinktion je Einheit), trägt Lichtfinger",
    },
    Switch { name: "air_layer_top", default: 9.5, doc: "Oberkante der Dunstschicht über dem Meer (Einheiten)" },
    Switch { name: "clouds", default: 1.0, doc: "Kumuli (Körper, Schatten, Schächte)" },
    Switch { name: "cloud_towers", default: 1.3, doc: "Wolkentürme um die Insel und am Horizont (Menge), 0 = aus" },
    Switch { name: "cirrus", default: 1.15, doc: "Eisschleier am hohen Himmel (Deckkraft), 0 = aus" },
    Switch {
        name: "cloud_deck",
        default: 0.0,
        doc: "Wolkenmeer: Höhe seiner Oberseite über dem Meer (Einheiten), 0 = aus",
    },
    Switch { name: "cloud_banks", default: 0.6, doc: "Hangwolken im Luv (Dichte), 0 = aus" },
    Switch { name: "cloud_shadow", default: 1.0, doc: "Wolkenschatten auf Land, Meer und Dunst (Stärke)" },
    Switch { name: "cloud_base", default: 16.5, doc: "Kondensationsniveau der Kumuli (Welt-Y), eine Basis für alle" },
    Switch { name: "cloud_density", default: 3.2, doc: "Extinktion der Kumuli je Welteinheit" },
    Switch {
        name: "sea_rough",
        default: 1.0,
        doc: "Bewegte See spiegelt über ihre Wellenflanken, 0 = glatter Spiegel",
    },
    Switch { name: "cloud_light", default: 0.8, doc: "Sonnenlicht in Wolken (Faktor)" },
    Switch { name: "cloud_warm", default: 1.0, doc: "Schein des Horizonts an den Unterseiten der Türme (Faktor)" },
    Switch { name: "cloud_grow", default: 0.0, doc: "Kumuli wachsen um so viele Einheiten (Bedeckung)" },
    Switch {
        name: "cloud_clear",
        default: 1.3,
        doc: "Wirkung von Thermik, Lee und Gipfeln auf die Kumuli (Einheiten)",
    },
    Switch { name: "cloud_wind", default: 0.35, doc: "Zug der Wolken, Einheiten je Sekunde" },
    Switch { name: "cloud_shift", default: 280.0, doc: "Wolkenzug vorspulen (Welteinheiten)" },
    Switch {
        name: "shower",
        default: 0.0,
        doc: "Abziehender Schauer mit Sonnenfenster (Stärke), 0 = aus; Einschalten wirkt nach R",
    },
    Switch { name: "shower_t", default: -1.0, doc: "Stand des Schauers 0…1, -1 = aus der Bildzeit" },
    Switch { name: "shower_start", default: 0.0, doc: "Bildzeit, zu der der Schauer bei 0 steht (s)" },
    Switch { name: "shower_seconds", default: 30.0, doc: "Dauer des Durchzugs (s), 30 = Zeitraffer × 40" },
    Switch { name: "shower_cross", default: -3.0, doc: "Querlage des Fensters zum Wind (Einheiten)" },
    Switch { name: "shower_length", default: 18.0, doc: "Sonnenfenster längs des Winds (Einheiten)" },
    Switch { name: "shower_width", default: 36.0, doc: "Sonnenfenster quer zum Wind (Einheiten)" },
    Switch { name: "shower_rain_edge", default: 3.0, doc: "Beginn des Regens vor der Fenstermitte (Einheiten)" },
    Switch { name: "shower_rain", default: 1.0, doc: "Regenschleier (Dichte), 0 = aus" },
    Switch { name: "shower_wet", default: 1.0, doc: "Nasse Flächen, 0 = aus" },
    Switch { name: "shower_steam", default: 1.0, doc: "Dampf über besonntem nassem Boden (Dichte), 0 = aus" },
    Switch { name: "sky_sh", default: 1.0, doc: "Himmelslicht nach Verdeckung, 0 = freier Himmel überall" },
    Switch { name: "sky_contrast", default: 1.0, doc: "Exponent auf die Himmelssicht (1 = physikalisch)" },
    Switch { name: "gi_bounce", default: 3.0, doc: "Abpraller im Höhenfeld (Durchgänge), 0 = aus" },
    Switch { name: "gi_gain", default: 1.0, doc: "Stärke des Abprallers (1 = physikalisch)" },
    Switch { name: "gi_glint", default: 1.0, doc: "Wasser wirft gespiegelte Sonne an die Hänge" },
    Switch { name: "crown_shadow", default: 1.0, doc: "Schatten der Kronen, Faktor auf ihre Extinktion, 0 = aus" },
    Switch { name: "light_budget", default: 4.0, doc: "Indirektes Licht je Bild (rund ms), 0 = alles in einem Bild" },
    Switch { name: "crown_self", default: 1.0, doc: "Selbstverschattung im Laub (Faktor)" },
    Switch { name: "tree_shadow", default: 1.0, doc: "Schattenkarte der Bäume im Bildausschnitt, 0 = nur Kronenfeld" },
    Switch { name: "tree_shadow_res", default: 3072.0, doc: "Kantenlänge der Baum-Schattenkarte, wirkt nach R" },
    Switch { name: "white_world", default: 0.0, doc: "Albedo überall = Wert (z. B. 0.4): nur das Licht beurteilen" },
];

const CLOUD_OD_SWITCHES: &[&str] = &[
    "clouds",
    "cloud_towers",
    "cloud_base",
    "cloud_density",
    "cloud_grow",
    "cloud_clear",
    "cloud_shift",
    "sun_elevation",
    "sun_azimuth",
];

/// Stufen, die in EINEM Bild neu gerechnet werden: Name in der Zeitmessung, Schalter, die sie
/// neu rechnen lassen, und Stufen, aus denen sie lesen (`height` = Gelände).
const STAGES: &[(&str, &[&str], &[&str])] = &[
    ("fields/sky-luts", &["sun_elevation", "sun_azimuth", "air_haze", "camera_kelvin"], &[]),
    ("fields/noise", &[], &[]),
    ("fields/cloud-shape", &[], &[]),
    ("fields/tower-shape", &[], &[]),
    (SUN_PASS, &["sun_elevation", "sun_azimuth", "sun_radius"], &["height"]),
    ("fields/fog-pool", &[], &["height"]),
    ("fields/cloud-bank", &["cloud_base"], &["height", SUN_PASS]),
    (CLOUD_OD_PASS, CLOUD_OD_SWITCHES, &["fields/cloud-shape", "fields/tower-shape", "fields/cloud-bank"]),
    // Nur mit `shower` (`LightField::record`).
    (SHOWER_PASS, &["shower_length", "shower_width", "shower_rain_edge"], &[]),
];
const SUN_PASS: &str = "fields/sun_h";
/// Kleinste Schattenhöhe (Welt-Y) in `sun_h` und Umfang der Skala: 0,0012 Einheiten je Stufe,
/// ein Sechzehntel des Abstands, um den das Bild sich über seine Fläche hebt. Das Land liegt
/// zwischen -8 und 36. Die kleinste heißt „kein Werfer" und geht in die Mittel der Mips ein.
pub const SUN_H: [f32; 2] = [-40.0, 80.0];

/// `generated/sun_h.wgsl`
pub fn sun_h_wgsl() -> String {
    format!("const SUN_H_LOW: f32 = {:?};\nconst SUN_H_SPAN: f32 = {:?};\n", SUN_H[0], SUN_H[1])
}
const CLOUD_OD_PASS: &str = "fields/cloud-od";
const SHOWER_PASS: &str = "fields/shower";

/// Stufen, die nach der Übernahme eines Weltstands (`LightField::record`) einzeln in den
/// Bildern danach laufen: bis dahin steht der geerbte Inhalt da. Gleitet das Gelände, gehen
/// sie danach mit ihm über (`LightField::fades`, dieselbe Reihenfolge).
const LATER: &[&str] = &["fields/cloud-bank", "fields/fog-pool"];

/// Das indirekte Licht (Horizonte, Himmel, Abpraller) als ein Vorgang über
/// mehrere Bilder (`light_budget`): Schalter und Stufen, die einen neuen
/// Durchgang auslösen. Gezeigt wird nur ein fertiger Stand, überblendet aus
/// dem vorigen (`indirect.rs`).
const INDIRECT_SWITCHES: &[&str] = &[
    "gi_bounce",
    "gi_glint",
    "white_world",
    "sun",
    "sky_sh",
    "sky_contrast",
    "vegetation",
    "veg_size",
    "veg_aue",
    "clouds",
    "cloud_towers",
    "cloud_shadow",
    "cloud_shift",
];
const INDIRECT_READS: &[&str] = &["fields/sky-luts", "fields/sun_h"];

const SKY_RES: u32 = 2048;
const GI_RES: u32 = 1024;
const RAD_RES: u32 = 2048;
const SUN_MIPS: u32 = 5;
const MAX_BOUNCES: u32 = 4;
/// Lage der Klammer auf der Scheibe (× Winkelradius), wie `sun_horizon`.
const DISC_STEPS: [f32; 4] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];

/// Der goldene Abend: tiefe Sonne hinter der Insel, die Täler von F2 und F3 im Schatten. Grundlage der übrigen Stimmungen.
const EVENING: &[(&str, f32)] = &[
    ("sun_elevation", 13.5),
    ("sun_azimuth", -145.0),
    ("camera_kelvin", 6400.0),
    ("air_mist", 0.45),
    ("air_river", 0.8),
    ("cloud_banks", 1.0),
    ("exposure", 1.55),
    ("hold_lights", 5.0),
    ("agx_saturation", 1.75),
];

/// Lichtstimmung ohne eigene Schalter: Die Vorgaben selbst sind der warme Nachmittag.
const AFTERNOON: &str = "nachmittag";

/// Benannte Lichtstimmungen (`rr … --mood name`), einzelne `--set` gelten danach. Außer beim Nachmittag stehen hier die
/// Unterschiede zum Abend (`set_mood`).
pub const MOODS: &[(&str, &[(&str, f32)])] = &[
    (AFTERNOON, &[]),
    ("abend", &[]),
    // Wolkenmeer in den Tälern, die Gipfel darüber in der ersten Sonne.
    (
        "morgen",
        &[
            ("sun_elevation", 9.0),
            ("sun_azimuth", 75.0),
            ("air_haze", 0.12),
            ("air_ap", 0.06),
            ("air_layer", 0.001),
            ("air_mist", 0.6),
            ("air_mist_lie", 0.6),
            ("cloud_deck", 4.2),
            ("cloud_banks", 1.2),
            ("cloud_towers", 0.7),
            ("clouds", 1.0),
            ("camera_kelvin", 5800.0),
            ("exposure", 1.25),
            ("hold_lights", 2.0),
            ("agx_lights", 0.3),
            ("gold_lights", 0.15),
        ],
    ),
    // Dunkle Front, durch deren Lücken die Sonne einzelne Flecken trifft.
    (
        "sturm",
        &[
            ("sun_elevation", 24.0),
            ("sun_azimuth", -120.0),
            ("air_haze", 0.12),
            ("air_ap", 0.08),
            ("air_layer", 0.003),
            ("air_mist", 0.7),
            ("clouds", 1.0),
            ("cloud_banks", 1.7),
            ("cloud_grow", 3.6),
            ("cloud_clear", 0.2),
            ("cloud_towers", 2.0),
            ("cloud_light", 0.3),
            ("cirrus", 3.0),
            ("cloud_warm", 0.3),
            ("cloud_wind", 1.2),
            ("wind_gust", 1.5),
            ("veg_wind", 1.4),
            ("camera_kelvin", 5600.0),
            ("exposure", 1.25),
            ("gold_lights", 0.4),
            ("agx_saturation", 1.45),
        ],
    ),
    // Ein klarer Tag mit hoher Sonne. Nicht das Licht, das bis Dezember 2026 die Vorgabe war: Messreihen und Bilder von
    // davor stellt er nicht nach.
    (
        "tag",
        &[
            ("sun_elevation", 30.0),
            ("sun_azimuth", -146.0),
            ("air_haze", 0.15),
            ("air_river", 0.0),
            ("cirrus", 1.0),
            ("cloud_towers", 1.0),
            ("exposure", 1.85),
            ("local_shadows", 0.5),
            ("hold_lights", 0.0),
            ("agx_lights", 0.5),
        ],
    ),
    // Belichtet auf den Himmel: das Land bleibt dunkel, sonst wäscht der Dunst es aus.
    (
        "gegenlicht",
        &[
            ("sun_elevation", 9.0),
            ("sun_azimuth", 160.0),
            ("air_haze", 0.14),
            ("air_ap", 0.05),
            ("air_layer", 0.004),
            ("camera_kelvin", 5900.0),
            ("exposure", 1.2),
            ("agx_toe", 0.3),
            ("agx_saturation", 1.8),
            ("agx_lights", 0.0),
        ],
    ),
    // Der Durchzug in der Zeit: `shower_t`, `shower_start`, `shower_seconds`.
    // Kräftige Schatten: unter der Decke trägt der Kontrast von Stein, Wald und Wasser.
    (
        "schauer",
        &[
            ("sun_elevation", -1.0),
            ("sun_azimuth", 0.0),
            ("air_ap", 0.06),
            ("air_layer", 0.0),
            ("air_mist", 0.4),
            ("air_mist_lie", 0.0),
            ("camera_kelvin", 6100.0),
            ("shower", 1.0),
            ("shower_rain", 0.4),
            ("clouds", 0.0),
            ("cirrus", 1.0),
            ("air_haze", 0.15),
            ("air_river", 0.0),
            ("hold_lights", 0.0),
            ("local_shadows", 0.5),
            ("agx_lights", 0.5),
            ("cloud_banks", 1.4),
            ("exposure", 2.25),
            ("agx_toe", 0.45),
            ("agx_saturation", 1.6),
        ],
    ),
];

/// Stellt das Licht auf die Stimmung `name`; unbekannte Namen sind ein Fehler.
pub fn set_mood(switches: &mut Switches, name: &str) -> Result<(), String> {
    let mood = MOODS.iter().find(|m| m.0 == name).ok_or_else(|| {
        format!("Stimmung `{name}`: bekannt sind {}", MOODS.iter().map(|m| m.0).collect::<Vec<_>>().join(", "))
    })?;
    // Von der vorigen bliebe sonst stehen, was diese nicht nennt: das Wolkenmeer, der Regen.
    mood_switches().try_for_each(|switch| switches.reset(switch))?;
    let base = if name == AFTERNOON { &[] } else { EVENING };
    base.iter().chain(mood.1).try_for_each(|&(switch, value)| switches.set(switch, value))
}

/// Alle Schalter, die irgendeine Stimmung setzt.
pub fn mood_switches() -> impl Iterator<Item = &'static str> {
    EVENING.iter().chain(MOODS.iter().flat_map(|m| m.1)).map(|s| s.0)
}

/// Schreibt die Sonne (Export bzw. Schalter, Farbe aus der Atmosphäre) in die
/// Frame-Uniforms: `sun_color` = Bestrahlung / π auf Meereshöhe.
pub fn apply_sun(u: &mut FrameUniforms, switches: &Switches) {
    let d = u.sun_dir.truncate();
    let el = match switches.get("sun_elevation") {
        e if e >= 0.0 => e.clamp(0.5, 90.0).to_radians(),
        _ => d.y.clamp(-1.0, 1.0).asin().max(0.5f32.to_radians()),
    };
    let az = d.x.atan2(d.z) + switches.get("sun_azimuth").to_radians();
    let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
    u.sun_dir = dir.extend(0.0);
    let t = atmosphere::sun_transmittance(dir.y, switches.get("air_haze"));
    u.sun_color = (t * atmosphere::SUN_E).extend(0.0);
}

/// `generated/weather.wgsl`: die Zahlen des Winds, und ob es einen Schauer gibt. Ohne Schauer steht er gar nicht erst in den Pipelines. Je
/// Pixel abgefragt kostete er auch abgeschaltet einige Hundertstel ms im Licht-Pass.
pub fn weather_wgsl(switches: &Switches) -> String {
    format!("const SHOWER_BUILT: bool = {};\n{}", switches.on("shower"), super::wind::wgsl())
}

/// Stand des Schauers 0…1. Bei einer Fahrt aus der Bildzeit, nie als Schalter je Bild:
/// ein geänderter Schalter verwirft den Verlauf des TAAU.
fn shower_t(switches: &Switches, time: f32) -> f32 {
    match switches.get("shower_t") {
        fixed if fixed >= 0.0 => fixed.min(1.0),
        _ => ((time - switches.get("shower_start")) / switches.get("shower_seconds").max(0.1)).clamp(0.0, 1.0),
    }
}

/// `LightInfo::shower`: Weg des Musters mit dem Wind, Querlage, Weg seit dem vorigen
/// Bild (Standbild 0), Stärke. `world` = Kante des Felds.
fn shower_uniform(switches: &Switches, time: f32, dt: f32, world: f32) -> Vec4 {
    let way = |time| world * (-0.515 + 1.065 * shower_t(switches, time));
    let strength = switches.get("shower").clamp(0.0, 1.0);
    Vec4::new(way(time), switches.get("shower_cross"), way(time) - way(time - dt), strength)
}

/// Spiegel von `LightInfo` in `common/light_fields.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LightUniforms {
    sun_axes: Vec4,
    sun_map: Vec4,
    sun_tan: Vec4,
    sun_disc: Vec4,
    /// Wolkenzug: xy des gezeigten `cloud_od`, zw des Stands in Arbeit.
    cloud: Vec4,
    /// Welt → Baum-Schattenkarte (`tree_shadow.rs`).
    tree_map: glam::Mat4,
    /// x Texelkante in Welteinheiten, y Tiefenbereich, z 1 = Karte gültig,
    /// w Blende des indirekten Lichts (1 = nur der neue Stand).
    tree_info: Vec4,
    /// S. `shower_uniform`.
    shower: Vec4,
    /// x Bezugshöhe des Musters, y Unterkante der Decke (Welt-Y); z 1 = die Felder des vorigen Stands gelten.
    shower_axes: Vec4,
}

impl LightUniforms {
    fn new(sun: Vec3, radius: f32, rect: [f32; 4]) -> LightUniforms {
        let away = -Vec2::new(sun.x, sun.z).normalize_or(Vec2::X);
        // Kleinstes sonnenparalleles Quadrat um das Feld.
        let edge = rect[3] * (away.x.abs() + away.y.abs());
        let el = sun.y.asin();
        let tan = DISC_STEPS.map(|u| (el + u * radius).max(0.2f32.to_radians()).tan());
        LightUniforms {
            sun_axes: Vec4::new(away.x, away.y, -away.y, away.x),
            sun_map: Vec4::new(rect[0] + 0.5 * rect[3], rect[1] + 0.5 * rect[3], 1.0 / edge, edge),
            sun_tan: Vec4::from(tan),
            sun_disc: Vec4::new(radius, el.tan(), el.cos() * el.cos(), el.sin()),
            cloud: Vec4::ZERO,
            tree_map: glam::Mat4::IDENTITY,
            tree_info: Vec4::ZERO,
            shower: Vec4::ZERO,
            shower_axes: Vec4::ZERO,
        }
    }
}

/// Bindungen 2… der Gruppe 4 in fester Reihenfolge (`light_fields.wgsl`).
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Transmittance,
    Multi,
    Sky,
    SunH,
    IrrSkyR,
    IrrSkyG,
    IrrSkyB,
    IrrGiR,
    IrrGiG,
    IrrGiB,
    Rad,
    /// Schreibt die Vegetation, kein Schritt hier.
    #[allow(dead_code)]
    Crown,
    CloudBank,
    AirScatter,
    AirTransmit,
    CloudShape,
    CloudOd,
    Noise,
    /// Ab hier Bindungen hinter den vorigen Ständen (`EXTRA_BINDING`).
    FogPool,
    Shower,
    /// `sun_h` des vorigen Stands.
    ThenSunH,
    /// Schreibt das Relief, kein Schritt hier.
    #[allow(dead_code)]
    Top,
    /// Kronenfeld des vorigen Stands (`FloraCarry`), kein Schritt schreibt es.
    #[allow(dead_code)]
    CrownThen,
    /// Höhe, oberste Fläche und Bezugshöhe des vorigen Stands, s. `light_fields.wgsl`.
    ThenGround,
    ThenTop,
    #[allow(dead_code)]
    ThenStep,
    /// Ab hier 3D (`EXTRAS_2D`).
    TowerShape,
    TowerOd,
}
const AIR_PASS: &str = "air/volume";
/// Ziele der Luft, sie liest den Rest der Gruppe 4 wie das Bild.
const AIR: &[Slot] = &[Slot::AirScatter, Slot::AirTransmit];
/// Was der vorige Stand liefert, für den Bergschatten.
const THEN: &[Slot] = &[Slot::ThenSunH, Slot::ThenGround, Slot::ThenTop];
/// Liest kein Feld-Schritt und bindet es deshalb nicht: sonst hielte er es fest.
const FOREIGN: &[Slot] = &[Slot::AirScatter, Slot::AirTransmit, Slot::ThenSunH, Slot::ThenGround, Slot::ThenTop];
/// Zuerst die 2D-Felder, dann die 3D-Texturen, zuletzt der kachelnde Sampler.
const SLOTS_2D: usize = 13;
const SLOTS_3D: usize = 5;
/// Felder eines Stands des indirekten Lichts: `irr_sky_*`, `irr_gi_*`, `rad`.
const SET: usize = 7;
/// Drei Stände: der vorige, der gezeigte, der in Arbeit.
const SETS: usize = 3;
/// Bindungen des vorigen Stands.
const PREV_BINDING: u32 = 4 + (SLOTS_2D + SLOTS_3D) as u32;
/// Weitere 2D-Felder ab `Slot::FogPool`.
const EXTRA_BINDING: u32 = PREV_BINDING + SET as u32;
const EXTRAS: usize = 10;
/// So viele davon sind 2D, der Rest 3D.
const EXTRAS_2D: usize = 8;
/// Eine Froxel-Säule je so viele Pixel, Scheiben in die Tiefe.
const AIR_TILE: u32 = 9;
const AIR_SLICES: u32 = 128;
const NOISE_RES: u32 = 128;
/// Kachel der Kumuli (384 × 384 × 7 Einheiten): Abstandsfeld, Tiefe zur Sonne.
const CLOUD_SHAPE: [u32; 3] = [768, 768, 40];
const CLOUD_OD: [u32; 3] = [640, 640, 40];
/// Kachel der Wolkentürme (1152 × 1152 × 72 Einheiten), ebenso.
const TOWER_SHAPE: [u32; 3] = [384, 384, 64];
const TOWER_OD: [u32; 3] = [320, 320, 24];
/// Schauer: Texel längs und quer zum Wind, Stufen bis 16 Einheiten je Texel.
const SHOWER: [u32; 2] = [1024, 256];
const SHOWER_MIPS: u32 = 7;
/// Unterkante der Schauerdecke (Welt-Y).
const SHOWER_DECK: f32 = 22.0;
/// Große Schritte laufen in so vielen Streifen.
const STRIPS: u32 = 8;
const BANK_RES: u32 = 512;

pub fn light_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ALL,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let mut entries = vec![
        buffer(0, wgpu::BufferBindingType::Uniform),
        buffer(1, wgpu::BufferBindingType::Storage { read_only: true }),
    ];
    let float = wgpu::TextureSampleType::Float { filterable: true };
    entries.extend((0..SLOTS_2D as u32).map(|k| frame::tex_entry(2 + k, float)));
    let volume = |binding| wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: float,
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
        ..frame::tex_entry(binding, float)
    };
    entries.extend((SLOTS_2D as u32..(SLOTS_2D + SLOTS_3D) as u32).map(|k| volume(2 + k)));
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 2 + (SLOTS_2D + SLOTS_3D) as u32,
        visibility: ALL,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    });
    entries.push(frame::tex_entry(3 + (SLOTS_2D + SLOTS_3D) as u32, wgpu::TextureSampleType::Depth));
    entries.extend((0..(SET + EXTRAS_2D) as u32).map(|k| frame::tex_entry(PREV_BINDING + k, float)));
    entries.extend((EXTRAS_2D..EXTRAS).map(|k| volume(EXTRA_BINDING + k as u32)));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("light"), entries: &entries })
}

/// Alles, was hinter Gruppe 4 liegt.
struct Bank {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    info: wgpu::Buffer,
    globals: wgpu::Buffer,
    /// Ersatz, solange der Erzeuger `globals` schreibt.
    no_globals: wgpu::Buffer,
    views: Vec<wgpu::TextureView>,
    /// Stände des indirekten Lichts, Reihenfolge wie `Slot::IrrSkyR`… `Rad`.
    sets: [Vec<wgpu::TextureView>; SETS],
    /// Ersatz für beschriebene Felder: 2D, 3D.
    dummy: [wgpu::TextureView; 2],
    wrap: wgpu::Sampler,
    tree_map: wgpu::TextureView,
    /// Reihenfolge wie `Slot` ab `FogPool`.
    extra: [wgpu::TextureView; EXTRAS],
}

impl Bank {
    /// Gruppe 4 mit den Ständen `now` und `prev`, ohne die Felder `written` (und
    /// ohne `globals`, falls `!globals`).
    fn group(&self, written: &[Slot], globals: bool, now: usize, prev: usize) -> wgpu::BindGroup {
        let first = Slot::IrrSkyR as usize;
        let masked = |slot: usize| written.iter().any(|&s| s as usize == slot);
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: self.info.as_entire_binding() },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: if globals { &self.globals } else { &self.no_globals }.as_entire_binding(),
            },
        ];
        for (k, view) in self.views.iter().enumerate() {
            let view = if (first..first + SET).contains(&k) { &self.sets[now][k - first] } else { view };
            let view = if masked(k) { &self.dummy[(k >= SLOTS_2D) as usize] } else { view };
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + k as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 2 + self.views.len() as u32,
            resource: wgpu::BindingResource::Sampler(&self.wrap),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 3 + self.views.len() as u32,
            resource: wgpu::BindingResource::TextureView(&self.tree_map),
        });
        for (k, view) in self.sets[prev].iter().enumerate() {
            let view = if masked(first + k) { &self.dummy[0] } else { view };
            entries.push(wgpu::BindGroupEntry {
                binding: PREV_BINDING + k as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        for (k, view) in self.extra.iter().enumerate() {
            let view = if masked(Slot::FogPool as usize + k) { &self.dummy[(k >= EXTRAS_2D) as usize] } else { view };
            entries.push(wgpu::BindGroupEntry {
                binding: EXTRA_BINDING + k as u32,
                resource: wgpu::BindingResource::TextureView(view),
            });
        }
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

struct Step {
    /// Name in `STAGES`; aufeinanderfolgende gleiche teilen einen Pass.
    pass: &'static str,
    pipeline: wgpu::ComputePipeline,
    own: wgpu::BindGroup,
    light: wgpu::BindGroup,
    groups: [u32; 3],
}

pub struct LightField {
    queue: wgpu::Queue,
    bank: Bank,
    rect: [f32; 4],
    sun: Vec3,
    /// Gruppe 4 je gezeigtem Stand des indirekten Lichts.
    groups: [wgpu::BindGroup; SETS],
    indirect: Indirect,
    steps: Vec<Step>,
    dirty: Vec<Dirty>,
    indirect_dirty: Dirty,
    air: Step,
    /// Wolkenzug (Welteinheiten) des Stands in `cloud_od`.
    od_drift: Cell<f32>,
    /// Der nächste Stand in Arbeit: fertige Streifen und sein Zug. Er entsteht in
    /// `cloud_od[0]` und wird erst ganz fertig nach `[1]` (gezeigt) kopiert.
    od_work: Cell<Option<(u32, f32)>>,
    cloud_od: [wgpu::Texture; 2],
    /// Dasselbe Paar für die Türme, im selben Takt.
    tower_od: [wgpu::Texture; 2],
    /// Wolkenzug von `cloud_od` für den Nachfolger (`drift_mark`), 0 = leer.
    od_mark: Arc<AtomicU32>,
    /// Dasselbe wie `od_drift` für den Abpraller.
    gi_drift: Cell<f32>,
    /// Hat dieser Renderer schon gezeichnet?
    begun: Cell<bool>,
    /// Nächste Stufe aus `LATER`; an deren Ende beginnt das indirekte Licht.
    later: Cell<usize>,
    trees: tree_shadow::TreeShadow,
    /// Wie die Stufen aus `LATER`, aber mit dem Ziel `Fade::next`.
    later_steps: Vec<Step>,
    fades: [Fade; LATER.len()],
    /// Gehen die Stufen aus `LATER` diesmal über?
    fading: Cell<bool>,
    /// Sonne, für die `sun_h` schon vor dem ersten Bild gerechnet ist.
    sun_ahead: Cell<Option<Vec3>>,
    /// Sonne, für die das `sun_h` des Vorgängers gilt.
    then_sun: Option<Vec3>,
    /// Seine Bezugshöhe gegen die eigene, geschrieben beim Tausch (`glide_from`).
    then_step: wgpu::Texture,
    gliding: Cell<bool>,
    /// Stufen ohne Weltbezug und ob ihr Ziel schon gefüllt ist (vom vorigen Renderer).
    timeless: [(&'static str, Arc<AtomicU32>); 3],
}

/// Farbformat der meisten Licht-Felder.
const HALF: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn volume(device: &wgpu::Device, label: &str, size: [u32; 3], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: size[2] },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// Luft vor der Kamera zu einer INTERNEN Bildgröße: Streulicht, Durchlass.
fn air_volumes(device: &wgpu::Device, image: [u32; 2]) -> [wgpu::TextureView; 2] {
    let [w, h] = image.map(|s| s.div_ceil(AIR_TILE));
    ["air_scatter", "air_transmit"]
        .map(|l| volume(device, l, [w, h, AIR_SLICES], HALF).create_view(&Default::default()))
}

impl LightField {
    pub fn new(init: &PassInit) -> anyhow::Result<LightField> {
        let device = init.device;
        let rect = world_rect(&init.scene.manifest.world);
        let tex = |label, size: [u32; 2], mips, format| {
            device.texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let half = HALF;
        let sun_res = (init.switches.get("sun_res").clamp(1024.0, 8192.0) as u32).next_power_of_two();
        let transmittance = tex("lut transmittance", [256, 64], 1, half);
        let multi = tex("lut multi", [32, 32], 1, half);
        let sky = tex("lut sky", [256, 256], 1, half);
        // Nie geteilt: Der Vorgänger zeigt sein Bild noch, während diese schon entsteht, und
        // geht danach aus seiner in diese über.
        let sun_h = device.texture_own(&wgpu::TextureDescriptor {
            label: Some("sun_h"),
            size: wgpu::Extent3d { width: sun_res, height: sun_res, depth_or_array_layers: 1 },
            mip_level_count: SUN_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        // Je Stand: drei Farbkanäle Himmel, drei Abpraller, Abstrahlung.
        let sets: [Vec<wgpu::Texture>; SETS] = std::array::from_fn(|_| {
            let mut set: Vec<_> = (0..3).map(|_| tex("irr_sky", [SKY_RES; 2], 1, half)).collect();
            set.extend((0..3).map(|_| tex("irr_gi", [GI_RES; 2], 1, half)));
            set.push(tex("rad", [RAD_RES; 2], RAD_RES.ilog2() + 1, half));
            set
        });
        let horizon = tex("horizon", [SKY_RES; 2], 1, wgpu::TextureFormat::Rgba32Uint);
        let air = air_volumes(device, init.targets.size);
        let noise = volume(device, "noise", [NOISE_RES; 3], wgpu::TextureFormat::Rgba8Unorm);
        let single = wgpu::TextureFormat::R32Float;
        let cloud_shape = volume(device, "cloud_shape", CLOUD_SHAPE, single);
        let tower_shape = volume(device, "tower_shape", TOWER_SHAPE, single);
        let timeless = [
            ("fields/noise", crate::pool::filled(&noise)),
            ("fields/cloud-shape", crate::pool::filled(&cloud_shape)),
            ("fields/tower-shape", crate::pool::filled(&tower_shape)),
        ];
        let tower_od = ["tower_od (in Arbeit)", "tower_od"].map(|l| volume(device, l, TOWER_OD, single));
        let cloud_od = ["cloud_od (in Arbeit)", "cloud_od"].map(|l| volume(device, l, CLOUD_OD, single));
        let shower = tex("shower_map", SHOWER, SHOWER_MIPS, half);
        let fog_pool = tex("fog_pool", [BANK_RES; 2], 1, half);
        let cloud_bank = tex("cloud_bank", [BANK_RES; 2], 1, half);
        let ground = init.carry.and_then(|c| c.ground.as_ref());
        let n = if ground.is_some() { init.scene.manifest.world.n as u32 } else { 1 };
        let then_step = device.texture_own(&wgpu::TextureDescriptor {
            label: Some("light step"),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: single,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let wrap = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wrap"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Trägt die Vegetation vorher ein.
        let crown = init.fields.get("crown")?;
        let crown_then = init.carry.and_then(|c| c.flora.as_ref()).and_then(|f| f.crown.as_ref()).unwrap_or(&crown);

        let trees = tree_shadow::TreeShadow::new(init, rect)?;

        let buffer = |label, size, usage| {
            device.buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        let globals_size = 5 * 16;
        let whole = |t: &wgpu::Texture| t.create_view(&Default::default());
        let empty = whole(&tex("leer", [1, 1], 1, half));
        // Ohne Vorgänger liest sie niemand (`shower_axes.z`).
        let of_then = |view: fn(&GroundCarry) -> &wgpu::TextureView| ground.map_or(&empty, view).clone();
        let bank = Bank {
            device: device.clone(),
            layout: init.layouts.light.clone(),
            info: buffer("light info", std::mem::size_of::<LightUniforms>() as u64, U::UNIFORM | U::COPY_DST),
            globals: buffer("light globals", globals_size, U::STORAGE),
            no_globals: buffer("light globals (leer)", globals_size, U::STORAGE),
            views: vec![
                whole(&transmittance),
                whole(&multi),
                whole(&sky),
                whole(&sun_h),
                whole(&sets[0][0]),
                whole(&sets[0][1]),
                whole(&sets[0][2]),
                whole(&sets[0][3]),
                whole(&sets[0][4]),
                whole(&sets[0][5]),
                whole(&sets[0][6]),
                crown.view.clone(),
                whole(&cloud_bank),
                air[0].clone(),
                air[1].clone(),
                whole(&cloud_shape),
                whole(&cloud_od[1]),
                whole(&noise),
            ],
            sets: std::array::from_fn(|k| sets[k].iter().map(whole).collect()),
            wrap,
            tree_map: trees.view.clone(),
            extra: [
                whole(&fog_pool),
                whole(&shower),
                of_then(|g| &g.sun_h),
                init.fields.get("surface_top")?.view,
                crown_then.view.clone(),
                of_then(|g| &g.height),
                of_then(|g| &g.top),
                whole(&then_step),
                whole(&tower_shape),
                whole(&tower_od[1]),
            ],
            dummy: [empty.clone(), whole(&volume(device, "leer 3D", [1, 1, 1], half))],
        };
        let table = buffer("sky table", 16 * 65 * 3 * 16, U::STORAGE);

        // Bindungen der Gruppe 3 je Schritt.
        enum Own<'a> {
            Write(u32, wgpu::TextureView, wgpu::TextureFormat),
            Read(u32, &'a wgpu::TextureView, wgpu::TextureSampleType),
            Buf(u32, &'a wgpu::Buffer, bool),
            Volume(u32, wgpu::TextureView, wgpu::TextureFormat),
            /// Erste Zeile eines Teilstücks (Uniform, Versatz im Puffer).
            Chunk(u32, &'a wgpu::Buffer, u64),
        }
        use Own::*;
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let mut steps = Vec::new();
        let luts = init.shaders.module(device, "fields/light/luts.wgsl")?;
        let sun = init.shaders.module(device, "fields/light/sun.wgsl")?;
        let horizon_mod = init.shaders.module(device, "fields/light/horizon.wgsl")?;
        let bounce = init.shaders.module(device, "fields/light/bounce.wgsl")?;
        let step = |steps: &mut Vec<Step>,
                    pass: &'static str,
                    module: &wgpu::ShaderModule,
                    entry: &str,
                    own: Vec<Own>,
                    written: &[Slot],
                    groups: [u32; 3],
                    set: usize| {
            let globals = !own.iter().any(|o| matches!(o, Buf(_, b, false) if **b == bank.globals));
            let layout: Vec<_> = own
                .iter()
                .map(|o| match o {
                    Write(b, _, f) => storage_entry(*b, *f),
                    Volume(b, _, format) => wgpu::BindGroupLayoutEntry {
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: *format,
                            view_dimension: wgpu::TextureViewDimension::D3,
                        },
                        ..storage_entry(*b, half)
                    },
                    Read(b, _, t) => frame::tex_entry(*b, *t),
                    Chunk(b, ..) => wgpu::BindGroupLayoutEntry {
                        binding: *b,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    Buf(b, _, read_only) => wgpu::BindGroupLayoutEntry {
                        binding: *b,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: *read_only },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                })
                .collect();
            let layout = device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(entry), entries: &layout });
            let entries: Vec<_> = own
                .iter()
                .map(|o| match o {
                    Write(b, v, _) | Volume(b, v, _) => {
                        wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }
                    }
                    Read(b, v, _) => {
                        wgpu::BindGroupEntry { binding: *b, resource: wgpu::BindingResource::TextureView(v) }
                    }
                    Buf(b, buf, _) => wgpu::BindGroupEntry { binding: *b, resource: buf.as_entire_binding() },
                    Chunk(b, buffer, offset) => wgpu::BindGroupEntry {
                        binding: *b,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer,
                            offset: *offset,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                })
                .collect();
            steps.push(Step {
                pass,
                pipeline: frame::compute_pipeline(device, module, &init.layouts.light_producer(device, &layout), entry),
                own: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(entry),
                    layout: &layout,
                    entries: &entries,
                }),
                // Die Luft liest kein Feld-Schritt: so hält auch keiner ein altes Volumen fest.
                light: bank.group(&[written, if pass == AIR_PASS { AIR } else { FOREIGN }].concat(), globals, set, set),
                groups,
            });
        };

        let sky_pass = "fields/sky-luts";
        let out = |t: &wgpu::Texture| Write(0, level(t, 0), t.format());
        step(
            &mut steps,
            sky_pass,
            &luts,
            "cs_transmittance",
            vec![out(&transmittance)],
            &[Slot::Transmittance],
            [32, 8, 1],
            0,
        );
        step(&mut steps, sky_pass, &luts, "cs_multi", vec![out(&multi)], &[Slot::Multi], [4, 4, 1], 0);
        step(&mut steps, sky_pass, &luts, "cs_sky", vec![out(&sky)], &[Slot::Sky], [32, 32, 1], 0);
        step(&mut steps, sky_pass, &luts, "cs_table", vec![Buf(1, &table, false)], &[], [16, 1, 1], 0);
        step(
            &mut steps,
            sky_pass,
            &luts,
            "cs_globals",
            vec![Buf(1, &table, false), Buf(2, &bank.globals, false)],
            &[],
            [1, 1, 1],
            0,
        );

        // Hüllhöhe des Geländes (shaders/fields/light/hull.wgsl, Bindung 10).
        let hull = init.fields.get("surface_top")?;
        let own = vec![out(&sun_h), Read(10, &hull.view, float)];
        step(&mut steps, SUN_PASS, &sun, "cs_scan", own, &[Slot::SunH], [1, sun_res, 1], 0);
        for m in 1..SUN_MIPS {
            let src = level(&sun_h, m - 1);
            let own = vec![Write(0, level(&sun_h, m), sun_h.format()), Read(1, &src, float)];
            step(&mut steps, SUN_PASS, &sun, "cs_mip", own, &[Slot::SunH], square(sun_res >> m), 0);
        }

        let noise_mod = init.shaders.module(device, "fields/light/noise.wgsl")?;
        let own = vec![Volume(0, whole(&noise), noise.format())];
        step(&mut steps, "fields/noise", &noise_mod, "cs_main", own, &[Slot::Noise], [NOISE_RES / 4; 3], 0);

        let fades = [
            Fade::new(init, "fields/cloud-fade", &cloud_bank, None, 1)?,
            Fade::new(init, "fields/fog-fade", &fog_pool, None, 1)?,
        ];

        let shape_mod = init.shaders.module(device, "fields/light/cloud_shape.wgsl")?;
        let own = vec![Volume(0, whole(&cloud_shape), single)];
        step(
            &mut steps,
            "fields/cloud-shape",
            &shape_mod,
            "cs_main",
            own,
            &[Slot::CloudShape],
            CLOUD_SHAPE.map(|s| s / 4),
            0,
        );

        let tower_mod = init.shaders.module(device, "fields/light/tower_shape.wgsl")?;
        let own = vec![Volume(0, whole(&tower_shape), single)];
        let groups = TOWER_SHAPE.map(|s| s / 4);
        step(&mut steps, "fields/tower-shape", &tower_mod, "cs_main", own, &[Slot::TowerShape], groups, 0);

        let bank_mod = init.shaders.module(device, "fields/light/cloud_bank.wgsl")?;
        let rain = init.fields.get("sim_rain").or_else(|_| init.fields.get("heights"))?;
        let own = vec![out(&cloud_bank), Read(1, &rain.view, float)];
        step(&mut steps, "fields/cloud-bank", &bank_mod, "cs_main", own, &[Slot::CloudBank], square(BANK_RES), 0);
        let own = vec![out(&fades[0].next), Read(1, &rain.view, float)];
        step(&mut steps, "fields/cloud-bank", &bank_mod, "cs_main", own, &[Slot::CloudBank], square(BANK_RES), 0);
        let mut later_steps = steps.split_off(steps.len() - 1);

        // Der Kaltluftsee liest Gruppe 4 nicht, schreibt also in kein gebundenes Feld:
        // sein Ziel bleibt dort durch die leere Textur ersetzt.
        let pool_mod = init.shaders.module(device, "fields/light/fog_pool.wgsl")?;
        let or_height = |name: &str| init.fields.get(name).or_else(|_| init.fields.get("heights"));
        let (temperature, area) = (or_height("sim_temperature")?, or_height("sim_area")?);
        for target in [&fog_pool, &fades[1].next] {
            let own = vec![
                out(target),
                Read(1, &rain.view, float),
                Read(2, &temperature.view, float),
                Read(3, &area.view, float),
            ];
            step(&mut steps, "fields/fog-pool", &pool_mod, "cs_main", own, &[Slot::FogPool], square(BANK_RES), 0);
        }
        later_steps.extend(steps.pop());

        // Erste Zeilen der Streifen: je Kantenlänge eine Tabelle, Versätze auf 256 Byte.
        let strip = |k: u32, res: u32| k * res / STRIPS;
        let rows: Vec<u32> = [SKY_RES, GI_RES, RAD_RES, CLOUD_OD[1], TOWER_OD[1]]
            .iter()
            .flat_map(|&res| (0..STRIPS).flat_map(move |k| [strip(k, res), 0, 0, 0]).collect::<Vec<_>>())
            .collect();
        let mut padded = vec![0u32; rows.len() / 4 * 64];
        for (k, r) in rows.as_chunks::<4>().0.iter().enumerate() {
            padded[k * 64..k * 64 + 4].copy_from_slice(r);
        }
        let row_buffer = buffer("light strips", padded.len() as u64 * 4, U::UNIFORM | U::COPY_DST);
        init.queue.write_buffer(&row_buffer, 0, bytemuck::cast_slice(&padded));
        let row = |table: u32, k: u32| Chunk(9, &row_buffer, ((table * STRIPS + k) * 256) as u64);
        let strip_groups = |res: u32| [res.div_ceil(8), (res / STRIPS).div_ceil(8), 1];

        let od_mod = init.shaders.module(device, "fields/light/cloud_od.wgsl")?;
        let tower_od_mod = init.shaders.module(device, "fields/light/tower_od.wgsl")?;
        for k in 0..STRIPS {
            let own = vec![Volume(0, whole(&cloud_od[0]), single), row(3, k)];
            step(&mut steps, CLOUD_OD_PASS, &od_mod, "cs_main", own, &[Slot::CloudOd], strip_groups(CLOUD_OD[0]), 0);
            // Je Streifen Kumuli und Türme hintereinander (`advance_cloud_od`).
            let own = vec![Volume(0, whole(&tower_od[0]), single), row(4, k)];
            let groups = strip_groups(TOWER_OD[0]);
            step(&mut steps, CLOUD_OD_PASS, &tower_od_mod, "cs_main", own, &[Slot::TowerOd], groups, 0);
        }

        let shower_mod = init.shaders.module(device, "fields/light/shower.wgsl")?;
        let own = vec![out(&shower)];
        let groups = [1, SHOWER[1].div_ceil(8), 1];
        step(&mut steps, SHOWER_PASS, &shower_mod, "cs_main", own, &[Slot::Shower], groups, 0);
        for m in 1..SHOWER_MIPS {
            let src = level(&shower, m - 1);
            let own = vec![Write(0, level(&shower, m), half), Read(1, &src, float)];
            let groups = [(SHOWER[0] >> m).div_ceil(8), (SHOWER[1] >> m).div_ceil(8), 1];
            step(&mut steps, SHOWER_PASS, &shower_mod, "cs_mip", own, &[Slot::Shower], groups, 0);
        }

        let air_mod = init.shaders.module(device, "fields/light/air.wgsl")?;
        let own = vec![Volume(0, air[0].clone(), half), Volume(1, air[1].clone(), half)];
        step(&mut steps, AIR_PASS, &air_mod, "cs_main", own, &[], air_groups(init.targets.size), 0);
        let air = steps.pop().expect("gerade angelegt");

        // Das indirekte Licht, je Stand dieselbe Folge: Horizonte → Himmelslicht →
        // je Abpraller Abstrahlung und Einsammeln, zuletzt die Abstrahlung des
        // fertigen Lichts (Spiegelungen). Große Schritte in Streifen.
        let albedo = init.fields.get("relief_albedo")?;
        let horizon_view = whole(&horizon);
        let sky_slots = [Slot::IrrSkyR, Slot::IrrSkyG, Slot::IrrSkyB];
        let gi_slots = [Slot::IrrGiR, Slot::IrrGiG, Slot::IrrGiB];
        let mut jobs: [Vec<Job>; SETS] = Default::default();
        for (set, jobs) in jobs.iter_mut().enumerate() {
            let t = &sets[set];
            let mut job = |cost: f32, min_bounce: u32, horizon: bool, steps: &mut Vec<Step>, from: usize| {
                jobs.push(Job { cost, min_bounce, horizon, steps: steps.split_off(from) });
            };
            for k in 0..STRIPS {
                let own = vec![out(&horizon), row(0, k), Read(10, &hull.view, float)];
                let from = steps.len();
                step(&mut steps, "light/horizon", &horizon_mod, "cs_horizon", own, &[], strip_groups(SKY_RES), set);
                job(1.2, 0, true, &mut steps, from);
            }
            for k in 0..STRIPS {
                let mut own =
                    vec![Read(1, &horizon_view, wgpu::TextureSampleType::Uint), Buf(2, &table, true), row(0, k)];
                own.extend((0..3).map(|c| Write(3 + c as u32, level(&t[c], 0), half)));
                let (name, groups) = ("light/irr_sky", strip_groups(SKY_RES));
                let from = steps.len();
                step(&mut steps, name, &horizon_mod, "cs_sky_light", own, &sky_slots, groups, set);
                job(0.4, 0, false, &mut steps, from);
            }
            let rad = &t[6];
            for b in 0..=MAX_BOUNCES {
                let entry = if b == 0 { "cs_rad_first" } else { "cs_rad" };
                for k in 0..STRIPS {
                    let mut own = vec![out(rad), row(2, k)];
                    own.push(Read(5, &albedo.view, float));
                    let from = steps.len();
                    step(&mut steps, "light/gi", &bounce, entry, own, &[Slot::Rad], strip_groups(RAD_RES), set);
                    job(0.25, b, false, &mut steps, from);
                }
                let from = steps.len();
                for m in 1..rad.mip_level_count() {
                    let src = level(rad, m - 1);
                    let own = vec![Write(0, level(rad, m), half), Read(1, &src, float)];
                    step(&mut steps, "light/gi", &bounce, "cs_rad_mip", own, &[Slot::Rad], square(RAD_RES >> m), set);
                }
                job(0.4, b, false, &mut steps, from);
                for k in 0..if b < MAX_BOUNCES { STRIPS } else { 0 } {
                    let mut own: Vec<_> = (0..3).map(|c| Write(2 + c as u32, level(&t[3 + c], 0), half)).collect();
                    own.extend([row(1, k), Read(10, &hull.view, float)]);
                    let from = steps.len();
                    step(&mut steps, "light/gi", &bounce, "cs_gather", own, &gi_slots, strip_groups(GI_RES), set);
                    job(1.0, b + 1, false, &mut steps, from);
                }
            }
        }

        // `sun_h` liegt im Sonnenraum (`LightUniforms::sun_map`), nicht in `rect`.
        init.fields.register("sun_h", Field::new(sun_h, rect));
        // Im Windsystem, ebenso (`SHOWER_RECT` in common/shower.wgsl).
        init.fields.register("shower_map", Field::new(shower, rect));
        let m = &init.scene.manifest.light;
        Ok(LightField {
            queue: init.queue.clone(),
            timeless,
            groups: shown_groups(&bank),
            bank,
            indirect: Indirect::new(jobs, crate::pool::filled(&sets[0][0])),
            rect,
            sun: Vec3::from(m.sun_direction).normalize_or(Vec3::Y),
            steps,
            dirty: STAGES.iter().map(|s| Dirty::on(s.1)).collect(),
            indirect_dirty: Dirty::on(INDIRECT_SWITCHES),
            air,
            od_drift: Cell::new(f32::NAN),
            od_work: Cell::new(None),
            od_mark: crate::pool::filled(&cloud_od[1]),
            cloud_od,
            tower_od,
            gi_drift: Cell::new(0.0),
            begun: Cell::new(false),
            later: Cell::new(LATER.len()),
            later_steps,
            fades,
            fading: Cell::new(false),
            trees,
            sun_ahead: Cell::new(None),
            then_sun: ground.map(|g| g.sun),
            then_step,
            gliding: Cell::new(false),
        })
    }

    /// Schattenhöhen eines noch nicht gezeigten Stands, wenn sein Gelände steht: im Tausch-Bild
    /// wären sie der größte Einzelposten.
    pub fn advance_sun(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let sun = ctx.uniforms.sun_dir.truncate();
        // Die Lage des Sonnenraums; alles übrige schreibt `record`.
        let info = LightUniforms::new(sun, sun_radius(ctx.switches), self.rect);
        self.queue.write_buffer(&self.bank.info, 0, bytemuck::bytes_of(&info));
        self.run_stage(encoder, ctx, SUN_PASS);
        self.sun_ahead.set(Some(sun));
    }

    /// Beim Tausch: Von hier an geht der Bergschatten des Vorgängers in den eigenen über.
    /// `step`: eigene Bezugshöhe minus seine (Sim-Raster, Welt-Y).
    pub fn glide_from(&self, step: &[f32]) {
        let size = self.then_step.size();
        if step.len() != (size.width * size.height) as usize {
            return;
        }
        self.queue.write_texture(
            self.then_step.as_image_copy(),
            bytemuck::cast_slice(step),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 4), rows_per_image: None },
            size,
        );
        self.gliding.set(true);
    }

    /// Bei derselben Kamera, s. `Renderer::continue_from`.
    pub fn continue_from(&self, old: &LightField) {
        self.trees.continue_from(&old.trees);
    }

    /// Nach dem Übergang liest niemand mehr die Schattenhöhen des vorigen Stands.
    pub fn release_then(&mut self) {
        if !self.gliding.replace(false) {
            return;
        }
        for slot in THEN {
            self.bank.extra[*slot as usize - Slot::FogPool as usize] = self.bank.dummy[0].clone();
        }
        self.groups = shown_groups(&self.bank);
        self.air.light = self.bank.group(AIR, true, 0, 0);
    }

    fn run_stage(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, name: &'static str) {
        let steps: Vec<_> = self.steps.iter().filter(|s| s.pass == name).collect();
        run(encoder, ctx, name, &steps);
    }

    pub fn resize(&mut self, device: &wgpu::Device, targets: &crate::targets::Targets) {
        let air = air_volumes(device, targets.size);
        let bind = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.air.own = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("air/volume"),
            layout: &self.air.pipeline.get_bind_group_layout(3),
            entries: &[
                bind(0, wgpu::BindingResource::TextureView(&air[0])),
                bind(1, wgpu::BindingResource::TextureView(&air[1])),
            ],
        });
        self.air.groups = air_groups(targets.size);
        for (slot, view) in [Slot::AirScatter, Slot::AirTransmit].into_iter().zip(air) {
            self.bank.views[slot as usize] = view;
        }
        self.groups = shown_groups(&self.bank);
    }

    /// Gruppe 4 für alle beleuchtenden Stufen.
    pub fn group(&self) -> &wgpu::BindGroup {
        &self.groups[self.indirect.shown()]
    }

    /// Je Bild; `height` = das Gelände ist eben neu gerechnet, `trees` wirft
    /// die Baumschatten.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &FrameCtx,
        height: bool,
        trees: &crate::passes::vegetation::VegetationPass,
    ) {
        let mut u: FrameUniforms = bytemuck::Zeroable::zeroed();
        u.sun_dir = self.sun.extend(0.0);
        apply_sun(&mut u, ctx.switches);
        let mut info = LightUniforms::new(u.sun_dir.truncate(), sun_radius(ctx.switches), self.rect);

        // Übernahme eines Weltstands: Schatten müssen sofort zu den neuen Höhen passen, das
        // übrige Licht des Vorgängers steht noch in den Texturen und wird danach in Stücken
        // ersetzt. Erst hier, nicht in `new`: ein gebauter Renderer kann ungezeigt verfallen.
        let first = !self.begun.replace(true);
        let od_mark = self.od_mark.load(Ordering::Relaxed);
        let heir = first
            && !ctx.world_dirty
            && !ctx.accumulate
            && ctx.switches.get("light_budget") > 0.0
            && od_mark != 0
            && self.indirect.inherit();
        if heir {
            self.od_drift.set(f32::from_bits(od_mark));
            self.gi_drift.set(self.od_drift.get());
            self.later.set(0);
        }

        let mut fresh = Vec::new();
        let mut od_target = self.od_drift.get();
        let drift = ctx.time * ctx.switches.get("cloud_wind") + ctx.switches.get("cloud_shift");
        for ((name, _, reads), dirty) in STAGES.iter().zip(&self.dirty) {
            if *name == SHOWER_PASS && !ctx.switches.on("shower") {
                continue;
            }
            // Ein Zeitsprung: die Lichtung über der Insel läge sichtbar falsch.
            let jump = *name == CLOUD_OD_PASS && ctx.switches.on("clouds") && (drift - self.od_drift.get()).abs() > 3.0;
            let upstream = jump || reads.iter().any(|r| fresh.contains(r) || (*r == "height" && height));
            if !dirty.check(ctx, upstream) || heir && !jump && (LATER.contains(name) || *name == CLOUD_OD_PASS) {
                continue;
            }
            if let Some((_, filled)) = self.timeless.iter().find(|t| t.0 == *name)
                && filled.swap(1, Ordering::Relaxed) != 0
            {
                continue;
            }
            fresh.push(*name);
            if *name == SUN_PASS && self.sun_ahead.take().is_some_and(|sun| same_sun(sun, u.sun_dir.truncate())) {
                continue;
            }
            if *name == CLOUD_OD_PASS {
                self.od_work.set(Some((0, drift)));
                od_target = drift;
                self.advance_cloud_od(encoder, ctx, STRIPS);
            } else {
                self.run_stage(encoder, ctx, name);
                if let Some(k) = LATER.iter().position(|l| l == name) {
                    self.fades[k].stop();
                }
            }
        }
        // Die Lichtung über der Insel steht, die Wolken ziehen: nachrechnen, bevor es
        // auffällt, ein Streifen je Bild. In kleinen Schritten: der fertige Stand wechselt am
        // Stück, nach einer ganzen Einheit Zug war das im ruhigen Bild als Tick zu sehen.
        self.fades.iter().for_each(|f| f.record(encoder, ctx));
        if ctx.switches.on("clouds") && !fresh.contains(&CLOUD_OD_PASS) {
            let moved = (drift - self.od_drift.get()).abs() > 0.15 || self.fades[0].active();
            if self.od_work.get().is_none() && moved {
                self.od_work.set(Some((0, drift)));
            }
            od_target = self.od_work.get().map_or(od_target, |(_, d)| d);
            self.advance_cloud_od(encoder, ctx, 1);
        }
        let upstream = height || INDIRECT_READS.iter().any(|r| fresh.contains(r));
        if self.indirect_dirty.check(ctx, upstream) {
            self.indirect.request(height || ctx.world_dirty, false);
            self.gi_drift.set(self.od_drift.get());
        } else if (self.od_drift.get() - self.gi_drift.get()).abs() > 4.0 {
            // Ziehende Wolken: der Abpraller folgt gemächlich, mit kleinem Budget.
            self.indirect.request(false, true);
            self.gi_drift.set(self.od_drift.get());
        }
        match LATER.get(self.later.get()) {
            // Das Tausch-Bild trägt schon den Sonnenschatten.
            _ if heir => {
                self.fading.set(ctx.uniforms.settle.x < 1.0);
                if self.fading.get() {
                    self.fades.iter().for_each(|f| f.keep(encoder));
                }
            }
            // Die Wolkentiefe folgt den Hangwolken von selbst, s. o.
            Some(name) if self.fading.get() => {
                let k = self.later.get();
                run(encoder, ctx, name, &[&self.later_steps[k]]);
                self.fades[k].begin(ctx);
                self.later.set(k + 1);
                self.gi_drift.set(drift);
            }
            Some(name) => {
                let steps: Vec<_> = self.steps.iter().filter(|s| s.pass == *name).collect();
                run(encoder, ctx, name, &steps);
                self.later.set(self.later.get() + 1);
                if self.later.get() == LATER.len() {
                    // Die Wolkentiefe liest die Hangwolken, der Abpraller danach die
                    // Wolkentiefe: ganz (0,4 ms), sonst mischte er alten und neuen Schatten.
                    self.od_work.set(Some((0, drift)));
                    od_target = drift;
                    self.advance_cloud_od(encoder, ctx, STRIPS);
                    self.gi_drift.set(drift);
                }
            }
            None => self.indirect.advance(encoder, ctx),
        }
        let [shown, work] = [self.od_drift.get(), od_target].map(cloud_drift);
        info.cloud = Vec4::new(shown.x, shown.y, work.x, work.y);
        info.shower = shower_uniform(ctx.switches, ctx.time, ctx.uniforms.time.y, self.rect[3]);
        info.shower_axes = Vec4::new(ctx.uniforms.grid.w + 1.0, SHOWER_DECK, 0.0, 0.0);
        // Bei einer anderen Sonne gälte sein Schatten nicht mehr.
        let same = self.then_sun.is_some_and(|then| same_sun(then, u.sun_dir.truncate()));
        if self.gliding.get() && same && ctx.uniforms.settle.x < 1.0 {
            info.shower_axes.z = 1.0;
        }
        let cam = ctx.camera;
        let fit = self.trees.fit(cam.world_from_camera, cam.fov_y, u.camera.z, u.sun_dir.truncate());
        info.tree_map = fit.view_proj;
        let texel = 2.0 * fit.half / self.trees.view.texture().width() as f32;
        info.tree_info = Vec4::new(
            texel,
            tree_shadow::depth_range(),
            (ctx.switches.on("tree_shadow") && ctx.switches.on("vegetation")) as u32 as f32,
            self.indirect.blend(),
        );
        self.queue.write_buffer(&self.bank.info, 0, bytemuck::bytes_of(&info));
        self.trees.draw(encoder, ctx, trees, &fit, height);
        if ctx.switches.on("air_ap") {
            run(encoder, ctx, self.air.pass, &[&self.air]);
        }
    }
}

impl LightField {
    /// Rechnet die nächsten `count` Streifen des Stands in Arbeit; ist er fertig, wird er
    /// als Ganzes gezeigt. Alle Streifen lesen denselben Zug (`LightInfo::cloud.zw`).
    fn advance_cloud_od(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, count: u32) {
        let Some((done, drift)) = self.od_work.get() else { return };
        let end = (done + count).min(STRIPS);
        let strips: Vec<_> = self.steps.iter().filter(|s| s.pass == CLOUD_OD_PASS).collect();
        run(encoder, ctx, CLOUD_OD_PASS, &strips[2 * done as usize..2 * end as usize]);
        if end < STRIPS {
            self.od_work.set(Some((end, drift)));
            return;
        }
        for [work, shown] in [&self.cloud_od, &self.tower_od] {
            encoder.copy_texture_to_texture(work.as_image_copy(), shown.as_image_copy(), shown.size());
        }
        self.od_drift.set(drift);
        self.od_mark.store(drift_mark(drift), Ordering::Relaxed);
        self.od_work.set(None);
    }
}

/// Wolkenzug als Marke: die Bits der Zahl, 0 heißt leer (die kleinste Zahl steht für 0,0).
fn drift_mark(drift: f32) -> u32 {
    drift.to_bits().max(1)
}

fn same_sun(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

fn sun_radius(switches: &Switches) -> f32 {
    switches.get("sun_radius").clamp(0.05, 3.0).to_radians()
}

/// Zugrichtung wie `cloud_drift` in `common/clouds.wgsl`.
fn cloud_drift(way: f32) -> Vec2 {
    Vec2::from(super::wind::DIR) * way
}

fn run(encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx, name: &'static str, steps: &[&Step]) {
    if steps.is_empty() {
        return;
    }
    let mut pass = ctx.compute(encoder, name);
    for s in steps {
        pass.set_pipeline(&s.pipeline);
        pass.set_bind_group(3, &s.own, &[]);
        pass.set_bind_group(4, &s.light, &[]);
        pass.dispatch_workgroups(s.groups[0], s.groups[1], s.groups[2]);
    }
}

/// Gruppe 4 je gezeigtem Stand, jeweils mit dem vorigen.
fn shown_groups(bank: &Bank) -> [wgpu::BindGroup; SETS] {
    std::array::from_fn(|k| bank.group(&[], true, k, (k + SETS - 1) % SETS))
}

/// Arbeitsgruppen des Luft-Volumens zu einer Bildgröße.
fn air_groups(image: [u32; 2]) -> [u32; 3] {
    let [w, h] = image.map(|s| s.div_ceil(AIR_TILE).div_ceil(8));
    [w, h, 1]
}

/// Arbeitsgruppen für ein Quadrat bei 8×8 Texeln je Gruppe.
fn square(res: u32) -> [u32; 3] {
    [res.div_ceil(8), res.div_ceil(8), 1]
}

fn level(t: &wgpu::Texture, mip: u32) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor { base_mip_level: mip, mip_level_count: Some(1), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Fahrt zieht den Schauer stetig, ein Standbild meldet keine Bewegung.
    #[test]
    fn shower_moves_with_time_or_stands_still() {
        let mut s = crate::default_switches();
        for a in ["shower=1", "shower_start=2", "shower_seconds=10"] {
            s.set_from_arg(a).unwrap();
        }
        let at = |s: &Switches, t: f32| shower_uniform(s, t, 0.1, 100.0);
        assert_eq!(at(&s, 0.0).x, -51.5);
        assert!((at(&s, 12.0).x - 55.0).abs() < 1e-3 && at(&s, 99.0).x == at(&s, 12.0).x);
        assert!((at(&s, 7.0).z - 0.01 * 106.5).abs() < 1e-3, "{}", at(&s, 7.0));
        s.set_from_arg("shower_t=0.5").unwrap();
        assert_eq!((at(&s, 3.0).x, at(&s, 3.0).z), (at(&s, 8.0).x, 0.0));
    }

    /// Das Quadrat des Sonnenraums enthält jede Ecke des Felds, und die
    /// Klammer steigt mit der Lage auf der Scheibe.
    #[test]
    fn sun_map_covers_the_field() {
        let rect = [-56.0, -56.0, 1.0 / 112.0, 112.0];
        for az in [0.0f32, 33.0, 90.0, 211.0, 310.0] {
            let (a, el) = (az.to_radians(), 26f32.to_radians());
            let sun = Vec3::new(el.cos() * a.sin(), el.sin(), el.cos() * a.cos());
            let u = LightUniforms::new(sun, 0.005, rect);
            for c in [[-56.0, -56.0], [56.0, -56.0], [-56.0, 56.0], [56.0, 56.0]] {
                let rel = Vec2::new(c[0] - u.sun_map.x, c[1] - u.sun_map.y);
                for axis in [Vec2::new(u.sun_axes.x, u.sun_axes.y), Vec2::new(u.sun_axes.z, u.sun_axes.w)] {
                    assert!((rel.dot(axis) * u.sun_map.z).abs() <= 0.5001, "Azimut {az}");
                }
            }
            // Zeilen laufen von der Sonne weg.
            assert!(Vec2::new(u.sun_axes.x, u.sun_axes.y).dot(Vec2::new(sun.x, sun.z)) < 0.0);
            assert!(u.sun_tan.x < u.sun_tan.y && u.sun_tan.z < u.sun_tan.w);
        }
    }
}
