//! Kamera des Spiels: Orbit um einen Blickpunkt auf dem Gelände mit den Ansichten F1–F3, dazu der
//! freie Flug und der gemerkte Blick (F4).
//!
//! F4 merkt den Blick, von anderswo führt es dorthin und dort wieder zurück. F2 und F3 suchen sich den
//! größten Fluss jedes Mal neu, und nach 500 Jahren ist das oft ein anderer. Der gemerkte Blick steht
//! fest im Raum: So liegt die Landschaft auf den Bildpunkt wieder da, und zu sehen ist, was der Fluss
//! getan hat. Nur wenn sich der Boden dort stark hebt oder senkt, geht der Blick mit.

use std::f32::consts::{PI, TAU};

use glam::{Mat4, Vec2, Vec3, Vec3Swizzles};
use renderer::Camera;
use renderer::orbit::{Ground, Orbit};
use scene::Scene;

/// Kleinster Abstand: Einzelne Bäume und Steine füllen das Bild. Bei flachem Blick hält `CLEARANCE` das Auge schon
/// etwas vorher fest.
const DIST_MIN: f32 = 2.5;
/// Darunter zählt das Rad im Verhältnis zum Abstand, s. [`way`]. So nah kommt man nur selbst, keine Ansicht.
const NEAR: f32 = 20.0;
/// Größter Abstand in Weltbreiten.
const DIST_MAX: f32 = 4.0;
const PITCH: std::ops::RangeInclusive<f32> = 0.15..=1.5;
/// So steil blickt der Flug höchstens, nach oben wie nach unten.
const UPRIGHT: f32 = 1.55;
const TURN: f32 = 0.005;
/// Schwenk je Sekunde relativ zum Abstand.
const PAN: f32 = 0.4;
const PRESET_SECONDS: f32 = 0.6;
/// Der Blickpunkt folgt der Geländehöhe (s), sonst springt das Bild an Kanten. Nur beim Schwenken, beim Zoomen
/// unter `NEAR` und so lange danach: Ändert sich die Welt unter ihm, steht die Kamera still.
const FOLLOW: f32 = 0.25;
const FOLLOW_ON: f32 = 1.0;
/// Luft zwischen Auge und Gelände oder Wasserspiegel, nach unten wie zur Seite: Der gezeichnete Fels steht an steilen
/// Wänden bis 0,8 neben der Sim-Höhe.
const CLEARANCE: f32 = 0.6;
/// Der Weg zu einer Ansicht, zum gemerkten Blick und zurück: So viel länger (s) dauert er über eine ganze Weltbreite
/// und mit einer halben Drehung, so hoch steigt er im Verhältnis zur Strecke mindestens, und so viel Luft bleibt
/// unterwegs.
const TRAVEL_SECONDS: f32 = 0.8;
const TURN_SECONDS: f32 = 0.7;
const TRAVEL_RISE: f32 = 0.15;
const TRAVEL_CLEARANCE: f32 = 2.0;
/// Bodenhöhe eines Blicks: das Mittel um seinen Punkt, so weit im Verhältnis zum Abstand. Erst was sie sich
/// mehr als `GROUND_SLACK` (ebenso) ändert, hebt oder senkt ihn: Ein Fluss, der sich eingräbt, verschöbe sonst
/// das ganze Bild.
const GROUND_REACH: f32 = 0.2;
const GROUND_SLACK: f32 = 0.05;
/// Näher am gemerkten Punkt als dieser Teil des Abstands ist man dort, F4 führt also zurück.
const THERE: f32 = 0.5;

/// Optik des Spiels.
pub const LENS: Camera =
    Camera { world_from_camera: Mat4::IDENTITY, fov_y: 55.0 / 180.0 * PI, near: 0.05, far: 1000.0 };

pub enum Preset {
    /// Ganze Insel, so groß, dass sie diesen Anteil des Bilds füllt.
    Land { fill: f32, pitch: f32 },
    /// Größter Fluss, so weit oberhalb der Mündung, mit Blick talaufwärts.
    River { dist: f32, pitch: f32, upstream: f32 },
}

/// F1 Diorama, F2 Tal, F3 Nah.
pub const NAMES: [&str; 3] = ["Diorama", "Tal", "Nah"];
pub const PRESETS: [Preset; 3] = [
    Preset::Land { fill: 0.85, pitch: 0.62 },
    Preset::River { dist: 30.0, pitch: 0.40, upstream: 12.0 },
    Preset::River { dist: 22.0, pitch: 0.52, upstream: 4.0 },
];

/// Gedrückte Richtungen, je −1…1. Ein halb gekippter Stick bewegt langsamer, zwei Tasten zugleich nicht schneller.
#[derive(Clone, Copy, Default)]
pub struct Drive {
    pub right: f32,
    pub forward: f32,
    /// Nur im Flug.
    pub up: f32,
    pub fast: bool,
}

#[derive(Clone, Copy)]
struct Fly {
    pos: Vec3,
    yaw: f32,
    pitch: f32,
}

impl Fly {
    fn camera(&self) -> Camera {
        let turn = Mat4::from_rotation_y(self.yaw) * Mat4::from_rotation_x(self.pitch);
        Camera { world_from_camera: Mat4::from_translation(self.pos) * turn, ..LENS }
    }

    fn of(camera: &Camera) -> Fly {
        let f = camera.forward();
        Fly { pos: camera.position(), yaw: (-f.x).atan2(-f.z), pitch: f.y.asin() }
    }
}

/// Die Kamera gleitet dorthin, wo Orbit oder Flug schon stehen: was ihr am Anfang dazu fehlt, wie weit
/// (0…1) und wie lange (s) sie unterwegs ist, und um wie viel sie auf halbem Weg höher steht.
struct Glide {
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    t: f32,
    seconds: f32,
    lift: f32,
    /// So tief steckte das Auge am Anfang im Boden, nach einem Flug durch den Berg.
    deep: f32,
}

impl Glide {
    /// So viel des Wegs fehlt noch, 1…0.
    fn rest(t: f32) -> f32 {
        0.5 + 0.5 * (t * PI).cos()
    }

    /// So hoch steht das Auge unterwegs hier mindestens. Auch der Flug, in dem sie ankommt, darf im Berg liegen.
    fn least(&self, to: Fly, ground: &Ground, xz: Vec2) -> f32 {
        let rest = Self::rest(self.t);
        lowest(ground, xz) - self.deep * rest - deep(to, ground) * (1.0 - rest)
    }

    /// Lage der Kamera, wenn sie bei `to` ankommt.
    fn at(&self, to: Fly) -> Fly {
        let rest = Self::rest(self.t);
        let up = Vec3::Y * self.lift * (self.t * PI).sin().powi(2);
        // Wer unterwegs dreht, kippte sonst über die Senkrechte.
        let pitch = (to.pitch + self.pitch * rest).clamp(-UPRIGHT, UPRIGHT);
        Fly { pos: to.pos + self.eye * rest + up, yaw: to.yaw + self.yaw * rest, pitch }
    }
}

#[derive(Clone, Copy)]
enum View {
    Orbit(Orbit),
    Fly(Fly),
}

/// Ein Blick, den man wiederfindet: die Kamera, der Punkt, den sie zeigt, wie weit er weg ist, die
/// Bodenhöhe dort, und wie tief ihr Auge im Boden steckt.
#[derive(Clone, Copy)]
struct Spot {
    view: View,
    at: Vec2,
    dist: f32,
    level: f32,
    deep: f32,
}

/// So hoch steht das Auge hier mindestens.
fn lowest(ground: &Ground, xz: Vec2) -> f32 {
    let around = (0..8).map(|k| xz + CLEARANCE * Vec2::from_angle(k as f32 * TAU / 8.0));
    around.fold(ground.top(xz), |y, p| y.max(ground.top(p))) + CLEARANCE
}

/// So viel fehlt diesem Auge zum Abstand vom Boden.
fn deep(eye: Fly, ground: &Ground) -> f32 {
    (lowest(ground, eye.pos.xz()) - eye.pos.y).max(0.0)
}

/// S. [`GROUND_REACH`].
fn level(ground: &Ground, at: Vec2, dist: f32) -> f32 {
    ground.mean(at, GROUND_REACH * dist)
}

struct Mark {
    /// Insel, zu der er gehört.
    seed: i64,
    year: f64,
    spot: Spot,
}

/// Hierher hat F4 geführt. Solange man dort ist, führt es zurück.
struct Led {
    seed: i64,
    from: Spot,
    to: Spot,
}

impl Led {
    fn there(&self, seed: i64, here: &Spot) -> bool {
        let mut apart = here.at.distance(self.to.at);
        // Wer sich im Flug umsieht, zeigt woandershin und ist noch da.
        if let (View::Fly(a), View::Fly(b)) = (here.view, self.to.view) {
            apart = apart.min(a.pos.distance(b.pos));
        }
        self.seed == seed && apart < THERE * self.to.dist
    }
}

/// Was F4 getan hat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Recall {
    /// Diesen Blick gemerkt.
    Set,
    /// Zum gemerkten Blick aus diesem Jahr.
    There(f64),
    /// Dort steht die Kamera schon.
    Here(f64),
    /// Zurück, woher man kam.
    Back,
}

pub struct GameCamera {
    pub orbit: Orbit,
    fly: Option<Fly>,
    /// Nach dem Flug auf den Orbit, zu einer Ansicht, zum gemerkten Blick und zurück.
    glide: Option<Glide>,
    mark: Option<Mark>,
    led: Option<Led>,
    /// Weg, den eine Grenze der letzten Raste des Mausrads geschluckt hat, s. `notch`.
    over: f32,
    /// So lange (s) folgt der Blickpunkt dem Gelände noch.
    follow: f32,
    world: f32,
}

impl GameCamera {
    pub fn new() -> GameCamera {
        let orbit = Orbit { target: Vec3::ZERO, dist: 135.0, yaw: 0.7, pitch: 0.85 };
        GameCamera { orbit, fly: None, glide: None, mark: None, led: None, over: 0.0, follow: 0.0, world: 112.0 }
    }

    /// Die Größe der Welt, bei jedem übernommenen Stand. `other`: Es ist eine andere als bisher.
    pub fn set_world(&mut self, size: f32, other: bool) {
        self.world = size;
        if other {
            self.over = 0.0;
        }
    }

    pub fn flying(&self) -> bool {
        self.fly.is_some()
    }

    /// So weit darf der Blickpunkt von der Mitte weg, je Achse.
    fn edge(&self) -> f32 {
        self.world * 0.5 * 0.92
    }

    /// Orbit ↔ freier Flug, ohne Sprung im Bild: Der Orbit greift den Punkt auf, auf
    /// den der Flug blickt, höchstens am Rand der Welt.
    pub fn toggle_fly(&mut self, ground: &Ground) {
        self.over = 0.0;
        let camera = self.camera(ground);
        self.glide = None;
        let pos = camera.position();
        match self.fly.take() {
            None => self.fly = Some(Fly::of(&camera)),
            Some(_) => {
                // Was zu sehen ist, nicht wohin sie gerade noch gleitet.
                let fly = Fly::of(&camera);
                self.orbit = self.landing(fly, ground);
                let to = self.raised(ground);
                let eye = pos - to.eye();
                self.glide = Some(Glide {
                    eye,
                    yaw: 0.0,
                    pitch: fly.pitch + to.pitch,
                    t: 0.0,
                    seconds: self.seconds(eye, 0.0),
                    lift: 0.0,
                    deep: deep(fly, ground),
                });
            }
        }
    }

    /// Der Orbit, der zeigt, was dieser Flug zeigt.
    fn landing(&self, fly: Fly, ground: &Ground) -> Orbit {
        let pos = fly.pos;
        let pitch = (-fly.pitch).clamp(*PITCH.start(), *PITCH.end());
        let look = Orbit { target: pos, dist: 0.0, yaw: fly.yaw, pitch }.camera(&LENS).forward();
        // Der Flug kennt keinen Boden, der Orbit steht immer darüber.
        let over = pos.with_y(pos.y.max(lowest(ground, pos.xz())));
        let edge = self.edge();
        let out = |p: f32, l: f32| (edge * l.signum() - p) / l;
        let dist = ground.trace_top(over, look, self.world * 2.0).unwrap_or(self.world * 0.5);
        let dist = dist.min(out(pos.x, look.x)).min(out(pos.z, look.z)).max(0.0);
        let seen = over + look * dist;
        let xz = Vec2::new(seen.x.clamp(-edge, edge), seen.z.clamp(-edge, edge));
        // Nie darunter: Um einen Punkt tief im Berg gedreht, liefe das Auge durch die Hänge.
        let target = Vec3::new(xz.x, seen.y.max(ground.top(xz)), xz.y);
        Orbit { target, dist: dist.max(DIST_MIN), yaw: fly.yaw, pitch }
    }

    /// Ist die Kamera zu einer Ansicht oder zum gemerkten Blick unterwegs? Ein Klick träfe irgendetwas auf dem Weg.
    pub fn travelling(&self) -> bool {
        self.glide.as_ref().is_some_and(|g| g.lift > 0.0)
    }

    /// Gibt es auf dieser Insel einen gemerkten Blick?
    pub fn marked(&self, seed: i64) -> bool {
        self.mark.as_ref().is_some_and(|m| m.seed == seed)
    }

    /// Merkt diesen Blick, statt des bisherigen.
    pub fn mark(&mut self, seed: i64, year: f64, ground: &Ground) {
        let spot = self.here(ground);
        self.mark = Some(Mark { seed, year, spot });
        // Wer den Blick, zu dem F4 geführt hat, nur nachstellt, findet von ihm noch zurück.
        self.led = self.led.take().filter(|l| l.there(seed, &spot)).map(|l| Led { to: spot, ..l });
    }

    /// F4: zurück, wenn es hierher geführt hat. Sonst zum gemerkten Blick, und ohne einen merkt es diesen.
    pub fn recall(&mut self, seed: i64, year: f64, ground: &Ground) -> Recall {
        let here = self.here(ground);
        if let Some(led) = self.led.take_if(|l| l.there(seed, &here)) {
            self.travel(led.from, ground);
            return Recall::Back;
        }
        let Some(mark) = self.mark.as_ref().filter(|m| m.seed == seed) else {
            self.mark(seed, year, ground);
            return Recall::Set;
        };
        let (spot, year) = (mark.spot, mark.year);
        // Unterwegs ist sie noch nicht dort, und wer nur zwischen Flug und Boden wechselte, will auch das zurück.
        let (stood, flew) = (self.glide.is_none(), self.flying());
        self.travel(spot, ground);
        if stood && self.glide.is_none() && flew == self.flying() {
            return Recall::Here(year);
        }
        self.led = Some(Led { seed, from: here, to: self.here(ground) });
        Recall::There(year)
    }

    /// Der Blick, auf dem die Kamera steht oder ankommt.
    fn here(&self, ground: &Ground) -> Spot {
        let (view, at, dist, deep) = match self.fly {
            Some(f) => {
                let look = f.camera().forward();
                let dist = ground.trace(f.pos, look, self.world * 2.0);
                let at = f.pos + look * dist.unwrap_or(0.0);
                // Dicht am Boden, erst recht darin, wäre man sonst nirgends mehr „dort“.
                (View::Fly(f), at.xz(), dist.map_or(NEAR, |d| d.max(DIST_MIN)), deep(f, ground))
            }
            None => {
                let o = self.orbit;
                (View::Orbit(o), o.target.xz(), o.dist, 0.0)
            }
        };
        Spot { view, at, dist, level: level(ground, at, dist), deep }
    }

    /// Dauer eines Wegs um `eye` mit dieser Drehung.
    fn seconds(&self, eye: Vec3, yaw: f32) -> f32 {
        PRESET_SECONDS + TRAVEL_SECONDS * (eye.length() / self.world).min(1.0) + TURN_SECONDS * yaw.abs() / PI
    }

    /// Gleitet zu diesem Blick, von dort, wo die Kamera gerade ist.
    fn travel(&mut self, spot: Spot, ground: &Ground) {
        let from = Fly::of(&self.camera(ground));
        let (change, slack) = (level(ground, spot.at, spot.dist) - spot.level, GROUND_SLACK * spot.dist);
        let rise = Vec3::Y * (change - change.clamp(-slack, slack));
        (self.glide, self.over, self.follow) = (None, 0.0, 0.0);
        match spot.view {
            View::Orbit(o) => (self.orbit, self.fly) = (Orbit { target: o.target + rise, ..o }, None),
            View::Fly(f) => {
                // Unter ihm kann ein Berg gewachsen sein, während der Boden, den er zeigt, blieb.
                let pos = f.pos + rise;
                let least = lowest(ground, pos.xz()) - spot.deep;
                self.fly = Some(Fly { pos: pos.with_y(pos.y.max(least)), ..f });
            }
        }
        let to = self.rest(ground);
        let eye = from.pos - to.pos;
        // Über den kürzeren Bogen.
        let yaw = (from.yaw - to.yaw + PI).rem_euclid(TAU) - PI;
        let pitch = from.pitch - to.pitch;
        // Eine Fahrt ohne Weg hielte nur das Formen auf.
        if eye.length() < 1e-3 && yaw.abs().max(pitch.abs()) < 1e-3 {
            return;
        }
        let mut glide =
            Glide { eye, yaw, pitch, t: 0.0, seconds: self.seconds(eye, yaw), lift: 0.0, deep: deep(from, ground) };
        // So hoch, dass sie über alles hinwegkommt, was dazwischen liegt. Gröber abgetastet fehlte die Spitze
        // eines Grats. Die Luft wächst unterwegs erst: Gleich am Anfang ganz verlangt, schösse sie aus einem
        // tiefen Blick 60 hoch.
        let mut lift = TRAVEL_RISE * eye.xz().length();
        for k in 12..=244 {
            glide.t = k as f32 / 256.0;
            let (p, up) = (glide.at(to).pos, (glide.t * PI).sin().powi(2));
            let least = glide.least(to, ground, p.xz()) + (TRAVEL_CLEARANCE - CLEARANCE) * up;
            lift = lift.max((least - p.y) / up);
        }
        (glide.t, glide.lift) = (0.0, lift.clamp(1e-3, self.world));
        self.glide = Some(glide);
    }

    /// Ziehen mit der rechten Maustaste (Pixel).
    pub fn turn(&mut self, d: Vec2) {
        match &mut self.fly {
            Some(f) => {
                f.yaw -= d.x * TURN;
                f.pitch = (f.pitch - d.y * TURN).clamp(-UPRIGHT, UPRIGHT);
            }
            None => {
                self.over = 0.0;
                self.orbit.yaw -= d.x * TURN;
                self.orbit.pitch = (self.orbit.pitch + d.y * TURN).clamp(*PITCH.start(), *PITCH.end());
            }
        }
    }

    /// Abstand ändern: `add` Einheiten am Rad, dann mal `times`.
    pub fn zoom(&mut self, add: f32, times: f32) {
        self.over = 0.0;
        self.orbit.dist = (dist_at(way(self.orbit.dist) + add) * times).clamp(DIST_MIN, self.world * DIST_MAX);
        // Nach einem Zeitraffer läge der Boden sonst weit über oder unter dem Blickpunkt, und man zoomte an ihm vorbei.
        if self.orbit.dist < NEAR && self.glide.is_none() && self.fly.is_none() {
            self.follow = FOLLOW_ON;
        }
    }

    /// Eine Raste des Mausrads. Was eine Grenze davon schluckt, zählt zurück zuerst: Eine Raste hin und eine
    /// zurück zeigt auch dort denselben Ausschnitt. Nur dafür, bis zum nächsten Drehen oder Schwenken: Wischen
    /// und Pinch kommen in vielen kleinen Schritten und müssen zurück sofort wirken.
    pub fn notch(&mut self, add: f32) {
        let want = way(self.orbit.dist) + self.over + add;
        self.zoom(self.over + add, 1.0);
        self.over = (want - way(self.orbit.dist)).clamp(-add.abs(), add.abs());
    }

    pub fn step(&mut self, d: Drive, ground: &Ground, dt: f32) {
        if let Some(g) = &mut self.glide {
            g.t += dt / g.seconds;
        }
        self.glide.take_if(|g| g.t >= 1.0);
        if let Some(f) = &mut self.fly {
            let m = f.camera().world_from_camera;
            let v = m.x_axis.truncate() * d.right - m.z_axis.truncate() * d.forward + Vec3::Y * d.up;
            let most = Vec3::new(d.right, d.forward, d.up).length().min(1.0);
            f.pos += v.normalize_or_zero() * most * self.world / 15.0 * if d.fast { 4.0 } else { 1.0 } * dt;
            return;
        }
        let edge = self.edge();
        let o = &mut self.orbit;
        let (s, c) = o.yaw.sin_cos();
        let v = (Vec2::new(c, -s) * d.right + Vec2::new(-s, -c) * d.forward).clamp_length_max(1.0);
        let xz = o.target.with_y(0.0) + Vec3::new(v.x, 0.0, v.y) * o.dist * PAN * dt;
        let xz = Vec2::new(xz.x.clamp(-edge, edge), xz.z.clamp(-edge, edge));
        if v != Vec2::ZERO {
            (self.follow, self.over) = (FOLLOW_ON, 0.0);
        } else {
            self.follow -= dt;
        }
        let near = if self.follow > 0.0 { 1.0 - (-dt / FOLLOW).exp() } else { 0.0 };
        // Nach einem Flug hoch über dem Meer liegt er weit in der Luft und fiele sonst in wenigen Bildern herab.
        let most = self.world * dt;
        let y = o.target.y + ((ground.top(xz) - o.target.y) * near).clamp(-most, most);
        o.target = Vec3::new(xz.x, y, xz.y);
    }

    /// Kamera des Bilds.
    pub fn camera(&self, ground: &Ground) -> Camera {
        let to = self.rest(ground);
        match (&self.glide, self.fly) {
            (Some(g), _) => {
                let mut now = g.at(to);
                now.pos.y = now.pos.y.max(g.least(to, ground, now.pos.xz()));
                now.camera()
            }
            (None, Some(f)) => f.camera(),
            (None, None) => self.raised(ground).camera(&LENS),
        }
    }

    /// Wo die Kamera steht, wenn sie angekommen ist.
    fn rest(&self, ground: &Ground) -> Fly {
        self.fly.unwrap_or_else(|| {
            let o = self.raised(ground);
            Fly { pos: o.eye(), yaw: o.yaw, pitch: -o.pitch }
        })
    }

    /// Der Orbit, das Auge senkrecht so weit gehoben, dass es über dem Gelände steht. Wer stattdessen die
    /// nächste freie Neigung sucht, springt, sobald sich beim Drehen ein Hang vor sie schiebt.
    fn raised(&self, ground: &Ground) -> Orbit {
        let o = self.orbit;
        let eye = o.eye();
        let least = lowest(ground, eye.xz());
        if eye.y >= least {
            return o;
        }
        let back = eye.with_y(least) - o.target;
        Orbit { dist: back.length(), pitch: back.y.atan2(back.x.hypot(back.z)), ..o }
    }

    /// Ansicht F1–F3 für die gezeigte Welt anfahren, `jump` = ohne Fahrt.
    pub fn preset(
        &mut self,
        preset: &Preset,
        scene: &Scene,
        ground: &Ground,
        aspect: f32,
        jump: bool,
    ) -> anyhow::Result<()> {
        // Aus dem Flug fährt sie von dort los, wo er endet.
        if self.fly.is_some() {
            self.toggle_fly(ground);
        }
        self.over = 0.0;
        // Damit verlässt man den Ort, an den F4 führte, auch wenn die Ansicht auf denselben Punkt zeigt.
        self.led = None;
        let from = self.orbit;
        let mut to = match *preset {
            Preset::Land { fill, pitch } => frame_land(scene, ground, from, fill, pitch, aspect)?,
            Preset::River { dist, pitch, upstream } => river_view(scene, ground, from, dist, pitch, upstream)?,
        };
        to.dist = to.dist.clamp(NEAR, self.world * DIST_MAX);
        if jump {
            (self.orbit, self.glide) = (to, None);
        } else {
            let at = to.target.xz();
            self.travel(
                Spot { view: View::Orbit(to), at, dist: to.dist, level: level(ground, at, to.dist), deep: 0.0 },
                ground,
            );
        }
        Ok(())
    }
}

/// Weg am Rad bis zu diesem Abstand. Unter `NEAR` schrumpft er im Verhältnis zum Abstand, sonst
/// ginge es dort mit einem Schritt bis an den Boden.
fn way(dist: f32) -> f32 {
    if dist < NEAR { NEAR * (1.0 + (dist / NEAR).ln()) } else { dist }
}

/// Umkehrung von [`way`].
fn dist_at(way: f32) -> f32 {
    if way < NEAR { NEAR * (way / NEAR - 1.0).exp() } else { way }
}

/// `Main.frame_land`: Kamera mit Gier und Neigung, die die Landzellen mittig zeigt und
/// in der knapperen Bildrichtung bis `fill` füllt. Herleitung dort. Ohne Land bleibt
/// der Blick stehen.
fn frame_land(scene: &Scene, ground: &Ground, now: Orbit, fill: f32, pitch: f32, aspect: f32) -> anyhow::Result<Orbit> {
    let w = &scene.manifest.world;
    let h = scene.buffer("heights")?.f32s()?;
    let axes = Orbit { target: Vec3::ZERO, dist: 0.0, yaw: now.yaw, pitch }.camera(&LENS).world_from_camera;
    let [right, up, back] = [axes.x_axis, axes.y_axis, axes.z_axis].map(|a| a.truncate());
    let stride = (w.n / 180).max(1);
    let (mut vertical, mut horizontal) = (Vec::new(), Vec::new());
    let (mut lo, mut hi, mut y_sum) = (Vec3::INFINITY, Vec3::NEG_INFINITY, 0.0);
    for j in (0..w.n).step_by(stride) {
        for i in (0..w.n).step_by(stride) {
            let y = h[j * w.n + i];
            if y <= w.sea_level {
                continue;
            }
            let p = Vec3::new(
                w.grid_origin[0] + i as f32 * w.cell,
                y * w.height_scale,
                w.grid_origin[1] + j as f32 * w.cell,
            );
            vertical.push(Vec2::new(p.dot(up), p.dot(back)));
            horizontal.push(Vec2::new(p.dot(right), p.dot(back)));
            (lo, hi, y_sum) = (lo.min(p), hi.max(p), y_sum + p.y);
        }
    }
    if vertical.is_empty() {
        return Ok(Orbit { pitch, ..now });
    }
    let kv = (LENS.fov_y * 0.5).tan() * fill;
    let kh = kv * aspect;
    let (mut v, mut r) = (edge_fit(&vertical, kv), edge_fit(&horizontal, kh));
    let depth = v.y.max(r.y);
    if v.y < depth {
        v = edge_fit_at(&vertical, depth, kv);
    } else {
        r = edge_fit_at(&horizontal, depth, kh);
    }
    let eye = up * v.x + right * r.x + back * depth;
    let mid = Vec3::new((lo.x + hi.x) * 0.5, y_sum / vertical.len() as f32, (lo.z + hi.z) * 0.5);
    // Drehpunkt auf die Fläche in der Bildmitte legen, Auge und Rahmen bleiben.
    let dist = ground.trace(eye, -back, w.world_size * 6.0).unwrap_or((eye - mid).dot(back));
    Ok(Orbit { target: eye - back * dist, dist, yaw: now.yaw, pitch })
}

/// (Versatz, Tiefe) des Auges, bei dem beide Bildkanten mit Steigung `k` knapp sitzen.
fn edge_fit(points: &[Vec2], k: f32) -> Vec2 {
    let far = |sign: f32| points.iter().map(|q| sign * q.x + k * q.y).fold(f32::MIN, f32::max);
    let (a, b) = (far(1.0), far(-1.0));
    Vec2::new((a - b) * 0.5, (a + b) / (2.0 * k))
}

/// Dasselbe mit vorgegebener Tiefe: Bisektion über die Steigung.
fn edge_fit_at(points: &[Vec2], depth: f32, k_max: f32) -> Vec2 {
    let (mut lo, mut hi) = (0.0, k_max);
    for _ in 0..24 {
        let k = (lo + hi) * 0.5;
        if edge_fit(points, k).y > depth { lo = k } else { hi = k }
    }
    Vec2::new(edge_fit(points, hi).x, depth)
}

/// `Main.river_view` samt `_clear_pitch`: vom größten Einzugsgebiet zur Mündung, dann
/// `upstream` Einheiten den größten Zuflüssen nach. Ohne Lauf bleibt der Blickpunkt.
fn river_view(
    scene: &Scene,
    ground: &Ground,
    now: Orbit,
    dist: f32,
    pitch: f32,
    upstream: f32,
) -> anyhow::Result<Orbit> {
    let w = &scene.manifest.world;
    let n = w.n;
    let h = scene.buffer("heights")?.f32s()?;
    let area = scene.buffer("sim_area")?.f32s()?;
    let receiver: Vec<i32> = bytemuck::pod_collect_to_vec(&scene.buffer("sim_receiver")?.bytes);
    let land = |k: usize| h[k] > w.sea_level;
    let at = |k: usize| Vec2::from(w.grid_origin) + Vec2::new((k % n) as f32, (k / n) as f32) * w.cell;
    let mut o = Orbit { dist, pitch, ..now };
    let largest = (0..h.len()).filter(|&k| land(k)).max_by(|&a, &b| area[a].total_cmp(&area[b]));
    if let Some(mut mouth) = largest.filter(|&k| area[k] > 0.0) {
        for _ in 0..h.len() {
            match usize::try_from(receiver[mouth]) {
                Ok(r) if r < h.len() && r != mouth && land(r) => mouth = r,
                _ => break,
            }
        }
        let (mut cell, mut walked) = (mouth, 0.0);
        while walked < upstream {
            let (i, j) = (cell % n, cell / n);
            let around = (j.saturating_sub(1)..=(j + 1).min(n - 1))
                .flat_map(|j| (i.saturating_sub(1)..=(i + 1).min(n - 1)).map(move |i| j * n + i));
            let feeds = around.filter(|&k| k != cell && receiver[k] == cell as i32 && land(k));
            let Some(next) = feeds.max_by(|&a, &b| area[a].total_cmp(&area[b])) else { break };
            walked += at(cell).distance(at(next));
            cell = next;
        }
        let target = at(cell);
        let mut seaward = at(mouth) - target;
        if seaward.length() < w.cell {
            seaward = at(mouth);
        }
        o.target = Vec3::new(target.x, 0.0, target.y);
        o.yaw = seaward.x.atan2(seaward.y);
    }
    o.target.y = ground.at(Vec2::new(o.target.x, o.target.z));
    while o.pitch < 1.3 && blocked(ground, &o) {
        o.pitch += 0.05;
    }
    Ok(o)
}

/// Verdeckt Gelände die Sicht vom Ziel zum Auge? Die nahe Umgebung des Ziels zählt
/// nicht, am Auge ist 1 Einheit Luft nötig.
fn blocked(ground: &Ground, o: &Orbit) -> bool {
    (6..25).any(|s| {
        let t = s as f32 / 24.0;
        let p = o.target.lerp(o.eye(), t);
        p.y < ground.at(Vec2::new(p.x, p.z)) + t
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth(name: &str) -> (Scene, Ground) {
        let dir = std::env::temp_dir().join(format!("riversim-kamera-{name}-{}", std::process::id()));
        scene::synth::write(&dir, 128).unwrap();
        let s = Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let g = Ground::new(&s).unwrap();
        (s, g)
    }

    /// Ein halb gekippter Stick bewegt halb so schnell. Zwei Tasten zugleich sind nicht schneller als eine.
    #[test]
    fn a_half_tilted_stick_moves_at_half_speed() {
        let (s, g) = synth("stick");
        for flying in [false, true] {
            let far = |right, forward| {
                let mut cam = GameCamera::new();
                cam.preset(&PRESETS[0], &s, &g, 1.6, true).unwrap();
                if flying {
                    cam.toggle_fly(&g);
                }
                let place = |c: &GameCamera| if flying { c.camera(&g).position() } else { c.orbit.target.with_y(0.0) };
                let from = place(&cam);
                cam.step(Drive { right, forward, ..Drive::default() }, &g, 0.05);
                place(&cam).distance(from)
            };
            let (whole, half, both) = (far(0.0, 1.0), far(0.0, 0.5), far(1.0, 1.0));
            assert!(whole > 0.1, "fliegt {flying}: {whole}");
            assert!((half / whole - 0.5).abs() < 0.01 && (both / whole - 1.0).abs() < 0.01, "{whole} {half} {both}");
        }
    }

    /// F1: alles Land liegt im Bild, in einer Richtung genau bis 85 %.
    #[test]
    fn diorama_frames_the_land() {
        let (s, g) = synth("land");
        let mut cam = GameCamera::new();
        cam.preset(&PRESETS[0], &s, &g, 1.6, true).unwrap();
        let c = cam.orbit.camera(&LENS);
        let w = &s.manifest.world;
        let h = s.buffer("heights").unwrap().f32s().unwrap();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for k in (0..h.len()).filter(|&k| h[k] > w.sea_level) {
            let p = Vec3::new(
                w.grid_origin[0] + (k % w.n) as f32 * w.cell,
                h[k] * w.height_scale,
                w.grid_origin[1] + (k / w.n) as f32 * w.cell,
            );
            let (px, py, _) = c.project(p, [1600, 1000]).unwrap();
            x = x.max((px / 800.0 - 1.0).abs());
            y = y.max((py / 500.0 - 1.0).abs());
        }
        assert!((x.max(y) - 0.85).abs() < 0.01, "{x} {y}");
    }

    #[test]
    fn pan_follows_the_view_and_the_ground() {
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::ZERO, dist: 50.0, yaw: 0.0, pitch: 0.6 };
        let g = Ground::flat(3.0);
        for _ in 0..60 {
            cam.step(Drive { forward: 1.0, ..Default::default() }, &g, 1.0 / 60.0);
        }
        // Gier 0 blickt nach −Z; 0,4 × Abstand je Sekunde.
        assert!((cam.orbit.target - Vec3::new(0.0, 3.0, -20.0)).length() < 0.1, "{}", cam.orbit.target);
    }

    /// Im Zeitraffer hebt und senkt sich das Land unter dem Blickpunkt: Das Bild steht.
    #[test]
    fn the_changing_world_does_not_move_the_camera() {
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::ZERO, dist: 50.0, yaw: 0.0, pitch: 0.6 };
        let (still, dt) = (Drive::default(), 1.0 / 60.0);
        cam.step(Drive { forward: 1.0, ..still }, &Ground::flat(3.0), dt);
        for _ in 0..90 {
            cam.step(still, &Ground::flat(3.0), dt);
        }
        // Nach dem Loslassen kommt der Blickpunkt noch am Boden an, dann steht er.
        assert!((cam.orbit.target.y - 3.0).abs() < 0.1, "{}", cam.orbit.target);
        let before = cam.camera(&Ground::flat(3.0)).world_from_camera;
        for k in 0..120 {
            let g = Ground::flat(3.0 + 0.02 * k as f32);
            cam.step(still, &g, dt);
            assert_eq!(cam.camera(&g).world_from_camera, before);
        }
    }

    /// Hebt sich das Land bis ans Auge, weicht die Kamera stetig aus, nicht in Rucken.
    #[test]
    fn the_eye_rises_smoothly_with_the_ground() {
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::ZERO, dist: 20.0, yaw: 0.0, pitch: 0.3 };
        let height = |k: usize| cam.camera(&Ground::flat(5.0 + 0.005 * k as f32)).position().y;
        for k in 0..400 {
            let step = height(k + 1) - height(k);
            assert!((-1e-3..0.01).contains(&step), "{k}: {step}");
        }
    }

    #[test]
    fn flying_and_back_keeps_the_view() {
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::new(5.0, 1.0, 2.0), dist: 40.0, yaw: 0.9, pitch: 0.6 };
        let g = Ground::flat(1.0);
        let before = cam.camera(&g).world_from_camera;
        cam.toggle_fly(&g);
        assert!(cam.flying() && cam.camera(&g).world_from_camera.abs_diff_eq(before, 1e-4));
        cam.toggle_fly(&g);
        assert!(!cam.flying() && cam.camera(&g).world_from_camera.abs_diff_eq(before, 1e-2));
    }

    /// Flüge kreuz und quer über die Insel, durch sie hindurch und aufs Meer hinaus.
    fn flights(s: &Scene, g: &Ground, mut land: impl FnMut(GameCamera)) {
        for k in 0..180 {
            let r = |m: u32| (k * 7919 + 13) % m;
            let mut cam = GameCamera::new();
            cam.set_world(s.manifest.world.world_size, false);
            cam.preset(&PRESETS[r(3) as usize], s, g, 1.6, true).unwrap();
            cam.toggle_fly(g);
            cam.turn(Vec2::new(r(1257) as f32, r(401) as f32 - 200.0));
            for _ in 0..60 * (1 + r(6)) {
                cam.step(Drive { forward: 1.0, fast: r(5) == 0, ..Default::default() }, g, 1.0 / 60.0);
            }
            land(cam);
        }
    }

    /// Weg und Drehung (Grad) zwischen zwei Bildern.
    fn moved(a: &Camera, b: &Camera) -> [f32; 2] {
        [a.position().distance(b.position()), a.forward().angle_between(b.forward()).to_degrees()]
    }

    /// Wer den Flug beendet, sieht weiter dasselbe Bild. Muss der Orbit woanders stehen (Blick
    /// zum Himmel, Ziel außerhalb der Welt, Auge im Berg), gleitet die Kamera dorthin, auch wenn
    /// man dabei schon dreht oder zoomt.
    #[test]
    fn leaving_flight_glides_into_the_orbit() {
        let (s, g) = synth("flugende");
        let air = |c: &Camera| c.position().y - g.at(Vec2::new(c.position().x, c.position().z));
        flights(&s, &g, |mut cam| {
            let start = cam.camera(&g);
            cam.toggle_fly(&g);
            let mut path = vec![start];
            for k in 0..90 {
                if k == 10 {
                    cam.turn(Vec2::ZERO);
                    cam.zoom(0.0, 1.0);
                }
                cam.step(Drive::default(), &g, 1.0 / 60.0);
                path.push(cam.camera(&g));
            }
            let end = path.last().unwrap();
            // Sinus über mindestens 36 Bilder: je Bild höchstens 4,4 % des Wegs.
            let whole = moved(&start, end);
            for w in path.windows(2) {
                let step = moved(&w[0], &w[1]);
                assert!((0..2).all(|k| step[k] < 0.05 * whole[k] + 0.05), "{step:?} von {whole:?}");
                assert!(air(&start) < CLEARANCE || air(&w[1]) > 0.0, "durch den Boden");
            }
            assert!(air(end) > 0.9 * CLEARANCE, "Auge im Boden");
            assert!(cam.orbit.target.xz().abs().max_element() <= cam.edge());
        });
    }

    /// Nach dem Flug, auch durch einen Berg, dreht sich das Bild um einen Punkt auf dem Boden, so
    /// schnell wie die Maus, und das Rad ändert den Abstand ohne Ruck.
    #[test]
    fn turning_after_a_flight_follows_the_mouse() {
        let (s, g) = synth("nachflug");
        let air = |p: Vec3| p.y - g.at(Vec2::new(p.x, p.z));
        flights(&s, &g, |mut cam| {
            cam.toggle_fly(&g);
            (0..90).for_each(|_| cam.step(Drive::default(), &g, 1.0 / 60.0));
            assert!(air(cam.orbit.target) > -0.1, "Ziel {} unter dem Boden", -air(cam.orbit.target));
            let drag = Vec2::new(6.0, 1.8);
            for k in 0..80 {
                let before = cam.camera(&g);
                cam.turn(drag);
                cam.step(Drive::default(), &g, 1.0 / 60.0);
                let (after, way) = (cam.camera(&g), drag.length() * TURN.to_degrees());
                let step = moved(&before, &after)[1];
                assert!(step < way + 5.0, "Bild {k}: {step:.1}° bei {way:.1}° mit der Maus");
                assert!(air(after.position()) > 0.9 * CLEARANCE, "Auge im Boden");
            }
            let before = cam.orbit.dist;
            cam.zoom(0.0, 1.1);
            assert!((cam.orbit.dist / before - 1.1).abs() < 1e-3, "von {before} auf {}", cam.orbit.dist);
            cam.zoom(0.0, 1.0 / 1.1);
            assert!((cam.orbit.dist / before - 1.0).abs() < 1e-3, "zurück auf {} statt {before}", cam.orbit.dist);
            cam.zoom(0.0, 1e-3);
            assert_eq!(cam.orbit.dist, DIST_MIN);
        });
    }

    /// Eine Raste hin und eine zurück zeigt denselben Ausschnitt, auch an den Grenzen und wenn dazwischen
    /// Zeit vergeht.
    #[test]
    fn a_notch_there_and_back_keeps_the_view() {
        let (_, g) = synth("raste");
        for k in 0..900 {
            let dist = DIST_MIN + 0.5 * k as f32;
            for add in [-8.0, 8.0, -24.0, 24.0, -0.8] {
                let mut cam = GameCamera::new();
                cam.orbit.dist = dist.min(cam.world * DIST_MAX);
                let from = cam.orbit.dist;
                cam.notch(add);
                cam.step(Drive::default(), &g, 1.0 / 60.0);
                cam.set_world(cam.world, false);
                cam.notch(-add);
                assert!((cam.orbit.dist / from - 1.0).abs() < 1e-4, "{from} um {add}: zurück auf {}", cam.orbit.dist);
            }
        }
    }

    /// An jeder Grenze: Wer das Rad weiterdreht, dreht zurück nur eine Raste leer, und auch die nicht, wenn er
    /// dazwischen etwas anderes tut. Wischen, Tasten und Pinch wirken immer sofort.
    #[test]
    fn a_limit_swallows_one_notch_at_most() {
        let (s, g) = synth("grenze");
        let far = GameCamera::new().world * DIST_MAX;
        for (limit, out) in [(DIST_MIN, 1.0), (far, -1.0)] {
            // So weit führt `back` von der Grenze weg, nachdem `push` lange dagegen lief.
            let gone = |push: &dyn Fn(&mut GameCamera), back: &dyn Fn(&mut GameCamera)| {
                let mut cam = GameCamera::new();
                cam.orbit.dist = limit;
                (0..100).for_each(|_| push(&mut cam));
                assert_eq!(cam.orbit.dist, limit);
                back(&mut cam);
                (way(cam.orbit.dist) - way(limit)) * out
            };
            let is = |what: &str, gone: f32, want: f32| {
                assert!((gone - want).abs() < 1e-3 * want.max(1.0), "{what} bei {limit}: {gone} statt {want}");
            };
            let notch = |cam: &mut GameCamera| cam.notch(-8.0 * out);
            let after = |between: &dyn Fn(&mut GameCamera)| {
                gone(&notch, &|cam| {
                    between(cam);
                    cam.notch(8.0 * out);
                })
            };
            is("eine Raste", after(&|_| {}), 0.0);
            is("zwei Rasten", after(&|cam| cam.notch(8.0 * out)), 8.0);
            is("Wischen dazwischen", after(&|cam| cam.zoom(0.18 * out, 1.0)), 8.18);
            is("Drehen", after(&|cam| cam.turn(Vec2::X)), 8.0);
            is("Schwenken", after(&|cam| cam.step(Drive { right: 1.0, ..Drive::default() }, &g, 0.01)), 8.0);
            is("andere Welt", after(&|cam| cam.set_world(cam.world, true)), 8.0);
            // Beide setzen auch den Abstand. Hier zählt nur, dass sie die Raste vergessen.
            let kept = |cam: &mut GameCamera| cam.orbit.dist = limit;
            is("F3", after(&|cam| (cam.preset(&PRESETS[2], &s, &g, 1.6, true).unwrap(), kept(cam)).1), 8.0);
            is("Flug", after(&|cam| (cam.toggle_fly(&g), cam.toggle_fly(&g), kept(cam)).2), 8.0);

            for (what, step) in [("Wischen", 0.18), ("Taste", 12.0)] {
                is(what, gone(&|cam| cam.zoom(-step * out, 1.0), &|cam| cam.zoom(step * out, 1.0)), step);
                is(what, gone(&notch, &|cam| cam.zoom(step * out, 1.0)), step);
            }
            let (closer, wider) = if out > 0.0 { (0.97, 1.03) } else { (1.03, 0.97) };
            let want = (way(limit * wider) - way(limit)) * out;
            is("Pinch", gone(&|cam| cam.zoom(0.0, closer), &|cam| cam.zoom(0.0, wider)), want);
        }
    }

    /// Über einem tiefen See bleibt das Auge auch ganz nah über dem Spiegel, von unten zerfällt das Bild. Und wer
    /// heranzoomt, landet an der Oberfläche, auch wenn der Blickpunkt noch auf der Höhe von früher steht.
    #[test]
    fn close_up_the_eye_stays_above_a_lake() {
        let (mut s, _) = synth("see");
        let w = s.manifest.world.clone();
        let middle = Vec2::from(w.grid_origin) + Vec2::splat(64.0 * w.cell);
        // Becken, 4 tief und 12 Zellen im Halbmesser, der Spiegel steht 10 über null.
        let out = |k: usize| Vec2::new((k % w.n) as f32 - 64.0, (k / w.n) as f32 - 64.0).length() / 12.0;
        let bed = |k: usize| if out(k) < 1.0 { 6.0 } else { 10.5 } / w.height_scale;
        let level = |k: usize| bed(k).max(if out(k) < 1.0 { 10.0 } else { 0.0 } / w.height_scale);
        for (name, v) in [("heights", &bed as &dyn Fn(usize) -> f32), ("filled", &level)] {
            let v: Vec<f32> = (0..w.n * w.n).map(v).collect();
            s.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&v).to_vec();
        }
        let g = Ground::new(&s).unwrap();
        assert!((g.at(middle) - 6.0).abs() < 1e-3 && (g.top(middle) - 10.0).abs() < 1e-3);
        for stale in [-5.0, 0.0, 15.0] {
            let mut cam = GameCamera::new();
            cam.orbit =
                Orbit { target: Vec3::new(middle.x, 10.0 + stale, middle.y), dist: 30.0, yaw: 0.0, pitch: 0.15 };
            (0..8).for_each(|_| cam.notch(-8.0));
            (0..90).for_each(|_| cam.step(Drive::default(), &g, 1.0 / 60.0));
            assert!((cam.orbit.target.y - 10.0).abs() < 0.3, "Blickpunkt auf {}", cam.orbit.target.y);
            // Kurz in den Flug und zurück ändert nichts.
            cam.turn(Vec2::new(0.0, 100.0));
            let dist = cam.orbit.dist;
            cam.toggle_fly(&g);
            cam.toggle_fly(&g);
            (0..90).for_each(|_| cam.step(Drive::default(), &g, 1.0 / 60.0));
            assert!(cam.orbit.dist < dist + 1.0, "von {dist} auf {}", cam.orbit.dist);
            for k in 0..60 {
                cam.turn(Vec2::new(25.0, if k < 30 { 8.0 } else { -8.0 }));
                let eye = cam.camera(&g).position().y;
                assert!(eye > 10.0 + 0.9 * CLEARANCE, "Auge auf {eye}");
            }
        }
    }

    /// Steigt ein See von einem Weltstand zum nächsten, gleitet sein Spiegel dorthin. Der Pinsel hebt den Grund, nicht
    /// den Spiegel.
    #[test]
    fn the_level_of_a_lake_glides_to_the_next_state() {
        let (mut s, _) = synth("spiegel");
        let (n, scale) = (s.manifest.world.n, s.manifest.world.height_scale);
        let mut ground = |bed: f32, level: f32| {
            for (name, y) in [("heights", bed), ("filled", level)] {
                let v = vec![y / scale; n * n];
                s.buffers.get_mut(name).unwrap().bytes = bytemuck::cast_slice(&v).to_vec();
            }
            Ground::new(&s).unwrap()
        };
        let (old, mut g) = (ground(6.0, 10.0), ground(6.0, 12.0));
        g.succeed(old);
        for (settle, want) in [(0.0, 10.0), (0.5, 11.0), (1.0, 12.0)] {
            g.settle = settle;
            assert!((g.top(Vec2::ZERO) - want).abs() < 1e-3, "{settle}: {}", g.top(Vec2::ZERO));
        }
        g.set_heights(&vec![9.0; n * n], 1.0);
        assert!((g.top(Vec2::ZERO) - 12.0).abs() < 1e-3);
        g.set_heights(&vec![13.0; n * n], 1.0);
        assert!((g.top(Vec2::ZERO) - 13.0).abs() < 1e-3);
        g.set_level(&vec![15.0; n * n], &vec![13.0; n * n], 1.0);
        assert!((g.top(Vec2::ZERO) - 15.0).abs() < 1e-3);
    }

    /// Schiebt sich beim Drehen ein Berg unter das Auge, steigt es darüber, und zwar stetig.
    #[test]
    fn the_eye_climbs_a_mountain_without_a_jump() {
        let (_, mut g) = synth("bergdrehen");
        // Kegel, 24 hoch, 10 im Halbmesser, 20 östlich der Mitte.
        let at = |k: usize| k as f32 * 100.0 / 127.0 - 50.0;
        let cone = |x: f32, z: f32| (24.0 - 2.4 * Vec2::new(x - 20.0, z).length()).max(1.0);
        let heights: Vec<f32> = (0..128 * 128).map(|k| cone(at(k % 128), at(k / 128))).collect();
        g.set_heights(&heights, 1.0);
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::new(0.0, 1.0, 0.0), dist: 22.0, yaw: 0.6, pitch: 0.4 };
        let mut high = 0.0f32;
        for k in 0..400 {
            let before = cam.camera(&g);
            cam.turn(Vec2::new(-1.0, 0.0));
            let after = cam.camera(&g);
            let step = moved(&before, &after);
            assert!(step[0] < 0.4 && step[1] < 1.0, "Bild {k}: {step:?}");
            high = high.max(after.position().y);
        }
        assert!(high > 20.0, "der Test streift den Berg nicht: {high}");
    }

    fn ride(cam: &mut GameCamera, g: &Ground) -> Vec<Camera> {
        let mut path = vec![cam.camera(g)];
        while cam.travelling() {
            cam.step(Drive::default(), g, 1.0 / 60.0);
            path.push(cam.camera(g));
            assert!(path.len() < 200, "kommt nicht an");
        }
        path
    }

    fn same(a: &Camera, b: &Camera) -> bool {
        a.world_from_camera.abs_diff_eq(b.world_from_camera, 2e-3)
    }

    /// Von überall zum gemerkten Blick und zurück, auch in den Flug mit Blick zum Himmel. Dort umgesehen
    /// zählt noch als dort, nach F1 oder einem Schwenk führt F4 wieder hin.
    #[test]
    fn f4_leads_there_and_back() {
        let (s, g) = synth("merken");
        let orbit =
            Orbit { target: Vec3::new(12.0, g.at(Vec2::new(12.0, 5.0)), 5.0), dist: 26.0, yaw: 5.9, pitch: 0.5 };
        let work =
            Orbit { target: Vec3::new(-20.0, g.at(Vec2::new(-20.0, -9.0)), -9.0), dist: 34.0, yaw: 0.3, pitch: 0.8 };
        for (fly_there, fly_work) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut cam = GameCamera::new();
            cam.orbit = orbit;
            if fly_there {
                cam.toggle_fly(&g);
                cam.turn(Vec2::new(30.0, -200.0));
            }
            let marked = cam.camera(&g);
            assert_eq!(cam.recall(7, 100.0, &g), Recall::Set);
            // Gleich noch einmal gedrückt, ist sie schon dort.
            assert_eq!(cam.recall(7, 600.0, &g), Recall::Here(100.0));
            assert!(cam.marked(7) && !cam.marked(8) && !cam.travelling() && same(&cam.camera(&g), &marked));
            // Von derselben Stelle, aber im Flug statt am Boden oder umgekehrt, führt F4 auch zurück.
            cam.toggle_fly(&g);
            assert_eq!(cam.recall(7, 600.0, &g), Recall::There(100.0));
            assert!(fly_there || !cam.travelling(), "eine Fahrt ohne Weg hält das Formen auf");
            ride(&mut cam, &g);
            assert_eq!((cam.flying(), cam.recall(7, 600.0, &g)), (fly_there, Recall::Back));
            ride(&mut cam, &g);
            assert_eq!(cam.flying(), !fly_there);

            (cam.orbit, cam.fly) = (work, None);
            if fly_work {
                cam.toggle_fly(&g);
            }
            let away = cam.camera(&g);
            for _ in 0..2 {
                assert_eq!(cam.recall(7, 600.0, &g), Recall::There(100.0));
                assert!(same(ride(&mut cam, &g).last().unwrap(), &marked) && cam.flying() == fly_there);
                cam.turn(Vec2::new(40.0, 10.0));
                assert_eq!(cam.recall(7, 600.0, &g), Recall::Back);
                assert!(same(ride(&mut cam, &g).last().unwrap(), &away) && cam.flying() == fly_work);
            }
            cam.recall(7, 600.0, &g);
            ride(&mut cam, &g);
            // Auch wenn die Übersicht genau auf den gemerkten Punkt zeigt.
            cam.preset(&PRESETS[0], &s, &g, 1.6, true).unwrap();
            cam.orbit.target = orbit.target;
            assert_eq!(cam.recall(7, 600.0, &g), Recall::There(100.0), "nach F1");
            ride(&mut cam, &g);
            (cam.orbit, cam.fly) = (work, None);
            assert_eq!(cam.recall(7, 600.0, &g), Recall::There(100.0), "nach einem Schwenk");
            // Eine andere Insel hat ihren eigenen; bis dahin bleibt dieser für F9.
            assert!(cam.marked(7) && !cam.marked(8));
            assert_eq!(cam.recall(8, 0.0, &g), Recall::Set);
            assert!(cam.marked(8) && !cam.marked(7));
        }
    }

    /// Gräbt sich der Fluss ein, bleibt das Bild auf den Punkt stehen. Hebt sich das ganze Land, geht der
    /// Blick mit, statt im Berg zu enden.
    #[test]
    fn the_marked_view_stays_unless_the_land_moves_far() {
        let (_, mut g) = synth("boden");
        let set = |g: &mut Ground, y: &dyn Fn(f32) -> f32| {
            let x = |k: usize| (k % 128) as f32 * 100.0 / 127.0 - 50.0;
            g.set_heights(&(0..128 * 128).map(|k| y(x(k))).collect::<Vec<_>>(), 1.0);
        };
        set(&mut g, &|_| 8.0);
        let mut cam = GameCamera::new();
        cam.orbit = Orbit { target: Vec3::new(0.0, 8.0, 0.0), dist: 24.0, yaw: 0.4, pitch: 0.4 };
        let marked = cam.camera(&g);
        cam.recall(7, 0.0, &g);
        for (rise, y) in
            [(0.0, &(|x: f32| if x.abs() < 1.5 { 6.5f32 } else { 8.0 }) as &dyn Fn(f32) -> f32), (10.8, &|_| 20.0f32)]
        {
            set(&mut g, y);
            cam.orbit.target = Vec3::new(30.0, 8.0, 30.0);
            assert_eq!(cam.recall(7, 500.0, &g), Recall::There(0.0));
            let end = *ride(&mut cam, &g).last().unwrap();
            let moved = end.position() - marked.position();
            assert!((moved - Vec3::Y * rise).length() < 0.01, "{moved} statt {rise}");
        }
    }

    /// Wächst unter dem Auge eines im Flug gemerkten Blicks ein Berg, steht es darüber statt darin.
    #[test]
    fn a_marked_flight_stays_above_a_mountain_that_grew() {
        let (_, mut g) = synth("gewachsen");
        let grow = |g: &mut Ground, high: f32| {
            let at = |k: usize| Vec2::new((k % 128) as f32, (k / 128) as f32) * 100.0 / 127.0 - 50.0;
            let cone = |k: usize| (high - 2.0 * at(k).distance(Vec2::new(0.0, 30.0))).max(1.0);
            g.set_heights(&(0..128 * 128).map(cone).collect::<Vec<_>>(), 1.0);
        };
        // Einmal über dem Boden, einmal um 1 zu tief: So bleibt es dann auch.
        for (y, air) in [(4.0, CLEARANCE), (0.6, CLEARANCE - 1.0)] {
            grow(&mut g, 1.0);
            let mut cam = GameCamera::new();
            cam.fly = Some(Fly { pos: Vec3::new(0.0, y, 30.0), yaw: 0.0, pitch: -0.2 });
            cam.mark(7, 0.0, &g);
            cam.fly = Some(Fly { pos: Vec3::new(-30.0, 30.0, -30.0), yaw: 0.0, pitch: -0.2 });
            grow(&mut g, 20.0);
            assert_eq!(cam.recall(7, 500.0, &g), Recall::There(0.0));
            let end = ride(&mut cam, &g).last().unwrap().position();
            let off = end.y - g.at(end.xz()) - air;
            assert!(end.y > 15.0 && off.abs() < 1e-3, "Auge auf {end}, {off} daneben");
        }
    }

    /// Wer den Blick nachstellt und neu merkt, findet von dort noch zurück.
    #[test]
    fn marking_anew_keeps_the_way_back() {
        let (mut cam, g) = (GameCamera::new(), Ground::flat(8.0));
        let view = |x: f32| Orbit { target: Vec3::new(x, 8.0, 0.0), dist: 24.0, yaw: 0.4, pitch: 0.4 };
        cam.orbit = view(20.0);
        cam.mark(7, 0.0, &g);
        cam.orbit = view(-20.0);
        let away = cam.camera(&g);
        cam.recall(7, 500.0, &g);
        ride(&mut cam, &g);
        cam.turn(Vec2::new(60.0, 0.0));
        cam.mark(7, 500.0, &g);
        assert_eq!(cam.recall(7, 500.0, &g), Recall::Back);
        assert!(same(ride(&mut cam, &g).last().unwrap(), &away));
        // Woanders gemerkt, ist man nicht mehr dort.
        cam.recall(7, 500.0, &g);
        ride(&mut cam, &g);
        cam.orbit = view(-35.0);
        cam.mark(7, 500.0, &g);
        cam.orbit = view(20.0);
        assert_eq!(cam.recall(7, 500.0, &g), Recall::There(500.0));
    }

    /// Wer auf dem Weg dreht, kippt nie über die Senkrechte.
    #[test]
    fn turning_on_the_way_never_tips_over() {
        let g = Ground::flat(1.0);
        for up in [-1.0, 1.0] {
            let mut cam = GameCamera::new();
            let view = |x: f32, pitch: f32| Fly { pos: Vec3::new(x, 20.0, 0.0), yaw: 0.0, pitch };
            cam.fly = Some(view(20.0, 0.0));
            cam.mark(7, 0.0, &g);
            cam.fly = Some(view(-20.0, 1.4 * up));
            cam.recall(7, 0.0, &g);
            cam.turn(Vec2::new(0.0, -400.0 * up));
            for c in ride(&mut cam, &g) {
                assert!(c.world_from_camera.y_axis.y > 0.0, "steht kopf");
            }
        }
    }

    /// Der Weg führt über die Berge, nicht hindurch, und ohne Ruck, auch von einem tiefen Blick zum
    /// anderen. Wer es sich unterwegs anders überlegt, kehrt ohne Sprung um.
    #[test]
    fn the_way_there_is_smooth_and_clear() {
        let (s, g) = synth("weg");
        let spot = |k: usize| {
            let r = |m: usize| ((k * 7919 + 13) % m) as f32 / m as f32;
            let xz = Vec2::new(r(97) - 0.5, r(61) - 0.5) * 0.8 * s.manifest.world.world_size;
            Orbit { target: xz.extend(g.at(xz)).xzy(), dist: 6.0 + 30.0 * r(7), yaw: TAU * r(31), pitch: 0.18 + r(5) }
        };
        for k in 0..150 {
            let mut cam = GameCamera::new();
            cam.set_world(s.manifest.world.world_size, false);
            cam.orbit = spot(k);
            cam.mark(7, 0.0, &g);
            cam.orbit = spot(k + 1);
            cam.recall(7, 0.0, &g);
            let mut path = Vec::new();
            for _ in 0..k % 40 {
                path.push(cam.camera(&g));
                cam.step(Drive::default(), &g, 1.0 / 60.0);
            }
            if k % 2 == 0 {
                cam.recall(7, 0.0, &g);
            }
            path.extend(ride(&mut cam, &g));
            // Und weiter zu F1, F2 oder F3.
            cam.preset(&PRESETS[k % 3], &s, &g, 1.6, false).unwrap();
            path.extend(ride(&mut cam, &g));
            for w in path.windows(2) {
                let ([way, turn], p) = (moved(&w[0], &w[1]), w[1].position());
                assert!(way < 6.0 && turn < 4.0, "{k}: Sprung um {way:.1} und {turn:.1}°");
                assert!(p.y - g.at(p.xz()) > 0.9 * CLEARANCE, "{k}: im Berg");
            }
        }
    }

    /// Steht ein steiler Grat zwischen zwei tiefen Blicken, steigt die Kamera früh genug, statt erst vor ihm
    /// hochgerissen zu werden.
    #[test]
    fn the_way_there_rises_before_a_ridge() {
        let (_, mut g) = synth("grat");
        let x = |k: usize| (k % 128) as f32 * 100.0 / 127.0 - 50.0;
        let heights: Vec<f32> = (0..128 * 128).map(|k| (24.0 - 6.0 * x(k).abs()).max(1.0)).collect();
        g.set_heights(&heights, 1.0);
        let view = |x: f32, yaw: f32| Orbit { target: Vec3::new(x, 1.0, 0.0), dist: 12.0, yaw, pitch: 0.2 };
        let mut cam = GameCamera::new();
        cam.orbit = view(30.0, 1.0);
        cam.mark(7, 0.0, &g);
        cam.orbit = view(-30.0, -0.7);
        cam.recall(7, 0.0, &g);
        let up: Vec<f32> = ride(&mut cam, &g).iter().map(|c| c.position().y).collect();
        let jerk = up.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        assert!(up.iter().any(|y| *y > 22.0), "der Test führt nicht über den Grat");
        assert!(jerk < 0.2, "Ruck {jerk}");
    }

    /// Auch F1–F3 fahren von dort los, wo der Flug endet, nicht vom Orbit davor.
    #[test]
    fn a_preset_starts_where_the_flight_ends() {
        let (s, g) = synth("flugansicht");
        flights(&s, &g, |mut cam| {
            let start = cam.camera(&g);
            cam.preset(&PRESETS[1], &s, &g, 1.6, false).unwrap();
            cam.step(Drive::default(), &g, 1.0 / 60.0);
            let step = moved(&start, &cam.camera(&g));
            assert!(!cam.flying() && step[0] < 1.0 && step[1] < 1.0, "{step:?}");
        });
    }

    /// F2 und F3 stehen auf der Mündungsseite des größten Laufs an Land und blicken schräg talaufwärts. Vor der
    /// Küste sammelt sich noch mehr Wasser, das zählt nicht.
    #[test]
    fn river_views_look_up_the_largest_river() {
        let (mut s, g) = synth("fluss");
        let w = s.manifest.world.clone();
        let h = s.buffer("heights").unwrap().f32s().unwrap();
        // Der Fluss läuft Spalte 64 hinab nach Süden (+z), aus Spalte 63 mündet in jede Zelle ein Bach.
        let coast = (40..w.n).find(|j| h[j * w.n + 64] <= w.sea_level).unwrap();
        let (mut area, mut receiver) = (vec![0.0f32; w.n * w.n], vec![-1i32; w.n * w.n]);
        for k in (20..coast).map(|j| j * w.n + 64) {
            (area[k], receiver[k]) = (100.0 + (k / w.n) as f32, (k + w.n) as i32);
            (area[k - 1], receiver[k - 1]) = (1.0, k as i32);
        }
        area[coast * w.n + 64] = 1e6;
        s.buffers.get_mut("sim_area").unwrap().bytes = bytemuck::cast_slice(&area).to_vec();
        s.buffers.get_mut("sim_receiver").unwrap().bytes = bytemuck::cast_slice(&receiver).to_vec();
        for preset in &PRESETS[1..] {
            let Preset::River { dist, pitch, upstream } = *preset else { panic!("F2 und F3 zeigen einen Fluss") };
            let mut cam = GameCamera::new();
            cam.preset(preset, &s, &g, 1.6, true).unwrap();
            let row = coast - 1 - (upstream / w.cell).ceil() as usize;
            let at = Vec2::from(w.grid_origin) + Vec2::new(64.0, row as f32) * w.cell;
            let (o, eye) = (cam.orbit, cam.camera(&g).position());
            assert!(o.target.distance(Vec3::new(at.x, g.at(at), at.y)) < 1e-3, "Ziel {} statt {at}", o.target);
            assert!((o.dist, o.pitch) == (dist, pitch), "{} {}", o.dist, o.pitch);
            // Zum Meer hin fällt das Land: Das Auge steht frei, `raised` hebt es nicht.
            assert!(eye.distance(o.eye()) < 1e-3, "Auge {eye} statt {}", o.eye());
            assert!((eye.xz() - at).normalize().distance(Vec2::Y) < 1e-3, "Auge {eye} nicht auf der Mündungsseite");
        }
    }

    /// Wer sich am gemerkten Blick im Flug umdreht, ist noch dort: F4 führt zurück.
    #[test]
    fn f4_leads_back_from_a_marked_flight() {
        let (mut cam, g) = (GameCamera::new(), Ground::flat(8.0));
        let (s, _) = synth("umsehen");
        // Weit über dem Boden und darin.
        for y in [30.0, 7.0] {
            cam.fly = Some(Fly { pos: Vec3::new(5.0, y, 5.0), yaw: 0.0, pitch: -0.5 });
            cam.mark(7, 0.0, &g);
            cam.preset(&PRESETS[0], &s, &g, 1.6, true).unwrap();
            let away = cam.camera(&g);
            assert_eq!(cam.recall(7, 500.0, &g), Recall::There(0.0));
            ride(&mut cam, &g);
            cam.turn(Vec2::new(500.0, 0.0));
            assert_eq!(cam.recall(7, 500.0, &g), Recall::Back, "Auge auf {y}");
            assert!(same(ride(&mut cam, &g).last().unwrap(), &away));
        }
    }

    /// Dicht über dem Boden oder darin beginnt und endet der Weg so ruhig wie sonst: Sie schießt nicht hoch, und
    /// bei der Ankunft springt nichts.
    #[test]
    fn a_way_close_to_the_ground_stays_low() {
        let g = Ground::flat(1.0);
        for (from, to) in [(1.7, 1.7), (1.7, 14.0), (14.0, 1.7), (-5.0, 9.0), (9.0, -5.0), (-5.0, -5.0)] {
            let view = |x: f32, y: f32| Fly { pos: Vec3::new(x, y, 0.0), yaw: 0.0, pitch: -0.2 };
            let mut cam = GameCamera::new();
            cam.fly = Some(view(20.0, to));
            cam.mark(7, 0.0, &g);
            cam.fly = Some(view(0.0, from));
            assert_eq!(cam.recall(7, 0.0, &g), Recall::There(0.0));
            let y: Vec<f32> = ride(&mut cam, &g).iter().map(|c| c.position().y).collect();
            let top = y.iter().copied().fold(0.0, f32::max);
            assert!(top < from.max(to).max(1.0) + 6.0, "von {from} nach {to}: bis {top:.0}");
            let step = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(step < 1.0, "von {from} nach {to}: Sprung um {step:.1}");
        }
    }

    /// Endet ein Flug hoch über dem Meer, sinkt die Kamera beim Schwenken herab, statt zu fallen.
    #[test]
    fn a_pan_after_a_high_flight_does_not_drop_the_camera() {
        let (mut cam, g) = (GameCamera::new(), Ground::flat(0.0));
        cam.fly = Some(Fly { pos: Vec3::new(0.0, 120.0, 90.0), yaw: PI, pitch: -0.5 });
        cam.toggle_fly(&g);
        (0..60).for_each(|_| cam.step(Drive::default(), &g, 1.0 / 60.0));
        for _ in 0..120 {
            let before = cam.camera(&g);
            cam.step(Drive { forward: 1.0, ..Drive::default() }, &g, 1.0 / 60.0);
            let way = moved(&before, &cam.camera(&g))[0];
            assert!(way < 2.5, "Sprung um {way:.1}");
        }
        assert!(cam.orbit.target.y < 1.0, "bleibt auf {} hängen", cam.orbit.target.y);
    }

    /// Beliebige Folgen von Eingaben auf steilem Gelände, das sich im Zeitraffer hebt und senkt: Die Kamera bleibt
    /// über dem Boden und bewegt sich ruhig, jeder Weg endet, und F4 führt hin und wieder zurück.
    #[test]
    fn any_sequence_of_inputs_keeps_the_camera_calm() {
        let (s, mut g) = synth("folgen");
        let mut dice = 1u64;
        let mut roll = |n: usize| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) as usize % n
        };
        // Je Insel zwölf Kegel im Meer, bis 26 hoch und 3,5 steil, vorher und nachher.
        let lands: Vec<[Vec<f32>; 2]> = (0..3)
            .map(|_| {
                let cones: Vec<[f32; 5]> = (0..12)
                    .map(|_| {
                        [(80, -40), (80, -40), (20, 6), (30, 6), (25, 10)]
                            .map(|(n, from)| (roll(n) as i32 + from) as f32)
                    })
                    .collect();
                [0, 1].map(|late| {
                    let height = |k: usize| {
                        let p = Vec2::new((k % 128) as f32, (k / 128) as f32) * 100.0 / 127.0 - 50.0;
                        let cone = |c: &[f32; 5]| c[2 + late] - 0.1 * c[4] * p.distance(Vec2::new(c[0], c[1]));
                        let shore = ((48.0 - p.abs().max_element()) / 8.0).clamp(0.0, 1.0);
                        1.0 + shore * cones.iter().map(cone).fold(0.0, f32::max)
                    };
                    (0..128 * 128).map(height).collect()
                })
            })
            .collect();
        let set = |g: &mut Ground, island: usize, time: f32| {
            let [a, b] = &lands[island];
            let t = 0.5 - 0.5 * (0.1 * time).cos();
            g.set_heights(&a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect::<Vec<_>>(), 1.0);
        };
        for round in 0..200 {
            let (mut island, mut time, mut log) = (roll(3), 0.0f32, Vec::new());
            set(&mut g, island, time);
            let mut cam = GameCamera::new();
            cam.set_world(100.0, false);
            // Gemerkter Blick, ob er im Flug lag und wie tief im Boden, und ob die Kamera gerade daraus kommt.
            let (mut marked, mut sunk) = (None::<(Camera, bool, f32)>, false);
            for _ in 0..30 {
                let stand = |cam: &GameCamera, g: &Ground| {
                    let to = cam.rest(g);
                    (to.camera(), cam.flying(), deep(to, g))
                };
                let (seed, here, before) = (island as i64, stand(&cam, &g), cam.camera(&g));
                let key = roll(12);
                match key {
                    0..=2 => cam.preset(&PRESETS[key], &s, &g, 1.6, false).unwrap(),
                    3 | 4 if cam.recall(seed, 0.0, &g) == Recall::Set => marked = Some(here),
                    5 => {
                        cam.mark(seed, 0.0, &g);
                        marked = Some(here);
                    }
                    6 | 7 => cam.toggle_fly(&g),
                    8 => cam.turn(Vec2::new(roll(601) as f32 - 300.0, roll(401) as f32 - 200.0)),
                    9 => cam.notch(8.0 * (roll(3) as f32 - 1.0)),
                    10 => cam.zoom(0.0, 0.7 + 0.1 * roll(7) as f32),
                    11 => {
                        island = roll(3);
                        set(&mut g, island, time);
                        cam.set_world(100.0, true);
                    }
                    _ => {}
                }
                if key < 8 {
                    let jump = moved(&before, &cam.camera(&g));
                    assert!(jump[0] < 0.1 && jump[1] < 0.1, "Folge {round}: Taste {key} springt um {jump:?}");
                }
                let mut push = |on: bool| if on { roll(3) as f32 - 1.0 } else { 0.0 };
                let on = key % 4 == 0;
                let drive = Drive { right: push(on), forward: push(on), up: push(on), fast: false };
                let (fps, frames, running) =
                    ([20.0, 60.0, 144.0, 240.0][roll(4)], [1, 5, 30, 200][roll(4)], roll(2) == 0);
                log.push((key, fps, frames, running, on));
                let mut last = None::<Camera>;
                for k in 0..frames {
                    let what = || format!("Folge {round}, Bild {k} nach {:?}", &log[log.len().saturating_sub(6)..]);
                    if running {
                        time += 1.0 / fps;
                        set(&mut g, island, time);
                    }
                    cam.step(drive, &g, 1.0 / fps);
                    let now = cam.camera(&g);
                    assert!(now.world_from_camera.is_finite(), "{}", what());
                    assert!(
                        PITCH.contains(&cam.orbit.pitch) && (DIST_MIN..=400.0).contains(&cam.orbit.dist),
                        "{}",
                        what()
                    );
                    // Nur der freie Flug geht in den Boden, und der Weg führt von dort heraus oder dorthin.
                    sunk = sunk && cam.glide.is_some() || deep(cam.rest(&g), &g) > 1e-3;
                    let air = now.position().y - g.at(now.position().xz());
                    let least = if cam.glide.is_some() { 0.0 } else { 0.9 * CLEARANCE };
                    assert!(sunk || air > least, "{}: Auge {air:.2} über dem Boden", what());
                    // Das erste Bild zeigt die Eingabe selbst.
                    if let Some(last) = last.replace(now) {
                        let [way, turn] = moved(&last, &now).map(|m| m * fps / 60.0);
                        assert!(way < 6.0 && turn < 5.0, "{}: {way:.2} und {turn:.2}°", what());
                    }
                }
                let away = stand(&cam, &g);
                match (roll(3) == 0).then(|| cam.recall(island as i64, 0.0, &g)) {
                    Some(Recall::Set) => marked = Some(away),
                    Some(Recall::Here(_)) => {
                        let (there, flew, _) = marked.unwrap();
                        let off = (away.0.position() - there.position()).xz().length();
                        assert!(off < 0.01 && away.1 == flew && !cam.travelling(), "Folge {round}: {off} daneben");
                    }
                    Some(Recall::There(_)) => {
                        let what = format!("Folge {round} nach {:?}", &log[log.len().saturating_sub(6)..]);
                        let (there, flew, sank) = marked.unwrap();
                        let at = *ride(&mut cam, &g).last().unwrap();
                        // Die Höhe geht mit dem Land.
                        let off = (at.position() - there.position()).xz().length()
                            + (at.world_from_camera.x_axis - there.world_from_camera.x_axis).length();
                        assert!(off < 0.01 && cam.flying() == flew, "{what}: F4 führt {off} daneben");
                        let sinks = deep(cam.rest(&g), &g) - sank;
                        assert!(sinks < 1e-3, "{what}: F4 führt {sinks} tiefer in den Boden");
                        assert_eq!(cam.recall(island as i64, 0.0, &g), Recall::Back, "{what}");
                        let back = *ride(&mut cam, &g).last().unwrap();
                        assert!(same(&back, &away.0) && cam.flying() == away.1, "{what}: F4 führt nicht zurück");
                    }
                    _ => {}
                }
            }
            for k in 0.. {
                if !cam.travelling() {
                    break;
                }
                cam.step(Drive::default(), &g, 0.05);
                assert!(k < 20 * 60, "Folge {round} kommt nicht an");
            }
        }
    }
}
