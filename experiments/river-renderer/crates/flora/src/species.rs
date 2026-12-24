//! Artentabelle. Alle Längen sind Anteile der jeweiligen Baumhöhe, wenn nicht
//! anders vermerkt; Farben sind lineare Albedo.

use crate::plan::Outline;
use glam::Vec3;

// Blattumrisse. Mehr als zwei Dreiecke je Blatt sieht man bei wenigen
// Bildpunkten nicht; mehr und kleinere Blätter sieht man.
/// Oval (Buche, Erle, Strauch), links und rechts versetzt.
const OVAL: Outline = Outline::Fold(0.36, 0.46);
/// Rautenförmig, unten am breitesten (Birke, Pappel).
const RHOMB: Outline = Outline::Fold(0.34, 0.34);
/// Lanzettlich (Weide).
const LANCE: Outline = Outline::Fold(0.38, 0.38);
/// Breit, vorn am breitesten (Bergahorn).
const BROAD: Outline = Outline::Fold(0.56, 0.48);

/// Baum- und Straucharten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Species {
    /// Fichte: schlanker Kegel, hängende Zweige, klare Etagen.
    Spruce,
    /// Tanne: fast walzenförmig, flache Astteller, im Alter „Storchennest".
    Fir,
    /// Lärche: licht, hellgrün, Astspitzen aufgebogen.
    Larch,
    /// Waldkiefer: jung kegelig, alt Schirmkrone auf kahlem, orangem Stamm.
    Pine,
    /// Krummholz (Latsche/Zirbe an der Waldgrenze): niedrig, liegende Stämme.
    MountainPine,
    /// Birke: weißer Stamm, schmale lichte Krone, hängende Spitzen.
    Birch,
    /// Weide: mehrstämmiger Pionier auf Kiesbänken, silbrig.
    Willow,
    /// Schwarzerle: dunkel, schmal-eiförmig, tief beastet.
    Alder,
    /// Pappel: hoch, säulig aufstrebend.
    Poplar,
    /// Buche: große dichte Kuppel.
    Beech,
    /// Bergahorn: breite Krone aus wenigen, deutlich getrennten Teilkronen.
    Maple,
    /// Strauch (Hasel, Holunder): vieltriebig bis zum Boden.
    Shrub,
    /// Totholz: stehender Stamm mit Aststummeln, ohne Laub.
    Snag,
    /// Stieleiche: breite, knorrige Krone auf kurzem Stamm, starke Hauptäste,
    /// im Alter mit Totästen.
    Oak,
    /// Esche: hoher gerader Stamm, lichte, hoch angesetzte Krone aus
    /// Fiederblättern.
    Ash,
}

impl Species {
    /// Neue Arten stehen hinten: die Plätze in [`crate::library`] bleiben gültig.
    pub const ALL: [Species; 15] = [
        Species::Spruce,
        Species::Fir,
        Species::Larch,
        Species::Pine,
        Species::MountainPine,
        Species::Birch,
        Species::Willow,
        Species::Alder,
        Species::Poplar,
        Species::Beech,
        Species::Maple,
        Species::Shrub,
        Species::Snag,
        Species::Oak,
        Species::Ash,
    ];

    /// Reifehöhe; 1 ist ein ausgewachsener Waldbaum.
    pub fn mature_height(self) -> f32 {
        match self {
            Species::Spruce => 1.05,
            Species::Fir => 1.08,
            Species::Larch => 1.0,
            Species::Pine => 0.95,
            Species::MountainPine => 0.24,
            Species::Birch => 0.85,
            Species::Willow => 0.50,
            Species::Alder => 0.80,
            Species::Poplar => 1.10,
            Species::Beech => 1.0,
            Species::Maple => 0.95,
            Species::Shrub => 0.24,
            Species::Snag => 0.80,
            Species::Oak => 0.95,
            Species::Ash => 1.08,
        }
    }
}

/// Eine Schwingung im Wind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// Eigenfrequenz in Hz.
    pub frequency: f32,
    /// Nachgiebigkeit (Kehrwert der Steifigkeit): Ausschlag gegenüber der
    /// weichsten Art, 0 starr … 1. Multipliziert [`crate::Vertex::wind`].
    pub give: f32,
}

/// Windverhalten einer Art: der Stamm schwankt langsam und nimmt die ganze
/// Krone mit, die Zweige schwingen darin schneller, jeder Ast mit seiner
/// [`crate::Vertex::phase`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    pub trunk: Swing,
    pub twig: Swing,
}

impl Species {
    /// Kennwerte eines reifen Baums, von Hand gesetzt in der Größenordnung
    /// echter Waldbäume. Kleinere schwingen schneller, s. [`crate::Tree::wind`].
    pub fn wind(self) -> Wind {
        // Stamm: Frequenz, Nachgiebigkeit; Zweige ebenso.
        let [f, g, tf, tg] = match self {
            Species::Spruce => [0.22, 0.45, 0.8, 0.30],
            Species::Fir => [0.22, 0.42, 0.8, 0.26],
            Species::Larch => [0.27, 0.60, 1.3, 0.55],
            Species::Pine => [0.24, 0.52, 1.0, 0.38],
            Species::MountainPine => [0.90, 0.20, 1.3, 0.30],
            Species::Birch => [0.30, 0.90, 2.3, 0.90],
            Species::Willow => [0.45, 0.85, 1.6, 0.90],
            Species::Alder => [0.30, 0.60, 1.6, 0.55],
            Species::Poplar => [0.28, 0.80, 3.0, 1.00],
            Species::Beech => [0.24, 0.48, 1.5, 0.50],
            Species::Maple => [0.24, 0.48, 1.4, 0.50],
            Species::Shrub => [0.90, 0.60, 1.8, 0.65],
            Species::Snag => [0.35, 0.12, 0.0, 0.00],
            Species::Oak => [0.18, 0.28, 1.1, 0.35],
            Species::Ash => [0.24, 0.52, 1.6, 0.62],
        };
        Wind { trunk: Swing { frequency: f, give: g }, twig: Swing { frequency: tf, give: tg } }
    }
}

/// sRGB (0…255) → linear.
pub(crate) fn srgb(r: u8, g: u8, b: u8) -> Vec3 {
    Vec3::new(r as f32, g as f32, b as f32).map(|c| {
        let c = c / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

/// Etagen-Nadelbaum: durchgehender Stamm mit Astquirlen.
pub(crate) struct Whorled {
    pub radius: f32,
    /// Kronenprofil: Radius ∝ t^taper, t = 0 Spitze … 1 Kronenbasis.
    pub taper: f32,
    pub whorls: f32,
    pub branches: f32,
    pub base: [f32; 2],
    /// Aststeigung (Tangens) an Spitze und Basis.
    pub slope: [f32; 2],
    pub sag: f32,
    pub tip_up: f32,
    /// Breite des Zweigfächers je Astlänge.
    pub frond: f32,
    /// Breite eines benadelten Zweigs je Zweiglänge.
    pub needle: f32,
    /// Länge der hängenden Zweige je Zweiglänge.
    pub hang: f32,
    /// Storchennest: im Alter wachsen die obersten Äste statt des Leittriebs.
    pub nest: f32,
    /// Abstand der Zweige am Ast.
    pub spacing: f32,
    pub opacity: f32,
    pub trunk: f32,
    pub leaf: [Vec3; 2],
    pub bark: [Vec3; 2],
    pub streaks: f32,
}

/// Krone aus Teilkronen: jeder Hauptast zielt auf ein Laub-Ellipsoid.
pub(crate) struct Lobed {
    /// Kronenradius, jung und reif.
    pub radius: [f32; 2],
    /// Kronenbasis, jung und alt.
    pub base: [f32; 2],
    /// Höhe der breitesten Stelle in der Krone (0…1).
    pub widest: [f32; 2],
    /// Klein: kastenförmig; groß: spitz zulaufend.
    pub profile: f32,
    pub lobes: f32,
    pub lobe: f32,
    /// Wie ungleich Teilkronen in Größe und Abstand sind: 0 Kuppel … 1 zerklüftet.
    pub rough: f32,
    /// Höhe einer Teilkrone je Breite.
    pub flat: [f32; 2],
    pub stems: usize,
    pub spread: f32,
    pub clumps: f32,
    /// Dunkle Füllblätter, Zweige und Blätter je Zweig in einem Büschel; bei
    /// Kiefern sind es Quirle und Nadeln.
    pub fill: usize,
    pub twigs: usize,
    pub leaves: usize,
    pub outline: Outline,
    /// Büschelradius je Teilkronenradius.
    pub clump: f32,
    pub leaf_len: f32,
    pub leaf_width: f32,
    /// Fiederblätter: Blättchen paarweise in einer Ebene am Zweig.
    pub pinnate: bool,
    /// Stärke der Hauptäste je Stammradius und ihre Krümmung.
    pub limb: f32,
    pub gnarl: f32,
    /// Hängende Zweigspitzen.
    pub weep: f32,
    /// Nadelbüschel (Strahlen aus der Büschelmitte) statt Blätter.
    pub needles: bool,
    /// Chance je Hauptast, im hohen Alter abgestorben und kahl zu sein.
    pub dead: f32,
    pub opacity: f32,
    pub trunk: f32,
    pub leaf: [Vec3; 2],
    pub bark: [Vec3; 2],
    pub spots: f32,
    /// Kontrast der Borkenrisse.
    pub streaks: f32,
}

pub(crate) enum Form {
    Whorled(Whorled),
    Lobed(Lobed),
    Snag,
}

pub(crate) fn form(species: Species) -> Form {
    let spruce = Whorled {
        radius: 0.25,
        taper: 0.88,
        whorls: 17.0,
        branches: 6.0,
        base: [0.02, 0.09],
        slope: [0.80, -0.22],
        sag: 0.34,
        tip_up: 0.26,
        frond: 0.42,
        needle: 0.42,
        hang: 1.35,
        nest: 0.0,
        spacing: 0.018,
        opacity: 2.2,
        trunk: 0.0125,
        leaf: [srgb(30, 48, 28), srgb(72, 94, 46)],
        bark: [srgb(88, 72, 60), srgb(104, 84, 68)],
        streaks: 0.60,
    };
    let beech = Lobed {
        radius: [0.30, 0.43],
        base: [0.12, 0.20],
        widest: [0.45, 0.50],
        profile: 0.55,
        lobes: 17.0,
        lobe: 0.165,
        rough: 0.65,
        flat: [0.95, 0.80],
        stems: 1,
        spread: 0.0,
        clumps: 9.0,
        fill: 1,
        twigs: 4,
        leaves: 5,
        outline: OVAL,
        clump: 0.48,
        leaf_len: 0.038,
        leaf_width: 0.0245,
        pinnate: false,
        limb: 0.42,
        gnarl: 0.07,
        weep: 0.1,
        needles: false,
        dead: 0.10,
        opacity: 3.4,
        trunk: 0.024,
        leaf: [srgb(48, 72, 28), srgb(104, 126, 50)],
        bark: [srgb(122, 116, 106), srgb(134, 128, 116)],
        spots: 0.0,
        streaks: 0.08,
    };
    match species {
        Species::Spruce => Form::Whorled(spruce),
        Species::Fir => Form::Whorled(Whorled {
            radius: 0.19,
            taper: 0.48,
            whorls: 15.0,
            branches: 6.0,
            base: [0.02, 0.14],
            slope: [0.45, 0.04],
            sag: 0.06,
            tip_up: 0.04,
            frond: 0.60,
            needle: 0.44,
            hang: 0.22,
            nest: 1.0,
            leaf: [srgb(28, 49, 34), srgb(66, 92, 60)],
            bark: [srgb(116, 110, 102), srgb(126, 118, 108)],
            ..spruce
        }),
        Species::Larch => Form::Whorled(Whorled {
            radius: 0.24,
            taper: 0.7,
            whorls: 14.0,
            branches: 5.0,
            base: [0.03, 0.17],
            slope: [0.60, -0.22],
            sag: 0.25,
            tip_up: 0.34,
            frond: 0.34,
            needle: 0.36,
            hang: 1.0,
            spacing: 0.024,
            opacity: 1.4,
            leaf: [srgb(84, 102, 42), srgb(138, 148, 72)],
            bark: [srgb(112, 82, 64), srgb(128, 98, 76)],
            ..spruce
        }),
        Species::Pine => Form::Lobed(Lobed {
            radius: [0.22, 0.36],
            base: [0.10, 0.56],
            widest: [0.25, 0.42],
            profile: 0.60,
            lobes: 12.0,
            lobe: 0.118,
            flat: [0.70, 0.34],
            clumps: 11.0,
            fill: 1,
            twigs: 3,
            leaves: 15,
            outline: Outline::Needle,
            clump: 0.42,
            leaf_len: 0.034,
            leaf_width: 0.0052,
            needles: true,
            opacity: 3.4,
            trunk: 0.018,
            leaf: [srgb(40, 58, 38), srgb(88, 104, 64)],
            bark: [srgb(104, 82, 66), srgb(164, 104, 68)],
            streaks: 0.60,
            rough: 1.0,
            gnarl: 0.22,
            limb: 0.52,
            ..beech
        }),
        Species::MountainPine => Form::Lobed(Lobed {
            radius: [0.70, 0.88],
            base: [0.0, 0.0],
            widest: [0.35, 0.35],
            profile: 0.45,
            lobes: 18.0,
            lobe: 0.3,
            flat: [0.80, 0.70],
            stems: 6,
            spread: 0.85,
            clumps: 8.0,
            fill: 1,
            twigs: 3,
            leaves: 13,
            outline: Outline::Needle,
            clump: 0.56,
            leaf_len: 0.088,
            leaf_width: 0.016,
            needles: true,
            opacity: 3.4,
            trunk: 0.020,
            leaf: [srgb(32, 50, 28), srgb(78, 96, 48)],
            bark: [srgb(92, 74, 60), srgb(110, 88, 70)],
            streaks: 0.50,
            ..beech
        }),
        Species::Birch => Form::Lobed(Lobed {
            radius: [0.20, 0.25],
            base: [0.18, 0.30],
            widest: [0.35, 0.40],
            profile: 0.75,
            lobes: 15.0,
            lobe: 0.098,
            flat: [1.15, 1.25],
            clumps: 8.0,
            fill: 1,
            twigs: 4,
            leaves: 5,
            outline: RHOMB,
            clump: 0.44,
            leaf_len: 0.024,
            leaf_width: 0.017,
            weep: 0.95,
            opacity: 2.2,
            trunk: 0.013,
            leaf: [srgb(84, 106, 42), srgb(144, 154, 74)],
            bark: [srgb(184, 178, 166), srgb(168, 160, 148)],
            spots: 0.3,
            rough: 0.8,
            ..beech
        }),
        Species::Willow => Form::Lobed(Lobed {
            radius: [0.42, 0.56],
            base: [0.06, 0.12],
            widest: [0.62, 0.64],
            profile: 0.55,
            lobes: 13.0,
            lobe: 0.165,
            flat: [1.10, 1.25],
            stems: 5,
            spread: 0.62,
            clumps: 9.0,
            fill: 0,
            twigs: 4,
            leaves: 6,
            outline: LANCE,
            clump: 0.46,
            leaf_len: 0.050,
            leaf_width: 0.0105,
            weep: 0.95,
            opacity: 2.6,
            trunk: 0.018,
            leaf: [srgb(88, 106, 70), srgb(140, 152, 112)],
            bark: [srgb(110, 98, 76), srgb(134, 122, 84)],
            streaks: 0.60,
            rough: 0.8,
            ..beech
        }),
        Species::Alder => Form::Lobed(Lobed {
            radius: [0.22, 0.27],
            base: [0.08, 0.15],
            widest: [0.30, 0.34],
            profile: 0.80,
            lobes: 17.0,
            lobe: 0.115,
            flat: [0.80, 0.75],
            clumps: 8.0,
            fill: 1,
            twigs: 4,
            leaves: 5,
            outline: OVAL,
            leaf_len: 0.0235,
            leaf_width: 0.0185,
            opacity: 3.4,
            trunk: 0.016,
            leaf: [srgb(34, 60, 30), srgb(70, 98, 46)],
            bark: [srgb(76, 66, 58), srgb(90, 80, 68)],
            streaks: 0.50,
            rough: 0.6,
            ..beech
        }),
        Species::Poplar => Form::Lobed(Lobed {
            radius: [0.115, 0.135],
            base: [0.07, 0.12],
            widest: [0.42, 0.45],
            profile: 0.60,
            lobes: 20.0,
            lobe: 0.080,
            flat: [1.7, 1.75],
            clumps: 8.0,
            fill: 1,
            twigs: 3,
            leaves: 6,
            outline: RHOMB,
            leaf_len: 0.021,
            leaf_width: 0.018,
            weep: -0.5,
            opacity: 3.0,
            trunk: 0.018,
            leaf: [srgb(70, 94, 44), srgb(122, 140, 76)],
            bark: [srgb(118, 110, 96), srgb(138, 132, 114)],
            streaks: 0.60,
            rough: 0.5,
            ..beech
        }),
        Species::Beech => Form::Lobed(beech),
        Species::Maple => Form::Lobed(Lobed {
            radius: [0.30, 0.46],
            base: [0.16, 0.27],
            widest: [0.50, 0.55],
            profile: 0.50,
            lobes: 11.0,
            lobe: 0.165,
            flat: [0.75, 0.62],
            clumps: 15.0,
            fill: 1,
            twigs: 4,
            leaves: 4,
            outline: BROAD,
            clump: 0.42,
            leaf_len: 0.033,
            leaf_width: 0.0345,
            opacity: 3.2,
            trunk: 0.025,
            leaf: [srgb(78, 96, 30), srgb(138, 142, 54)],
            bark: [srgb(112, 98, 82), srgb(126, 112, 94)],
            streaks: 0.40,
            rough: 0.9,
            ..beech
        }),
        Species::Shrub => Form::Lobed(Lobed {
            radius: [0.50, 0.66],
            base: [0.02, 0.02],
            widest: [0.40, 0.42],
            profile: 0.50,
            lobes: 10.0,
            lobe: 0.27,
            flat: [0.95, 0.95],
            stems: 6,
            spread: 0.6,
            clumps: 9.0,
            fill: 1,
            twigs: 5,
            leaves: 5,
            outline: OVAL,
            leaf_len: 0.054,
            leaf_width: 0.034,
            opacity: 3.0,
            trunk: 0.015,
            leaf: [srgb(62, 82, 36), srgb(112, 124, 58)],
            bark: [srgb(104, 88, 70), srgb(118, 102, 80)],
            streaks: 0.30,
            rough: 0.8,
            ..beech
        }),
        Species::Oak => Form::Lobed(Lobed {
            radius: [0.38, 0.58],
            base: [0.12, 0.20],
            widest: [0.50, 0.44],
            profile: 0.42,
            lobes: 14.0,
            lobe: 0.160,
            flat: [0.72, 0.56],
            clumps: 11.0,
            twigs: 4,
            leaves: 5,
            outline: BROAD,
            clump: 0.44,
            leaf_len: 0.033,
            leaf_width: 0.0225,
            limb: 0.60,
            gnarl: 0.38,
            weep: 0.0,
            dead: 0.26,
            opacity: 3.4,
            trunk: 0.031,
            leaf: [srgb(54, 68, 32), srgb(108, 116, 56)],
            bark: [srgb(98, 88, 76), srgb(112, 102, 88)],
            streaks: 0.75,
            rough: 1.0,
            ..beech
        }),
        Species::Ash => Form::Lobed(Lobed {
            radius: [0.21, 0.31],
            base: [0.22, 0.42],
            widest: [0.45, 0.55],
            profile: 0.55,
            lobes: 19.0,
            lobe: 0.118,
            flat: [1.10, 1.05],
            clumps: 8.0,
            twigs: 3,
            leaves: 7,
            outline: LANCE,
            clump: 0.50,
            leaf_len: 0.033,
            leaf_width: 0.0135,
            pinnate: true,
            limb: 0.4,
            gnarl: 0.05,
            weep: 0.25,
            dead: 0.12,
            opacity: 2.2,
            trunk: 0.018,
            leaf: [srgb(70, 96, 52), srgb(124, 146, 84)],
            bark: [srgb(112, 106, 92), srgb(126, 120, 104)],
            streaks: 0.45,
            rough: 0.9,
            ..beech
        }),
        Species::Snag => Form::Snag,
    }
}
