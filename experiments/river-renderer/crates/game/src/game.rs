//! Das Spiel ohne Fenster: gezeigter Stand, Kamera, Werkzeug, Zeitraffer. `frame`
//! zeichnet ein Bild und wartet dabei nie auf Simulation oder Feldarbeit.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use renderer::between::{Moment, Verdict, Why};
use renderer::fields::lift::Stroke;
use renderer::fields::light::{mood_switches, set_mood};
use renderer::gpu::OutOfMemory;
use renderer::orbit::Ground;
use renderer::pace::{Lack, Pace};
use renderer::timer::{Done, GpuTimer, Work};
use renderer::{Gpu, Renderer, Switches};
use sim::{Command, Failed, Packet, Stamp, Trigger, WorldSource};

use crate::brush::{Brush, Preview};
use crate::camera::{Drive, GameCamera, PRESETS, Recall};
use crate::clock::{CALM, Clock};
use crate::journal::Journal;
use crate::notice::{self, About, Extra, Notice, Now, Pictures, Told};
use crate::outlook::Cells;
use crate::saves::{self, Folder};
use crate::takeover::{Abandoned, Built, Log, Worker};
use crate::tools::{self, Setting, TOOLS};
use crate::trail::Trail;
use crate::worlds::{Choice, Disk, Do, Entry, Spot, View, Way, Wish, Worlds, Yield};

/// Jahre je Sekunde.
pub const SPEEDS: [f64; 3] = [10.0, 30.0, 60.0];
/// Zeitsprünge in Jahren.
pub const JUMPS: [f64; 4] = [100.0, 1_000.0, 10_000.0, 100_000.0];
/// Der kleinste Radius sind rund vier Sim-Zellen.
pub const RADIUS: std::ops::RangeInclusive<f32> = 0.6..=30.0;
pub const STRENGTH: std::ops::RangeInclusive<f32> = 0.25..=3.0;
/// So lange nach der letzten Regung der Maus sieht noch einen Pinsel, wer nur zuschaut.
const AIMING: Duration = Duration::from_secs(2);
/// So lange nach einem Strich wartet das volle Detail auf den nächsten.
const STROKE_PAUSE: Duration = Duration::from_millis(250);
/// So lange ruht der Pinsel, bis das Spiel von selbst sichert. Ein Hieb, der dann doch gleich käme, wartete darauf.
const AUTOSAVE_PAUSE: Duration = Duration::from_secs(2);
/// So viele überholte Stände darf das Spiel hintereinander verwerfen. Wer pausenlos malt,
/// sähe sonst nie Detail.
const MAX_DROPPED: u32 = 2;
/// So viele Weltstände in Folge dürfen ausfallen, bevor das Spiel aufgibt.
const MAX_FAILED: u32 = 5;
/// War der Grafikspeicher voll, kommt der nächste Versuch nach dieser Zeit: Bis dahin gibt vielleicht ein anderes
/// Programm etwas frei.
const MEMORY_PAUSE: Duration = Duration::from_secs(5);
/// So lange (s) muss die Kamera stehen, bis das Bild als ruhend gilt.
const STILL: f32 = 0.3;
/// GPU-Zeit je Bild für den nächsten Stand (ms).
const SLICE_MS: f32 = 4.25;
/// Davon für den gezeigten Stand, solange seine Relief-Fenster der Kamera nachlaufen: sonst
/// stünden Scheibe und Relief im selben Bild.
const CATCH_UP_MS: f32 = 1.5;
/// So viele Bilder nach einem Tausch gehören dem Licht, das den neuen Stand nachzieht: 14 bei der Vorgabe 4 von
/// `light_budget` (ms je Bild) und 3 Abprallern, mehr bei kleinerem Budget und wo die GPU ein Mehrfaches für dasselbe
/// Licht braucht.
fn light_frames(r: &Renderer) -> u32 {
    let rate = r.timer.as_ref().map_or(1.0, |t| t.rate("light/gi"));
    let cost = 12.0 * (1.0 + r.switches.get("gi_bounce")) * rate;
    2 + (cost / (r.switches.get("light_budget") * r.share).max(1.0)).ceil() as u32
}
/// Abstand der Bilder (ms), für den `SLICE_MS` und `light_budget` gemeint sind.
const MEANT_FOR: f64 = 1000.0 / 60.0;
/// So viel Mal diese Budgets darf ein Bild, s. `Renderer::share`. Eine langsame GPU hält 40 oder 30 Bilder/s, da ist je
/// Bild mehr Zeit, und ein neuer Stand braucht sonst entsprechend länger.
fn share(timer: Option<&GpuTimer>, interval: f64) -> f32 {
    if timer.is_some_and(GpuTimer::slow) { (interval / MEANT_FOR).max(1.0) as f32 } else { 1.0 }
}
/// Größter Zeitschritt der Bewegungen (s). Die Strömungssimulation läuft bei Lücken ab
/// 1 s neu ein; ungekappt zöge ein Ruck damit den nächsten nach sich.
pub const MAX_DT: f32 = 0.1;

/// Ein Strich, der noch nicht im Bild ist. Folgen Klicks schnell aufeinander, zählt der erste.
struct Pending {
    begun: Instant,
    /// Kam seine erste Höhe schon an (schnelles Paket)?
    height: bool,
}

/// Ende des letzten Strichs und der Stand der Welt danach, sobald er bekannt ist.
#[derive(Clone, Copy)]
struct LastStroke {
    ended: Instant,
    state: Option<u64>,
}

/// Alles, was Tasten und Oberfläche am Spiel ändern.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Platz in [`TOOLS`].
    Tool(usize),
    Radius(f32),
    Strength(f32),
    Run(bool),
    /// Platz in [`SPEEDS`].
    Speed(usize),
    /// Jahre.
    Jump(f64),
    CancelJump,
    NewIsland,
    Save,
    Load,
    /// Beenden, und mit `true` vorher speichern, s. [`Game::leave`].
    Leave(bool),
    /// Ansicht F1–F3 (0–2).
    View(usize),
    Fly,
    /// In eine Welt, aus der man kam. Von dort führt ein Weg wieder hierher.
    Rewind(Way),
    /// Antwort auf [`Hud::choice`].
    Yield(Yield),
    /// Diesen Blick merken.
    Mark,
    /// Zum gemerkten Blick, dort zurück; ohne einen merken.
    Recall,
    /// Nächste Lichtstimmung.
    Mood,
    /// Nächste Windstärke.
    Wind,
    /// Pinselring zeigen, verbergen.
    Rim,
    /// Zwischenbilder an, aus.
    Between,
}

/// Laufender Zeitsprung in der Anzeige.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leap {
    pub years: f64,
    /// Gerechneter Anteil.
    pub share: f32,
    /// Abgebrochen; das laufende Stück rechnet noch zu Ende.
    pub ending: bool,
    /// Vor ihn führt kein Weg.
    pub bare: bool,
    /// Ein Strich fiel hinein ([`crate::worlds::Jump::struck`]).
    pub struck: bool,
}

/// Was die Oberfläche zeigt.
#[derive(Clone, Debug, PartialEq)]
pub struct Hud {
    /// Ist eine Welt da?
    pub ready: bool,
    pub year: f64,
    pub running: bool,
    /// Angehalten oder übersprungen, das Bild holt die Simulation noch ein.
    pub settling: bool,
    /// Bis zu diesem Jahr, und dieses sichert F5. `None`, solange noch ein Schritt eintreffen kann.
    pub until: Option<f64>,
    pub speed: usize,
    /// Gewähltes Werkzeug, und das wirksame, solange Shift gedrückt ist.
    pub tool: usize,
    pub effective: usize,
    pub radius: f32,
    /// Wirksamer Radius, wenn das Werkzeug ihn deckelt.
    pub capped: Option<f32>,
    pub strength: f32,
    pub stroking: bool,
    pub flying: bool,
    /// Zuletzt gewählte Ansicht.
    pub view: usize,
    /// Gibt es auf dieser Insel einen gemerkten Blick?
    pub marked: bool,
    /// Zeigt das Spiel den Pinselring?
    pub rim: bool,
    pub jump: Option<Leap>,
    /// Die Menüeinträge für [`Action::Rewind`].
    pub rewind: Vec<Entry>,
    /// Das muss der Spieler erst entscheiden.
    pub choice: Option<Choice>,
    /// „Neue Insel entsteht" oder „Spielstand lädt".
    pub change: Option<&'static str>,
    /// Seed der gezeigten Insel, `None` = Spielstand.
    pub seed: Option<u32>,
    pub notice: Option<Notice>,
    /// Der Sim-Thread ist tot, es lässt sich auch nicht mehr speichern.
    pub gone: bool,
    /// Geht ohne F5 verloren, was seitdem geschah? s. [`Worlds::unguarded`].
    pub unguarded: bool,
    /// Damit endet das Spiel: keine Welt, kein neuer Stand mehr.
    pub failed: Option<String>,
    /// Zwischenbilder, `Err` = weshalb gerade keine laufen, `None` = sie sind aus.
    pub extra: Option<Result<Extra, &'static str>>,
}

/// Lichtstimmungen der Taste L. Der Schauer fehlt: Seine Pipelines entstehen nur beim Start
/// (`--mood schauer`). Das Gegenlicht auch: Es ist auf den Himmel belichtet, zum Formen bliebe das Land zu dunkel.
const KEY_MOODS: [&str; 5] = ["nachmittag", "abend", "morgen", "sturm", "tag"];

/// Windstärken der Taste G: Böen für alles, was weht, und der Ausschlag der Pflanzen.
const KEY_WINDS: [(&str, [f32; 2]); 3] = [("Sturm", [1.5, 1.4]), ("still", [0.0, 0.25]), ("leicht", [0.6, 0.6])];
const WIND_SWITCHES: [&str; 2] = ["wind_gust", "veg_wind"];

/// Schalter zu gewählter Stimmung und Windstärke, je 0 = wie beim Start. Der gewählte Wind geht dem der Stimmung vor.
fn weather(base: &Switches, mood: usize, wind: usize) -> Switches {
    let mut out = base.clone();
    if let Some(k) = mood.checked_sub(1) {
        set_mood(&mut out, KEY_MOODS[k]).expect("Stimmung der Taste");
    }
    if let Some(k) = wind.checked_sub(1) {
        for (name, value) in WIND_SWITCHES.into_iter().zip(KEY_WINDS[k].1) {
            out.set(name, value).expect("Schalter des Winds");
        }
    }
    out
}

/// Protokolliert eine neue Auflösung oder Stufe. Selten, und nur mit Zeitpunkt neben einem langen Bild zu gebrauchen.
fn regulated(journal: &mut Journal, pace: &Pace) {
    let g = pace.governor();
    let mut what = format!("Auflösung {}, Takt {:.1} ms", g.scale(), g.interval());
    if g.between() > 0 {
        what += &format!(", Zwischenbilder {}", g.between());
    }
    journal.write(&format!("{what} (GPU im Mittel {:.1} ms)", g.mean().unwrap_or(0.0)));
    journal.event(what);
}

/// Die Stimmung nach `mood`. Die, mit der das Spiel begann, kommt nur einmal vor, als „wie beim Start“.
fn mood_after(base: &Switches, mood: usize) -> usize {
    let all = KEY_MOODS.len() + 1;
    let new = |&k: &usize| k == 0 || weather(base, k, 0).values() != base.values();
    (1..=all).map(|step| (mood + step) % all).find(new).unwrap_or(0)
}

/// Setzt in `to` nur, was `weather` ändert, nach dem Vorbild `from`: Was das Spiel selbst schaltet (Strömung), bleibt
/// stehen.
fn copy_weather(to: &mut Switches, from: &Switches) {
    for name in mood_switches().chain(WIND_SWITCHES) {
        to.set(name, from.get(name)).expect("Schalter einer Stimmung");
    }
}

/// Was gerade zu sehen ist.
struct Shown {
    stamp: Stamp,
    renderer: Renderer,
    /// Gezeigte Fläche samt Verschiebung, für Zeiger, Pinselrand und Kamera.
    ground: Ground,
    /// Gezeigtes Jahr; daraus folgen `heights` (Sim-Höhen) und der Übergang des Stands.
    clock: Clock,
    heights: Vec<f32>,
}

impl Shown {
    /// Bringt Renderer und Fläche auf das gezeigte Jahr; `fresh` = der Renderer ist neu.
    fn follow(&mut self, fresh: bool) {
        self.renderer.settle_at = Some(self.clock.settle());
        if self.clock.heights(&mut self.heights) || fresh {
            let scale = self.renderer.scene().manifest.world.height_scale;
            self.renderer.set_heights(&self.heights);
            self.ground.set_heights(&self.heights, scale);
        }
        self.ground.local = self.renderer.local_ground(self.clock.settle());
        self.ground.settle = self.clock.settle();
    }
}

/// Wasserlauf aus dem Paket am Strichende. Bleibt, bis ein gezeigter Stand ihn enthält.
struct StrokeWater {
    stamp: Stamp,
    heights: Arc<[f32]>,
    filled: Arc<[f32]>,
    fields: Vec<scene::Buffer>,
}

impl StrokeWater {
    /// `time`: dieselbe Uhr wie bei `Renderer::render`.
    fn show(&self, s: &mut Shown, time: f32, journal: &Journal) {
        s.ground.set_level(&self.filled, &self.heights, s.renderer.scene().manifest.world.height_scale);
        if let Err(e) = s.renderer.set_water(time, &self.heights, &self.filled, &self.fields) {
            journal.error(format_args!("Wasser nach dem Strich: {e:#}"));
        }
    }
}

/// S. [`Game::drawn`].
#[derive(Clone, Copy, Default)]
pub struct Drawn {
    /// Übernahmen davor.
    pub state: usize,
    /// Fortschritt des Übergangs, 1 = fertig.
    pub settle: f32,
    pub year: f64,
}

pub struct Game {
    /// Bildtakt und geregelte Auflösung; ohne VSync oder Fenster keine.
    pub pace: Option<Pace>,
    gpu: Arc<Gpu>,
    source: Box<dyn WorldSource>,
    worker: Worker,
    /// Schalter beim Start und die Stimmung darüber: 0 keine, sonst `KEY_MOODS`.
    base: Switches,
    mood: usize,
    /// Stelle in `KEY_WINDS` + 1, 0 = Wind vom Start.
    wind: usize,
    log: Log,
    drawn: Drawn,
    pub journal: Journal,
    brush: Brush,
    shown: Option<Shown>,
    /// Abtrag durch Striche seit dem letzten vollen Paket (Welteinheiten), leer = keiner.
    cut: Vec<f32>,
    /// Striche, die dem gezeigten Stand fehlen, je mit dem Stand der Welt danach. Was zwischen zwei
    /// vollen Paketen gemalt wurde, ist einer: Kein Stand kann einen Teil davon enthalten.
    strokes: Vec<(u64, Stroke)>,
    /// Kam seit dem letzten ein volles Paket?
    parted: bool,
    /// Neuester bekannter Stand der Simulation.
    latest: Option<Stamp>,
    /// Letzte Höhen einer Welt, die noch nicht zu sehen ist: Sie rechnet schon, während ihr erstes
    /// Bild entsteht.
    early: Option<(Stamp, Arc<[f32]>)>,
    /// Gebaut, noch nicht gezeigt: Seine Felder rechnen in Scheiben neben dem Bild her.
    ready: Option<Built>,
    /// Seine Felder stehen; er wartet, bis der gezeigte Stand ausgeglitten ist.
    prepared: bool,
    /// Rechnet die GPU gerade an ihm, s. `advance_next`?
    slicing: bool,
    /// Scheiben, die er schon hatte.
    slices: u32,
    /// Bilder seit dem letzten Tausch.
    since_swap: u32,
    /// Der gezeigte Stand ist ganz da, der nächste noch nicht fertig.
    late: bool,
    last_stroke: Option<LastStroke>,
    water: Option<StrokeWater>,
    /// Überholte Bauten hintereinander, s. `outdated`.
    dropped: u32,
    /// Aufträge beim Worker, der älteste vorn, jeder mit dem Abtrag, den er zeigen soll.
    builds: VecDeque<(Stamp, Vec<f32>)>,
    /// Ein Paket ist angefordert und noch nicht da.
    requested: bool,
    /// Wann der nächste Stand bestellt wurde.
    ordered: Instant,
    told: Option<Told>,
    /// So oft führte eine Taste zu einem anderen Blick ([`About::View`]).
    views: u32,
    /// Die zuletzt gewählte Ansicht, am Anfang das Diorama.
    chosen_view: usize,
    /// Weltstände, deren Bau scheiterte: in Folge, und in der ganzen Sitzung.
    failed_builds: u32,
    faults: u32,
    /// Wann zuletzt ein Stand am vollen Grafikspeicher scheiterte, bis wieder einer gelingt.
    full: Option<Instant>,
    /// Erste Fehlermeldung.
    failed: Option<String>,

    pub camera: GameCamera,
    pub drive: Drive,
    /// Abstand zu dem, worauf der Blick liegt, gleitend (`Moment::reach`).
    reach: f32,
    size: [u32; 2],
    /// Bildschirm-Pixel je logischem Pixel.
    pub scale: f32,
    time: f32,

    /// Mauszeiger (Pixel), `None` außerhalb des Fensters.
    pub cursor: Option<Vec2>,
    /// Sein Weg, für den Ring auf zwei Zwischenbildern.
    pub trail: Trail,
    /// Der Zeiger liegt auf der Oberfläche: Dort gibt es keinen Pinsel, und ein Strich setzt aus.
    pub covered: bool,
    /// Letzte Regung der Maus oder Wahl am Pinsel.
    pub moved: Instant,
    /// Der Spieler schaut zu (Oberfläche aus): Der Pinsel erlischt, wenn die Maus ruht. Sonst greift
    /// er ein und sieht immer, was der nächste Klick träfe.
    pub watching: bool,
    /// Jemand zieht am Regler für den Radius: Der Pinsel zeigt sich in der Bildmitte.
    pub sizing: bool,
    /// Pinselrand zeichnen (aus für Clips).
    pub show_rim: bool,
    /// Statt des Mauszeigers: dieser Ort der Welt (Abläufe ohne Menschen).
    pub aim: Option<Vec2>,
    /// Shift: Anheben wird Absenken und umgekehrt.
    pub invert: bool,
    stroke: Option<tools::Stroke>,
    /// Letzter Strich, bis er zu sehen ist.
    waiting: Option<Pending>,
    tool: usize,
    radius: f32,
    strength: f32,
    speed: usize,
    running: bool,
    worlds: Worlds<Folder>,
    /// Beim ersten Bild zu sagen.
    greeting: Option<String>,
    /// Niemand sieht das Bild: Die Simulation wartet, s. `hide`.
    hidden: bool,
    /// Wann und in welchem gezeigten Jahr angehalten wurde, bis das Bild ruht.
    paused: Option<(Instant, f64)>,
    /// Blick des letzten Bilds, und seit wann (s) er steht.
    view: (glam::Mat4, f32),
    /// Zuletzt bestelltes Tempo der Simulation (J./s).
    sim_rate: f64,
    /// So oft ist sie angehalten und hat es noch nicht bestätigt: Ihr letzter Schritt kann noch kommen.
    halting: usize,
    /// Schalterwert der Strömungssimulation bei stehender Welt.
    water_sim: f32,
    /// Ein Stand mit Strömung passte nicht in den Grafikspeicher: bis zum nächsten Start oder Halt oder zur
    /// nächsten Welt kommen alle ohne sie.
    dry: bool,
    /// Schalterwert `between`, s. [`Game::between`].
    between: f32,
    /// Meldungen darüber ([`Game::announce`]), `None` = still, denn niemand hat danach gefragt.
    pictures: Option<Pictures>,
    /// Weshalb es zuletzt eine Runde lang keine gab.
    without: Why,
    /// Zählt für [`Moment::strikes`].
    strikes: u64,
    /// S. [`Game::look`].
    eye: Option<renderer::Camera>,
    /// Beginn eines Bilds, dessen zweite Hälfte noch fehlt ([`Game::complete`]).
    half: Option<Instant>,
}

/// Was der Ablauf mit Zwischenbildern vom Bild will.
#[derive(Clone, Copy, Default)]
pub struct Ask {
    /// Nur die erste Hälfte einreichen (`Renderer::halves`), den Rest holt [`Game::complete`].
    pub halves: bool,
    /// Bewegung und Tiefe für MetalFX (`Renderer::moved`).
    pub moved: bool,
}

/// Ein gezeichnetes Bild der Welt, noch ohne Pinselring und Oberfläche.
pub struct Painted {
    pub camera: renderer::Camera,
    /// S. [`Game::aimed`].
    pub pointer: Option<Vec3>,
    pub moment: Moment,
}

impl Game {
    pub fn new(
        gpu: Arc<Gpu>,
        source: Box<dyn WorldSource>,
        worker: Worker,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        scale: f32,
        journal: Journal,
    ) -> Game {
        let camera = GameCamera::new();
        Game {
            pace: None,
            brush: Brush::new(&gpu, format),
            gpu,
            source,
            base: worker.switches.clone(),
            mood: 0,
            wind: 0,
            worker,
            log: Log::default(),
            drawn: Drawn::default(),
            journal,
            shown: None,
            cut: Vec::new(),
            strokes: Vec::new(),
            parted: false,
            latest: None,
            early: None,
            ready: None,
            prepared: false,
            slicing: false,
            slices: 0,
            since_swap: 0,
            late: false,
            last_stroke: None,
            water: None,
            dropped: 0,
            builds: VecDeque::new(),
            // Das erste Paket einer Welt kommt von selbst.
            requested: true,
            ordered: Instant::now(),
            told: None,
            views: 0,
            chosen_view: 0,
            failed_builds: 0,
            faults: 0,
            full: None,
            failed: None,
            reach: camera.orbit.dist,
            camera,
            drive: Drive::default(),
            size,
            scale,
            time: 0.0,
            cursor: None,
            trail: Trail::default(),
            covered: false,
            moved: Instant::now(),
            watching: false,
            sizing: false,
            show_rim: true,
            aim: None,
            invert: false,
            stroke: None,
            waiting: None,
            tool: tools::RAISE,
            radius: 10.0,
            strength: 1.0,
            speed: 1,
            running: false,
            worlds: Worlds::new(Folder::closed(saves::file())),
            greeting: None,
            hidden: false,
            paused: None,
            view: (glam::Mat4::ZERO, 0.0),
            sim_rate: 0.0,
            halting: 0,
            water_sim: 0.0,
            dry: false,
            between: 0.0,
            pictures: None,
            without: Why::Building,
            strikes: 0,
            eye: None,
            half: None,
        }
    }

    pub fn resize(&mut self, size: [u32; 2]) {
        if size[0] > 0 && size[1] > 0 {
            self.size = size;
            self.journal.event(format!("Fenster {}×{}", size[0], size[1]));
            if let Some(s) = &mut self.shown {
                s.renderer.resize(&self.gpu, size);
            }
        }
    }

    /// Womit die Sitzung beginnt: Seed der ersten Insel, `file` = stattdessen eine Welt daraus. Dazu, was frühere an
    /// Sicherungen ließen.
    pub fn begin_with(&mut self, seed: u32, file: Option<&Path>, scripted: bool) {
        let save = self.worlds.disk.file.clone();
        let real = |file: &Path| file.canonicalize().ok();
        let is = |other: &Path| file.and_then(real).is_some_and(|file| real(other) == Some(file));
        let begins = file.map(|_| is(&save));
        let laid = (1..=saves::LAID).map(|k| saves::laid(&save, k)).find(|laid| is(laid));
        let laid = laid.map(|laid| saves::head(&laid));
        let (folder, found) = saves::open(&save, scripted);
        // Wer sie zum zweiten Mal öffnet, hat sie schon auf einem Platz oder im Spielstand.
        let mut there = found.iter().map(|(slot, _)| Spot::Place(*slot)).chain([Spot::Save]);
        self.worlds.from_laid = laid.is_some() && !there.any(|spot| laid == Some(folder.head(spot)));
        let alone = folder.owned().err().filter(|_| !scripted);
        self.greeting =
            alone.map(|why| format!("{why}. Dieses Spiel sichert nichts von selbst. Vor dem Beenden speichern (F5)"));
        self.worlds.disk = folder;
        self.worlds.begin(seed, begins, scripted, &found);
    }

    pub fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    pub fn ready(&self) -> bool {
        self.shown.is_some()
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn set_radius(&mut self, radius: f32) {
        self.radius = radius.clamp(*RADIUS.start(), *RADIUS.end());
        self.moved = Instant::now();
    }

    /// Übernahmen seit dem Start, ohne die erste Welt.
    pub fn takeovers(&self) -> usize {
        self.log.takeovers()
    }

    /// Wirksames Werkzeug (Platz in [`TOOLS`]).
    pub fn effective(&self) -> usize {
        tools::effective(self.tool, self.invert, self.camera.flying())
    }

    pub fn hud(&self) -> Hud {
        let spec = &TOOLS[self.effective()];
        let real = spec.radius(self.radius, self.cell());
        let progress = |j: crate::worlds::Jump| {
            let done = (self.latest.map_or(j.from, |l| l.year) - j.from) / j.years;
            let share = done.clamp(0.0, 1.0) as f32;
            Leap { years: j.years, share, ending: j.cancelled, bare: j.bare, struck: j.struck }
        };
        let (resting, goal) = (!self.running && self.worlds.jump().is_none(), self.until());
        Hud {
            ready: self.shown.is_some(),
            year: self.shown_year(),
            running: self.running,
            settling: resting && (goal.is_some() || self.halting > 0),
            until: goal.filter(|_| resting && self.halting == 0),
            speed: self.speed,
            tool: self.tool,
            effective: self.effective(),
            radius: self.radius,
            capped: (real < self.radius).then_some(real),
            strength: self.strength,
            stroking: self.stroke.is_some(),
            flying: self.camera.flying(),
            view: self.chosen_view,
            marked: self.camera.marked(self.island()),
            rim: self.show_rim,
            jump: self.worlds.jump().map(progress),
            change: self.worlds.change().map(|wish| match wish {
                Wish::Island(_) => "Neue Insel entsteht",
                Wish::Load => "Spielstand lädt",
                _ => "Die andere Welt lädt",
            }),
            rewind: self.worlds.ways(),
            choice: self.worlds.choice(),
            seed: (!self.worlds.loaded()).then_some(self.island() as u32),
            notice: self.standing().map(|t| t.notice.clone()),
            gone: self.worlds.gone(),
            unguarded: self.worlds.unguarded(),
            failed: self.failed.clone(),
            extra: (self.between > 0.0).then(|| self.extra().ok_or_else(|| self.lack().0)),
        }
    }

    pub fn act(&mut self, action: Action) {
        match action {
            Action::Tool(k) => (self.tool, self.moved) = (k.min(TOOLS.len() - 1), Instant::now()),
            Action::Radius(r) => self.set_radius(r),
            Action::Strength(s) => self.strength = s.clamp(*STRENGTH.start(), *STRENGTH.end()),
            // Ob eine andere Welt läuft, steht mit ihr fest: Laden hält an.
            Action::Run(on) => match self.worlds.closed() {
                Some(what) => self.tell(what, false),
                None => self.set_running(on),
            },
            Action::Speed(k) => {
                self.speed = k.min(SPEEDS.len() - 1);
                self.feed();
            }
            // Noch steht keine Welt im Bild, die sich speichern oder verlassen ließe.
            Action::Jump(_) | Action::NewIsland | Action::Save | Action::Load | Action::Rewind(_)
                if self.shown.is_none() => {}
            Action::Jump(years) => self.go(Wish::Jump(years)),
            Action::CancelJump => self.worlds.cancel_jump(),
            Action::Leave(save) => {
                self.end_stroke();
                self.worlds.leave(save);
            }
            Action::NewIsland => self.go(Wish::Island(sim::next_seed(self.worlds.seed()))),
            Action::Save => self.worlds.save(&self.facts()),
            Action::Load => self.go(Wish::Load),
            Action::View(k) => {
                // Die Kamera fährt von selbst: Ein gehaltener Strich zöge quer über die Insel mit.
                self.end_stroke();
                (self.views, self.chosen_view) = (self.views + 1, k);
                self.preset(k, false);
            }
            Action::Fly => {
                self.end_stroke();
                self.views += 1;
                self.toggle_fly();
            }
            Action::Rewind(way) => self.go(Wish::Rewind(way)),
            Action::Yield(what) => self.worlds.answer(what, &self.facts()),
            Action::Mark => self.recall(true),
            Action::Recall => self.recall(false),
            Action::Mood => self.next_mood(),
            Action::Wind => self.next_wind(),
            Action::Rim => self.toggle_rim(),
            Action::Between => self.toggle_between(),
        }
        self.carry_out();
    }

    /// In eine andere Zeit oder Welt.
    fn go(&mut self, wish: Wish) {
        self.end_stroke();
        self.worlds.go(wish, &self.facts());
    }

    fn facts(&self) -> View {
        View { island: self.island(), seen: self.shown_year(), running: self.running, now: Instant::now() }
    }

    /// Tut, was [`Worlds`] verlangt. Nach jedem Aufruf, der dort etwas ändert.
    fn carry_out(&mut self) {
        for what in std::mem::take(&mut self.worlds.todo) {
            let path = |spot| self.worlds.disk.path(spot);
            match what {
                Do::Jump(years) => self.source.send(Command::Jump(years)),
                Do::CancelJump => self.source.send(Command::CancelJump),
                Do::Generate(seed) => self.source.send(Command::Generate { seed }),
                Do::Load(spot) => self.source.send(Command::Load(path(spot))),
                Do::Save(spot) => self.source.send(Command::Save(path(spot))),
                Do::Run(on) => self.set_running(on),
                Do::Tell(text, error, about) => self.note(text, error, about),
                Do::Log(e) => self.journal.write(&format!("FEHLER {e}")),
                Do::Event(what) => self.journal.event(what),
            }
        }
    }

    pub fn tell(&mut self, text: impl Into<String>, error: bool) {
        self.note(text.into(), error, About::Event);
    }

    fn note(&mut self, text: String, error: bool, about: About) {
        self.journal.write(&format!("{} {text}", if error { "FEHLER" } else { "MELDUNG" }));
        self.told = Some(Told::new(text, error, about));
    }

    /// Die Meldung im Bild.
    fn standing(&self) -> Option<&Told> {
        self.told.as_ref().filter(|t| t.stands(t.at.elapsed(), self.now()))
    }

    fn now(&self) -> Now {
        Now { views: self.views, running: self.running, busy: !self.worlds.free() }
    }

    /// Nach [`Action::Leave`] in jedem Bild zu fragen: Ist gesichert, darf das Fenster zu? Scheitert es, bleibt das Spiel
    /// offen.
    pub fn leave(&mut self) -> bool {
        let done = self.worlds.exit(&self.facts());
        self.carry_out();
        done
    }

    /// Bis zu diesem Jahr läuft das Bild nach, was die Simulation bisher schickte. Kommt kein Weltstand
    /// mehr, zählt nur noch das Jahr.
    fn until(&self) -> Option<f64> {
        let shown = self.shown.as_ref()?;
        shown.clock.until().filter(|_| self.failed.is_none() || shown.clock.rolling(false))
    }

    /// Sim-Zelle in Welteinheiten.
    fn cell(&self) -> f32 {
        self.shown.as_ref().map_or(1.0, |s| s.renderer.scene().manifest.world.cell)
    }

    /// Gezeigtes Jahr, im Zeitraffer hinter der Simulation.
    pub fn shown_year(&self) -> f64 {
        self.shown.as_ref().map_or(0.0, |s| s.clock.now())
    }

    /// Gezeigte Höhe (Welt-Y).
    pub fn height_at(&self, xz: Vec2) -> f32 {
        self.shown.as_ref().map_or(0.0, |s| s.ground.at(xz))
    }

    /// Gezeigte Höhe aller Zellen (Welt-Y).
    pub fn heights(&self) -> Vec<f32> {
        let Some(s) = &self.shown else { return Vec::new() };
        let w = &s.renderer.scene().manifest.world;
        let at = |k: usize| Vec2::from(w.grid_origin) + Vec2::new((k % w.n) as f32, (k / w.n) as f32) * w.cell;
        (0..w.n * w.n).map(|k| s.ground.at(at(k))).collect()
    }

    /// Kamera des Exports, wenn die Szene eine hat.
    pub fn export_view(&mut self) {
        let Some(s) = &self.shown else { return };
        let manifest = &s.renderer.scene().manifest;
        if !manifest.camera.orbit.is_null() {
            self.camera.orbit = renderer::orbit::Orbit::from_manifest(manifest);
        }
    }

    /// Zeigt das Bild den neuesten Stand, und rechnet niemand mehr?
    pub fn settled(&self) -> bool {
        let calm = self.stroke.is_none() && self.worlds.free();
        calm && self.shown.as_ref().is_some_and(|s| s.clock.settled()) && !self.behind()
    }

    /// So viele Weltstände sind in der Sitzung ausgefallen; eine Prüfung ist damit rot.
    pub fn faults(&self) -> u32 {
        self.faults
    }

    pub fn failure(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Fehlt dem Bild etwas? Immer der nächste Stand, auch in der Pause: Dort rollt das Bild
    /// bis zum Jahr der Simulation aus. Mit `pause_rollout=0` bleibt der gezeigte stehen, bis
    /// ein Strich ihn ändert. Steht die Welt auf einem Stand aus dem Zeitraffer, fehlt ihm die
    /// Strömung: Dann kommt derselbe noch einmal.
    fn behind(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| {
            let newer = Some(s.stamp) != self.latest
                && (self.running || s.clock.roll || s.clock.beyond() || self.outdated(&s.stamp) || self.replaced(s));
            newer || (self.water_sim > 0.0 && !self.dry && !self.rolling() && s.renderer.without_flow())
        })
    }

    /// Ist die GPU so langsam, dass im Zeitraffer weniger genügen muss?
    fn weak(&self) -> bool {
        self.shown.as_ref().and_then(|s| s.renderer.timer.as_ref()).is_some_and(GpuTimer::slow)
    }

    /// Läuft die Welt im Bild, im Zeitraffer oder beim Ausrollen nach dem Anhalten?
    fn rolling(&self) -> bool {
        self.shown.as_ref().map_or(self.running, |s| s.clock.rolling(self.running))
    }

    fn busy(&self) -> bool {
        self.requested || !self.builds.is_empty() || self.ready.is_some()
    }

    pub fn set_running(&mut self, on: bool) {
        if self.running && !on {
            self.paused = Some((Instant::now(), self.shown_year()));
        } else if on {
            self.paused = None;
        }
        self.dry &= self.running == on;
        self.running = on;
        self.feed();
    }

    /// Hält die Simulation im Vorlauf der Anzeigezeit.
    fn feed(&mut self) {
        let rate = SPEEDS[self.speed];
        let ahead = self.shown.as_mut().map_or(rate, |s| s.clock.sim_rate(rate));
        let rate = if self.running && !self.hidden { ahead } else { 0.0 };
        if std::mem::replace(&mut self.sim_rate, rate) != rate {
            // Eine ausgefallene Simulation bestätigt keinen Halt mehr.
            self.halting += usize::from(rate == 0.0 && !self.worlds.gone());
            self.source.send(Command::Rate(rate));
        }
    }

    /// `rate` muss in `SPEEDS` stehen.
    pub fn set_speed(&mut self, rate: f64) {
        self.speed = SPEEDS.iter().position(|s| *s == rate).expect("Tempo aus `SPEEDS`");
        self.set_running(self.running);
    }

    /// Weltstand, Fortschritt und Jahr des zuletzt GEZEICHNETEN Bilds. Nach dem Zeichnen kann im selben
    /// Bild schon der nächste Stand übernehmen, einzeln abgefragt passten sie nicht zusammen.
    pub fn drawn(&self) -> Drawn {
        self.drawn
    }

    /// Wird gerade gepinselt?
    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
    }

    /// Himmel, Land oder Wasser je Ausgabe-Pixel des letzten Bilds (`tick.rs`). Wartet auf die GPU.
    pub fn classes(&self) -> Vec<u8> {
        let Some(s) = &self.shown else { return vec![crate::tick::SKY; (self.size[0] * self.size[1]) as usize] };
        let ([w, h], [iw, ih]) = (self.size, s.renderer.internal_size());
        let probe = s.renderer.probe(&self.gpu);
        // Wasser schreibt keinen G-Buffer, die Prüfwerte nennen es `FORWARD`; `water` ist sein Bett.
        let water = [renderer::targets::class_id("water"), renderer::passes::probe::FORWARD];
        let class = |id: u32| match id {
            0 => crate::tick::SKY,
            id if water.contains(&id) => crate::tick::WATER,
            _ => crate::tick::LAND,
        };
        let at = |x: u32, y: u32| probe[(y * ih / h * iw + x * iw / w) as usize][3] as u32;
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| class(at(x, y))).collect()
    }

    pub fn toggle_running(&mut self) {
        self.act(Action::Run(!self.running));
    }

    pub fn change_speed(&mut self, by: isize) {
        self.speed = self.speed.saturating_add_signed(by).min(SPEEDS.len() - 1);
        self.set_running(self.running);
    }

    pub fn change_radius(&mut self, larger: bool) {
        self.set_radius(radius_step(self.radius, larger));
    }

    /// Speicher-Aufstellung nach stderr und ins Protokoll.
    pub fn report_memory(&mut self) {
        let report = renderer::memory::report(&self.gpu.device);
        self.journal.write(&report);
        self.journal.say(report);
    }

    pub fn toggle_fly(&mut self) {
        if let Some(s) = &self.shown {
            self.camera.toggle_fly(&s.ground);
        }
    }

    /// Seed der gezeigten Welt. Ein Spielstand trägt den seiner Insel.
    fn island(&self) -> i64 {
        self.shown.as_ref().map_or(0, |s| s.renderer.scene().manifest.world.seed)
    }

    /// Der gemerkte Blick (F4), `anew`: diesen merken (Shift+F4). Der Strich endet: Er zöge sonst quer
    /// über die Insel mit.
    fn recall(&mut self, anew: bool) {
        let (seed, now) = (self.island(), self.shown_year());
        self.end_stroke();
        self.views += 1;
        let Some(s) = &self.shown else { return };
        let done = if anew {
            self.camera.mark(seed, now, &s.ground);
            Recall::Set
        } else {
            self.camera.recall(seed, now, &s.ground)
        };
        use crate::ui::format::{since, years};
        let about = if done == Recall::Set { About::Event } else { About::View(self.views) };
        let text = match done {
            Recall::Set => format!("Blick gemerkt, Jahr {}. F4 führt von überall dorthin", years(now)),
            Recall::There(then) => format!("Gemerkter Blick{}. F4 führt zurück", since(then, now)),
            Recall::Here(then) => format!("Schon am gemerkten Blick{}", since(then, now)),
            Recall::Back => "Wieder da, wo du warst".into(),
        };
        self.note(text, false, about);
    }

    pub fn preset(&mut self, index: usize, jump: bool) {
        let Some(s) = &self.shown else { return };
        let aspect = self.size[0] as f32 / self.size[1] as f32;
        if let Err(e) = self.camera.preset(&PRESETS[index], s.renderer.scene(), &s.ground, aspect, jump) {
            self.tell(format!("Ansicht {}: {e:#}", crate::camera::NAMES[index]), true);
        }
    }

    /// Nächste Lichtstimmung; nach der letzten wieder das Licht vom Start.
    fn next_mood(&mut self) {
        self.mood = mood_after(&self.base, self.mood);
        self.set_weather();
        let name = self.mood.checked_sub(1).map_or("wie beim Start", |k| KEY_MOODS[k]);
        self.tell(format!("Licht: {name}"), false);
    }

    /// Nächste Windstärke; nach der letzten wieder der Wind, den das Licht mitbringt.
    fn next_wind(&mut self) {
        self.wind = (self.wind + 1) % (KEY_WINDS.len() + 1);
        self.set_weather();
        let name = self.wind.checked_sub(1).map_or("normal", |k| KEY_WINDS[k].0);
        self.tell(format!("Wind: {name}"), false);
    }

    /// Zwischenbilder (`crate::twice`): 0 = aus, 1 = an. Nur zum Vergleichen: 2 = ein einzelnes rechnet MetalFX, auch über
    /// einen Wechsel des Weltstands hinweg, 3 = immer 40 echte und 120 gezeigte.
    pub fn between(&self) -> f32 {
        self.between
    }

    /// Zwischenbilder an und aus, für diese Sitzung. Wer das tut, erfährt auch, ob sie laufen.
    pub fn toggle_between(&mut self) {
        self.pictures = Some(Pictures::default());
        let on = if self.between > 0.0 { 0.0 } else { self.base.get("between").max(1.0) };
        let what = self.set_between(on);
        self.note(what, false, About::Pictures);
    }

    fn set_between(&mut self, value: f32) -> String {
        self.between = value;
        // Neue Weltstände bringen gleich mit, was MetalFX vom Renderer braucht.
        self.worker.switches.set("between", (value == 2.0).into()).expect("Schalter der Zwischenbilder");
        self.without = Why::Building;
        let what = format!("Zwischenbilder {}", if value > 0.0 { "an, sobald sie hineinpassen" } else { "aus" });
        self.journal.event(what.clone());
        what
    }

    fn extra(&self) -> Option<Extra> {
        let pace = self.pace.as_ref().filter(|_| self.between > 0.0)?;
        let (later, real) = (pace.later()?, 1000.0 / pace.governor().interval());
        let shown = real * (pace.governor().between() + 1) as f64;
        let [real, shown, later] = [real, shown, later].map(|v| v.round() as u32);
        Some(Extra { real, shown, later })
    }

    /// Weshalb keine laufen, und ob das eine Meldung wert ist. Strich und Ruhe kommen ohne sie aus.
    fn lack(&self) -> (&'static str, bool) {
        let pace = self.pace.as_ref().map_or(Lack::Free, Pace::lack);
        let why = match self.without {
            Why::Room if matches!(pace, Lack::Free | Lack::Screen) => Why::Room,
            Why::Room if self.stroking() => Why::Stroke,
            Why::Room if self.resting() => Why::Still,
            why => why,
        };
        (notice::lack(why, pace), matches!(why, Why::Room | Why::Unsupported | Why::Gap))
    }

    /// Nach jeder Runde. Zwischenbilder kosten Bedienung, und das soll niemand nur spüren: Gehen sie an oder auf eine
    /// andere Stufe, steht es im Bild. Bleiben sie aus, steht da, warum. Laufen sie nur ab Werk, sagen es allein Hilfe
    /// und Protokoll.
    pub fn announce(&mut self, verdict: Verdict) {
        if let Verdict::Real(why) = verdict {
            self.without = why;
        }
        let state = match (self.extra(), verdict) {
            (Some(extra), Verdict::Between) => Ok(extra),
            (None, Verdict::Real(_)) => {
                let (why, matters) = self.lack();
                Err(matters.then_some(why))
            }
            _ => return,
        };
        // Vor anderen Meldungen wartet sie.
        if self.standing().is_some_and(|t| t.about != About::Pictures) {
            return;
        }
        if let Some(text) = self.pictures.as_mut().and_then(|p| p.news(state, Instant::now())) {
            self.note(text, false, About::Pictures);
        }
    }

    /// Es gibt keine.
    pub fn refuse_between(&mut self, why: String) {
        self.between = 0.0;
        let why = format!("Keine Zwischenbilder: {why}");
        match self.pictures {
            Some(_) => self.tell(why, true),
            None => self.journal.write(&format!("FEHLER {why}")),
        }
    }

    /// Beim Start. `asked`: Der Schalter steht in der Befehlszeile. Sonst gilt die Vorgabe, und Meldungen bleiben aus.
    pub fn begin_between(&mut self, asked: bool) {
        let value = self.base.get("between");
        if value > 0.0 && asked {
            self.toggle_between();
        } else if value > 0.0 {
            let what = self.set_between(value);
            self.journal.write(&what);
        }
    }

    /// Wer das gezeigte Bild zeichnet, `None` beim Ladebild.
    pub fn renderer(&self) -> Option<&Renderer> {
        self.shown.as_ref().map(|s| &s.renderer)
    }

    /// Schalter vom Start (`--set`).
    pub fn switch(&self, name: &str) -> f32 {
        self.base.get(name)
    }

    /// Ohne Ring formt nichts: Ein laufender Strich endet, und der nächste Druck holt den Ring nur zurück (`press`).
    fn toggle_rim(&mut self) {
        self.show_rim = !self.show_rim;
        if !self.show_rim {
            self.end_stroke();
        }
        self.tell(
            if self.show_rim { "Pinselring an" } else { "Pinselring aus, B oder ein Klick zeigt ihn wieder" },
            false,
        );
    }

    /// Druck der linken Maustaste im Gelände. Im Himmel und neben der Welt steht kein Ring, dort beginnt auch kein
    /// Strich: Er formte, sobald der Zeiger beim Ziehen Land trifft.
    pub fn press(&mut self) {
        if !self.show_rim {
            self.toggle_rim();
        } else if self.pointer().is_some() {
            self.begin_stroke();
        }
    }

    /// Ein Stand, der noch gebaut wird, bekommt es beim Eintreffen (`receive`).
    fn set_weather(&mut self) {
        let weather = weather(&self.base, self.mood, self.wind);
        let ready = self.ready.as_mut().map(|b| &mut b.renderer.switches);
        let shown = self.shown.as_mut().map(|s| &mut s.renderer.switches);
        for switches in shown.into_iter().chain(ready).chain([&mut self.worker.switches]) {
            copy_weather(switches, &weather);
        }
        // Ob ein Stand regnen kann, entscheidet sich beim Bau (`SHOWER_BUILT`). Käme er trocken zur Welt, fehlte der
        // Regen, wenn L wieder beim Licht vom Start ankommt.
        self.worker.switches.set("shower", self.base.get("shower")).expect("Schalter des Schauers");
    }

    pub fn reload_shaders(&mut self) {
        let Some(s) = &mut self.shown else { return };
        // Auch hier entscheidet der Start, ob der Regen in die Shader kommt (`set_weather`).
        let switches = &mut s.renderer.switches;
        let rain = switches.get("shower");
        switches.set("shower", self.base.get("shower")).expect("Schalter des Schauers");
        let done = s.renderer.reload_shaders(&self.gpu);
        s.renderer.switches.set("shower", rain).expect("Schalter des Schauers");
        match done {
            Ok(()) => {
                self.journal.event("Shader neu geladen");
                self.journal.say("Shader neu geladen");
            }
            Err(e) => {
                self.journal.error(format_args!("Shader: {e:#}"));
                self.tell("Shader fehlerhaft, die alten bleiben", true);
            }
        }
    }

    /// Nimmt das Gelände Hiebe an? Sonst verfallen sie: auf eine Welt, die gerade getauscht wird, nach
    /// „Beenden“, und solange die Kamera zu einer Ansicht fährt.
    fn takes_strokes(&self) -> bool {
        self.worlds.closed().is_none() && !self.worlds.leaving() && !self.camera.travelling()
    }

    pub fn begin_stroke(&mut self) {
        if self.shown.is_some() && self.takes_strokes() && self.stroke.is_none() {
            self.stroke = Some(tools::Stroke::new());
            // Auch ein Klick, der kürzer als ein Bild ist, wirkt.
            self.dab(1.0 / 60.0);
        }
    }

    pub fn end_stroke(&mut self) {
        if let Some(end) = self.stroke.take().and_then(tools::Stroke::end) {
            self.source.send(end);
            self.last_stroke = Some(LastStroke { ended: Instant::now(), state: None });
        }
    }

    /// Der Zeiger war eben nicht auf dem Gelände: Der Strich geht dort nicht durch.
    pub fn lift_stroke(&mut self) {
        if let Some(stroke) = &mut self.stroke {
            stroke.lift();
        }
    }

    fn dab(&mut self, dt: f32) {
        let (at, below, cell) = (self.pointer(), self.height_below(), self.cell());
        let set = Setting { tool: self.effective(), radius: self.radius, strength: self.strength };
        let sight = self.sight();
        let under = self.stroke.as_ref().and_then(|s| self.hit(s.sight?));
        let Some(stroke) = &mut self.stroke else { return };
        let Some(p) = at else { return stroke.lift() };
        stroke.touched = stroke.touched.or(below);
        if let Some(u) = under {
            stroke.drift(Vec2::new(u.x, u.z));
        }
        stroke.sight = sight;
        let ground = self.shown.as_ref().map(|s| &s.ground);
        let seen = |at: Vec2| sight.zip(ground).is_none_or(|((eye, _), g)| g.sees(eye, at));
        let dabs = stroke.dabs(set, Vec2::new(p.x, p.z), cell, dt, seen);
        for command in stroke.commands(dabs) {
            self.worlds.touch();
            if command == Command::StrokeBegin {
                self.waiting.get_or_insert(Pending { begun: Instant::now(), height: false });
            }
            self.source.send(command);
        }
    }

    /// Höhe unter dem Zeiger in der Simulation (Sim-Einheiten) und im Bild (Welt-Y), `None` =
    /// kein Gelände. Für die Simulation zählt ihr neuester Stand, nicht der gezeigte: Sie ist im
    /// Zeitraffer voraus, und „Einebnen" auf die ältere Höhe risse dort ein Loch, wo sich das
    /// Land inzwischen gehoben hat.
    fn height_below(&self) -> Option<(f32, f32)> {
        let (p, s) = (self.pointer()?, self.shown.as_ref()?);
        let w = &s.renderer.scene().manifest.world;
        let at = (Vec2::new(p.x, p.z) - Vec2::from(w.grid_origin)) / w.cell;
        Some((tools::sample(s.clock.last(), w.n, at), p.y))
    }

    /// Zeigt das Bild den Pinsel? Wer zuschaut, sieht ihn nur, solange er zielt oder malt.
    fn aiming(&self) -> bool {
        self.takes_strokes() && (self.stroke.is_some() || !self.watching || self.moved.elapsed() < AIMING)
    }

    /// Vergeht gerade Zeit, im Zeitraffer oder im Zeitsprung?
    pub fn passing(&self) -> bool {
        self.running || self.worlds.jump().is_some()
    }

    /// Hält ein Strich den nächsten Weltstand zurück? In der Pause ja, dort hat ihn der Strich
    /// schon überholt. Läuft die Zeit, fehlte dem Bild sonst nach langem Malen der Nachschub.
    fn held(&self) -> bool {
        self.stroke.is_some() && !self.rolling()
    }

    /// Punkt der gezeigten Fläche unter dem Mauszeiger, `None` auch über der Oberfläche.
    pub fn pointer(&self) -> Option<Vec3> {
        if let (Some(at), Some(s)) = (self.aim, &self.shown) {
            return Some(Vec3::new(at.x, s.ground.at(at), at.y));
        }
        self.hit(self.sight()?)
    }

    /// Strahl (Auge, Richtung), mit dem der Spieler zielt; ohne Zeiger im Gelände keiner.
    fn sight(&self) -> Option<(Vec3, Vec3)> {
        self.ray(self.cursor.filter(|_| !self.covered && self.aim.is_none())?)
    }

    /// Strahl durch diesen Ort des Bilds (Pixel).
    fn ray(&self, cursor: Vec2) -> Option<(Vec3, Vec3)> {
        let camera = self.eye.unwrap_or(self.camera.camera(&self.shown.as_ref()?.ground));
        Some((camera.position(), camera.ray(cursor.into(), self.size)))
    }

    /// Das Bild am Schirm zeigt die Welt aus dieser Kamera, `None` = aus der jetzigen. Mit Zwischenbildern ist die
    /// schon weiter, gezielt wird aber auf das, was zu sehen ist.
    pub fn look(&mut self, eye: Option<renderer::Camera>) {
        self.eye = eye;
    }

    /// Pause, und die Kamera steht seit dem vorigen Bild.
    pub fn resting(&self) -> bool {
        !self.rolling() && self.view.1 > 0.0
    }

    /// Wo er die gezeigte Fläche trifft.
    fn hit(&self, (eye, ray): (Vec3, Vec3)) -> Option<Vec3> {
        let s = self.shown.as_ref()?;
        let world = &s.renderer.scene().manifest.world;
        // Null: Das Auge ist im Flug unter dem Boden. Ein Klick formte sonst dort, wo es steht, egal wohin er zeigt.
        let p = eye + ray * s.ground.trace(eye, ray, world.world_size * 6.0).filter(|&t| t > 0.0)?;
        // Neben dem Gitter liegt nur Meer.
        let edge = world.world_size * 0.5;
        (p.x.abs() <= edge && p.z.abs() <= edge).then_some(p)
    }

    /// Es gibt gerade kein Bild.
    pub fn suspend(&mut self) {
        self.journal.suspend();
    }

    /// Niemand sieht das Bild, oder wieder jemand. Ohne Bild steht die Anzeigezeit: Liefe die
    /// Simulation weiter, staute sie je Takt 2 MB Höhen auf (in zehn Minuten 5 GB), und das Bild
    /// jagte ihr danach mit doppeltem Tempo hinterher.
    pub fn hide(&mut self, hidden: bool) {
        self.suspend();
        if std::mem::replace(&mut self.hidden, hidden) != hidden {
            self.journal.write(if hidden { "Fenster nicht zu sehen, die Welt wartet" } else { "Fenster zu sehen" });
            self.feed();
        }
    }

    /// Bewegt sich gerade etwas, das jemand sehen will: Zeitraffer, Strich, Zeitsprung oder eine neue
    /// Welt? Nach einem endgültigen Fehler kommt keine mehr.
    pub fn active(&self) -> bool {
        let coming = self.failed.is_none() && !self.settled();
        self.rolling() || self.stroke.is_some() || !self.worlds.free() || coming
    }

    /// Gleich nach einem Bild: Was hier abgeholt wird, geht vom Warten ab statt vom nächsten Bild. Im Strich holt erst das
    /// nächste Bild ab, nach dem Hieb (`strike_then_receive`).
    pub fn receive_after_frame(&mut self) {
        if self.stroke.is_none() {
            self.receive();
        }
    }

    /// Erst der Hieb, dann die Pakete: Gezielt ist er auf den Boden des letzten Bilds. An wandernden Ufern
    /// (`Ground::local`) steht der Boden mit dem Paket schon so, wie ihn der vorige Hieb hinterließ.
    fn strike_then_receive(&mut self, gap: Duration) {
        if self.stroke.is_some() {
            self.dab(gap.as_secs_f32());
        }
        let since = Instant::now();
        self.receive();
        self.journal.stage("Pakete und Tausch", since.elapsed());
        self.feed();
    }

    /// Ein Bild, begonnen bei `now`; davon ging `waited` für die Fensterfläche drauf.
    pub fn frame(
        &mut self,
        now: Instant,
        waited: Duration,
        view: &wgpu::TextureView,
        taken: &dyn Fn(Vec2, Vec2) -> bool,
    ) {
        let gap = self.begin(now);
        self.journal.stage("Warten auf die Bildfläche", waited);
        let Some(painted) = self.picture(gap, view, Ask::default()) else { return };
        self.ring(view, &painted.camera, painted.pointer, taken, None);
        self.proceed(&painted.camera);
    }

    /// Schließt das vorige Bild ab. Liefert seine Dauer.
    pub fn begin(&mut self, now: Instant) -> Duration {
        self.journal.begin(now).unwrap_or(Duration::from_millis(16))
    }

    /// Die Welt ohne Pinselring und Oberfläche, `gap` nach dem vorigen Bild. `None`: Es gibt noch keine, zu sehen ist
    /// das Ladebild.
    pub fn picture(&mut self, gap: Duration, view: &wgpu::TextureView, ask: Ask) -> Option<Painted> {
        self.log.frame(gap, !self.builds.is_empty());
        self.journal.building(!self.builds.is_empty());
        self.strike_then_receive(gap);
        self.write_log();
        let dt = gap.as_secs_f32().min(MAX_DT);
        let Some(s) = &mut self.shown else {
            self.time += dt;
            self.brush.loading(&self.gpu, view, self.size, self.scale, self.time);
            return None;
        };
        self.time += dt;
        s.clock.step(dt.into(), self.running, SPEEDS[self.speed]);
        s.follow(false);
        let rolling = s.clock.rolling(self.running);
        let late = rolling && s.clock.settled() && !self.prepared;
        if late && !std::mem::replace(&mut self.late, late) {
            self.journal.event("Anzeigezeit ohne nächsten Stand");
        }
        self.late = late;
        self.camera.step(self.drive, &s.ground, dt);
        let camera = self.camera.camera(&s.ground);
        *self.worker.view.lock().unwrap() = Some(camera);
        let pointer = self.aimed(&camera, self.cursor);
        let held = self.held();
        let s = self.shown.as_mut().expect("eben geprüft");

        // Der Blick liegt auf dem Pinsel, sonst auf der Bildmitte.
        let reach = match pointer {
            Some(p) => (p - camera.position()).dot(camera.forward()),
            None if self.camera.flying() => s.ground.hit(camera.position(), camera.forward(), 400.0),
            None => self.camera.orbit.dist,
        };
        self.reach = approach(self.reach, reach, dt);

        // Im Zeitraffer fließt das Wasser analytisch. Sonst läuft die Strömungssimulation auch
        // im Strich weiter: Der nächste Stand übernimmt ihre Strömung (`Renderer::continue_from`).
        let still = !rolling;
        let _ = s.renderer.switches.set("water_sim", if still { self.water_sim } else { 0.0 });
        // Ein Abpraller trägt fast alles, die übrigen kosten auf einer langsamen GPU je Stand 200 ms: Dort kommen sie erst,
        // wenn die Welt steht.
        let bounces = self.base.get("gi_bounce");
        let weak = s.renderer.timer.as_ref().is_some_and(GpuTimer::slow);
        if let Some(p) = &mut self.pace {
            p.weak(weak);
        }
        let hasty = rolling && weak;
        let _ = s.renderer.switches.set("gi_bounce", if hasty { bounces.min(1.0) } else { bounces });
        let clouds = self.base.get("cloud_steps");
        let _ = s.renderer.switches.set("cloud_steps", if hasty { clouds.min(0.5) } else { clouds });
        // Eine andere Welt soll schnell da sein.
        scene::spare_power(hasty && self.worlds.free());
        let _ = s.renderer.switches.set("between", ask.moved.into());
        s.renderer.halves = ask.halves;

        let view_now = camera.world_from_camera;
        self.view = if view_now == self.view.0 { (view_now, self.view.1 + dt) } else { (view_now, 0.0) };
        // Was steht, soll scharf sein; im Zeitraffer, in der Fahrt und im Strich zählt der Takt.
        let still = !rolling && self.view.1 > STILL && self.settled();
        if let Some(p) = &mut self.pace
            && p.rest(still)
        {
            let g = p.governor();
            let what = if still { "Ruhe" } else { "Bewegung" };
            self.journal.write(&format!("Auflösung {}, Takt {:.1} ms ({what})", g.scale(), g.interval()));
        }
        let s = self.shown.as_mut().expect("eben geprüft");
        // Scheibe, Nachzug des Lichts und Relief-Fenster teilen sich die Zeit eines Bilds.
        let computes = (self.ready.is_some() && !self.prepared) || self.worker.asking().is_some();
        let sliced = computes && !held;
        // Im Zeitraffer hat das Licht bis zur nächsten Scheibe Zeit, da soll es kein Bild verzögern.
        s.renderer.share = match &self.pace {
            Some(p) if sliced || !hasty => share(s.renderer.timer.as_ref(), p.governor().interval()),
            _ => 1.0,
        };
        let lighting = self.since_swap <= light_frames(&s.renderer);
        s.renderer.field_ms = if sliced || lighting { CATCH_UP_MS } else { f32::INFINITY };
        let started = Instant::now();
        s.renderer.set_scale(self.pace.as_ref().and_then(Pace::scale));
        s.renderer.render(&self.gpu, &camera, self.time, dt, view);
        self.half = Some(started);
        self.drawn =
            Drawn { state: self.log.takeovers(), settle: s.renderer.frame_uniforms().settle.x, year: s.clock.now() };
        if !ask.halves {
            self.complete();
        }
        let s = self.shown.as_ref().expect("eben geprüft");
        let timer = s.renderer.timer.as_ref();
        self.journal.rendered(&s.renderer.trace, timer.map(|t| t.serial()));
        if let Some(t) = timer {
            let times = t.collect_numbered(&self.gpu.device, &self.gpu.queue);
            if let Some(p) = &mut self.pace {
                p.begun(t.serial());
                if p.measured(t.take_ends()) {
                    regulated(&mut self.journal, p);
                }
                let [w, h] = [s.renderer.internal_size()[1], s.renderer.size()[1]];
                self.journal.paced(&p.take_shown(), p.period(), w as f32 / h as f32);
            }
            self.journal.gpu(times);
        }
        let moment = Moment {
            camera,
            reach: self.reach,
            size: self.size,
            world: s.stamp.world,
            state: s.stamp.state,
            running: self.running,
            speed: self.speed,
            jumping: self.worlds.jump().is_some(),
            stroking: self.stroke.is_some(),
            strikes: self.strikes,
            still,
            follows: s.renderer.follows(),
            gap: gap.as_secs_f32(),
        };
        Some(Painted { camera, pointer, moment })
    }

    /// Was die GPU neben den Szenen fertig hat (`Flow::take_times`), für den Takt.
    pub fn composed(&mut self, parts: Vec<(Work, Done)>) {
        if let Some(p) = &mut self.pace
            && p.composed(parts)
        {
            regulated(&mut self.journal, p);
        }
    }

    /// Reicht ein, was vom letzten Bild noch fehlt.
    pub fn complete(&mut self) {
        let Some(started) = self.half.take() else { return };
        if let Some(s) = &mut self.shown {
            s.renderer.finish(&self.gpu);
        }
        self.log.submitted(&self.gpu, started);
    }

    /// Was der Pinsel in einem Bild aus dieser Kamera trifft, `None` = nichts oder er ist nicht zu sehen. `cursor` =
    /// [`Game::cursor`] oder ein Ort davor.
    pub fn aimed(&self, camera: &renderer::Camera, cursor: Option<Vec2>) -> Option<Vec3> {
        let through = |at: Vec2| self.hit((camera.position(), camera.ray(at.into(), self.size)));
        if self.sizing
            && let Some(p) = through(Vec2::new(self.size[0] as f32, self.size[1] as f32) * 0.5)
        {
            return Some(p);
        }
        if !self.aiming() {
            None
        } else if self.aim.is_some() {
            self.pointer()
        } else {
            through(cursor.filter(|_| !self.covered)?)
        }
    }

    /// Der Pinselring auf ein Bild aus dieser Kamera, `pointer` nach [`Game::aimed`], gemessen mit `timer`.
    pub fn ring(
        &mut self,
        view: &wgpu::TextureView,
        camera: &renderer::Camera,
        pointer: Option<Vec3>,
        taken: &dyn Fn(Vec2, Vec2) -> bool,
        timer: Option<&GpuTimer>,
    ) {
        let tool = self.effective();
        if let Some(p) = pointer.filter(|_| self.show_rim)
            && let Some(s) = &self.shown
        {
            let scene = s.renderer.scene();
            let w = &scene.manifest.world;
            let grid = |at: Vec2| (at - Vec2::from(w.grid_origin)) / w.cell;
            // Unter dem Gletscher bewegt kein Werkzeug das Bett (`Terrain.underIce`).
            let ice = scene.buffers.get("sim_ice").map_or(&[][..], |b| &b.bytes);
            let still = |at: Vec2| {
                let c = grid(at).round().clamp(Vec2::ZERO, Vec2::splat((w.n - 1) as f32));
                let k = 4 * (c.y as usize * w.n + c.x as usize);
                ice.get(k..k + 4).is_some_and(|i| bytemuck::pod_read_unaligned::<f32>(i) > tools::ICE)
            };
            let touched = self.stroke.as_ref().and_then(|s| s.touched);
            let (sim, y) =
                touched.unwrap_or_else(|| (tools::sample(s.clock.last(), w.n, grid(Vec2::new(p.x, p.z))), p.y));
            let look = Preview {
                tool,
                strength: self.strength,
                height_scale: w.height_scale,
                cells: Cells { origin: w.grid_origin.into(), cell: w.cell, still: &still },
                taken,
                center: p,
                radius: TOOLS[tool].radius(self.radius, w.cell),
                // Auf dem Meer zählt der Grund, nicht der Wasserspiegel im Bild.
                level: if y > s.ground.sea() { y } else { sim * w.height_scale },
            };
            self.brush.draw(&self.gpu, view, camera, self.size, self.scale, &s.ground, &look, timer);
        }
    }

    /// Nach dem Bild: nächster Weltstand, und ruht nach dem Anhalten alles?
    pub fn proceed(&mut self, camera: &renderer::Camera) {
        self.since_swap = self.since_swap.saturating_add(1);
        self.advance_next(camera);
        // Am Ende des Bilds: Ein Ablauf hört auf, sobald es ruht.
        if let Some((at, year)) = self.paused.filter(|_| self.settled()) {
            self.paused = None;
            let (now, s) = (self.shown_year(), at.elapsed().as_secs_f64());
            self.journal.write(&format!("Pause: ausgerollt in {s:.1} s, Jahr {year:.0} bis {now:.0}"));
        }
    }

    /// Pakete und fertige Stände abholen, nie warten. Auch ohne Bild (Fenster verdeckt)
    /// aufzurufen: Der Ausgang der Simulation fasst nur einige Pakete. Ein volles Paket
    /// wird erst angefordert, wenn das vorige da und verarbeitet ist (`busy`).
    pub fn receive(&mut self) {
        while let Some(packet) = self.source.try_recv() {
            match packet {
                Packet::Fast { stamp, trigger, heights, filled, fields } => {
                    self.meet(stamp);
                    if let Some(l) = self.last_stroke.as_mut().filter(|_| trigger == Trigger::Settled) {
                        // Kommen zwei Enden nacheinander an, hat erst das zweite beide Striche.
                        l.state = Some(stamp.state);
                    }
                    if let Some(s) = self.shown.as_mut().filter(|s| s.stamp.world == stamp.world) {
                        // Neue Höhen zu einem Jahr, das schon da ist, stehen sofort im Bild.
                        if stamp.year <= s.clock.last_year() && s.clock.last()[..] != heights[..] {
                            self.strikes += 1;
                        }
                        // Die letzten Hiebe stecken erst im Paket am Strichende.
                        if matches!(trigger, Trigger::Stroke | Trigger::Settled) {
                            let scale = s.renderer.scene().manifest.world.height_scale;
                            add_cut(&mut self.cut, s.clock.last(), &heights, scale);
                            let n = s.renderer.scene().manifest.world.n;
                            if let Some(stroke) = Stroke::between(n, s.clock.last(), &heights) {
                                // Sonst kopierte der Strich die Felder, die der Zeiger noch hält.
                                s.ground.local = None;
                                s.renderer.strike(&stroke, false);
                                // Vor dem nächsten Bild kann schon der nächste Druck kommen.
                                s.ground.local = s.renderer.local_ground(s.clock.settle());
                                let whole = match self.strokes.pop_if(|_| !self.parted) {
                                    Some((_, before)) => before.and(&stroke),
                                    None => stroke,
                                };
                                self.strokes.push((stamp.state, whole));
                                self.parted = false;
                            }
                        }
                        let shape = heights.clone();
                        s.clock.push(stamp.year, heights);
                        if self.worlds.jump().is_some() && stamp.year > s.clock.now() {
                            s.clock.leap();
                        }
                        // Solange die Anzeigezeit läuft, liegt das Wasser der Simulation in der Zukunft des
                        // Bilds: Gegen den gezeigten Stand gehalten, spränge es in der ganzen Welt voraus und
                        // läge auf Boden, den es noch nicht gibt. Den Strich trägt dann allein das Gelände,
                        // sein Wasser gleitet mit dem Stand herein, der ihn enthält.
                        if let Some(filled) = filled.filter(|_| !s.clock.rolling(self.running)) {
                            let water = StrokeWater { stamp, heights: shape, filled, fields };
                            water.show(s, self.time, &self.journal);
                            self.water = Some(water);
                            self.strikes += 1;
                        }
                    } else {
                        self.early = Some((stamp, heights));
                    }
                    if trigger == Trigger::JumpEnd {
                        self.worlds.jump_ended(&self.facts());
                    }
                    if let Some(w) = self.waiting.as_mut().filter(|w| !w.height && trigger != Trigger::Timelapse) {
                        w.height = true;
                        self.log.touched = Some(w.begun);
                    }
                }
                Packet::Full { stamp, mut scene, .. } => {
                    self.meet(stamp);
                    self.requested = false;
                    if self.shown.as_ref().is_some_and(|s| s.stamp.world != stamp.world) {
                        // Ein Strich endet mit seiner Welt.
                        (self.last_stroke, self.stroke, self.waiting) = (None, None, None);
                    }
                    let same = self.shown.as_ref().filter(|s| s.stamp.world == stamp.world);
                    // Ein volles Paket enthält alle Hiebe der Pakete vor ihm.
                    let cut = std::mem::take(&mut self.cut);
                    let parted = std::mem::replace(&mut self.parted, true);
                    let struck = same.and(self.strokes.last()).filter(|_| !parted).map(|(_, s)| over_grid(s, &scene));
                    if same.is_some() {
                        attach(&mut scene, "cut", &cut);
                        attach(&mut scene, "struck", &struck.unwrap_or_default());
                    }
                    let carry = same.map(|s| s.renderer.carry());
                    if self.shown.is_some() {
                        // Im Zeitraffer und beim Ausrollen fließt das Wasser analytisch: Der gezeigte Stand hält noch
                        // seinen Vorgänger, daneben ist auf einer schwachen GPU für die Strömung kein Platz. Sie kommt,
                        // wenn die Welt steht.
                        let later = carry.is_some() && self.rolling() && self.weak();
                        let sim = if later || self.dry { 0.0 } else { self.water_sim };
                        self.worker.switches.set("water_sim", sim).expect("Schalter der Strömung");
                    }
                    self.builds.push_back((stamp, cut));
                    self.worker.build(stamp, scene, self.size, carry, self.shown.is_none());
                }
                Packet::Halted => self.halting = self.halting.saturating_sub(1),
                Packet::Saved { path, bytes } => {
                    self.journal.say(format!("gespeichert: {}", path.display()));
                    self.worlds.saved(bytes, &self.facts());
                }
                Packet::Error(what, e) => {
                    let ends = match what {
                        Failed::Thread => {
                            // Auch kein Schritt mehr.
                            self.halting = 0;
                            self.worlds.failed(what, String::new(), &self.facts());
                            true
                        }
                        Failed::Full => {
                            // Wie ein gescheiterter Bau: Der nächste wird gleich bestellt.
                            self.requested = false;
                            self.missed() || self.shown.is_none()
                        }
                        // Ohne jede Welt geht nichts weiter.
                        _ => self.latest.is_none(),
                    };
                    if ends {
                        // Kommt nie wieder ein Stand, bleibt das im Bild stehen.
                        self.fail(e);
                    } else {
                        self.journal.say(format!("Fehler: {e}"));
                        self.worlds.failed(what, e, &self.facts());
                    }
                }
            }
            self.carry_out();
        }
        while let Some(built) = self.worker.try_recv() {
            let begun = self.builds.pop_front();
            match built {
                // Eine neue Welt ist schon unterwegs: das hier ist die alte.
                Ok(b) if self.latest.is_some_and(|l| l.world != b.stamp.world) => self.worker.retire(b.renderer),
                Ok(mut b) => {
                    // Die Stimmung kann seit der Bestellung gewechselt haben.
                    copy_weather(&mut b.renderer.switches, &weather(&self.base, self.mood, self.wind));
                    self.journal.event("Bau fertig");
                    (self.prepared, self.slices) = (false, 0);
                    if let Some(old) = self.ready.replace(b) {
                        self.worker.retire(old.renderer);
                    }
                }
                Err(e) => {
                    let current = begun.filter(|(stamp, _)| self.latest.is_some_and(|l| l.world == stamp.world));
                    // Was eine verlassene Welt an Speicher brauchte, sagt nichts über die neue.
                    let left = current.is_none() && e.is::<OutOfMemory>();
                    if let Some((_, cut)) = current {
                        self.regain(&cut);
                    }
                    if left {
                        self.journal.event(format!("{OutOfMemory}, in einer verlassenen Welt"));
                    }
                    if left || e.is::<Abandoned>() {
                        continue;
                    }
                    if e.is::<OutOfMemory>() && self.shown.is_some() {
                        self.out_of_memory();
                        continue;
                    }
                    let e = format!("{e:#}");
                    if self.missed() || self.shown.is_none() || !self.worker.alive() {
                        self.fail(e);
                        continue;
                    }
                    // Der gezeigte Stand trägt die Welt weiter, der nächste wird gleich bestellt.
                    self.journal.say(format!("Fehler: {e}"));
                    self.tell(e, true);
                }
            }
        }
        if self.worker.freed() {
            self.journal.event("alter Stand freigegeben");
        }
        self.abandon_outdated();
        // Eine andere Welt erbt nichts, ihre Höhe, ihr Relief und ihren Bewuchs hat der Worker schon gerechnet.
        let other = |b: &mut Built| self.shown.as_ref().is_none_or(|s| s.stamp.world != b.stamp.world);
        if let Some(b) = self.ready.take_if(other) {
            self.install(b);
        }
        let calm = self.last_stroke.is_none_or(|l| l.ended.elapsed() >= STROKE_PAUSE);
        let resting = self.rolling() || (self.stroke.is_none() && calm);
        // Im Zeitraffer in gleichen Abständen, sonst sofort. Die Uhr einer verlassenen Welt sagt nichts mehr.
        let due =
            !self.running || self.shown.as_ref().is_none_or(|s| self.replaced(s) || s.clock.due(SPEEDS[self.speed]));
        // Entsteht eine andere Welt, kommt ihr erster Stand von selbst. Bestellt käme er ein zweites Mal, ohne den ersten
        // zu kennen.
        let room = self.full.is_none_or(|t| t.elapsed() >= MEMORY_PAUSE);
        if room && self.behind() && due && resting && !self.worlds.coming() && !self.busy() && self.failed.is_none() {
            (self.requested, self.ordered) = (true, Instant::now());
            if let Some(s) = &mut self.shown {
                s.clock.order();
            }
            self.source.send(Command::RequestFull);
        }
        let rests = self.last_stroke.is_none_or(|l| l.ended.elapsed() >= AUTOSAVE_PAUSE);
        let calm = self.shown.is_some() && self.stroke.is_none() && rests;
        self.worlds.tick(calm, &self.facts());
        self.carry_out();
    }

    /// Nach dem Bild: eine Scheibe des nächsten Stands, und ist er fertig, der Tausch.
    /// Die ersten rechnet noch der Worker, sie zählen genauso. Während der Pinsel die Welt hält
    /// (`held`), zeigt `V` die Form.
    fn advance_next(&mut self, camera: &renderer::Camera) {
        let (lit, share) = self
            .shown
            .as_ref()
            .map_or((true, 1.0), |s| (self.since_swap > light_frames(&s.renderer), s.renderer.share));
        let free = !self.held() && lit;
        let (work, asked) = (free && self.ready.is_some(), free && self.worker.asking().is_some());
        let slice = SLICE_MS * share;
        // Von der ersten Scheibe bis zur letzten, auch solange der Worker dazwischen baut: Sonst wechselte die Auflösung
        // mehrmals je Stand.
        let coming = !self.prepared && (self.ready.is_some() || !self.builds.is_empty());
        self.slicing = coming && (self.slicing || asked || work);
        if let Some(p) = &mut self.pace {
            p.background(if self.slicing && free { slice as f64 } else { 0.0 });
        }
        let behind = self.shown.as_ref().is_some_and(|s| s.renderer.catching_up());
        let budget = if behind { slice - CATCH_UP_MS } else { slice };
        if asked {
            self.journal.event("Synthese-Scheibe");
            self.worker.grant(budget);
        }
        let Some(mut b) = self.ready.take_if(|_| work) else { return };
        if self.latest.is_some_and(|l| l.world != b.stamp.world) {
            self.worker.retire(b.renderer);
            return;
        }
        // Im Zeitraffer trägt die Grobform den Strich, bis ein Stand ihn enthält: Verworfene
        // Stände ließen das Bild dort stehen.
        if !self.rolling() && self.outdated(&b.stamp) && self.dropped < MAX_DROPPED {
            self.dropped += 1;
            self.discard(b);
            return;
        }
        if !self.prepared {
            let since = Instant::now();
            // Im Zeitraffer braucht sein erstes Bild die Zellen der Strömung nicht. Beim Ausrollen schon: Bis zum
            // Tausch steht die Welt meist.
            let sim = if self.running { 0.0 } else { self.water_sim };
            let _ = b.renderer.switches.set("water_sim", sim);
            b.renderer.windows_later(self.rolling() && self.weak());
            // Sie misst mit: Danach richtet sich, wie viel die nächste rechnet.
            b.renderer.timer = self.shown.as_mut().and_then(|s| s.renderer.timer.take());
            let advanced = self.gpu.validated(|| Ok(b.renderer.advance(&self.gpu, camera, budget)));
            if let Some(s) = &mut self.shown {
                s.renderer.timer = b.renderer.timer.take();
            }
            match advanced {
                Ok(done) => self.prepared = done,
                Err(e) => {
                    self.discard(b);
                    if e.is::<OutOfMemory>() {
                        self.out_of_memory();
                    } else if self.missed() {
                        self.fail(format!("{e:#}"));
                    } else {
                        self.tell(format!("{e:#}"), true);
                    }
                    return;
                }
            }
            self.journal.stage("Scheibe", since.elapsed());
            self.slices += 1;
            self.journal.event(format!("Scheibe {}", self.slices));
            if let Some(s) = self.shown.as_mut().filter(|s| self.prepared && s.clock.rolling(self.running)) {
                let calm = if s.renderer.timer.as_ref().is_some_and(GpuTimer::slow) { CALM } else { 0.0 };
                s.clock.took(self.ordered.elapsed().as_secs_f64(), calm);
            }
        }
        // Nie zwei Übergänge zugleich.
        let due = self.behind() && self.shown.as_ref().is_none_or(|s| s.renderer.settled());
        if self.prepared && due {
            self.install(b);
        } else {
            self.ready = Some(b);
        }
    }

    /// Gibt es diese Welt in der Simulation nicht mehr?
    fn replaced(&self, s: &Shown) -> bool {
        self.latest.is_some_and(|l| l.world != s.stamp.world)
    }

    /// Fehlt diesem Stand der letzte Strich?
    fn outdated(&self, stamp: &Stamp) -> bool {
        self.last_stroke.is_some_and(|l| l.state.is_none_or(|s| stamp.state < s))
    }

    /// Überholten Stand verwerfen; sein Abtrag geht an den nächsten.
    fn discard(&mut self, b: Built) {
        self.journal.event(format!("Weltstand {}.{} überholt", b.stamp.world, b.stamp.state));
        if let Some(cut) = b.renderer.scene().buffer("cut").ok().and_then(|c| c.f32s().ok()) {
            self.regain(&cut);
        }
        self.prepared = false;
        self.worker.retire(b.renderer);
    }

    /// Abtrag eines Stands, den niemand sehen wird, für den nächsten.
    fn regain(&mut self, cut: &[f32]) {
        self.cut.resize(cut.len().max(self.cut.len()), 0.0);
        self.cut.iter_mut().zip(cut).for_each(|(sum, c)| *sum += c);
    }

    /// Wartet der Worker mit einem Stand, den niemand mehr braucht, bricht er ihn ab; s. `advance_next`.
    fn abandon_outdated(&mut self) {
        let Some(stamp) = self.worker.asking() else { return };
        let other = self.latest.is_some_and(|l| l.world != stamp.world);
        let outdated = !self.held() && !self.rolling() && self.outdated(&stamp) && self.dropped < MAX_DROPPED;
        if other || outdated {
            self.dropped += u32::from(!other);
            self.journal.event(format!("Weltstand {}.{} überholt", stamp.world, stamp.state));
            self.worker.abandon();
        }
    }

    /// Ein Stand der Simulation ist da. Eine andere Welt versucht es wieder sofort und mit Strömung.
    fn meet(&mut self, stamp: Stamp) {
        if self.latest.is_some_and(|l| l.world != stamp.world) {
            (self.dry, self.full) = (false, None);
        }
        self.latest = Some(stamp);
        self.worlds.meet(stamp, Instant::now());
    }

    /// Der nächste Stand fand keinen Platz. Der gezeigte trägt die Welt weiter, und nach `MEMORY_PAUSE` versucht es das
    /// Spiel wieder, so oft es sein muss. Im Bild steht es einmal je Folge. Hatte er eine Strömung, lässt das Spiel erst
    /// einmal nur sie weg: Sie braucht rund 300 MiB, und eine stehende Welt baute sonst ohne Ende an ihr.
    fn out_of_memory(&mut self) {
        self.faults += 1;
        if !self.dry && self.worker.switches.get("water_sim") > 0.0 {
            self.journal.error(format!("{OutOfMemory}: weiter ohne Strömung"));
            self.dry = true;
            return;
        }
        let text = format!("{OutOfMemory}: Die Welt bleibt stehen, bis wieder Platz ist");
        self.journal.say(format!("Fehler: {text}"));
        match self.full.replace(Instant::now()) {
            None => self.tell(text, true),
            Some(_) => self.journal.write(&format!("FEHLER {text}")),
        }
    }

    fn install(&mut self, mut b: Built) {
        // Der Nachfolger übernimmt die Verläufe, an denen der Rest noch schreibt.
        self.complete();
        let started = Instant::now();
        (self.dropped, self.since_swap, self.prepared) = (0, 0, false);
        (self.failed_builds, self.full) = (0, None);
        b.renderer.resize(&self.gpu, self.size);
        self.journal.event(format!("Weltstand {}.{} übernommen", b.stamp.world, b.stamp.state));
        let first = self.shown.is_none();
        let other = self.shown.as_ref().is_some_and(|s| s.stamp.world != b.stamp.world);
        // Der Timer zieht um, seine Bildnummern laufen über die Übernahmen weiter.
        b.renderer.timer = match &mut self.shown {
            Some(old) => {
                let timer = old.renderer.timer.take();
                if let Some(t) = &timer {
                    let slices = t.take_asides();
                    let (sum, most) = (slices.iter().sum::<f64>(), slices.iter().copied().fold(0.0, f64::max));
                    self.journal.write(&format!(
                        "Scheiben: {} gemessen, {sum:.0} ms GPU, längste {most:.1} ms; GPU gegen Schätzung: {}; beim Bau: {}",
                        slices.len(),
                        t.rates(),
                        b.rates
                    ));
                }
                timer
            }
            // Abschaltbar, um seine eigenen Kosten zu messen.
            None if std::env::var_os("RR_GPU_TIMES").is_some_and(|v| v == "0") => None,
            None => GpuTimer::new(&self.gpu.device, &self.gpu.queue),
        };
        let mut clock = None;
        if let Some(old) = self.shown.take() {
            if old.stamp.world == b.stamp.world {
                b.renderer.continue_from(&old.renderer);
                clock = Some(old.clock);
                b.ground.succeed(old.ground);
            }
            self.worker.retire(old.renderer);
        }
        let visible = self.last_stroke.filter(|l| l.state.is_some_and(|s| b.stamp.state >= s));
        // Ein Strich, der noch gehalten wird, begann nach diesem Ende.
        let stroke = visible.and_then(|l| Some((self.waiting.take_if(|w| w.begun <= l.ended)?.begun, l.ended)));
        self.log.installed(&b, started.elapsed(), stroke);
        self.camera.set_world(b.renderer.scene().manifest.world.world_size, other);
        // Die Grobform bleibt beim Tausch stehen: Das gezeigte Jahr läuft einfach weiter.
        let roll = b.renderer.switches.get("pause_rollout") > 0.0;
        let kept = clock.is_some();
        let mut clock = match clock {
            Some(mut c) => {
                c.show(b.stamp.year, self.running);
                c
            }
            None => {
                let base = b.renderer.scene().buffer("heights").and_then(|h| h.f32s()).unwrap_or_default();
                Clock::new(b.stamp.year, base.into())
            }
        };
        clock.roll = roll;
        // Sonst wüsste die Anzeigezeit in der Pause nicht, dass die Simulation weiter ist.
        let newer = |e: &Stamp| e.world == b.stamp.world && e.state > b.stamp.state;
        if let Some((e, heights)) = self.early.take().filter(|(e, _)| newer(e)) {
            clock.push(e.year, heights);
        }
        let mut shown = Shown { stamp: b.stamp, renderer: b.renderer, ground: b.ground, clock, heights: Vec::new() };
        // Fehlt dem neuen Stand ein Strich, steht auch auf dessen Boden sein Fels.
        self.strokes.retain(|(state, _)| kept && *state > shown.stamp.state);
        for (_, stroke) in &self.strokes {
            shown.renderer.strike(stroke, true);
        }
        // Erst jetzt: Der Zeiger braucht den Boden ohne diese Striche.
        shown.follow(true);
        // Fehlt dem neuen Stand der letzte Strich, bekommt er dessen Wasserlauf noch einmal.
        self.water =
            self.water.take().filter(|w| w.stamp.world == shown.stamp.world && w.stamp.state > shown.stamp.state);
        if let Some(w) = &self.water {
            w.show(&mut shown, self.time, &self.journal);
        }
        self.shown = Some(shown);
        if other {
            self.worlds.arrived(&self.facts());
            self.carry_out();
        }
        if first {
            self.water_sim = self.shown.as_ref().map_or(0.0, |s| s.renderer.switches.get("water_sim"));
            self.preset(0, true);
            if let Some(text) = self.greeting.take() {
                self.tell(text, true);
            }
        }
    }

    fn write_log(&mut self) {
        for line in self.log.lines.drain(..) {
            self.journal.write(&line);
            self.journal.say(line);
        }
    }

    /// Zusammenfassung der Sitzung nach stderr und ins Protokoll.
    pub fn finish(&mut self) {
        self.end_stroke();
        self.worlds.finish(&self.facts());
        self.carry_out();
        let failed = self.source.quit();
        failed.iter().for_each(|e| self.journal.error(e));
        self.worlds.ended(failed.is_empty() && self.failed.is_none());
        let report = renderer::memory::report(&self.gpu.device);
        self.journal.write(&report);
        self.log.summary();
        self.write_log();
        self.journal.close();
    }

    /// Wieder kein neuer Stand. `true`: zu oft in Folge, das Spiel gibt auf.
    fn missed(&mut self) -> bool {
        self.failed_builds += 1;
        self.faults += 1;
        self.failed_builds > MAX_FAILED
    }

    /// Meldung zeigen; der alte Stand bleibt stehen, neue werden nicht mehr angefordert.
    fn fail(&mut self, e: String) {
        self.journal.error(&e);
        self.failed.get_or_insert(e);
    }
}

/// Zählt zu `cut`, was zwischen zwei Höhenständen (Sim-Einheiten) abgetragen wurde.
fn add_cut(cut: &mut Vec<f32>, before: &[f32], after: &[f32], scale: f32) {
    if before.len() != after.len() {
        return;
    }
    cut.resize(after.len(), 0.0);
    for (c, (a, b)) in cut.iter_mut().zip(before.iter().zip(after)) {
        *c += (a - b).max(0.0) * scale;
    }
}

/// Ein Strich auf dem ganzen Raster, in Welteinheiten.
fn over_grid(stroke: &Stroke, scene: &scene::Scene) -> Vec<f32> {
    let (n, scale) = (scene.manifest.world.n, scene.manifest.world.height_scale);
    let mut grid = vec![0.0; n * n];
    let wide = stroke.max[0] - stroke.min[0];
    for (row, by) in stroke.by.chunks_exact(wide).enumerate() {
        let from = (stroke.min[1] + row) * n + stroke.min[0];
        grid[from..from + wide].iter_mut().zip(by).for_each(|(sum, by)| *sum = by * scale);
    }
    grid
}

/// Legt der Szene bei, was Striche bewegt haben; haben sie es nicht, fehlt der Puffer. `cut`: Abtrag, bis ihn ein Stand
/// zeigt. `struck`: mit Vorzeichen, seit dem vorigen Stand, auch wenn der verworfen wurde: Seine Höhen kennt
/// `scene::Memory` schon.
fn attach(scene: &mut scene::Scene, name: &str, by: &[f32]) {
    let n = scene.manifest.world.n;
    if by.len() != n * n || by.iter().all(|by| *by == 0.0) {
        return;
    }
    let buffer = scene::Buffer {
        name: name.into(),
        dtype: scene::DType::F32,
        shape: vec![n, n],
        bytes: bytemuck::cast_slice(by).to_vec(),
        source: "frame".into(),
        desc: "Von Strichen bewegt (Welteinheiten)".into(),
    };
    scene.buffers.insert(name.into(), buffer);
}

/// Eine Stufe größer oder kleiner: über 3 in Schritten von 2, darunter von 0,6.
pub fn radius_step(radius: f32, larger: bool) -> f32 {
    let fine = radius < 2.9 || (radius < 3.1 && !larger);
    let step = if fine { 0.6 } else { 2.0 };
    let next = radius + if larger { step } else { -step };
    if next < 3.0 && !fine { 3.0 } else { next }.clamp(*RADIUS.start(), *RADIUS.end())
}

/// `Game::reach` nach `dt` Sekunden, wenn der Blick jetzt auf etwas im Abstand `to` liegt. Streift der Zeiger für ein
/// Bild einen nahen Grat, gälte eine schnelle Fahrt sonst als Schnitt.
fn approach(reach: f32, to: f32, dt: f32) -> f32 {
    reach + (to - reach) * (1.0 - (-dt / 0.15).exp())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    #[cfg(feature = "bridge")]
    use std::time::SystemTime;

    use super::*;
    use crate::camera::LENS;
    use crate::saves::tests::{Dir, world};
    use glam::Mat4;
    use renderer::between::{Means, Plan, judge};

    /// Ein mit G gewählter Wind bleibt, wenn L das Licht wechselt. Ohne Wahl weht der Wind der Stimmung.
    #[test]
    fn a_chosen_wind_outlasts_a_new_mood() {
        let base = renderer::default_switches();
        let wind = |mood: &str, wind: usize| {
            let mood = match mood {
                "" => 0,
                name => 1 + KEY_MOODS.iter().position(|m| *m == name).unwrap(),
            };
            let mut shown = base.clone();
            copy_weather(&mut shown, &weather(&base, mood, wind));
            WIND_SWITCHES.map(|name| shown.get(name))
        };
        let still = KEY_WINDS.iter().position(|w| w.0 == "still").unwrap();
        for mood in ["", "nachmittag", "abend", "morgen", "sturm", "tag"] {
            assert_eq!(wind(mood, still + 1), KEY_WINDS[still].1, "{mood}");
        }
        let start = WIND_SWITCHES.map(|name| base.get(name));
        assert_eq!([wind("", 0), wind("morgen", 0)], [start; 2]);
        assert!(wind("sturm", 0)[0] > start[0]);
    }

    /// Jeder Druck auf L ändert das Licht: Die Stimmung vom Start kommt nicht noch einmal unter ihrem Namen.
    #[test]
    fn every_press_changes_the_light() {
        for started in ["nachmittag", "abend", "tag", "gegenlicht"] {
            let mut base = renderer::default_switches();
            set_mood(&mut base, started).unwrap();
            let (mut mood, mut seen) = (0, vec![weather(&base, 0, 0).values().to_vec()]);
            loop {
                mood = mood_after(&base, mood);
                if mood == 0 {
                    break;
                }
                let now = weather(&base, mood, 0).values().to_vec();
                assert!(!seen.contains(&now), "{} nach dem Start mit {started}", KEY_MOODS[mood - 1]);
                seen.push(now);
            }
            assert_eq!(seen.len(), KEY_MOODS.len() + usize::from(!KEY_MOODS.contains(&started)), "{started}");
        }
    }

    /// Mit welcher Stimmung das Spiel auch begann, L zeigt danach jede so, wie sie allein aussieht.
    #[test]
    fn moods_do_not_mix() {
        for started in ["nachmittag", "morgen", "schauer"] {
            let mut base = renderer::default_switches();
            set_mood(&mut base, started).unwrap();
            let mut shown = base.clone();
            for (k, mood) in KEY_MOODS.iter().enumerate() {
                let mut alone = renderer::default_switches();
                set_mood(&mut alone, mood).unwrap();
                copy_weather(&mut shown, &weather(&base, k + 1, 0));
                assert_eq!(shown.values(), alone.values(), "{mood} nach {started}");
            }
            copy_weather(&mut shown, &weather(&base, 0, 0));
            assert_eq!(shown.values(), base.values(), "zurück zu {started}");
        }
    }

    /// Nur Absenken zählt, über mehrere Pakete summiert; ohne Abtrag fehlt der Puffer.
    #[test]
    fn the_cut_sums_what_strokes_removed() {
        let dir = std::env::temp_dir().join(format!("riversim-cut-{}", std::process::id()));
        scene::synth::write(&dir, 16).unwrap();
        let mut scene = scene::Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let mut cut = Vec::new();
        let level = |h: f32| {
            let mut v = vec![0.5; 256];
            v[7] = h;
            v
        };
        add_cut(&mut cut, &level(0.5), &level(0.6), 24.0);
        attach(&mut scene, "cut", &cut);
        assert!(!scene.buffers.contains_key("cut"));
        add_cut(&mut cut, &level(0.6), &level(0.5), 24.0);
        add_cut(&mut cut, &level(0.5), &level(0.4), 24.0);
        attach(&mut scene, "cut", &cut);
        let got = scene.buffer("cut").unwrap().f32s().unwrap();
        assert!((got[7] - 4.8).abs() < 1e-4 && got.iter().sum::<f32>() == got[7], "{}", got[7]);
    }

    /// Simulation, deren Pakete der Test selbst schickt.
    struct Fed(std::sync::mpsc::Receiver<Packet>);

    impl WorldSource for Fed {
        fn send(&mut self, _: Command) {}

        fn try_recv(&mut self) -> Option<Packet> {
            self.0.try_recv().ok()
        }
    }

    /// Dieselbe, die dazu ihre Befehle festhält.
    struct Noted(Fed, Arc<std::sync::Mutex<Vec<Command>>>);

    impl WorldSource for Noted {
        fn send(&mut self, command: Command) {
            self.1.lock().unwrap().push(command);
        }

        fn try_recv(&mut self) -> Option<Packet> {
            self.0.try_recv()
        }
    }

    /// Simulation, die nur festhält, welches Tempo sie fahren soll.
    #[derive(Default, Clone)]
    struct Rates(Arc<std::sync::Mutex<Vec<f64>>>);

    impl WorldSource for Rates {
        fn send(&mut self, command: Command) {
            if let Command::Rate(rate) = command {
                self.0.lock().unwrap().push(rate);
            }
        }

        fn try_recv(&mut self) -> Option<Packet> {
            None
        }
    }

    /// Ohne Bild steht die Anzeigezeit, also muss auch die Simulation warten.
    #[test]
    fn the_world_waits_while_nobody_sees_the_window() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let format = renderer::Offscreen::FORMAT;
        let gpu = Arc::new(Gpu::headless().unwrap());
        let worker = Worker::start(gpu.clone(), renderer::default_switches(), renderer::resources::shaders(), format);
        let log = std::env::temp_dir().join(format!("riversim-verdeckt-{}.log", std::process::id()));
        let rates = Rates::default();
        let source = Box::new(rates.clone());
        let mut game = Game::new(gpu, source, worker, format, [64, 36], 1.0, Journal::open(log.clone()));
        game.set_running(true);
        for hidden in [true, true, false] {
            game.hide(hidden);
        }
        game.hide(true);
        game.set_running(false);
        game.hide(false);
        assert_eq!(*rates.0.lock().unwrap(), [30.0, 0.0, 30.0, 0.0], "läuft unbesehen oder läuft nicht weiter");
        let _ = std::fs::remove_file(log);
    }

    pub(crate) fn island(name: &str) -> scene::Scene {
        island_of(name, 64)
    }

    fn island_of(name: &str, n: usize) -> scene::Scene {
        let dir = std::env::temp_dir().join(format!("riversim-insel-{name}-{}", std::process::id()));
        scene::synth::write(&dir, n).unwrap();
        let scene = scene::Scene::load(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        scene
    }

    /// Spiel, das diese Welt schon zeigt, der Weg für weitere Pakete und sein Protokoll.
    fn playing(scene: scene::Scene, name: &str) -> (Game, std::sync::mpsc::Sender<Packet>, PathBuf) {
        let (mut game, packets, log) = loading(scene, name);
        show(&mut game);
        (game, packets, log)
    }

    /// Dasselbe mit Zwischenbildern.
    pub(crate) fn playing_between(name: &str) -> (Game, std::sync::mpsc::Sender<Packet>, PathBuf) {
        let (mut game, packets, log) = loading_with(island(name), name, &["between=1"]);
        game.begin_between(true);
        show(&mut game);
        (game, packets, log)
    }

    /// Welt im Bild, und wie viele Bilder seit dem letzten Tausch ganz fertig sind (`Game::proceed`).
    pub(crate) fn shown_world(game: &Game) -> Option<u32> {
        game.shown.as_ref().map(|s| s.stamp.world)
    }

    pub(crate) fn proceeded(game: &Game) -> u32 {
        game.since_swap
    }

    /// Dasselbe noch im Ladebild.
    fn loading(scene: scene::Scene, name: &str) -> (Game, std::sync::mpsc::Sender<Packet>, PathBuf) {
        loading_with(scene, name, &[])
    }

    fn loading_with(
        scene: scene::Scene,
        name: &str,
        sets: &[&str],
    ) -> (Game, std::sync::mpsc::Sender<Packet>, PathBuf) {
        let (packets, from) = std::sync::mpsc::channel();
        let (game, log) = showing(Box::new(Fed(from)), name, sets);
        let stamp = Stamp { world: 1, state: 0, year: 0.0 };
        packets.send(Packet::Full { stamp, scene }).unwrap();
        (game, packets, log)
    }

    /// Spiel, das zeigt, was von dort kommt, und sein Protokoll.
    fn showing(source: Box<dyn WorldSource>, name: &str, sets: &[&str]) -> (Game, PathBuf) {
        shading(source, name, sets, renderer::resources::shaders())
    }

    fn shading(source: Box<dyn WorldSource>, name: &str, sets: &[&str], shaders: PathBuf) -> (Game, PathBuf) {
        const SIZE: [u32; 2] = [64, 36];
        let format = renderer::Offscreen::FORMAT;
        let gpu = Arc::new(Gpu::headless().unwrap());
        let mut switches = renderer::default_switches();
        let small = ["height_res=256", "channel_res=256", "relief_res=256", "sun_res=1024", "tree_shadow_res=512"];
        for s in small.iter().chain(&["water_sim_warmup=0", "vegetation=0", "clouds=0"]).chain(sets) {
            switches.set_from_arg(s).unwrap();
        }
        let worker = Worker::start(gpu.clone(), switches, shaders, format);
        let log = std::env::temp_dir().join(format!("riversim-{name}-{}.log", std::process::id()));
        (Game::new(gpu, source, worker, format, SIZE, 1.0, Journal::open(log.clone())), log)
    }

    /// Bis die Welt da ist, ohne sie zu zeichnen.
    fn show(game: &mut Game) {
        let end = Instant::now() + Duration::from_secs(60);
        while !game.ready() {
            assert!(Instant::now() < end && game.failed.is_none(), "keine Welt: {:?}", game.failed);
            game.receive();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ein Spiel, das seine Welt schon zeigt, und sein eigener Ordner. Die Simulation spielt der Test.
    struct Stage {
        game: Game,
        packets: std::sync::mpsc::Sender<Packet>,
        sent: Arc<std::sync::Mutex<Vec<Command>>>,
        stamp: Stamp,
        heights: Arc<[f32]>,
        name: &'static str,
        dir: Dir,
        log: PathBuf,
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.log);
        }
    }

    impl Stage {
        fn new(name: &'static str) -> Stage {
            Stage::with(name, Dir::new(), None, false)
        }

        fn with(name: &'static str, dir: Dir, file: Option<&Path>, scripted: bool) -> Stage {
            let mut stage = Stage::loading(name, dir, file, scripted);
            show(&mut stage.game);
            stage
        }

        /// Dasselbe noch im Ladebild. Das erste volle Paket ist unterwegs.
        fn loading(name: &'static str, dir: Dir, file: Option<&Path>, scripted: bool) -> Stage {
            let (packets, from) = std::sync::mpsc::channel();
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            let (mut game, log) = showing(Box::new(Noted(Fed(from), sent.clone())), name, &[]);
            game.worlds = Worlds::new(Folder::closed(dir.file()));
            game.begin_with(1337, file, scripted);
            let (scene, stamp) = (island(name), Stamp { world: 1, state: 0, year: 0.0 });
            let heights = scene.buffer("heights").unwrap().f32s().unwrap().into();
            packets.send(Packet::Full { stamp, scene }).unwrap();
            Stage { game, packets, sent, stamp, heights, name, dir, log }
        }

        /// Befehle seit dem letzten Mal, ohne Tempo und bestellte Weltstände.
        fn took(&self) -> Vec<Command> {
            let all = std::mem::take(&mut *self.sent.lock().unwrap());
            all.into_iter().filter(|c| !matches!(c, Command::Rate(_) | Command::RequestFull)).collect()
        }

        fn reply(&mut self, packet: Packet) {
            self.packets.send(packet).unwrap();
            self.game.receive();
        }

        /// Der nächste Stand, `years` später.
        fn fast(&mut self, trigger: Trigger, years: f64) {
            self.stamp = Stamp { state: self.stamp.state + 1, year: self.stamp.year + years, ..self.stamp };
            let (stamp, heights) = (self.stamp, self.heights.clone());
            self.reply(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() });
        }

        /// Schreibt die Welt in diese Datei, neu und dann umbenannt wie die Simulation, und meldet es.
        fn saved(&mut self, path: &Path) {
            let new = self.dir.0.join("neu");
            let number = 100 * self.stamp.world + self.stamp.state as u32;
            std::fs::write(&new, world(number, self.game.island() as u32, self.stamp.year)).unwrap();
            std::fs::rename(new, path).unwrap();
            self.reply(Packet::Saved { path: path.into(), bytes: 5 << 20 });
        }

        fn fails(&mut self, what: Failed) {
            self.reply(Packet::Error(what, "Platte voll".into()));
        }

        /// Eine andere Welt kommt an, und das Bild zeigt sie.
        fn arrives(&mut self, seed: i64, year: f64) {
            let mut scene = island(self.name);
            (scene.manifest.world.year, scene.manifest.world.seed) = (year, seed);
            self.stamp = Stamp { world: self.stamp.world + 1, state: self.stamp.state + 1, year };
            self.reply(Packet::Full { stamp: self.stamp, scene });
            let end = Instant::now() + Duration::from_secs(60);
            while !self.game.worlds.free() {
                assert!(Instant::now() < end, "die andere Welt kommt nicht");
                self.game.receive();
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Ein Klick aufs Land, den die Simulation gleich beantwortet. Nur seine Zeit ist noch nicht verstrichen.
        fn shape(&mut self) {
            self.game.cursor = Some(Vec2::new(32.0, 18.0));
            self.game.begin_stroke();
            self.game.end_stroke();
            assert!(matches!(self.took()[..], [Command::StrokeBegin, Command::Dab(_), Command::StrokeEnd]));
            self.fast(Trigger::Settled, 0.0);
        }

        /// Dasselbe mitten in einem Zeitsprung: Dort antwortet sie erst danach.
        fn shape_in_jump(&mut self) {
            self.game.cursor = Some(Vec2::new(32.0, 18.0));
            self.game.begin_stroke();
            self.game.end_stroke();
        }

        fn place(&self, slot: usize) -> PathBuf {
            crate::saves::back(&self.dir.file(), slot)
        }

        fn says(&self) -> String {
            self.game.hud().notice.map_or(String::new(), |n| n.text)
        }

        fn ways(&self) -> Vec<String> {
            self.game.hud().rewind.into_iter().map(|entry| entry.name).collect()
        }
    }

    /// Ein Ordner mit geformten Welten auf so vielen Plätzen. Platz 0 hält die jüngste.
    fn built(places: usize) -> Dir {
        let dir = Dir::new();
        std::fs::create_dir_all(&dir.0).unwrap();
        for slot in 0..places {
            std::fs::write(crate::saves::back(&dir.file(), slot), world(slot as u32, 100, slot as f64)).unwrap();
        }
        let order: Vec<_> = (0..places).map(|slot| (slot, true)).collect();
        Folder::closed(dir.file()).rank(&order, &[true; crate::saves::PLACES]);
        dir
    }

    /// Sonst rechnete der Worker neben dem nächsten Test weiter, auf einem zweiten Gerät.
    #[test]
    fn a_test_leaves_no_worker_on_the_gpu() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = loading(island("ende"), "ende");
        let gpu = game.gpu.clone();
        game.receive();
        assert!(!game.ready(), "der Bau ist schon fertig");
        drop(game);
        assert_eq!(Arc::strong_count(&gpu), 1, "der Worker rechnet noch");
        let _ = std::fs::remove_file(log);
    }

    /// Die Welt läuft schon, während ihr erstes Bild entsteht. Wer genau dann anhält, sieht sie bis
    /// zum Jahr der Simulation ausrollen, statt dass das Bild dahinter stehen bleibt.
    #[test]
    fn a_pause_at_the_first_picture_reaches_the_simulation() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("anfang");
        let heights: Vec<f32> = scene.buffer("heights").unwrap().f32s().unwrap().iter().map(|h| h + 0.01).collect();
        let (mut game, packets, log) = loading(scene, "anfang");
        game.set_running(true);
        for (state, year) in [(1, 60.0), (2, 120.0)] {
            let stamp = Stamp { world: 1, state, year };
            let (trigger, heights) = (Trigger::Timelapse, heights.clone().into());
            packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
        }
        show(&mut game);
        game.set_running(false);
        let shown = game.shown.as_mut().unwrap();
        assert_eq!(shown.stamp.year, 0.0);
        while shown.clock.rolling(false) {
            shown.clock.step(0.1, false, 60.0);
        }
        shown.follow(false);
        assert_eq!((shown.clock.now(), &shown.heights), (120.0, &heights), "Bild und Simulation stehen verschieden");
        let _ = std::fs::remove_file(log);
    }

    /// Entsteht eine neue Insel, während der Zeitraffer läuft, bestellt das Spiel keinen Stand mehr. Er käme als zweiter
    /// der neuen Welt, gebaut ohne den ersten zu kennen. Kam sie ohne ihren Stand an, bestellt es ihn. Solange die alte
    /// Welt noch gesichert wird, läuft sie weiter und das Bild mit ihr.
    #[test]
    fn a_coming_world_is_not_ordered_twice() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("doppelt");
        let orders = |s: &Stage| {
            let sent = std::mem::take(&mut *s.sent.lock().unwrap());
            sent.iter().filter(|c| matches!(c, Command::RequestFull)).count()
        };
        let leaves = |s: &mut Stage| {
            s.game.set_running(true);
            s.game.act(Action::NewIsland);
            let [Command::Save(file)] = &s.took()[..] else { panic!("die Welt im Bild wird erst gesichert") };
            file.clone()
        };
        let file = leaves(&mut s);
        s.saved(&file);
        assert!(matches!(s.took()[..], [Command::Generate { .. }]));
        // Weit genug, dass der Zeitraffer sonst bestellte (`Clock::due`).
        s.fast(Trigger::Timelapse, 200.0);
        assert_eq!(orders(&s), 0, "bestellt neben der entstehenden Insel");
        s.stamp.world += 1;
        s.fast(Trigger::Settled, 0.0);
        assert_eq!(orders(&s), 1, "die neue Insel kam ohne ihren Stand");

        let mut s = Stage::new("doppelt-gesichert");
        leaves(&mut s);
        s.fast(Trigger::Timelapse, 200.0);
        assert_eq!(orders(&s), 1, "das Bild steht, während die alte Welt gesichert wird");
    }

    /// Pause, sofort F5, sofort F9, vor dem allerersten Spielstand: Zeitkarte, Meldung und geladene Welt
    /// nennen dasselbe Jahr, und geladen wird erst, was geschrieben ist. Scheitert das Speichern, bleibt
    /// die Welt.
    #[test]
    fn a_pause_saves_and_loads_one_moment() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("moment");
        let file = s.dir.file();
        let goal = |s: &Stage| (s.game.hud().settling, s.game.hud().until);

        // Im Lauf gedrückt, und das Speichern scheitert.
        s.game.set_running(true);
        s.fast(Trigger::Timelapse, 325.0);
        assert_eq!(goal(&s), (false, None), "im Zeitraffer");
        s.game.act(Action::Save);
        s.game.act(Action::Load);
        assert_eq!(
            (s.took(), s.game.hud().change.is_some()),
            (vec![Command::Save(file.clone())], true),
            "{}",
            s.says()
        );
        s.fails(Failed::Save);
        assert_eq!(
            (s.took(), s.game.hud().change, s.game.running),
            (vec![], None, true),
            "die Welt bleibt und läuft weiter"
        );
        assert_eq!(s.says(), "Platte voll. Diese Welt bleibt");

        // Pause, F5 und F9, während ein letzter Schritt noch rechnet: Bis zum bestätigten Halt steht kein
        // Jahr da, danach das gesicherte.
        s.game.act(Action::Run(false));
        assert_eq!((s.game.hud().year, goal(&s)), (0.0, (true, None)), "das Jahr steht noch nicht fest");
        s.game.act(Action::Save);
        s.game.act(Action::Load);
        s.fast(Trigger::Timelapse, 15.0);
        assert_eq!(goal(&s), (true, None), "der Halt ist noch nicht bestätigt");
        // Bis zur Antwort rollt das Bild weiter. Die Meldung nennt das Jahr, das beim Druck zu sehen war.
        s.game.shown.as_mut().unwrap().clock.step(1.0, false, 60.0);
        assert!(s.game.hud().year > 1.0);
        s.reply(Packet::Halted);
        assert_eq!(
            (goal(&s), s.took()),
            ((true, Some(340.0)), vec![Command::Save(file.clone())]),
            "lädt vor dem Speichern"
        );
        s.saved(&file);
        assert_eq!(s.took(), [Command::Load(file)]);
        assert_eq!(s.says(), "Gespeichert: Jahr 340, 5 MB. Das Bild zeigte noch Jahr 0");
        s.arrives(0, 340.0);
        assert_eq!((s.game.hud().year, goal(&s), s.game.running), (340.0, (false, None), false));
        assert_eq!(s.says(), "Geladen: Jahr 340, angehalten");
    }

    /// Wer eingreift, sieht auch bei ruhender Maus, was der nächste Klick träfe. Wer zuschaut, hat
    /// nach 2 s freie Sicht, und jeder Klick formt weiter genau einmal.
    #[test]
    fn the_brush_rests_only_for_those_who_watch() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = playing(island("zuschauen"), "zuschauen");
        game.cursor = Some(Vec2::new(32.0, 18.0));
        let long_ago = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        for (running, tool) in [false, true].into_iter().flat_map(|r| (0..TOOLS.len()).map(move |k| (r, k))) {
            let what = format!("{}, Zeitraffer {running}", TOOLS[tool].name);
            game.set_running(running);
            game.act(Action::Tool(tool));
            (game.watching, game.moved) = (false, long_ago);
            assert!(game.aiming() && game.pointer().is_some(), "{what}: beim Eingreifen fehlt der Pinsel");
            game.watching = true;
            assert!(!game.aiming(), "{what}: der Pinsel stört beim Zuschauen");
            game.act(Action::Tool(tool));
            assert!(game.aiming(), "{what}: die Werkzeugtaste holt ihn nicht zurück");
            game.moved = long_ago;
            game.begin_stroke();
            assert!(game.stroking() && game.aiming(), "{what}: ein Klick beim Zuschauen formt nicht");
            game.end_stroke();
            assert!(!game.aiming(), "{what}: der Pinsel bleibt nach dem Strich stehen");
        }
        // Über der Oberfläche gibt es keinen, auch beim Eingreifen nicht.
        (game.watching, game.covered) = (false, true);
        assert!(game.pointer().is_none());
        let _ = std::fs::remove_file(log);
    }

    /// Nach dem Start im Schauer steht der Regen wieder an, sobald L einmal herum ist. Jeder Stand, der dazwischen
    /// bestellt wird, bekommt ihn in seine Shader.
    #[test]
    fn rain_returns_after_all_moods() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = playing(island("regen"), "regen");
        set_mood(&mut game.base, "schauer").unwrap();
        for _ in KEY_MOODS {
            game.next_mood();
            assert!(!game.shown.as_ref().unwrap().renderer.switches.on("shower"), "Regen in einer anderen Stimmung");
            let shader = renderer::fields::light::weather_wgsl(&game.worker.switches);
            assert!(shader.contains("SHOWER_BUILT: bool = true"), "der nächste Stand kann nicht mehr regnen");
        }
        game.next_mood();
        assert!(game.shown.as_ref().unwrap().renderer.switches.on("shower"), "der Regen bleibt aus");
        let _ = std::fs::remove_file(log);
    }

    /// Ohne Ring beim Druck kein Strich, auch wenn der Zeiger danach auf Land kommt.
    #[test]
    fn a_press_without_a_ring_shapes_nothing() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = playing(island("himmel"), "himmel");
        let land = Some(Vec2::new(32.0, 18.0));
        for eye in [Vec3::new(0.0, 100.0, 0.0), Vec3::new(0.0, -100.0, 0.0)] {
            let above = eye.y > 0.0;
            assert_eq!(game.hit((eye, Vec3::NEG_Y)).is_some(), above, "von oben trifft er, von unten nicht");
            assert!(game.hit((eye, Vec3::Y)).is_none());
        }
        // Weit draußen vor der Insel: Der Zeiger liegt neben der Welt.
        let target = game.camera.orbit.target;
        game.camera.orbit.target = Vec3::new(1e3, 0.0, 1e3);
        game.cursor = land;
        assert!(game.pointer().is_none());
        game.press();
        assert!(!game.stroking(), "der Druck neben der Welt beginnt einen Strich");
        game.camera.orbit.target = target;
        assert!(game.pointer().is_some());
        game.press();
        assert!(game.stroking(), "auf Land formt der Druck");
        let _ = std::fs::remove_file(log);
    }

    /// Mit B ausgeblendet formt der Pinsel nichts, auch wenn die Meldung dazu niemand sah (Tab, B, Tab). Ein Druck holt
    /// den Ring zurück, erst der nächste formt.
    #[test]
    fn a_hidden_brush_shapes_nothing() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = playing(island("ring"), "ring");
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (_keep, from) = std::sync::mpsc::channel();
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        game.cursor = Some(Vec2::new(32.0, 18.0));
        game.press();
        assert!(game.stroking(), "ein Klick formt");
        game.toggle_rim();
        assert!(!game.stroking(), "der Strich geht ohne Ring weiter");
        let before = sent.lock().unwrap().len();
        game.press();
        assert!(game.show_rim && !game.stroking(), "der Druck formt unsichtbar");
        game.end_stroke();
        assert_eq!(sent.lock().unwrap().len(), before, "die Simulation bekam einen unsichtbaren Strich");
        game.press();
        assert!(game.stroking(), "mit Ring formt der nächste Druck wieder");
        let _ = std::fs::remove_file(log);
    }

    /// F1–F4 und F beim Formen: Der Strich endet, bevor die Kamera losfährt, und erst ein neuer Druck nach der Ankunft formt
    /// wieder. Sonst zöge er eine Spur quer über die Insel.
    #[test]
    fn a_view_ends_the_stroke() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("ansicht"), "ansicht");
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(std::sync::mpsc::channel().1), sent.clone()));
        game.cursor = Some(Vec2::new(32.0, 18.0));
        game.act(Action::Mark);
        assert!(game.hud().marked);
        // Die Kamera beginnt auf F1, F führt in den Flug und wieder hinaus.
        for (key, action) in [
            ("F2", Action::View(1)),
            ("F1", Action::View(0)),
            ("F3", Action::View(2)),
            ("F4", Action::Recall),
            ("F4 zurück", Action::Recall),
            ("F", Action::Fly),
            ("F zurück", Action::Fly),
        ] {
            game.begin_stroke();
            assert!(game.stroking(), "vor {key}");
            game.act(action);
            sent.lock().unwrap().clear();
            game.strike_then_receive(Duration::from_millis(16));
            let shaped = sent.lock().unwrap().iter().any(|c| matches!(c, Command::Dab(_)));
            assert!(!game.stroking() && !shaped, "{key}: der Strich fährt mit");
            assert_eq!(game.camera.travelling(), !matches!(action, Action::Fly), "{key}");
            while game.camera.travelling() {
                game.begin_stroke();
                assert!(!game.stroking() && !game.aiming(), "{key}: ein Klick formt unterwegs");
                game.camera.step(Drive::default(), &game.shown.as_ref().unwrap().ground, 0.05);
            }
        }
        let _ = std::fs::remove_file(log);
    }

    /// „Speichern und beenden“ mitten im Zeitsprung: Der laufende Strich endet, bis zur Antwort aufs
    /// Speichern formt nichts mehr, und kein Pinsel verspricht es. Scheitert das Speichern, wirkt der
    /// nächste Druck wieder, ein verfallener nicht nachträglich.
    #[test]
    fn nothing_is_shaped_while_leaving() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("beenden");
        s.game.cursor = Some(Vec2::new(32.0, 18.0));
        s.game.act(Action::Jump(1000.0));
        // Die Sicherung vor dem Sprung ist geschrieben, bevor er rechnet.
        s.saved(&s.place(0));
        s.game.begin_stroke();
        assert!(s.game.stroking() && s.game.aiming(), "neben dem Zeitsprung lässt sich malen");
        s.took();

        s.game.act(Action::Leave(true));
        assert!(!s.game.stroking(), "der laufende Strich geht weiter");
        let press = |s: &mut Stage, when: &str| {
            s.game.begin_stroke();
            assert!(!s.game.stroking() && !s.game.aiming(), "{when}: das Gelände nimmt noch etwas an");
            assert!(!s.game.leave());
        };
        press(&mut s, "im letzten Stück des Sprungs");
        s.fails(Failed::Jump);
        press(&mut s, "vor dem Speichern");
        press(&mut s, "beim Speichern");
        assert_eq!(s.took(), [Command::StrokeEnd, Command::CancelJump, Command::Save(s.dir.file())]);
        s.fails(Failed::Save);
        assert!(!s.game.leave());

        // Die Taste ist seit dem letzten Druck unten. Auch das nächste Bild macht daraus keinen Strich.
        let view = renderer::Offscreen::new(&s.game.gpu.device, [64, 36]);
        s.game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
        assert!(!s.game.stroking() && s.game.aiming(), "bleibt gesperrt oder holt den Druck nach");
        assert_eq!(s.took(), []);
        s.game.begin_stroke();
        assert!(s.game.stroking(), "der nächste Druck wirkt nicht");
    }

    /// „Speichern und beenden“ und „Beenden“ gehen erst, wenn die Datei steht. Endet das Programm von außen, während sie noch
    /// auf den Sprung warten, geht ihr Speichern trotzdem hinaus, und zurück bleiben nur Welten, die zählen.
    #[test]
    fn an_end_from_outside_still_saves() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("beenden-gleich");
        s.shape();
        s.game.act(Action::Leave(false));
        assert!(!s.game.leave() && s.took() == [Command::Save(s.place(0))], "geht ohne Sicherung");
        s.saved(&s.place(0));
        assert!(s.game.leave());

        for save in [true, false] {
            let mut s = Stage::new("abmelden");
            s.game.act(Action::Jump(1000.0));
            s.saved(&s.place(0));
            s.shape_in_jump();
            s.took();
            s.game.act(Action::Leave(save));
            assert!(!s.game.leave());
            assert_eq!(s.took(), [Command::CancelJump]);
            s.game.finish();
            // Sonst dorthin, wo ihre Fassung vor dem Sprung liegt.
            let to = if save { s.dir.file() } else { s.place(0) };
            assert_eq!(s.took(), [Command::Save(to)], "mit Speichern: {save}");
        }
    }

    /// Jede Meldung endet mit dem, wovon sie handelt: das „angehalten“ mit dem Zeitraffer, die Rückkehr mit dem nächsten
    /// Sprung.
    #[test]
    fn no_message_outlives_what_it_says() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("meldung");
        s.game.set_running(false);
        s.game.note("Geladen, angehalten".into(), false, About::Halt);
        assert!(!s.says().is_empty());
        s.game.act(Action::Run(true));
        assert_eq!(s.says(), "");
        s.game.note("Zeitsprung zu Ende".into(), false, About::Before);
        assert!(!s.says().is_empty());
        s.game.act(Action::Jump(100.0));
        assert_eq!(s.says(), "");
    }

    /// Sprung, zurück, neue Insel, F5 und F9: Jeder Befehl trifft die richtige Datei, und Menü, Jahr, Saat und Meldung sagen,
    /// wo der Spieler ist. Die Regeln dahinter prüft `worlds/tests.rs`.
    #[test]
    fn a_jump_can_be_taken_back() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("zurueck");
        let [a, b, c] = [0, 1, 2].map(|slot| s.place(slot));
        let is = |s: &Stage| (s.game.hud().year, s.game.hud().seed, s.game.running);
        s.shape();
        s.game.set_running(true);
        s.game.act(Action::Jump(1000.0));
        s.game.act(Action::Jump(1000.0));
        assert_eq!((s.took(), s.says()), (vec![Command::Save(a.clone())], "Der Zeitsprung läuft noch".into()));
        s.saved(&a);
        assert_eq!((s.took(), s.ways()), (vec![Command::Jump(1000.0)], vec![]), "noch ist er nicht gesprungen");
        s.fast(Trigger::JumpEnd, 1000.0);
        let menu = "Im Menü Zeitsprung geht es zurück";
        assert_eq!(
            (s.says(), s.ways()),
            (
                format!("Zeitsprung zu Ende: Jahr 1.000. {menu}, bis zum nächsten Sprung, Wechsel oder Beenden"),
                vec!["Zurück ins Jahr 0".into()]
            )
        );

        let back = |s: &Stage| Action::Rewind(s.game.hud().rewind[0].way);
        s.game.act(back(&s));
        assert_eq!((s.took(), s.game.running), (vec![Command::Save(b.clone())], false), "die Zeit läuft weiter");
        assert_eq!(s.game.hud().change, Some("Die andere Welt lädt"));
        s.saved(&b);
        assert_eq!(s.took(), [Command::Load(a.clone())]);
        s.arrives(0, 0.0);
        // Wer hier nur schaut, verliert ihn nicht: Bis wann er gilt, sagt das Menü erst nach einem Strich.
        assert_eq!(
            (s.says(), s.ways()),
            (format!("Wieder im Jahr 0, angehalten. {menu}"), vec!["Vor ins Jahr 1.000".into()])
        );
        assert_eq!(is(&s), (0.0, Some(0), false));

        let new = sim::next_seed(1337);
        s.shape();
        s.game.act(Action::NewIsland);
        assert_eq!((s.took(), s.game.hud().change), (vec![Command::Save(a.clone())], Some("Neue Insel entsteht")));
        s.saved(&a);
        assert_eq!(s.took(), [Command::Generate { seed: new }]);
        s.arrives(new.into(), 0.0);
        assert_eq!((is(&s), s.ways()), ((0.0, Some(new), false), vec!["Insel 0, Jahr 0".into()]));

        s.game.act(Action::Save);
        s.saved(&s.dir.file());
        assert_eq!(s.took(), [Command::Save(s.dir.file())]);
        s.shape();
        s.game.act(Action::Load);
        assert_eq!((s.took(), s.game.hud().change), (vec![Command::Save(b.clone())], Some("Spielstand lädt")));
        s.saved(&b);
        assert_eq!(s.took(), [Command::Load(s.dir.file())]);
        s.arrives(new.into(), 0.0);
        assert_eq!(is(&s), (0.0, None, false), "der Spielstand heißt nicht nach seiner Saat");

        // Auf dem Weg zurück ist die Datei nicht zu lesen: Die Welt bleibt, und der Weg auch.
        let ways = s.ways();
        s.game.act(back(&s));
        s.took();
        s.fails(Failed::World);
        assert_eq!((s.says(), s.ways(), s.game.hud().change), ("Platte voll. Diese Welt bleibt".into(), ways, None));
        s.game.finish();
        assert!(a.is_file() && !c.is_file());
    }

    /// Auf allen Plätzen liegt eine geformte Insel: Die Frage steht im Bild, vorher schreibt und wechselt nichts. Die Antwort
    /// nimmt den Platz, den der Spieler hergab, und bis das Neue dort liegt, bleibt die alte.
    #[test]
    fn full_places_ask_which_world_goes() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::with("voll", built(crate::saves::SLOTS), None, false);
        s.shape();
        for action in [Action::NewIsland, Action::Jump(100.0), Action::Rewind(s.game.hud().rewind[2].way)] {
            s.game.act(action);
            assert!(s.game.hud().choice.is_some() && s.took().is_empty(), "{action:?}");
            s.game.act(Action::Yield(Yield::Nothing));
            assert!(s.game.hud().choice.is_none() && s.took().is_empty(), "{action:?}");
        }
        s.game.act(Action::NewIsland);
        let given =
            s.game.hud().choice.unwrap().rows.into_iter().find(|(name, _)| name == "Insel 100, Jahr 3").unwrap().1;
        s.game.act(Action::Yield(given));
        assert_eq!((s.took(), s.ways().len()), (vec![Command::Save(s.place(3))], crate::saves::SLOTS));
        s.fails(Failed::Save);
        assert_eq!((s.took(), s.ways().len()), (vec![], crate::saves::SLOTS), "die alte ist fort, die neue nicht da");
        assert_eq!(s.says(), "Platte voll. Diese Welt bleibt");
    }

    /// Beginnt das Spiel mit dem eigenen Spielstand, gleich wie der Weg dorthin geschrieben ist, kennt es ihn: F5 ersetzt ihn,
    /// ohne ihn aufzuheben, und von dort geht es auch ohne freien Platz weiter, F9 führt ja zurück. Bei einer anderen Datei
    /// ist ihm der Spielstand fremd.
    #[test]
    fn a_session_that_opens_its_save_knows_it() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for (start, own) in [("daneben/../welt.rsworld", true), ("andere.rsworld", false)] {
            let begin = |places: usize| {
                let dir = built(places);
                std::fs::create_dir(dir.0.join("daneben")).unwrap();
                for name in ["welt.rsworld", "andere.rsworld"] {
                    std::fs::write(dir.0.join(name), world(50, 7, 0.0)).unwrap();
                }
                let file = dir.0.join(start);
                Stage::with("eigener", dir, Some(&file), false)
            };
            let mut s = begin(crate::saves::SLOTS);
            s.game.act(Action::NewIsland);
            let goes = s.took() == [Command::Generate { seed: sim::next_seed(1337) }];
            assert_eq!((goes, s.game.hud().choice.is_none()), (own, own), "{start}");
            let mut s = begin(0);
            s.game.act(Action::Save);
            s.saved(&s.dir.file());
            assert_eq!(s.ways().len(), usize::from(!own), "{start}: aufgehoben oder nicht");
        }
    }

    /// So viele Sitzungen auf derselben Startinsel, wie es Plätze gibt, jede formt sie anders und endet ohne F5: Beim nächsten
    /// Start führt das Menü zu jeder, mit bitgleichen Höhen. Formt der Spieler noch eine und gibt keine her, liegen alle da,
    /// auch die neue. Mit der echten Simulation auf kleinem Gitter.
    #[cfg(feature = "bridge")]
    #[test]
    fn islands_of_one_seed_come_back_from_every_place() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (dir, logs) = (Dir::new(), std::cell::RefCell::new(PathBuf::new()));
        let file = dir.file();
        let start = || {
            let (mut game, log) = showing(Box::new(sim::LiveWorld::with_grid(1337, 128, Some(400.0))), "jede", &[]);
            game.worlds = Worlds::new(Folder::closed(file.clone()));
            game.begin_with(1337, None, false);
            show(&mut game);
            *logs.borrow_mut() = log;
            game
        };
        let until = |game: &mut Game, done: &dyn Fn(&Game) -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            while !done(game) {
                assert!(Instant::now() < end && game.failed.is_none(), "kommt nicht: {:?}", game.hud().notice);
                game.receive();
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let heights = |path: &Path| {
            let mut world = simbridge::World::open(path).unwrap();
            world.prepare_frame().unwrap();
            world.field::<f32>("heights").unwrap()
        };
        let shape = |game: &mut Game, k: usize| {
            game.aim = Some(Vec2::new(k as f32 * 2.0 - 4.0, 1.0));
            game.begin_stroke();
            (0..5).for_each(|_| game.dab(0.1));
            game.end_stroke();
            until(game, &|game| game.last_stroke.is_some_and(|l| l.state.is_some()));
        };
        const SLOTS: usize = crate::saves::SLOTS;
        let lie = || -> Vec<Vec<f32>> {
            let files = (0..crate::saves::PLACES).map(|slot| crate::saves::back(&file, slot));
            files.filter(|file| file.is_file()).map(|file| heights(&file)).collect()
        };
        let mut built: Vec<Vec<f32>> = Vec::new();
        for k in 0..SLOTS {
            let mut game = start();
            assert_eq!(game.hud().rewind.len(), k);
            shape(&mut game, k);
            game.finish();
            let mut new = lie();
            new.retain(|world| !built.contains(world));
            assert_eq!(new.len(), 1, "Sitzung {k} formt nichts Neues");
            built.append(&mut new);
        }
        let all_there = || {
            let lie = lie();
            assert!(built.iter().all(|world| lie.contains(world)), "eine fehlt");
        };
        let shown = |game: &Game| {
            let scene = game.shown.as_ref().unwrap().renderer.scene();
            scene.buffer("heights").unwrap().f32s().unwrap().to_vec()
        };
        let (began, mut game) = (SystemTime::now(), start());
        let mut seen = Vec::new();
        for _ in 0..SLOTS {
            // Wer geht, bekommt eine neue Datei: Was von vorhin ist, war noch nicht im Bild.
            let ways = game.hud().rewind;
            let old = ways.iter().find(|entry| entry.at.is_some_and(|at| at < began));
            let old = old.unwrap_or_else(|| panic!("zu einer führt kein Weg: {ways:?}, {seen:?}"));
            assert!(old.name.starts_with("Insel 1337, Jahr "), "{}", old.name);
            game.act(Action::Rewind(old.way));
            assert!(!game.worlds.free(), "{:?}", game.hud().notice);
            until(&mut game, &|game| game.worlds.free());
            let which = built.iter().position(|b| *b == shown(&game)).expect("die Höhen sind andere");
            assert!(!seen.contains(&which), "zweimal dieselbe");
            seen.push(which);
        }
        game.finish();
        drop(game);
        all_there();
        // Gleich ob er die Frage noch beantwortet: Gibt er keine her, liegt auch seine neue da, und das Menü führt hin.
        for answered in [true, false] {
            let mut game = start();
            assert_eq!(game.hud().rewind.len(), SLOTS);
            shape(&mut game, SLOTS);
            game.last_stroke = None;
            until(&mut game, &|game| game.hud().choice.is_some());
            if answered {
                game.act(Action::Yield(Yield::Nothing));
                game.receive();
                assert!(game.hud().choice.is_none(), "fragt noch einmal");
            }
            game.finish();
            drop(game);
            all_there();
            let last = crate::saves::back(&file, crate::saves::RESERVE);
            let new = heights(&last);
            assert!(!built.contains(&new));
            if answered {
                std::fs::remove_file(last).unwrap();
                continue;
            }
            let mut game = start();
            assert_eq!(game.hud().rewind.len(), SLOTS + 1);
            game.act(Action::Rewind(game.hud().rewind[0].way));
            until(&mut game, &|game| game.worlds.free());
            assert!(shown(&game) == new, "die zuletzt geformte ist fort");
        }
        let _ = std::fs::remove_file(logs.into_inner());
    }

    /// Neben einem zweiten Spiel sagt dieses beim ersten Bild, dass es nichts von selbst sichert, und schreibt auf keinen
    /// Platz. Ein Ablauf schreibt auch nichts und schweigt.
    #[test]
    fn a_second_game_writes_over_nobody() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for scripted in [false, true] {
            let dir = built(1);
            let _first = crate::saves::open(&dir.file(), false);
            let before = std::fs::read(crate::saves::back(&dir.file(), 0)).unwrap();
            let mut s = Stage::with("zweites", dir, None, scripted);
            assert_eq!(s.says().starts_with("Ein anderes RiverSim läuft schon"), !scripted, "{}", s.says());
            assert_eq!((s.game.hud().unguarded, s.ways().len()), (!scripted, usize::from(!scripted)));
            s.game.act(Action::Jump(1000.0));
            assert_eq!(s.took(), [Command::Jump(1000.0)], "schreibt auf den Platz des anderen");
            s.fast(Trigger::JumpEnd, 1000.0);
            s.game.finish();
            assert_eq!(s.took(), [], "beim Beenden");
            assert_eq!(std::fs::read(s.place(0)).unwrap(), before);
        }
    }

    /// Die Zeit für die nächste Sicherung ist um: Sie wartet, bis der Pinsel ruht, und trifft den Platz neben dem Rückweg.
    #[test]
    fn a_changed_world_saves_itself() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::with("selbst", built(1), None, false);
        s.game.set_running(true);
        s.fast(Trigger::Timelapse, 5.0);
        assert_eq!(s.took(), [], "zu früh");
        s.game.worlds.pass(crate::worlds::AUTOSAVE);
        s.game.stroke = Some(tools::Stroke::new());
        s.game.receive();
        assert_eq!(s.took(), [], "mitten im Strich");
        (s.game.stroke, s.game.last_stroke) = (None, Some(LastStroke { ended: Instant::now(), state: None }));
        s.game.receive();
        assert_eq!(s.took(), [], "gleich nach dem Strich");
        s.game.last_stroke = None;
        s.game.receive();
        assert_eq!(s.took(), [Command::Save(s.place(1))]);
        s.game.receive();
        s.saved(&s.place(1));
        assert_eq!((s.took(), s.says(), s.ways().len()), (vec![], String::new(), 1), "einmal und still");
    }

    /// Bevor die erste Welt im Bild steht, tun F5, F9, Sprung und neue Insel nichts. Was die Simulation bis dahin nicht
    /// schafft, meldet das Spiel und wartet weiter. Nur wenn gar keine Welt entsteht, gibt es auf.
    #[test]
    fn nothing_leaves_before_the_first_picture() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let dir = built(1);
        std::fs::write(dir.file(), world(50, 7, 0.0)).unwrap();
        let mut s = Stage::loading("davor", dir, None, false);
        for met in [false, true] {
            if met {
                s.game.receive();
                assert!(s.game.latest.is_some());
            }
            let way = s.game.hud().rewind[0].way;
            for action in [Action::Save, Action::Load, Action::NewIsland, Action::Jump(100.0), Action::Rewind(way)] {
                s.game.act(action);
                assert_eq!(
                    (s.took(), s.game.worlds.free(), s.says()),
                    (vec![], true, String::new()),
                    "{action:?}, {met}"
                );
            }
        }
        s.fails(Failed::Step);
        assert_eq!((s.game.failure(), s.says()), (None, "Platte voll".into()));
        show(&mut s.game);

        let mut s = Stage::loading("davor", Dir::new(), None, false);
        s.packets = {
            // Statt der Welt kommt nur ein Fehler.
            let (packets, from) = std::sync::mpsc::channel();
            s.game.source = Box::new(Fed(from));
            packets
        };
        s.fails(Failed::World);
        assert_eq!(s.game.failure(), Some("Platte voll"));
    }

    /// Fällt der Faden der Simulation oder der Weltstände aus, sagt das Spiel es einmal und zeigt die Welt weiter. Rechnet
    /// die Simulation noch, sichert sie auch noch. Ist sie fort, wartet nichts mehr auf sie.
    #[test]
    fn a_dead_thread_is_told_once() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("faden");
        s.game.worker = Worker::crashed(renderer::default_switches());
        s.fast(Trigger::Timelapse, 5.0);
        assert_eq!(s.game.failure(), Some("Feld-Faden abgestürzt"));
        let told = s.game.failed_builds;
        s.game.worlds.pass(crate::worlds::AUTOSAVE);
        (0..5).for_each(|_| s.game.receive());
        assert_eq!((s.game.failed_builds, s.took()), (told, vec![Command::Save(s.place(0))]), "sichert nicht mehr");
        s.saved(&s.place(0));

        // Mitten im Anhalten, und F5 schreibt gerade. Das Bild läuft noch bis zum letzten Stand, den es hat.
        s.game.set_running(true);
        s.game.set_running(false);
        s.game.act(Action::Save);
        assert_eq!((s.game.halting, s.game.hud().gone), (1, false));
        s.fails(Failed::Thread);
        assert_eq!((s.game.halting, s.game.hud().gone), (0, true));
        s.took();
        for action in [Action::Save, Action::Run(true), Action::Jump(100.0)] {
            s.game.act(action);
            assert_eq!((s.took(), s.game.running), (vec![], false), "{action:?}");
        }
        s.game.act(Action::Leave(false));
        assert!(s.game.leave(), "das Fenster geht nicht mehr zu");
    }

    /// Reicht der Grafikspeicher nicht, bleibt der gezeigte Stand, und das Spiel bestellt den nächsten nach einer Pause
    /// wieder, so oft es sein muss. Anders als bei anderen Fehlern gibt es nicht auf.
    #[test]
    fn full_memory_only_delays_the_next_state() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("speicher-voll");
        (0..=MAX_FAILED).for_each(|_| s.game.out_of_memory());
        assert_eq!((s.game.failure(), s.game.faults()), (None, MAX_FAILED + 1));
        assert!(s.says().starts_with("Der Grafikspeicher ist voll"), "{}", s.says());
        let orders = |s: &Stage| {
            let sent = std::mem::take(&mut *s.sent.lock().unwrap());
            sent.iter().filter(|c| matches!(c, Command::RequestFull)).count()
        };
        s.fast(Trigger::Timelapse, 5.0);
        assert_eq!(orders(&s), 0, "versucht es sofort wieder");
        s.game.full = Instant::now().checked_sub(MEMORY_PAUSE);
        s.game.receive();
        assert_eq!(orders(&s), 1, "versucht es nicht wieder");
        // Auch im Zeitraffer, wenn es eine neue Welt trifft: Die Uhr der alten steht.
        s.game.set_running(true);
        s.stamp.world += 1;
        s.game.requested = false;
        s.fast(Trigger::Timelapse, 10.0);
        for k in 0..3 {
            assert_eq!(orders(&s), 1, "nach {k} Fehlschlägen kommt die neue Welt nie");
            s.game.requested = false;
            s.game.out_of_memory();
            s.game.full = Instant::now().checked_sub(MEMORY_PAUSE);
            s.game.receive();
        }
    }

    /// Auf einer langsamen GPU entstehen Stände aus dem Zeitraffer ohne Strömung. Bleibt die Welt auf so einem stehen, kommt derselbe noch
    /// einmal, diesmal mit ihr, und dann keiner mehr.
    #[test]
    fn a_still_world_gets_its_flow_back() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("stroemung");
        let view = renderer::Offscreen::new(&s.game.gpu.device, [64, 36]);
        let frames = |s: &mut Stage, done: &dyn Fn(&Game) -> bool| {
            let end = Instant::now() + Duration::from_secs(60);
            while !done(&s.game) {
                assert!(Instant::now() < end && s.game.failed.is_none(), "kommt nicht: {:?}", s.game.failed);
                s.game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
            }
        };
        let arrives = |s: &mut Stage| {
            let mut scene = island(s.name);
            scene.manifest.world.year = s.stamp.year;
            s.reply(Packet::Full { stamp: s.stamp, scene });
            frames(s, &|game| game.builds.is_empty() && game.ready.is_none());
            s.game.shown.as_ref().unwrap().renderer.without_flow()
        };
        s.game.set_running(true);
        s.fast(Trigger::Timelapse, 5.0);
        s.game.shown.as_ref().unwrap().renderer.timer.as_ref().expect("misst").pretend_slow();
        assert!(arrives(&mut s), "im Zeitraffer braucht niemand die Strömung");
        s.game.set_running(false);
        frames(&mut s, &|game| !game.rolling());
        assert!(s.game.behind(), "der stehenden Welt fehlt die Strömung");
        // Reicht der Speicher dafür nicht, bleibt es ohne, bis die Welt wieder lief.
        s.game.worker.switches.set("water_sim", s.game.water_sim).unwrap();
        s.game.out_of_memory();
        assert!(!s.game.behind() && s.game.dry, "baut ohne Ende an der Strömung");
        s.game.set_running(true);
        s.game.set_running(false);
        frames(&mut s, &|game| !game.rolling());
        assert!(s.game.behind(), "versucht es nie wieder");
        assert!(!arrives(&mut s) && !s.game.behind());
        s.game.out_of_memory();
        s.stamp.world += 1;
        assert!(s.game.dry && !arrives(&mut s), "die nächste Welt kommt erst ohne Strömung");
    }

    /// Springt mitten im Werkzeugzug die Zeit, die Welt oder der Blick, endet der Zug davor. Die Taste bleibt unten und
    /// die Maus wandert: Daraus wird unterwegs und nach der Ankunft kein Hieb, erst aus dem nächsten Druck.
    #[test]
    fn a_drag_ends_at_every_leap() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let mut s = Stage::new("zug");
        let view = renderer::Offscreen::new(&s.game.gpu.device, [64, 36]);
        let drag = |s: &mut Stage| {
            for x in [20.0, 32.0, 44.0] {
                s.game.cursor = Some(Vec2::new(x, 18.0));
                s.game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
            }
        };
        std::fs::write(s.dir.file(), world(50, 7, 0.0)).unwrap();
        for what in ["Sprung", "zurück", "F9"] {
            let action = match what {
                "Sprung" => Action::Jump(1000.0),
                "zurück" => Action::Rewind(s.game.hud().rewind[0].way),
                _ => Action::Load,
            };
            s.game.cursor = Some(Vec2::new(32.0, 18.0));
            s.game.begin_stroke();
            drag(&mut s);
            let before = s.took();
            assert!(matches!(before[..], [Command::StrokeBegin, Command::Dab(_), ..]), "{what}: {before:?}");
            s.game.act(action);
            assert!(!s.game.stroking(), "{what}: der Zug geht weiter");
            let all = s.took();
            let [Command::StrokeEnd, Command::Save(file)] = &all[..] else { panic!("{what}: {all:?}") };
            drag(&mut s);
            if s.game.worlds.change().is_some() {
                s.game.begin_stroke();
                assert!(!s.game.stroking() && !s.game.aiming(), "{what}: ein Klick formt unterwegs");
            }
            s.saved(file);
            assert!(matches!(s.took()[..], [Command::Jump(_) | Command::Load(_)]), "{what}");
            drag(&mut s);
            if what == "Sprung" {
                s.fast(Trigger::JumpEnd, 1000.0)
            } else {
                s.arrives(0, 0.0)
            }
            drag(&mut s);
            s.game.end_stroke();
            assert_eq!(s.took(), [], "{what}: ein Hieb, den niemand wollte");
        }
    }

    /// Ein gehaltener Strich trifft in jedem Bild den Boden, den der Spieler sieht, auch wo der gerade
    /// anders steht als die Höhe der Simulation und das Paket des vorigen Hiebs dazwischenkommt, schon beim
    /// Zeichnen oder erst im Warten.
    #[test]
    fn a_held_stroke_hits_the_ground_on_the_screen() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("gehalten");
        let heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let (mut game, _, log) = playing(scene, "gehalten");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        game.cursor = Some(Vec2::new(32.0, 18.0));
        let place = |game: &Game| game.pointer().map(|p| Vec2::new(p.x, p.z)).unwrap();
        let below = place(&game);
        // Das gezeichnete Bild: Unter dem ruhenden Zeiger steht der Boden mal so hoch, mal so.
        let shift = |game: &mut Game, k: u64| {
            let y = if k.is_multiple_of(2) { 30.0 } else { 10.0 };
            game.shown.as_mut().unwrap().ground.local = Some(renderer::fields::local::Local::flat(y));
            place(game)
        };
        let aimed: Vec<Vec2> = (0..4).map(|k| shift(&mut game, k)).collect();
        for (a, b) in [(aimed[0], below), (aimed[1], below), (aimed[0], aimed[1])] {
            assert!(a.distance(b) > 1.0, "der Test sieht keinen Unterschied: {a} {b}");
        }
        // „Anheben" wirkt in jedem Bild, wo der Boden gerade steht. Die Spitzhacke schlägt einmal: Den Weg
        // des Bodens füllt sie nicht auf.
        for (tool, hits) in [(0, &aimed[..]), (5, &aimed[..1])] {
            game.act(Action::Tool(tool));
            shift(&mut game, 0);
            game.begin_stroke();
            for k in 1..4 {
                let stamp = Stamp { world: 1, state: 10 * tool as u64 + k, year: 0.0 };
                let heights = heights.iter().map(|h| h + 0.001 * stamp.state as f32).collect();
                let packet =
                    Packet::Fast { stamp, trigger: Trigger::Stroke, heights, filled: None, fields: Vec::new() };
                packets.send(packet).unwrap();
                shift(&mut game, k);
                // Wie die Ereignisschleife nach jedem Bild.
                game.receive_after_frame();
                game.strike_then_receive(Duration::from_millis(16));
            }
            game.end_stroke();
            let done: Vec<Vec2> = (sent.lock().unwrap().drain(..))
                .filter_map(|c| if let Command::Dab(d) = c { Some(Vec2::new(d.x, d.z)) } else { None })
                .collect();
            let same = done.len() == hits.len() && done.iter().zip(hits).all(|(a, b)| a.distance(*b) < 1e-3);
            assert!(same, "Werkzeug {tool}: {done:?} statt {hits:?}");
        }
        let _ = std::fs::remove_file(log);
    }

    /// Ab Werk laufen Zwischenbilder still, die Hilfe nennt sie trotzdem. Wer `I` drückt oder den Schalter angibt, bekommt
    /// Meldungen. Was nur MetalFX liest, baut der Worker in keinem Fall.
    #[test]
    fn pictures_between_stay_silent_until_someone_asks() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let start = |name: &str, set: &str, asked| {
            let (mut game, _packets, log) = loading_with(island(name), name, &[set]);
            game.begin_between(asked);
            (game, log)
        };
        let builds = |game: &Game| game.worker.switches.get("between");
        let said = |game: &Game| game.standing().map(|t| t.notice.text.clone());
        // So lange gibt es keine, dass es eine Meldung wert wäre.
        let lacking = |game: &mut Game| {
            game.announce(Verdict::Real(Why::Room));
            std::thread::sleep(Duration::from_millis(1600));
            game.announce(Verdict::Real(Why::Room));
        };

        let (mut game, log) = start("still-an", "between=1", false);
        assert_eq!((game.between(), builds(&game), said(&game)), (1.0, 0.0, None));
        lacking(&mut game);
        assert_eq!(said(&game), None);
        assert!(matches!(game.hud().extra, Some(Err(_))), "die Hilfe sagt, warum keine laufen");
        game.toggle_between();
        assert_eq!((game.between(), said(&game)), (0.0, Some("Zwischenbilder aus".into())));
        assert!(game.hud().extra.is_none());
        game.toggle_between();
        assert_eq!((game.between(), builds(&game)), (1.0, 0.0));
        assert_eq!(said(&game), Some("Zwischenbilder an, sobald sie hineinpassen".into()));
        lacking(&mut game);
        assert!(said(&game).is_some_and(|t| t.starts_with("Keine Zwischenbilder: ")), "{:?}", said(&game));
        let _ = std::fs::remove_file(log);

        // Auch ein Fehler bleibt still, die echten Bilder laufen ja weiter.
        let (mut game, log) = start("still-fehler", "between=1", false);
        game.refuse_between("kaputt".into());
        assert_eq!((game.between(), said(&game)), (0.0, None));
        let _ = std::fs::remove_file(log);

        let (mut game, log) = start("aus", "between=0", true);
        assert_eq!((game.between(), said(&game)), (0.0, None));
        game.toggle_between();
        assert_eq!(game.between(), 1.0, "`I` schaltet sie trotzdem an");
        let _ = std::fs::remove_file(log);
    }

    /// Aus dem Bundle gestartet liest niemand stderr: Fehlt nach dem Strich das Wasser oder laden die Shader nicht, steht
    /// der Grund im Protokoll, und kein Erfolg.
    #[test]
    #[cfg(unix)]
    fn what_fails_in_the_picture_is_in_the_log() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let link = std::env::temp_dir().join(format!("riversim-shader-{}", std::process::id()));
        std::os::unix::fs::symlink(renderer::resources::shaders(), &link).unwrap();
        let scene = island("stumm");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let (packets, from) = std::sync::mpsc::channel();
        let (mut game, log) = shading(Box::new(Fed(from)), "stumm", &[], link.clone());
        let (stamp, trigger) = (Stamp { world: 1, state: 0, year: 0.0 }, Trigger::Settled);
        packets.send(Packet::Full { stamp, scene }).unwrap();
        show(&mut game);
        // Dem Wasser fehlt der Abfluss.
        let (stamp, filled) = (Stamp { state: 1, ..stamp }, Some(heights.clone()));
        packets.send(Packet::Fast { stamp, trigger, heights, filled, fields: Vec::new() }).unwrap();
        game.receive();
        std::fs::remove_file(link).unwrap();
        game.told = None;
        game.reload_shaders();
        assert!(game.told.as_ref().is_some_and(|t| t.notice.error), "im Bild steht nichts davon");
        for k in 0..2 {
            game.journal.begin(Instant::now() + Duration::from_millis(60 * k));
        }
        game.journal.close();
        let noted = std::fs::read_to_string(&log).unwrap();
        for what in ["FEHLER Wasser nach dem Strich: ", "FEHLER Shader: "] {
            assert!(noted.contains(what), "{what}: {noted}");
        }
        assert!(noted.contains("LANGSAM") && !noted.contains("Shader neu geladen"), "{noted}");
        let _ = std::fs::remove_file(log);
    }

    /// Der Sprung geht ohne die Sicherung weiter, und erst seine Ankunft sagt es dem Spieler. Im Protokoll steht es gleich.
    /// Nach F5 kommt beides zusammen, und die Zeile steht nicht doppelt da.
    #[test]
    fn a_failed_backup_is_in_the_log_at_once() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for (what, then, told) in
            [(Action::Jump(100.0), vec![Command::Jump(100.0)], false), (Action::Save, Vec::new(), true)]
        {
            let mut s = Stage::new("stille-sicherung");
            s.game.act(what);
            assert!(matches!(s.took()[..], [Command::Save(_)]));
            s.game.told = None;
            s.fails(Failed::Save);
            assert_eq!((s.took(), s.game.told.is_some()), (then, told));
            s.game.journal.close();
            let noted = std::fs::read_to_string(&s.log).unwrap();
            assert_eq!(noted.matches("FEHLER Platte voll").count(), 1, "{noted}");
        }
    }

    /// Kommt das Paket eines Hiebs zwischen zwei Bildern an, etwa gleich nach dem Loslassen, trifft der nächste Druck
    /// weiter das wandernde Ufer und nicht die Höhe der Simulation darunter.
    #[test]
    fn a_packet_between_frames_leaves_the_wandering_bank() {
        use renderer::fields::local::Opening;
        let Some(_turn) = crate::gpu_turn() else { return };
        let (scene, mut next) = (island("ufer"), island("ufer-danach"));
        let mut heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let raised: Vec<f32> = heights.iter().map(|h| h + 0.3).collect();
        next.buffers.get_mut("heights").unwrap().bytes = bytemuck::cast_slice(&raised).to_vec();
        let (mut game, packets, log) = playing(scene, "ufer");
        let stamp = |state| Stamp { world: 1, state, year: 0.0 };
        packets.send(Packet::Full { stamp: stamp(1), scene: next }).unwrap();
        let view = renderer::Offscreen::new(&game.gpu.device, [64, 36]);
        let end = Instant::now() + Duration::from_secs(60);
        while game.shown.as_ref().unwrap().stamp != stamp(1) {
            assert!(Instant::now() < end, "der zweite Stand kommt nicht an");
            game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
        }
        // Mitten im Übergang, überall ein neues Bett: Zu sehen ist der gehobene Boden, die Simulation steht noch tiefer.
        let shown = game.shown.as_mut().unwrap();
        let opening = Opening { size: 2, beds: vec![[0; 2]; 4].into(), drift: vec![[0; 4]; 4].into() };
        shown.renderer.fields().set_opening(Some(opening));
        shown.clock.step(0.5, false, 60.0);
        shown.follow(false);
        // Auf Land am Fluss.
        game.camera.orbit =
            renderer::orbit::Orbit { target: Vec3::new(10.0, 6.0, -10.0), dist: 40.0, yaw: 0.0, pitch: 0.5 };
        game.cursor = Some(Vec2::new(32.0, 18.0));
        let place = |game: &Game| game.pointer().map(|p| Vec2::new(p.x, p.z)).unwrap();
        let seen = place(&game);
        let local = game.shown.as_mut().unwrap().ground.local.take();
        assert!(seen.distance(place(&game)) > 1.0, "der Test sieht kein Ufer");
        game.shown.as_mut().unwrap().ground.local = local;
        // Ein Hieb weit weg vom Zeiger.
        heights[0] += 0.1;
        let (trigger, heights) = (Trigger::Stroke, heights.into());
        packets.send(Packet::Fast { stamp: stamp(2), trigger, heights, filled: None, fields: Vec::new() }).unwrap();
        game.receive();
        assert_eq!(game.latest, Some(stamp(2)));
        assert!(seen.distance(place(&game)) < 1e-3, "{seen} gezeigt, {} getroffen", place(&game));
        let _ = std::fs::remove_file(log);
    }

    /// In einem Bild über einen Grat gezogen: Im Tal dahinter, das niemand sieht, schlägt die Spitzhacke nicht,
    /// aber unter dem Zeiger am Hang gegenüber, auch wenn die Kamera dabei fährt. Auf freiem Hang bleibt ihre
    /// Kerbe ohne Lücke.
    #[test]
    fn the_pickaxe_digs_only_what_the_screen_shows() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("grat"), "grat");
        let (_packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        // Von vorn (+z) nach hinten: Vorland, Grat bei z = 12, Tal, Hang ab z = -12.
        let profile = |z: f32| 2.0 + (9.0 - 2.0 * (z - 12.0).abs()).max(0.0) + (-12.0 - z).max(0.0) * 0.6;
        let s = game.shown.as_mut().unwrap();
        let w = &s.renderer.scene().manifest.world;
        let (n, cell, z0) = (w.n, w.cell, w.grid_origin[1]);
        let heights: Vec<f32> = (0..n * n).map(|k| profile(z0 + (k / n) as f32 * cell)).collect();
        s.ground.set_heights(&heights, 1.0);
        game.camera.orbit =
            renderer::orbit::Orbit { target: Vec3::new(0.0, 8.0, 12.0), dist: 26.0, yaw: 0.0, pitch: 0.2 };
        game.act(Action::Tool(5));
        // Zeigt auf den Boden bei (x, z).
        let aim = |game: &mut Game, x: f32, z: f32| {
            let g = &game.shown.as_ref().unwrap().ground;
            let camera = game.camera.camera(g);
            let (px, py, _) = camera.project(Vec3::new(x, g.at(Vec2::new(x, z)), z), game.size).unwrap();
            game.cursor = Some(Vec2::new(px, py));
            let p = game.pointer().unwrap();
            assert!(Vec2::new(p.x - x, p.z - z).length() < 0.5, "Zeiger bei {p} statt {x}, {z}");
        };
        // `slide`: So weit fährt die Kamera zwischen den beiden Bildern zur Seite.
        let mut stroke = |from: (f32, f32), to: (f32, f32), slide: f32| -> Vec<Vec2> {
            game.camera.orbit.target.x = 0.0;
            aim(&mut game, from.0, from.1);
            game.begin_stroke();
            game.camera.orbit.target.x = slide;
            aim(&mut game, to.0, to.1);
            game.strike_then_receive(Duration::from_millis(16));
            game.end_stroke();
            let dab = |c| if let Command::Dab(d) = c { Some(Vec2::new(d.x, d.z)) } else { None };
            sent.lock().unwrap().drain(..).filter_map(dab).collect()
        };
        let spacing = 1.5 * cell;
        for slide in [0.0, 4.0, -4.0] {
            let over = stroke((0.0, 13.0), (0.0, -30.0), slide);
            let valley: Vec<_> = over.iter().filter(|p| (-12.0..8.0).contains(&p.y)).collect();
            assert!(valley.is_empty(), "Kamera {slide:+}: Hiebe im verdeckten Tal: {valley:?}");
            let end = over.last().unwrap().distance(Vec2::new(0.0, -30.0));
            assert!(over.len() > 1 && end < spacing + 0.5, "Kamera {slide:+}: kein Hieb am Hang: {over:?}");
        }
        let free = stroke((-12.0, -22.0), (12.0, -36.0), 0.0);
        assert_eq!(free.len(), 1 + (Vec2::new(24.0, 14.0).length() / spacing) as usize, "{free:?}");
        assert!(free.windows(2).all(|p| (p[0].distance(p[1]) - spacing).abs() < 1e-2), "Lücke am freien Hang");
        let _ = std::fs::remove_file(log);
    }

    /// Jeder Strich zählt bis zu seinem letzten Hieb, auch wenn der erst im Paket am Strichende steckt und noch kein Stand
    /// den Strich davor enthält.
    #[test]
    fn every_stroke_counts_to_its_last_dab() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("hiebe");
        let (scale, sea) = (scene.manifest.world.height_scale, scene.manifest.world.sea_level);
        let mut heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let land = heights.iter().position(|h| *h > sea + 0.1).unwrap();
        let (mut game, packets, log) = playing(scene, "hiebe");
        game.cursor = Some(Vec2::new(32.0, 18.0));
        for state in 1..=3 {
            game.begin_stroke();
            assert!(game.waiting.is_some(), "der Strich beginnt nicht");
            game.end_stroke();
            heights[land] -= 0.01;
            let stamp = Stamp { world: 1, state, year: 0.0 };
            let (trigger, heights) = (Trigger::Settled, heights.clone().into());
            packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
            game.receive();
            let (cut, struck) = (game.cut[land], game.strokes.last().unwrap().1.by[0] * scale);
            let dug = 0.01 * state as f32 * scale;
            assert!((cut - dug).abs() < 1e-3 && (struck + dug).abs() < 1e-3, "Strich {state}: {cut}, {struck}");
        }
        let _ = std::fs::remove_file(log);
    }

    /// Jeder Stand erfährt, was Striche seit dem vorigen bewegten, mit Vorzeichen. Der Nachfolger eines verworfenen kennt
    /// dessen Striche schon: Sie stecken in den Höhen, an die sich die Szene erinnert. Der Abtrag für die Trübung
    /// zählt dagegen, bis ihn ein Stand zeigt.
    #[test]
    fn a_state_learns_what_strokes_moved_since_the_one_before() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("bewegt");
        let (scale, sea) = (scene.manifest.world.height_scale, scene.manifest.world.sea_level);
        let mut heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let land = heights.iter().position(|h| *h > sea + 0.1).unwrap();
        let (mut game, packets, log) = playing(scene, "bewegt");
        let mut state = 0;
        let mut strike = |game: &mut Game, by: f32| {
            state += 1;
            heights[land] += by / scale;
            let (stamp, trigger) = (Stamp { world: 1, state, year: 0.0 }, Trigger::Stroke);
            let heights = heights.clone().into();
            packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
            game.receive();
        };
        // Baut den nächsten Stand und gibt ihn samt dem Inhalt beider Puffer heraus.
        let build = |game: &mut Game, state: u64| {
            let stamp = Stamp { world: 1, state, year: 0.0 };
            packets.send(Packet::Full { stamp, scene: island("bewegt") }).unwrap();
            let end = Instant::now() + Duration::from_secs(60);
            while game.ready.is_none() {
                assert!(Instant::now() < end && game.failed.is_none(), "kein Stand: {:?}", game.failed);
                game.receive();
                // Sonst gewährt sie das Bild, hier zeichnet niemand.
                game.worker.grant(f32::INFINITY);
                std::thread::sleep(Duration::from_millis(5));
            }
            let built = game.ready.take().unwrap();
            let held = |name: &str| built.renderer.scene().buffer(name).map_or(0.0, |b| b.f32s().unwrap()[land]);
            let held = ["cut", "struck"].map(held);
            (built, held)
        };
        let same = |a: [f32; 2], b: [f32; 2]| (0..2).all(|k| (a[k] - b[k]).abs() < 1e-3);
        for by in [-0.5, 0.2] {
            strike(&mut game, by);
        }
        let (first, held) = build(&mut game, 2);
        assert!(same(held, [0.5, -0.3]), "erster Stand: {held:?}");
        strike(&mut game, -0.4);
        game.discard(first);
        let (second, held) = build(&mut game, 3);
        assert!(same(held, [0.9, -0.4]), "nach dem verworfenen: {held:?}");
        game.install(second);
        let (_, held) = build(&mut game, 4);
        assert!(same(held, [0.0; 2]), "ohne Strich: {held:?}");
        let _ = std::fs::remove_file(log);
    }

    /// Ein Strich endet mit seiner Welt. Sein Raster passt nicht in eine kleinere, die geladen wird, bevor ein Stand ihn
    /// enthält.
    #[test]
    fn a_stroke_does_not_reach_into_a_smaller_world() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("kleiner");
        let mut heights = scene.buffer("heights").unwrap().f32s().unwrap();
        let (mut game, packets, log) = playing(scene, "kleiner");
        *heights.last_mut().unwrap() += 0.01;
        let (stamp, trigger) = (Stamp { world: 1, state: 1, year: 0.0 }, Trigger::Stroke);
        let heights = heights.into();
        packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
        let (stamp, scene) = (Stamp { world: 2, state: 2, year: 0.0 }, island_of("kleiner", 32));
        packets.send(Packet::Full { stamp, scene }).unwrap();
        game.receive();
        assert!(game.strokes.len() == 1 && game.latest.unwrap().world == 2, "Strich oder neue Welt fehlt");
        let _ = std::fs::remove_file(log);
    }

    /// Eine Fahrt mit dem Zeiger über einem nahen Grat: für ein Bild bleibt sie eine Fahrt, auf Dauer zählt der Grat.
    #[test]
    fn a_glance_at_a_near_ridge_is_no_cut() {
        const DT: f32 = 1.0 / 60.0;
        const FAR: f32 = 40.0;
        const RIDGE: f32 = 4.0;
        let moment = |x: f32, reach: f32| Moment {
            camera: renderer::Camera { world_from_camera: Mat4::from_translation(Vec3::X * x), ..LENS },
            reach,
            size: [1728, 1052],
            world: 1,
            state: 1,
            running: false,
            speed: 0,
            jumping: false,
            stroking: false,
            strikes: 0,
            still: false,
            follows: true,
            gap: DT,
        };
        let means = Means { built: Some(true), plan: Some(Plan { pictures: 1, interval: DT }), across_swaps: false };
        let drive = |reach: f32| judge(Some(&moment(0.0, FAR)), Some(&moment(2.0, reach)), &means);

        assert_eq!(drive(approach(FAR, RIDGE, DT)), Verdict::Between);
        let stayed = (0..60).fold(FAR, |reach, _| approach(reach, RIDGE, DT));
        assert_eq!(drive(stayed), Verdict::Begin(Why::Cut));
        // Bei 30 Bildern je Sekunde gleitet es so schnell wie bei 60.
        let twice = approach(approach(FAR, RIDGE, DT), RIDGE, DT);
        assert!((approach(FAR, RIDGE, 2.0 * DT) - twice).abs() < 1e-3, "{twice}");
    }

    /// Im Zeitraffer ist das Paket am Strichende dem Bild um Hunderte Jahre voraus. Sein Wasser
    /// gegen den gezeigten Stand gehalten, verschöbe jeden Fluss der Welt und stünde als Lappen auf
    /// dem gehobenen Land. Erst wenn die Anzeigezeit die Simulation eingeholt hat, zählt es.
    #[test]
    fn stroke_water_waits_until_the_picture_has_caught_up() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("strichwasser");
        let sea = scene.manifest.world.sea_level;
        let fields = ["sim_receiver", "sim_area"].map(|f| scene.buffer(f).unwrap().clone());
        let heights = scene.buffer("heights").unwrap().f32s().unwrap();
        // Ein Strich hebt eine Stelle im Meer.
        let raised: Vec<f32> = heights.iter().map(|&h| if h < sea { h + 0.5 } else { h }).collect();
        let after = |state: u64, year: f64| Packet::Fast {
            stamp: Stamp { world: 1, state, year },
            trigger: Trigger::Settled,
            heights: raised.clone().into(),
            filled: Some(raised.iter().map(|h| h.max(sea)).collect()),
            fields: fields.to_vec(),
        };

        let (mut game, packets, log) = playing(scene, "strichwasser");
        game.set_running(true);
        packets.send(after(1, 400.0)).unwrap();
        game.receive();
        assert!(game.rolling() && game.water.is_none(), "Wasser aus der Zukunft liegt im Bild");
        // Steht die Welt, wirkt derselbe Strich sofort.
        game.set_running(false);
        let clock = &mut game.shown.as_mut().unwrap().clock;
        while clock.rolling(false) {
            clock.step(0.1, false, 60.0);
        }
        packets.send(after(2, 400.0)).unwrap();
        game.receive();
        assert!(game.water.is_some(), "in der Pause fehlt das Wasser des Strichs");
        let _ = std::fs::remove_file(log);
    }
}
