//! Das Spiel ohne Fenster: gezeigter Stand, Kamera, Werkzeug, Zeitraffer. `frame`
//! zeichnet ein Bild und wartet dabei nie auf Simulation oder Feldarbeit.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use glam::{Vec2, Vec3};
use renderer::fields::lift::Stroke;
use renderer::fields::light::{mood_switches, set_mood};
use renderer::orbit::Ground;
use renderer::pace::Pace;
use renderer::timer::GpuTimer;
use renderer::{Gpu, Renderer, Switches};
use sim::{Command, Failed, Packet, Stamp, Trigger, WorldSource};

use crate::brush::{Brush, Preview};
use crate::camera::{Drive, GameCamera, PRESETS};
use crate::clock::Clock;
use crate::journal::Journal;
use crate::notice::{self, About, Notice, Now, Told, way_back};
use crate::outlook::Cells;
use crate::takeover::{Built, Log, Worker};
use crate::tasks::{Change, Entry, Exit, Jump, Saving, Tasks, Way, Wish, World, Worth};
use crate::tools::{self, Setting, TOOLS};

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
/// So lange (s) muss die Kamera stehen, bis das Bild als ruhend gilt.
const STILL: f32 = 0.3;
/// GPU-Zeit je Bild für den nächsten Stand (ms).
const SLICE_MS: f32 = 4.25;
/// Davon für den gezeigten Stand, solange seine Relief-Fenster der Kamera nachlaufen: sonst
/// stünden Scheibe und Relief im selben Bild.
const CATCH_UP_MS: f32 = 1.5;
/// So viele Bilder nach einem Tausch gehören dem Licht, das den neuen Stand nachzieht:
/// 14 bei der Vorgabe 4 von `light_budget` (ms je Bild), mehr bei kleinerem Budget.
fn light_frames(budget: f32) -> u32 {
    2 + (48.0 / budget.max(1.0)).ceil() as u32
}
/// Größter Zeitschritt der Bewegungen (s). Die Strömungssimulation läuft bei Lücken ab
/// 1 s neu ein; ungekappt zöge ein Ruck damit den nächsten nach sich.
const MAX_DT: f32 = 0.1;

/// Womit eine Welt weichen darf, die das Spiel nicht sichern kann.
const FIRST_SAVE: &str = ", erst anhalten und speichern (F5)";
/// Hängt an der Meldung zum ersten F5 über einen Spielstand, den die Sitzung nicht kannte.
const ASIDE: &str = ". Der Spielstand davor ist aufgehoben, im Menü Zeitsprung";

/// Ein Strich, der noch nicht im Bild ist: Beginn, Ende, Stand der Welt danach.
struct Pending {
    begun: Instant,
    ended: Option<Instant>,
    /// Kam seine erste Höhe schon an (schnelles Paket)?
    height: bool,
    state: Option<u64>,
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
    /// Speichern und beenden, s. [`Game::leave`].
    Leave,
    /// Ansicht F1–F3 (0–2).
    View(usize),
    Fly,
    /// In die Welt, aus der man zuletzt kam: vor dem Zeitsprung, dem Laden, der neuen Insel. Noch einmal führt wieder
    /// hierher.
    Rewind(Way),
    /// Antwort auf [`Hud::choice`].
    Yield(Yield),
}

/// Laufender Zeitsprung in der Anzeige.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leap {
    pub years: f64,
    /// Gerechneter Anteil.
    pub share: f32,
    /// Abgebrochen; das laufende Stück rechnet noch zu Ende.
    pub ending: bool,
}

/// Eine Frage, ohne deren Antwort eine Welt verloren ginge.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub title: &'static str,
    pub text: String,
    /// Je Zeile, was sie sagt, und was sie bedeutet. Führt ein Weg in diese Welt, steht da dasselbe wie im Menü.
    pub rows: Vec<(String, Option<Way>, Yield)>,
}

/// Die Antwort.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Yield {
    /// Die Welt auf diesem Platz darf weichen.
    World(usize),
    /// Die im Bild geht ohne Sicherung.
    Shown,
    /// Alles bleibt, wie es ist.
    Nothing,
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
    /// Geht ohne F5 verloren, was seitdem geschah? Weil dieses Spiel nichts sichert oder es zuletzt nicht gelang.
    pub unguarded: bool,
    /// Damit endet das Spiel: keine Welt, kein neuer Stand mehr.
    pub failed: Option<String>,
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
    fn show(&self, renderer: &mut Renderer, time: f32, journal: &Journal) {
        if let Err(e) = renderer.set_water(time, &self.heights, &self.filled, &self.fields) {
            journal.say(format!("Wasser nach dem Strich: {e:#}"));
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
    /// Aufträge beim Worker, dazu ein angefordertes, noch nicht eingetroffenes Paket.
    building: usize,
    requested: bool,
    /// Wann der nächste Stand bestellt wurde.
    ordered: Instant,
    told: Option<Told>,
    /// Weltstände, deren Bau scheiterte: in Folge, und in der ganzen Sitzung.
    failed_builds: u32,
    faults: u32,
    /// Erste Fehlermeldung.
    failed: Option<String>,

    pub camera: GameCamera,
    pub drive: Drive,
    size: [u32; 2],
    /// Bildschirm-Pixel je logischem Pixel.
    pub scale: f32,
    time: f32,

    /// Mauszeiger (Pixel), `None` außerhalb des Fensters.
    pub cursor: Option<Vec2>,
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
    tasks: Tasks,
    /// Seed der Sitzung; daraus folgt die nächste Insel. Laden ändert ihn nicht.
    seed: u32,
    /// Ist die gezeigte Welt ein Spielstand?
    from_file: bool,
    saves: PathBuf,
    /// Hält den Ordner für dieses Spiel, s. [`crate::saves::open`]. `Err`: Von selbst sichert es nichts.
    folder: Result<Option<std::fs::File>, String>,
    /// Beim ersten Bild zu sagen.
    greeting: Option<String>,
    /// Das wartet auf eine Antwort ([`Hud::choice`]), und weshalb sich gar nichts sichern lässt.
    asked: Option<(Wish, Option<String>)>,
    /// Dieser Rang der Sicherungen steht in ihrer Dateizeit.
    ranked: Option<Vec<(usize, bool)>>,
    /// Ein Ablauf spielt (`--demo`, `--lapse`): Seine Welt braucht niemand wieder.
    scripted: bool,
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
    /// Weshalb es vor den laufenden Zeitsprung nicht zurückgeht. Steht in der Meldung an seinem Ende: Für sich
    /// überschriebe die sie nach einem kurzen Sprung sofort.
    unsaved: Option<String>,
    /// Die Welt vor dem laufenden Zeitsprung steht im Spielstand. Das sagt die Meldung an seinem Ende, wenn keine Sicherung
    /// davor führt.
    from_save: Option<&'static str>,
    /// Schalterwert der Strömungssimulation bei stehender Welt.
    water_sim: f32,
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
            slices: 0,
            since_swap: 0,
            late: false,
            last_stroke: None,
            water: None,
            dropped: 0,
            building: 0,
            // Das erste Paket einer Welt kommt von selbst.
            requested: true,
            ordered: Instant::now(),
            told: None,
            failed_builds: 0,
            faults: 0,
            failed: None,
            camera: GameCamera::new(),
            drive: Drive::default(),
            size,
            scale,
            time: 0.0,
            cursor: None,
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
            tasks: Tasks::default(),
            seed: 0,
            from_file: false,
            saves: crate::saves::file(),
            folder: Err(String::new()),
            greeting: None,
            asked: None,
            ranked: None,
            scripted: false,
            hidden: false,
            paused: None,
            view: (glam::Mat4::ZERO, 0.0),
            sim_rate: 0.0,
            halting: 0,
            unsaved: None,
            from_save: None,
            water_sim: 0.0,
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

    /// Womit die Sitzung beginnt: Seed der ersten Insel, `file` = stattdessen eine Welt daraus. Dazu die Sicherung
    /// der letzten, wenn eine daliegt.
    pub fn begin_with(&mut self, seed: u32, file: Option<&Path>, scripted: bool) {
        (self.seed, self.from_file, self.scripted) = (seed, file.is_some(), scripted);
        let real = |file: &Path| file.canonicalize().ok();
        if file.and_then(real).is_some_and(|file| real(&self.saves) == Some(file)) {
            self.tasks.open_save();
        }
        let found = crate::saves::open(&self.saves, scripted);
        self.tasks.adopt(&found.left, found.former);
        for &(slot, _) in &found.left {
            if let Some((island, year, at)) = crate::saves::describe(&self.saves, slot) {
                self.tasks.describe(slot, World { island: island.into(), year, from_file: true, filed: false, at });
            }
        }
        let alone = found.folder.as_ref().err().filter(|_| !scripted);
        self.greeting =
            alone.map(|why| format!("{why}. Dieses Spiel sichert nichts von selbst. Vor dem Beenden speichern (F5)"));
        self.folder = found.folder;
    }

    /// Darf diese Sitzung Sicherungen schreiben, und steht der Ordner noch? Neben einem zweiten Spiel nie: Auf den Plätzen
    /// liegen dessen Welten.
    fn guarded(&self) -> Result<(), String> {
        self.folder.as_ref().map_err(String::clone).and_then(|_| crate::saves::prepare(&self.saves))
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn ready(&self) -> bool {
        self.shown.is_some()
    }

    #[cfg(target_os = "macos")]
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
        let progress = |j: Jump| {
            let done = (self.latest.map_or(j.from, |l| l.year) - j.from) / j.years;
            Leap { years: j.years, share: done.clamp(0.0, 1.0) as f32, ending: j.cancelled }
        };
        let (resting, goal) = (!self.running && self.tasks.jump().is_none(), self.until());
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
            jump: self.tasks.jump().map(progress),
            change: self.tasks.change().map(|c| match c {
                Change::Island(_) => "Neue Insel entsteht",
                Change::Load { .. } => "Spielstand lädt",
                Change::Rewind { .. } => "Die andere Welt lädt",
            }),
            // Das Bild läuft nach einem Sprung noch nach, es zählt das Jahr der Simulation.
            rewind: self.ways(),
            choice: self.choice(),
            seed: (!self.from_file).then_some(self.island() as u32),
            notice: self.standing().map(|t| t.notice.clone()),
            gone: self.tasks.gone(),
            unguarded: !self.scripted
                && (self.folder.is_err() || self.tasks.failing() || self.tasks.homeless(self.worth())),
            failed: self.failed.clone(),
        }
    }

    pub fn act(&mut self, action: Action) {
        match action {
            Action::Tool(k) => (self.tool, self.moved) = (k.min(TOOLS.len() - 1), Instant::now()),
            Action::Radius(r) => self.set_radius(r),
            Action::Strength(s) => self.strength = s.clamp(*STRENGTH.start(), *STRENGTH.end()),
            // Ob eine andere Welt läuft, steht mit ihr fest: Laden hält an.
            Action::Run(on) => match self.tasks.closed() {
                Some(what) => self.tell(what, false),
                None => self.set_running(on),
            },
            Action::Speed(k) => {
                self.speed = k.min(SPEEDS.len() - 1);
                self.feed();
            }
            Action::Jump(years) => self.jump(years),
            Action::CancelJump => self.cancel_jump(),
            Action::Leave => {
                self.end_stroke();
                self.asked = None;
                self.tasks.leave();
                self.cancel_jump();
            }
            Action::NewIsland => self.new_island(),
            Action::Save => drop(self.save()),
            Action::Load => self.load(),
            Action::View(k) => {
                // Die Kamera fährt von selbst: Ein gehaltener Strich zöge quer über die Insel mit.
                self.end_stroke();
                self.preset(k, false);
            }
            Action::Fly => {
                self.end_stroke();
                self.toggle_fly();
            }
            Action::Rewind(way) => self.rewind(way),
            Action::Yield(what) => self.answer(what),
        }
    }

    fn tell(&mut self, text: impl Into<String>, error: bool) {
        self.note(text.into(), error, About::Event);
    }

    /// Eine Meldung, die nur gilt, solange `about` stimmt.
    fn tell_while(&mut self, about: About, text: impl Into<String>) {
        self.note(text.into(), false, about);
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
        Now { running: self.running, busy: self.tasks.jump().is_some() || self.tasks.change().is_some() }
    }

    /// Steht dem etwas im Weg ([`Tasks::obstacle`], [`Tasks::fixed`])? Dann sagt es das Spiel.
    fn hindered(&mut self, by: Option<&'static str>) -> bool {
        let Some(what) = by else { return self.shown.is_none() };
        self.tell(what, false);
        true
    }

    fn jump(&mut self, years: f64) {
        let (false, Some(l)) = (self.hindered(self.tasks.fixed()), self.latest) else { return };
        self.end_stroke();
        let (guarded, wish) = (self.guarded(), Wish::Jump(years));
        let crowded = guarded.is_ok() && self.tasks.crowded(self.worth(), wish);
        let built = self.worth() == Worth::Built;
        let bare = crowded || guarded.is_err() && built && !self.tasks.answered();
        let returns = if guarded.is_ok() { self.returns(wish) } else { self.reloads() };
        if bare && !returns && self.ask(wish, &guarded) {
            return;
        }
        if self.returns(wish) {
            self.tasks.doubt_save();
        }
        // Wo das Spiel nichts sichern kann, weicht die Welt nach dem Sprung auch F9 nicht ([`Game::change`]).
        let way = if guarded.is_ok() { ". F9 führt davor zurück" } else { ". Die Welt davor steht im Spielstand" };
        self.from_save = self.reloads().then_some(way);
        // Erst sichern, dann springen: Die Simulation arbeitet der Reihe nach.
        let keep = !crowded && self.tasks.worth_keeping(self.worth(), true);
        self.unsaved = match guarded {
            Ok(()) if keep => {
                self.back_up();
                None
            }
            // Um eine Insel ohne Striche ist es nicht schade.
            Ok(()) => built.then(|| "Alle Plätze für Sicherungen sind belegt".into()),
            Err(e) => Some(e),
        };
        self.unsaved.take_if(|_| self.scripted || self.from_save.is_some());
        self.tasks.begin_jump(l.year, years);
        self.source.send(Command::Jump(years));
    }

    /// Fragt den Spieler, bevor `wish` geschieht. `false`: Es gibt keinen.
    fn ask(&mut self, wish: Wish, guarded: &Result<(), String>) -> bool {
        if !self.scripted {
            self.asked = Some((wish, guarded.clone().err()));
        }
        !self.scripted
    }

    /// Die Frage dazu.
    fn choice(&self) -> Option<Choice> {
        let (wish, unguarded) = self.asked.as_ref()?;
        if let Some(why) = unguarded {
            return Some(Choice {
                title: "Ohne Weg zurück springen?",
                text: format!("{why}. Die Welt davor bleibt nur, wenn sie vorher gespeichert ist (F5)."),
                rows: vec![("Springen".into(), None, Yield::Shown)],
            });
        }
        let year = self.latest.map_or(0.0, |l| l.year);
        let rivals = self.tasks.rivals(*wish, self.island(), year).into_iter();
        let (why, shown) = match wish {
            Wish::Jump(_) => ("Für den Weg zurück vor den Sprung fehlt einer", "Keine, ohne Weg zurück springen"),
            Wish::Change(_) => ("Für diesen Wechsel fehlt einer", "Die im Bild"),
            Wish::Keep => ("Für die Welt im Bild fehlt einer", "Keine, die im Bild hält nur F5 fest"),
        };
        let slots = crate::saves::SLOTS;
        Some(Choice {
            title: "Welche Welt darf weichen?",
            text: format!("Alle {slots} Plätze für Sicherungen sind belegt. {why}. Was hier weicht, ist fort."),
            rows: rivals
                .map(|(slot, entry)| (entry.name, Some(entry.way), Yield::World(slot)))
                .chain([(shown.into(), None, Yield::Shown)])
                .collect(),
        })
    }

    fn answer(&mut self, what: Yield) {
        let Some((wish, _)) = self.asked.take() else { return };
        match (what, wish) {
            (Yield::World(slot), _) => {
                self.tell(format!("„{}“ weicht", self.named(slot)), false);
                if wish == Wish::Keep && !self.latest.is_some_and(|here| self.tasks.unsaved(here)) {
                    return self.tasks.clear(slot);
                }
                self.tasks.give(Some(slot));
            }
            (_, Wish::Keep) => {
                self.tell("Diese Welt bekommt keinen Platz, auch beim Beenden nicht. Fest hält sie nur F5", false);
                return self.tasks.decline();
            }
            (Yield::Shown, _) => self.tasks.give(None),
            (Yield::Nothing, _) => return,
        }
        match wish {
            Wish::Jump(years) => {
                // Danach nicht gleich die nächste Frage, für die Welt nach dem Sprung.
                self.tasks.skip_autosave(Instant::now());
                self.jump(years);
            }
            Wish::Change(change) => self.change(change),
            Wish::Keep => self.write_autosave(),
        }
        // Es kam nicht dazu, etwa weil der Ordner inzwischen fehlt: Für das nächste Mal gilt die Antwort nicht.
        if self.tasks.free() {
            self.tasks.drop_change();
        }
    }

    /// So steht die Welt auf diesem Platz im Menü.
    fn named(&self, slot: usize) -> String {
        let ways = self.ways();
        let on = |entry: &Entry| self.tasks.left(entry.way).is_some_and(|left| left.slot == slot);
        let Some(k) = ways.iter().position(on) else { return "Eine Welt".into() };
        let [name, age] = &crate::ui::format::worlds(&ways)[k];
        if age.is_empty() { name.clone() } else { format!("{name} ({age})") }
    }

    /// Steht die Welt im Bild genau so im Spielstand?
    fn filed(&self) -> bool {
        self.latest.is_some_and(|here| self.tasks.filed(here)) && !self.striking()
    }

    /// s. [`Tasks::reloads`].
    fn reloads(&self) -> bool {
        self.latest.is_some_and(|here| self.tasks.reloads(here)) && !self.striking()
    }

    /// s. [`Tasks::returns`].
    fn returns(&self, wish: Wish) -> bool {
        self.latest.is_some_and(|here| self.tasks.returns(here, wish)) && !self.striking()
    }

    /// Was an der Welt im Bild hängt.
    fn worth(&self) -> Worth {
        self.latest.map_or(Worth::Built, |here| self.tasks.worth(here))
    }

    /// Fehlt der letzte Strich noch im jüngsten Stand der Simulation?
    fn striking(&self) -> bool {
        self.last_stroke.is_some_and(|l| l.state.is_none())
    }

    fn ways(&self) -> Vec<Entry> {
        self.tasks.ways(self.island(), self.latest.map_or(0.0, |l| l.year))
    }

    /// Sichert die Welt, bevor sie springt oder einer anderen weicht. `false`: Es ist kein Platz frei.
    fn back_up(&mut self) -> bool {
        let Some(slot) = self.tasks.begin_backup(self.worth()) else { return false };
        // Die Datei von vorhin bleibt, bis die neue ganz dasteht: Vielleicht ist es die letzte automatische Sicherung.
        self.source.send(Command::Save(crate::saves::back(&self.saves, slot)));
        true
    }

    /// Sichert eine veränderte Welt von selbst, sobald es niemanden stört. Davon erfährt nur, wer nach einem Absturz neu
    /// startet ([`Game::begin_with`]).
    fn autosave(&mut self) {
        let now = Instant::now();
        let Some(here) = self.latest.filter(|_| self.shown.is_some() && self.asked.is_none()) else { return };
        let calm = self.last_stroke.is_none_or(|l| now.duration_since(l.ended) >= AUTOSAVE_PAUSE);
        if !calm || self.stroke.is_some() {
            return;
        }
        // Nicht erst nach fünf Minuten: Bis dahin hängt mehr an ihr.
        if self.folder.is_ok() && self.tasks.asks_room(here, now) {
            self.ask(Wish::Keep, &Ok(()));
        } else if self.tasks.autosave_due(here, now) {
            self.write_autosave();
        }
    }

    fn write_autosave(&mut self) {
        if self.scripted {
            return;
        }
        if self.folder.is_err() {
            return self.tasks.skip_autosave(Instant::now());
        }
        if let Err(e) = self.guarded() {
            return self.autosave_failed(e);
        }
        let Some(slot) = self.tasks.begin_autosave(self.worth()) else {
            return self.tasks.skip_autosave(Instant::now());
        };
        let file = crate::saves::back(&self.saves, slot);
        self.journal.event("Automatische Sicherung");
        self.source.send(Command::Save(file));
    }

    /// Nach jeder Änderung an den Wegen zurück und jeder neuen Sicherung, sobald keine mehr schreibt. Ein F5 hält das
    /// nicht auf: Ersetzt es eine Welt, muss deren Sicherung vorher ihren Rang haben.
    fn rank_backups(&mut self) {
        if self.folder.is_err() || self.tasks.saving_backup() {
            return;
        }
        let order = self.tasks.order();
        if self.ranked.as_ref() != Some(&order) {
            crate::saves::rank(&self.saves, &order);
            self.ranked = Some(order);
        }
    }

    fn autosave_failed(&mut self, e: String) {
        if self.tasks.autosave_failed(Instant::now()) {
            self.tell(format!("Automatische Sicherung gescheitert: {e}"), true);
        }
    }

    fn cancel_jump(&mut self) {
        if self.tasks.cancel_jump() {
            self.source.send(Command::CancelJump);
        }
    }

    /// Nach [`Action::Leave`] in jedem Bild zu fragen: Ist gespeichert, darf das Fenster zu?
    /// Scheitert das Speichern, bleibt das Spiel offen.
    pub fn leave(&mut self) -> bool {
        let exit = self.tasks.exit();
        if exit == Exit::Save && !self.save() {
            self.tasks.stay();
        }
        exit == Exit::Quit
    }

    /// Beenden ohne Speichern gilt auch nach „Speichern und beenden“, solange das noch wartet.
    pub fn forgo_save(&mut self) {
        self.tasks.stay();
    }

    /// Bis zu diesem Jahr läuft das Bild nach, was die Simulation bisher schickte. Kommt kein Weltstand
    /// mehr, zählt nur noch das Jahr.
    fn until(&self) -> Option<f64> {
        let shown = self.shown.as_ref()?;
        shown.clock.until().filter(|_| self.failed.is_none() || shown.clock.rolling(false))
    }

    fn new_island(&mut self) {
        if self.hindered(self.tasks.fixed()) {
            return;
        }
        self.change(Change::Island(sim::next_seed(self.seed)));
    }

    /// Eine andere Welt soll her. Erst sichern, sonst bleibt diese.
    fn change(&mut self, change: Change) {
        self.end_stroke();
        let guarded = self.guarded();
        if let (Err(e), false) = (&guarded, self.scripted) {
            // Eine geformte Welt geht nur, wenn F5 genau diesen Stand hat.
            if self.worth() == Worth::Built && !self.filed() {
                // Vor dem Laden nicht: Das F5 ersetzte den Spielstand, den der Spieler gerade holen will.
                let first = if matches!(change, Change::Load { .. }) { "" } else { FIRST_SAVE };
                return self.tell(format!("{e}. Diese Welt bleibt{first}"), true);
            }
        }
        let wish = Wish::Change(change);
        let crowded = guarded.is_ok() && self.tasks.crowded(self.worth(), wish);
        if crowded && !self.returns(wish) && self.ask(wish, &guarded) {
            return;
        }
        if !matches!(change, Change::Load { .. }) && self.returns(wish) {
            self.tasks.doubt_save();
        }
        self.tasks.begin_change(change);
        // Eine neue Insel läuft im Tempo der alten weiter, eine geladene Welt steht. Scheitert das Laden, läuft die alte.
        if !matches!(change, Change::Island(_)) {
            self.set_running(false);
        }
        let keep = guarded.is_ok() && !crowded && self.tasks.worth_keeping(self.worth(), false);
        if !keep || !self.back_up() {
            self.exchange();
        }
    }

    /// Schickt den Tausch ab, sobald alles Speichern davor beantwortet ist.
    fn exchange(&mut self) {
        match self.tasks.change_due() {
            Some(Change::Island(seed)) => self.source.send(Command::Generate { seed }),
            Some(Change::Load { .. }) => self.source.send(Command::Load(self.saves.clone())),
            Some(Change::Rewind { way, .. }) => {
                let file = match way {
                    Way::Former => Some(crate::saves::former(&self.saves)),
                    Way::Last | Way::Other | Way::Waiting(_) => {
                        self.tasks.left(way).map(|left| crate::saves::back(&self.saves, left.slot))
                    }
                };
                if let Some(file) = file {
                    return self.source.send(Command::Load(file));
                }
                // Eine andere als die angebotene lädt es nie.
                if let Some(on) = self.tasks.drop_change() {
                    self.set_running(on);
                }
                self.tell("Zu dieser Welt führt kein Weg mehr. Die im Bild bleibt", true);
            }
            None => {}
        }
    }

    /// `false`: Es kam nicht in Gang, der Grund steht in der Meldung.
    fn save(&mut self) -> bool {
        !self.hindered(self.tasks.obstacle()) && self.store()
    }

    /// Schickt F5 ab, auch mitten in einem Zeitsprung: Dort holt [`WorldSource::quit`] es nach.
    fn store(&mut self) -> bool {
        // Der Spielstand einer früheren Sitzung bleibt im Spiel erreichbar.
        let strange = self.tasks.strange_save();
        let aside = |()| if strange { crate::saves::set_aside(&self.saves) } else { Ok(()) };
        if let Err(e) = crate::saves::prepare(&self.saves).and_then(aside) {
            self.tell(e, true);
            return false;
        }
        self.tasks.begin_save(self.shown_year());
        // Was dabei aus dem Spielstand verschwindet, zählt schon jetzt wieder auf seinem Platz.
        self.rank_backups();
        self.source.send(Command::Save(self.saves.clone()));
        true
    }

    fn load(&mut self) {
        if self.hindered(self.tasks.fixed()) {
            return;
        }
        // Das erste F5 schreibt vielleicht noch.
        if !self.tasks.saving_game() && !self.saves.is_file() {
            self.tasks.lose_save();
            self.tell("Noch kein Spielstand. Erst speichern (F5)", false);
            return;
        }
        self.change(Change::Load { running: self.running });
    }

    /// In eine Welt, aus der man kam. Der Spielstand bleibt, wie er ist.
    fn rewind(&mut self, way: Way) {
        if self.hindered(self.tasks.fixed()) {
            return;
        }
        if !self.ways().iter().any(|entry| entry.way == way) {
            return self.tell("Es gibt noch keine Welt, in die es zurückgeht", false);
        }
        self.change(Change::Rewind { way, running: self.running });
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
        let calm = self.stroke.is_none() && self.tasks.free();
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
    /// ein Strich ihn ändert.
    fn behind(&self) -> bool {
        self.shown.as_ref().is_some_and(|s| {
            Some(s.stamp) != self.latest
                && (self.running || s.clock.roll || s.clock.beyond() || self.outdated(&s.stamp) || self.replaced(s))
        })
    }

    /// Läuft die Welt im Bild, im Zeitraffer oder beim Ausrollen nach dem Anhalten?
    fn rolling(&self) -> bool {
        self.shown.as_ref().map_or(self.running, |s| s.clock.rolling(self.running))
    }

    fn busy(&self) -> bool {
        self.requested || self.building > 0 || self.ready.is_some()
    }

    pub fn set_running(&mut self, on: bool) {
        if self.running && !on {
            self.paused = Some((Instant::now(), self.shown_year()));
        } else if on {
            self.paused = None;
        }
        self.running = on;
        self.feed();
    }

    /// Hält die Simulation im Vorlauf der Anzeigezeit.
    fn feed(&mut self) {
        let rate = SPEEDS[self.speed];
        let ahead = self.shown.as_mut().map_or(rate, |s| s.clock.sim_rate(rate));
        let rate = if self.running && !self.hidden { ahead } else { 0.0 };
        if std::mem::replace(&mut self.sim_rate, rate) != rate {
            self.halting += usize::from(rate == 0.0);
            self.source.send(Command::Rate(rate));
        }
    }

    /// Tempo aus `SPEEDS`, das `rate` am nächsten liegt.
    pub fn set_speed(&mut self, rate: f64) {
        let off = |k: &usize| (SPEEDS[*k] - rate).abs();
        self.speed = (0..SPEEDS.len()).min_by(|a, b| off(a).total_cmp(&off(b))).unwrap_or(0);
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

    /// Eine Stufe größer oder kleiner: über 3 in Schritten von 2, darunter von 0,6.
    pub fn change_radius(&mut self, larger: bool) {
        let fine = self.radius < 2.9 || (self.radius < 3.1 && !larger);
        let step = if fine { 0.6 } else { 2.0 };
        let radius = self.radius + if larger { step } else { -step };
        self.set_radius(if radius < 3.0 && !fine { 3.0 } else { radius });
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

    pub fn preset(&mut self, index: usize, jump: bool) {
        let Some(s) = &self.shown else { return };
        let aspect = self.size[0] as f32 / self.size[1] as f32;
        if let Err(e) = self.camera.preset(&PRESETS[index], s.renderer.scene(), &s.ground, aspect, jump) {
            self.journal.say(format!("Ansicht F{}: {e:#}", index + 1));
        }
    }

    /// Nächste Lichtstimmung; nach der letzten wieder das Licht vom Start.
    pub fn next_mood(&mut self) {
        self.mood = mood_after(&self.base, self.mood);
        self.set_weather();
        let name = self.mood.checked_sub(1).map_or("wie beim Start", |k| KEY_MOODS[k]);
        self.tell(format!("Licht: {name}"), false);
    }

    /// Nächste Windstärke; nach der letzten wieder der Wind, den das Licht mitbringt.
    pub fn next_wind(&mut self) {
        self.wind = (self.wind + 1) % (KEY_WINDS.len() + 1);
        self.set_weather();
        let name = self.wind.checked_sub(1).map_or("normal", |k| KEY_WINDS[k].0);
        self.tell(format!("Wind: {name}"), false);
    }

    /// Ohne Ring formt nichts: Ein laufender Strich endet, und der nächste Druck holt den Ring nur zurück (`press`).
    pub fn toggle_rim(&mut self) {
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
        self.journal.event("Shader neu geladen");
        // Auch hier entscheidet der Start, ob der Regen in die Shader kommt (`set_weather`).
        let switches = &mut s.renderer.switches;
        let rain = switches.get("shower");
        switches.set("shower", self.base.get("shower")).expect("Schalter des Schauers");
        let done = s.renderer.reload_shaders(&self.gpu);
        s.renderer.switches.set("shower", rain).expect("Schalter des Schauers");
        match done {
            Ok(()) => self.journal.say("Shader neu geladen"),
            Err(e) => self.journal.say(format!("Shader-Fehler (alter Stand bleibt):\n{e:#}")),
        }
    }

    /// Nimmt das Gelände Hiebe an? Sonst verfallen sie: auf eine Welt, die gerade getauscht wird, und
    /// nach „Speichern und beenden“.
    fn takes_strokes(&self) -> bool {
        self.tasks.closed().is_none() && !self.tasks.leaving()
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
            if let Some(w) = &mut self.waiting {
                w.ended = Some(Instant::now());
            }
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
            if command == Command::StrokeBegin {
                self.tasks.touch();
                let begun = Instant::now();
                self.waiting.get_or_insert(Pending { begun, ended: None, height: false, state: None });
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
        self.running || self.tasks.jump().is_some()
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
        let camera = self.camera.camera(&self.shown.as_ref()?.ground);
        Some((camera.position(), camera.ray(cursor.into(), self.size)))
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
    /// Welt?
    pub fn active(&self) -> bool {
        self.rolling() || self.stroke.is_some() || !self.tasks.free() || !self.settled()
    }

    /// Erst der Hieb, dann die Pakete: Gezielt ist er auf den Boden des letzten Bilds. Das Paket des
    /// vorigen Hiebs nimmt diesem bis zum nächsten `Shown::follow` die wandernden Ufer
    /// (`Ground::local`), und der Hieb landete daneben.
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
        let gap = self.journal.begin(now).unwrap_or(Duration::from_millis(16));
        self.journal.stage("Warten auf die Bildfläche", waited);
        self.log.frame(gap, self.building > 0);
        self.journal.building(self.building > 0);
        self.strike_then_receive(gap);
        self.write_log();
        let dt = gap.as_secs_f32().min(MAX_DT);
        let aiming = self.aiming();
        let Some(s) = &mut self.shown else {
            self.time += dt;
            self.brush.loading(&self.gpu, view, self.size, self.scale, self.time);
            return;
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
        let middle = Vec2::new(self.size[0] as f32, self.size[1] as f32) * 0.5;
        let sized = if self.sizing { self.ray(middle).and_then(|r| self.hit(r)) } else { None };
        let pointer = sized.or(if aiming { self.pointer() } else { None });
        let (held, tool) = (self.held(), self.effective());
        let s = self.shown.as_mut().expect("eben geprüft");

        // Scharf ist der Pinsel, sonst die Bildmitte; die Schärfe gleitet nach.
        let focus = match pointer {
            Some(p) => (p - camera.position()).dot(camera.forward()),
            None if self.camera.flying() => s.ground.hit(camera.position(), camera.forward(), 400.0),
            None => self.camera.orbit.dist,
        };
        s.renderer.focus += (focus - s.renderer.focus) * (1.0 - (-dt / 0.15).exp());

        // Im Zeitraffer fließt das Wasser analytisch. Sonst läuft die Strömungssimulation auch
        // im Strich weiter: Der nächste Stand übernimmt ihre Strömung (`Renderer::continue_from`).
        let still = !rolling;
        let _ = s.renderer.switches.set("water_sim", if still { self.water_sim } else { 0.0 });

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
        let sliced = self.ready.is_some() && !self.prepared && !held;
        let lighting = self.since_swap <= light_frames(s.renderer.switches.get("light_budget"));
        s.renderer.field_ms = if sliced || lighting { CATCH_UP_MS } else { f32::INFINITY };
        let started = Instant::now();
        s.renderer.set_scale(self.pace.as_ref().and_then(Pace::scale));
        s.renderer.render(&self.gpu, &camera, self.time, dt, view);
        self.drawn =
            Drawn { state: self.log.takeovers(), settle: s.renderer.frame_uniforms().settle.x, year: s.clock.now() };
        self.log.submitted(&self.gpu, started);
        let timer = s.renderer.timer.as_ref();
        self.journal.rendered(&s.renderer.trace, timer.map(|t| t.serial()));
        if let Some(t) = timer {
            let times = t.collect_numbered(&self.gpu.device, &self.gpu.queue);
            if let Some(p) = &mut self.pace {
                p.begun(t.serial());
                if p.measured(t.take_ends()) {
                    let g = p.governor();
                    let what = format!("Auflösung {}, Takt {:.1} ms", g.scale(), g.interval());
                    // Selten, und nur mit Zeitpunkt neben einem langen Bild zu gebrauchen.
                    self.journal.write(&format!("{what} (GPU im Mittel {:.1} ms)", g.mean().unwrap_or(0.0)));
                    self.journal.event(what);
                }
                let [w, h] = [s.renderer.internal_size()[1], s.renderer.size()[1]];
                self.journal.paced(&p.take_shown(), p.period(), w as f32 / h as f32);
            }
            self.journal.gpu(times);
        }
        if let Some(p) = pointer.filter(|_| self.show_rim) {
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
            self.brush.draw(&self.gpu, view, &camera, self.size, self.scale, &s.ground, &look);
        }
        self.since_swap = self.since_swap.saturating_add(1);
        self.advance_next(&camera);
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
                    self.latest = Some(stamp);
                    self.tasks.meet(stamp, self.from_file, Instant::now());
                    if let Some(l) = self.last_stroke.as_mut().filter(|_| trigger == Trigger::Settled) {
                        l.state.get_or_insert(stamp.state);
                    }
                    let ended = self.waiting.as_ref().is_some_and(|w| w.ended.is_some() && w.state.is_none());
                    if let Some(s) = self.shown.as_mut().filter(|s| s.stamp.world == stamp.world) {
                        if trigger == Trigger::Stroke || (trigger == Trigger::Settled && ended) {
                            let scale = s.renderer.scene().manifest.world.height_scale;
                            add_cut(&mut self.cut, s.clock.last(), &heights, scale);
                            let n = s.renderer.scene().manifest.world.n;
                            if let Some(stroke) = Stroke::between(n, s.clock.last(), &heights) {
                                // Sonst kopierte der Strich die Felder, die der Zeiger noch hält.
                                s.ground.local = None;
                                s.renderer.strike(&stroke, false);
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
                        if self.tasks.jump().is_some() && stamp.year > s.clock.now() {
                            s.clock.leap();
                        }
                        // Solange die Anzeigezeit läuft, liegt das Wasser der Simulation in der Zukunft des
                        // Bilds: Gegen den gezeigten Stand gehalten, spränge es in der ganzen Welt voraus und
                        // läge auf Boden, den es noch nicht gibt. Den Strich trägt dann allein das Gelände,
                        // sein Wasser gleitet mit dem Stand herein, der ihn enthält.
                        if let Some(filled) = filled.filter(|_| !s.clock.rolling(self.running)) {
                            let water = StrokeWater { stamp, heights: shape, filled, fields };
                            water.show(&mut s.renderer, self.time, &self.journal);
                            self.water = Some(water);
                        }
                    } else {
                        self.early = Some((stamp, heights));
                    }
                    if trigger == Trigger::JumpEnd {
                        self.tasks.unmoved(stamp);
                        if self.tasks.jump().is_some_and(|jump| jump.from == stamp.year) {
                            // Abgebrochen, bevor er begann: Es gibt kein Davor.
                            (self.from_save, self.unsaved) = (None, None);
                        }
                        let kept = self.tasks.end_jump(stamp.year);
                        let back = if kept { way_back(Some(true)) } else { self.from_save.unwrap_or_default() };
                        self.unsaved.take_if(|_| kept);
                        let (text, error) = notice::jump_ended(stamp.year, back, self.unsaved.take());
                        self.note(text, error, About::Before);
                    }
                    if let Some(w) = self.waiting.as_mut().filter(|w| !w.height && trigger != Trigger::Timelapse) {
                        w.height = true;
                        self.log.touched = Some(w.begun);
                    }
                    if let Some(w) = self.waiting.as_mut().filter(|w| w.ended.is_some() && trigger == Trigger::Settled)
                    {
                        w.state.get_or_insert(stamp.state);
                    }
                }
                Packet::Full { stamp, mut scene, .. } => {
                    self.latest = Some(stamp);
                    self.tasks.meet(stamp, self.from_file, Instant::now());
                    (self.requested, self.parted) = (false, true);
                    if self.shown.as_ref().is_some_and(|s| s.stamp.world != stamp.world) {
                        // Ein Strich endet mit seiner Welt.
                        (self.last_stroke, self.stroke, self.waiting) = (None, None, None);
                    }
                    self.building += 1;
                    let same = self.shown.as_ref().filter(|s| s.stamp.world == stamp.world);
                    // Ein volles Paket enthält alle Hiebe der Pakete vor ihm.
                    let cut = std::mem::take(&mut self.cut);
                    if same.is_some() {
                        attach_cut(&mut scene, &cut);
                    }
                    let carry = same.map(|s| s.renderer.carry());
                    self.worker.build(stamp, scene, self.size, carry);
                }
                Packet::Halted => self.halting = self.halting.saturating_sub(1),
                Packet::Saved { path, bytes } => {
                    self.journal.say(format!("gespeichert: {}", path.display()));
                    let year = self.latest.map_or(0.0, |l| l.year);
                    self.ranked = None;
                    let filed = self.latest.is_some_and(|here| self.tasks.filed(here));
                    let saved = self.tasks.end_save(true);
                    if let Some(here) = self.latest {
                        self.tasks.secured(here, Instant::now());
                    }
                    if let Some(Saving::Backup(slot, worth)) = saved {
                        let world = World {
                            island: self.island(),
                            year,
                            from_file: self.from_file,
                            filed,
                            at: Some(SystemTime::now()),
                        };
                        self.tasks.backed_up(slot, worth, world);
                    }
                    let aside = matches!(saved, Some(Saving::Game(_))) && crate::saves::settle(&self.saves, true);
                    self.tasks.set_aside(aside);
                    self.exchange();
                    let seen = match saved {
                        Some(Saving::Backup(..) | Saving::Auto(..)) => continue,
                        Some(Saving::Game(seen)) => seen,
                        None => year,
                    };
                    // Das Bild hängt der Simulation nach. Ohne ein Wort davon läse sich ihr Jahr wie ein Fehler.
                    let [year, seen] = [year, seen].map(crate::ui::format::years);
                    let late = if seen == year { String::new() } else { format!(". Das Bild zeigte noch Jahr {seen}") };
                    let aside = if aside { ASIDE } else { "" };
                    self.tell(format!("Gespeichert: Jahr {year}, {} MB{late}{aside}", bytes.div_ceil(1 << 20)), false);
                }
                // Die Welt läuft weiter; nur ohne jedes Bild ist es das Ende.
                Packet::Error(what, e) if self.shown.is_some() => {
                    self.journal.say(format!("Fehler: {e}"));
                    if what == Failed::Save && self.tasks.backing_up() {
                        // Der Sprung läuft trotzdem, der Spielstand ist nicht betroffen.
                        self.tasks.end_save(false);
                        self.unsaved = self.from_save.is_none().then_some(e);
                        continue;
                    }
                    if what == Failed::Save && self.tasks.autosaving() {
                        self.tasks.end_save(false);
                        self.autosave_failed(e);
                        // Vielleicht wartete ein Tausch darauf, für dessen Welt sich keine eigene Sicherung lohnt.
                        self.exchange();
                        continue;
                    }
                    let waited = what == Failed::Save && self.tasks.change().is_some();
                    if let Some(on) = self.tasks.lost(what) {
                        self.set_running(on);
                    }
                    if what == Failed::Save && !self.tasks.saving_game() {
                        crate::saves::settle(&self.saves, false);
                    }
                    let kept = waited && self.tasks.change().is_none();
                    let e = if kept { format!("{}. Diese Welt bleibt", e.trim_end_matches('.')) } else { e };
                    let mut over = what == Failed::Thread;
                    if over {
                        // Auch kein Schritt mehr.
                        self.halting = 0;
                    }
                    if what == Failed::Full {
                        // Wie ein gescheiterter Bau: Der nächste wird gleich bestellt.
                        self.requested = false;
                        over = self.missed();
                    }
                    // Kommt nie wieder ein Stand, bleibt das im Bild stehen.
                    if over {
                        self.fail(e);
                    } else {
                        self.tell(e, true);
                    }
                }
                Packet::Error(_, e) => self.fail(e),
            }
        }
        while let Some(built) = self.worker.try_recv() {
            self.building = self.building.saturating_sub(1);
            match built {
                // Eine neue Welt ist schon unterwegs: das hier ist die alte.
                Ok(b) if self.latest.is_some_and(|l| l.world != b.stamp.world) => self.worker.retire(b.renderer),
                Ok(mut b) => {
                    // Die Stimmung kann seit der Bestellung gewechselt haben.
                    copy_weather(&mut b.renderer.switches, &weather(&self.base, self.mood, self.wind));
                    self.failed_builds = 0;
                    self.journal.event("Bau fertig");
                    (self.prepared, self.slices) = (false, 0);
                    if let Some(old) = self.ready.replace(b) {
                        self.worker.retire(old.renderer);
                    }
                }
                Err(e) => {
                    let e = format!("{e:#}");
                    if self.missed() || self.shown.is_none() || !self.worker.alive() {
                        self.fail(e);
                        return;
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
        // Eine andere Welt erbt nichts und wird am Stück gerechnet, wie beim Start.
        let other = |b: &mut Built| self.shown.as_ref().is_none_or(|s| s.stamp.world != b.stamp.world);
        if let Some(b) = self.ready.take_if(other) {
            self.install(b);
        }
        let calm = self.last_stroke.is_none_or(|l| l.ended.elapsed() >= STROKE_PAUSE);
        let resting = self.rolling() || (self.stroke.is_none() && calm);
        // Im Zeitraffer in gleichen Abständen, sonst sofort.
        let due = !self.running || self.shown.as_ref().is_none_or(|s| s.clock.due(SPEEDS[self.speed]));
        if self.behind() && due && resting && !self.busy() && self.failed.is_none() {
            (self.requested, self.ordered) = (true, Instant::now());
            if let Some(s) = &mut self.shown {
                s.clock.order();
            }
            self.source.send(Command::RequestFull);
        }
        self.rank_backups();
        self.autosave();
    }

    /// Nach dem Bild: eine Scheibe des nächsten Stands, und ist er fertig, der Tausch.
    /// Während der Pinsel die Welt hält (`held`), zeigt `V` die Form.
    fn advance_next(&mut self, camera: &renderer::Camera) {
        let budget = self.shown.as_ref().map_or(0.0, |s| s.renderer.switches.get("light_budget"));
        let work = !self.held() && self.since_swap > light_frames(budget) && self.ready.is_some();
        if let Some(p) = &mut self.pace {
            p.background(if work && !self.prepared { SLICE_MS as f64 } else { 0.0 });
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
            let behind = self.shown.as_ref().is_some_and(|s| s.renderer.catching_up());
            let budget = if behind { SLICE_MS - CATCH_UP_MS } else { SLICE_MS };
            // Im Zeitraffer braucht sein erstes Bild die Zellen der Strömung nicht. Beim Ausrollen schon: Bis zum
            // Tausch steht die Welt meist.
            let sim = if self.running { 0.0 } else { self.water_sim };
            let _ = b.renderer.switches.set("water_sim", sim);
            self.prepared = b.renderer.advance(&self.gpu, camera, budget);
            self.journal.stage("Scheibe", since.elapsed());
            self.slices += 1;
            self.journal.event(format!("Scheibe {}", self.slices));
            if let Some(s) = self.shown.as_mut().filter(|s| self.prepared && s.clock.rolling(self.running)) {
                s.clock.took(self.ordered.elapsed().as_secs_f64());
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
            self.cut.resize(cut.len(), 0.0);
            self.cut.iter_mut().zip(cut).for_each(|(sum, c)| *sum += c);
        }
        self.worker.retire(b.renderer);
    }

    fn install(&mut self, mut b: Built) {
        let started = Instant::now();
        (self.dropped, self.since_swap, self.prepared) = (0, 0, false);
        b.renderer.resize(&self.gpu, self.size);
        self.journal.event(format!("Weltstand {}.{} übernommen", b.stamp.world, b.stamp.state));
        let first = self.shown.is_none();
        let other = self.shown.as_ref().is_some_and(|s| s.stamp.world != b.stamp.world);
        // Der Timer zieht um, seine Bildnummern laufen über die Übernahmen weiter.
        b.renderer.timer = match &mut self.shown {
            Some(old) => old.renderer.timer.take(),
            // Abschaltbar, um seine eigenen Kosten zu messen.
            None if std::env::var_os("RR_GPU_TIMES").is_some_and(|v| v == "0") => None,
            None => GpuTimer::new(&self.gpu.device, &self.gpu.queue),
        };
        let mut clock = None;
        if let Some(old) = self.shown.take() {
            if old.stamp.world == b.stamp.world {
                b.renderer.continue_from(&old.renderer);
                clock = Some(old.clock);
            }
            b.renderer.focus = old.renderer.focus;
            self.worker.retire(old.renderer);
        }
        let visible = |w: &mut Pending| w.state.is_some_and(|s| b.stamp.state >= s);
        let stroke = self.waiting.take_if(visible).and_then(|w| Some((w.begun, w.ended?)));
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
            w.show(&mut shown.renderer, self.time, &self.journal);
        }
        self.shown = Some(shown);
        if other && let Some(arrived) = self.tasks.end_change(self.island()) {
            let year = crate::ui::format::years(self.shown_year());
            let back = way_back(arrived.back.map(|way| self.tasks.ends(way)));
            match arrived.change {
                Change::Island(seed) => {
                    (self.seed, self.from_file) = (seed, false);
                    self.tell_while(About::Before, format!("Neue Insel {seed}{back}"));
                }
                Change::Rewind { .. } => {
                    self.from_file = arrived.from.and_then(|l| l.world).is_none_or(|w| w.from_file);
                    self.tell_while(About::Halt, format!("Wieder im Jahr {year}, angehalten{back}"));
                }
                Change::Load { .. } => {
                    self.from_file = true;
                    self.tell_while(About::Halt, format!("Geladen: Jahr {year}, angehalten{back}"));
                }
            }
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
        // Das Dock und das Abmelden fragen nicht, und „Beenden“ ohne Speichern heißt nur, dass der Spielstand
        // bleibt, wie er ist. Was der Spieler zuletzt baute, kommt trotzdem auf die Platte.
        self.end_stroke();
        let striking = self.striking();
        if self.tasks.owes_save() {
            self.store();
        }
        // Im Zeitsprung zählt die Sicherung davor. Scheiterte sie, oder fiel danach noch ein Strich, kommt der Stand mitten
        // daraus auf die Platte.
        let bare = self.tasks.jump().is_some_and(|jump| self.unsaved.is_some() || jump.struck);
        if self.latest.is_some_and(|here| self.tasks.unsaved(here) || striking && self.tasks.free() || bare) {
            self.tasks.close();
            self.write_autosave();
        }
        let failed = self.source.quit();
        if self.tasks.saving_game() {
            crate::saves::settle(&self.saves, false);
        }
        for e in &failed {
            self.journal.say(format!("Fehler: {e}"));
            self.journal.write(&format!("FEHLER {e}"));
        }
        // Je rund 100 MB. Scheiterte ein Speichern oder fiel die Simulation aus, liegt dort vielleicht die einzige Fassung.
        let written = failed.is_empty() && self.failed.is_none() && self.folder.is_ok();
        if written {
            let order = self.tasks.order();
            crate::saves::rank(&self.saves, &order);
            for slot in (0..crate::saves::PLACES).filter(|slot| order.iter().all(|(kept, _)| kept != slot)) {
                let _ = std::fs::remove_file(crate::saves::back(&self.saves, slot));
            }
        }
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
        self.journal.say(format!("Fehler: {e}"));
        self.journal.write(&format!("FEHLER {e}"));
        self.failed.get_or_insert(e);
        self.tasks.end_change(self.island());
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

/// Legt den Abtrag als Puffer `cut` in die Szene; ohne Abtrag fehlt er.
fn attach_cut(scene: &mut scene::Scene, cut: &[f32]) {
    let n = scene.manifest.world.n;
    if cut.len() != n * n || cut.iter().all(|c| *c == 0.0) {
        return;
    }
    let buffer = scene::Buffer {
        name: "cut".into(),
        dtype: scene::DType::F32,
        shape: vec![n, n],
        bytes: bytemuck::cast_slice(cut).to_vec(),
        source: "frame".into(),
        desc: "Abtrag durch Pinselstriche seit dem vorigen Stand (Welteinheiten)".into(),
    };
    scene.buffers.insert("cut".into(), buffer);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein mit G gewählter Wind bleibt, wenn L das Licht wechselt. Ohne Wahl weht der Wind der Stimmung.
    #[test]
    fn a_chosen_wind_outlasts_a_new_mood() {
        let base = renderer::default_switches();
        let wind = |mood: &str, wind: usize| {
            let mood = KEY_MOODS.iter().position(|m| *m == mood).map_or(0, |k| k + 1);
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
        attach_cut(&mut scene, &cut);
        assert!(!scene.buffers.contains_key("cut"));
        add_cut(&mut cut, &level(0.6), &level(0.5), 24.0);
        add_cut(&mut cut, &level(0.5), &level(0.4), 24.0);
        attach_cut(&mut scene, &cut);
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

    fn island(name: &str) -> scene::Scene {
        let dir = std::env::temp_dir().join(format!("riversim-insel-{name}-{}", std::process::id()));
        scene::synth::write(&dir, 64).unwrap();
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

    /// Dasselbe noch im Ladebild.
    fn loading(scene: scene::Scene, name: &str) -> (Game, std::sync::mpsc::Sender<Packet>, PathBuf) {
        let (packets, from) = std::sync::mpsc::channel();
        let (game, log) = showing(Box::new(Fed(from)), name);
        let stamp = Stamp { world: 1, state: 0, year: 0.0 };
        packets.send(Packet::Full { stamp, trigger: Trigger::Settled, scene }).unwrap();
        (game, packets, log)
    }

    /// Spiel, das zeigt, was von dort kommt, und sein Protokoll.
    fn showing(source: Box<dyn WorldSource>, name: &str) -> (Game, PathBuf) {
        const SIZE: [u32; 2] = [64, 36];
        let format = renderer::Offscreen::FORMAT;
        let gpu = Arc::new(Gpu::headless().unwrap());
        let mut switches = renderer::default_switches();
        let small = ["height_res=256", "channel_res=256", "relief_res=256", "sun_res=1024", "tree_shadow_res=512"];
        for s in small.iter().chain(&["water_sim_warmup=0", "vegetation=0", "clouds=0"]) {
            switches.set_from_arg(s).unwrap();
        }
        let worker = Worker::start(gpu.clone(), switches, renderer::resources::shaders(), format);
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

    /// Pause, sofort F5, sofort F9, vor dem allerersten Spielstand: Zeitkarte, Meldung und geladene Welt
    /// nennen dasselbe Jahr, und geladen wird erst, was geschrieben ist. Scheitert das Speichern, bleibt
    /// die Welt, auch wenn ein älterer Spielstand daliegt.
    #[test]
    fn a_pause_saves_and_loads_one_moment() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("moment");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let mut later = island("moment-geladen");
        later.manifest.world.year = 340.0;
        let (mut game, _, log) = playing(scene, "moment");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-moment-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        let notice = |game: &Game| game.hud().notice.map_or(String::new(), |n| n.text);
        let loads = || sent.lock().unwrap().iter().filter(|c| matches!(c, Command::Load(_))).count();

        let goal = |game: &Game| (game.hud().settling, game.hud().until);
        let fast = |state: u64, year: f64| Packet::Fast {
            stamp: Stamp { world: 1, state, year },
            trigger: Trigger::Timelapse,
            heights: heights.clone(),
            filled: None,
            fields: Vec::new(),
        };

        // Im Lauf gedrückt, und das Speichern scheitert.
        game.set_running(true);
        packets.send(fast(1, 325.0)).unwrap();
        game.receive();
        assert_eq!(goal(&game), (false, None), "im Zeitraffer");
        game.act(Action::Save);
        game.act(Action::Load);
        assert!(game.hud().change.is_some() && loads() == 0, "lädt vor dem Speichern: {}", notice(&game));
        packets.send(Packet::Halted).unwrap();
        packets.send(Packet::Error(Failed::Save, "Platte voll.".into())).unwrap();
        game.receive();
        assert_eq!((loads(), game.hud().change, game.running), (0, None, true), "die Welt bleibt und läuft weiter");
        assert_eq!(notice(&game), "Platte voll. Diese Welt bleibt");
        // Die Sicherung passte noch, geladen wird trotzdem nicht.
        packets.send(Packet::Saved { path: crate::saves::back(&game.saves, 0), bytes: 1 }).unwrap();
        game.receive();
        assert_eq!((loads(), game.hud().rewind), (0, vec![]));

        // Pause, F5 und F9, während ein letzter Schritt noch rechnet: Bis zum bestätigten Halt steht kein
        // Jahr da, danach das gesicherte.
        game.act(Action::Run(false));
        assert_eq!((game.hud().year, goal(&game)), (0.0, (true, None)), "das Jahr steht noch nicht fest");
        game.act(Action::Save);
        game.act(Action::Load);
        let backup = crate::saves::back(&game.saves, 0);
        packets.send(fast(2, 340.0)).unwrap();
        game.receive();
        assert_eq!(goal(&game), (true, None), "der Halt ist noch nicht bestätigt");
        // Bis zur Antwort rollt das Bild weiter. Die Meldung nennt das Jahr, das beim Druck zu sehen war.
        game.shown.as_mut().unwrap().clock.step(1.0, false, 60.0);
        assert!(game.hud().year > 1.0);
        packets.send(Packet::Halted).unwrap();
        game.receive();
        assert_eq!((goal(&game), loads()), ((true, Some(340.0)), 0));
        packets.send(Packet::Saved { path: game.saves.clone(), bytes: 5 << 20 }).unwrap();
        game.receive();
        assert_eq!(loads(), 0, "lädt vor der Sicherung");
        assert_eq!(notice(&game), "Gespeichert: Jahr 340, 5 MB. Das Bild zeigte noch Jahr 0");
        packets.send(Packet::Saved { path: backup, bytes: 5 << 20 }).unwrap();
        game.receive();
        assert_eq!(loads(), 1);

        let stamp = Stamp { world: 2, state: 3, year: 340.0 };
        packets.send(Packet::Full { stamp, trigger: Trigger::Settled, scene: later }).unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while game.hud().change.is_some() {
            assert!(Instant::now() < end, "die geladene Welt kommt nicht");
            game.receive();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((game.hud().year, goal(&game), game.running), (340.0, (false, None), false));
        let says =
            "Geladen: Jahr 340, angehalten. Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung oder Wechsel";
        assert_eq!(notice(&game), says);
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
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

    /// F1–F3 und F beim Formen: Der Strich endet, bevor die Kamera losfährt, und erst ein neuer Druck formt wieder.
    #[test]
    fn a_view_ends_the_stroke() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("ansicht"), "ansicht");
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(std::sync::mpsc::channel().1), sent.clone()));
        game.cursor = Some(Vec2::new(32.0, 18.0));
        // F führt in den Flug und wieder hinaus.
        for (key, action) in [
            ("F1", Action::View(0)),
            ("F2", Action::View(1)),
            ("F3", Action::View(2)),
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
        }
        let _ = std::fs::remove_file(log);
    }

    /// „Speichern und beenden“ mitten im Zeitsprung: Der laufende Strich endet, bis zur Antwort aufs
    /// Speichern formt nichts mehr, und kein Pinsel verspricht es. Scheitert das Speichern, wirkt der
    /// nächste Druck wieder, ein verfallener nicht nachträglich.
    #[test]
    fn nothing_is_shaped_while_leaving() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("beenden"), "beenden");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-beenden-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        game.cursor = Some(Vec2::new(32.0, 18.0));
        game.act(Action::Jump(1000.0));
        // Die Sicherung vor dem Sprung ist geschrieben, bevor er rechnet.
        packets.send(Packet::Saved { path: crate::saves::back(&game.saves, 0), bytes: 1 }).unwrap();
        game.receive();
        game.begin_stroke();
        assert!(game.stroking() && game.aiming(), "neben dem Zeitsprung lässt sich malen");

        game.act(Action::Leave);
        assert!(!game.stroking(), "der laufende Strich geht weiter");
        let press = |game: &mut Game, when: &str| {
            game.begin_stroke();
            assert!(!game.stroking() && !game.aiming(), "{when}: das Gelände nimmt noch etwas an");
        };
        press(&mut game, "im letzten Stück des Sprungs");
        assert!(!game.leave());
        packets.send(Packet::Error(Failed::Jump, "Sprung zu Ende".into())).unwrap();
        game.receive();
        press(&mut game, "vor dem Speichern");
        assert!(!game.leave());
        press(&mut game, "beim Speichern");
        packets.send(Packet::Error(Failed::Save, "Platte voll".into())).unwrap();
        game.receive();
        assert!(!game.leave());

        // Die Taste ist seit dem letzten Druck unten. Auch das nächste Bild macht daraus keinen Strich.
        let view = renderer::Offscreen::new(&game.gpu.device, [64, 36]);
        game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
        assert!(!game.stroking() && game.aiming(), "bleibt gesperrt oder holt den Druck nach");
        let mut after: Vec<Command> = sent.lock().unwrap().clone();
        after.drain(..after.iter().position(|c| *c == Command::StrokeEnd).expect("der Strich endet nicht"));
        after.retain(|c| !matches!(c, Command::Rate(_) | Command::RequestFull));
        assert_eq!(after, [Command::StrokeEnd, Command::CancelJump, Command::Save(game.saves.clone())]);
        game.begin_stroke();
        assert!(game.stroking(), "der nächste Druck wirkt nicht");
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Endet das Programm von außen, während „Speichern und beenden“ noch auf den Sprung wartet, geht sein
    /// Speichern trotzdem hinaus. Wer danach doch ohne Speichern beendet, behält den alten Spielstand.
    #[test]
    fn an_end_from_outside_still_saves() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for forgone in [false, true] {
            let (mut game, _, log) = playing(island("abmelden"), "abmelden");
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            game.source = Box::new(Noted(Fed(std::sync::mpsc::channel().1), sent.clone()));
            let folder = std::env::temp_dir().join(format!("riversim-abmelden-{}", std::process::id()));
            game.saves = folder.join("welt.rsworld");
            game.act(Action::Jump(1000.0));
            game.act(Action::Leave);
            assert!(!game.leave());
            if forgone {
                game.forgo_save();
            }
            game.finish();
            let own = Command::Save(game.saves.clone());
            let saves = sent.lock().unwrap().iter().filter(|c| **c == own).count();
            assert_eq!(saves, usize::from(!forgone), "verzichtet: {forgone}");
            let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
        }
    }

    /// Die Sicherung vor dem Zeitsprung scheiterte, oder danach fiel noch ein Strich, und mitten im Sprung schließt das
    /// Fenster: Dann steht die Welt so in keiner Datei, und das Beenden schreibt sie. Sonst genügt die Sicherung.
    #[test]
    fn quitting_in_a_jump_writes_what_the_backup_missed() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for (fails, strikes) in [(false, false), (true, false), (false, true)] {
            let (mut game, _, log) = playing(island("mitten"), "mitten");
            let (packets, from) = std::sync::mpsc::channel();
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            game.source = Box::new(Noted(Fed(from), sent.clone()));
            let folder = std::env::temp_dir().join(format!("riversim-mitten-{}", std::process::id()));
            game.saves = folder.join("welt.rsworld");
            game.folder = crate::saves::claim(&game.saves);
            let file = crate::saves::back(&game.saves, 0);
            game.act(Action::Jump(1000.0));
            let done = Packet::Saved { path: file.clone(), bytes: 1 };
            packets.send(if fails { Packet::Error(Failed::Save, "Platte voll".into()) } else { done }).unwrap();
            game.receive();
            sent.lock().unwrap().clear();
            if strikes {
                game.tasks.touch();
            }
            game.finish();
            let saved = sent.lock().unwrap().contains(&Command::Save(file));
            assert_eq!(saved, fails || strikes);
            let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
        }
    }

    /// Jede Meldung endet mit dem, wovon sie handelt: das „angehalten“ mit dem Zeitraffer, die Rückkehr mit dem nächsten
    /// Sprung.
    #[test]
    fn no_message_outlives_what_it_says() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("meldung"), "meldung");
        let says = |game: &Game| game.hud().notice.map_or(String::new(), |n| n.text);
        game.set_running(false);
        game.tell_while(About::Halt, "Geladen, angehalten");
        assert!(!says(&game).is_empty());
        game.act(Action::Run(true));
        assert_eq!(says(&game), "");
        game.tell_while(About::Before, "Zeitsprung zu Ende");
        assert!(!says(&game).is_empty());
        let folder = std::env::temp_dir().join(format!("riversim-meldung-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.act(Action::Jump(100.0));
        assert_eq!(says(&game), "");
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Vor jedem Weg aus der Welt sichert das Spiel sie ohne ein Wort, und „Zurück“ führt hin und wieder her. Der
    /// Spielstand bleibt unberührt. Ohne Sicherung läuft ein Sprung trotzdem, und das Spiel sagt es; ein Tausch
    /// unterbleibt. Fehlt die Datei beim Laden, bleibt die Welt ebenso.
    #[test]
    fn a_jump_can_be_taken_back() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("zurueck");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let (mut game, _, log) = playing(scene, "zurueck");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-zurueck-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        crate::saves::prepare(&game.saves).unwrap();
        std::fs::write(&game.saves, "Spielstand").unwrap();
        let [a, b] = [0, 1].map(|slot| crate::saves::back(&game.saves, slot));
        let notice = |game: &Game| game.hud().notice.map_or(String::new(), |n| n.text);
        let end = |state: u64, year: f64| Packet::Fast {
            stamp: Stamp { world: 1, state, year },
            trigger: Trigger::JumpEnd,
            heights: heights.clone(),
            filled: None,
            fields: Vec::new(),
        };
        let took = || -> Vec<Command> {
            let all = std::mem::take(&mut *sent.lock().unwrap());
            all.into_iter().filter(|c| !matches!(c, Command::Rate(_) | Command::RequestFull)).collect()
        };
        let reply = |game: &mut Game, packet: Packet| {
            packets.send(packet).unwrap();
            game.receive();
        };
        let saved = |file: &PathBuf| Packet::Saved { path: file.clone(), bytes: 9 };
        let ways = |game: &Game| game.hud().rewind.into_iter().map(|entry| entry.name).collect::<Vec<_>>();
        let full = || Packet::Error(Failed::Save, "Platte voll".into());

        game.act(Action::Rewind(Way::Last));
        assert_eq!((notice(&game).as_str(), took()), ("Es gibt noch keine Welt, in die es zurückgeht", vec![]));
        // Auch wenn der Weg erst danach verschwindet, lädt es nicht den aufgehobenen Spielstand.
        game.tasks.begin_change(Change::Rewind { way: Way::Last, running: false });
        game.exchange();
        let says = "Zu dieser Welt führt kein Weg mehr. Die im Bild bleibt";
        assert_eq!((notice(&game).as_str(), took(), game.hud().change), (says, vec![], None));
        game.act(Action::Jump(1000.0));
        assert_eq!(took(), [Command::Save(a.clone()), Command::Jump(1000.0)]);
        reply(&mut game, full());
        reply(&mut game, end(1, 1000.0));
        let says = "Zeitsprung zu Ende: Jahr 1.000. Davor geht es nicht zurück: Platte voll";
        assert_eq!((notice(&game).as_str(), ways(&game)), (says, vec![]));

        game.act(Action::Jump(100.0));
        reply(&mut game, saved(&a));
        let back = vec!["Zurück ins Jahr 1.000".to_string()];
        assert_eq!((notice(&game).as_str(), ways(&game)), ("", vec![]), "still, und noch ist er nicht gesprungen");
        reply(&mut game, end(2, 1100.0));
        let says =
            "Zeitsprung zu Ende: Jahr 1.100. Im Menü Zeitsprung geht es zurück, bis zum nächsten Sprung oder Wechsel";
        assert_eq!((notice(&game).as_str(), ways(&game)), (says, back.clone()));
        took();

        // Ohne Sicherung kein Tausch, gleich welcher. Der zweite Druck verfällt.
        for action in [Action::Rewind(Way::Last), Action::Load, Action::NewIsland] {
            game.act(action);
            game.act(action);
            assert_eq!((took(), game.hud().change.is_some()), (vec![Command::Save(b.clone())], true), "{action:?}");
            reply(&mut game, full());
            assert_eq!((took(), game.hud().change, ways(&game)), (vec![], None, back.clone()), "{action:?}");
            assert_eq!(notice(&game), "Platte voll. Diese Welt bleibt");
        }
        // Die Datei ist beschädigt oder fort.
        game.act(Action::Rewind(Way::Last));
        reply(&mut game, saved(&b));
        assert_eq!(took(), [Command::Save(b.clone()), Command::Load(a.clone())]);
        reply(&mut game, Packet::Error(Failed::World, "Prüfsumme stimmt nicht".into()));
        assert_eq!((game.hud().change, ways(&game)), (None, back));

        // Hin, wieder her, und von einer neuen Insel zurück: Immer in die Datei, die gerade nicht gebraucht wird.
        let (home, new) = (game.island(), sim::next_seed(0));
        let steps = [
            (Action::Rewind(Way::Last), 1000.0, home, "Wieder im Jahr 1.000, angehalten", "Vor ins Jahr 1.100".into()),
            (
                Action::Rewind(Way::Last),
                1100.0,
                home,
                "Wieder im Jahr 1.100, angehalten",
                "Zurück ins Jahr 1.000".into(),
            ),
            (
                Action::NewIsland,
                0.0,
                new.into(),
                "Im Menü Zeitsprung geht es zurück",
                format!("Insel {home}, Jahr 1.100"),
            ),
            (
                Action::Rewind(Way::Other),
                1100.0,
                home,
                "Wieder im Jahr 1.100, angehalten",
                format!("Insel {new}, Jahr 0"),
            ),
        ];
        for (k, (action, year, seed, says, back)) in steps.into_iter().enumerate() {
            let (to, other) = if k % 2 == 0 { (&b, &a) } else { (&a, &b) };
            if action == Action::NewIsland {
                // Nur eine geformte Insel bekommt den Weg, der bleibt.
                game.tasks.touch();
            }
            game.act(action);
            assert_eq!(took(), [Command::Save(to.clone())], "{k}");
            reply(&mut game, saved(to));
            let next = match action {
                Action::NewIsland => Command::Generate { seed: new },
                _ => Command::Load(other.clone()),
            };
            assert_eq!(took(), [next], "{k}");
            let mut scene = island("sprung-danach");
            (scene.manifest.world.year, scene.manifest.world.seed) = (year, seed);
            let stamp = Stamp { world: 2 + k as u32, state: 3 + k as u64, year };
            reply(&mut game, Packet::Full { stamp, trigger: Trigger::Settled, scene });
            let until = Instant::now() + Duration::from_secs(60);
            while game.hud().change.is_some() {
                assert!(Instant::now() < until, "die andere Welt kommt nicht");
                game.receive();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(notice(&game).contains(says), "{k}: {}", notice(&game));
            let hud = game.hud();
            assert_eq!((hud.year, hud.seed, ways(&game)), (year, u32::try_from(seed).ok(), vec![back]), "{k}");
            assert!(!game.running, "{k}");
        }
        assert_eq!(std::fs::read(&game.saves).unwrap(), b"Spielstand", "der Spielstand ist angefasst");

        // Am Ende bleibt die Welt im Bild, auch mitten im Tausch. Die neue Insel, auf der nichts geschah, braucht niemand.
        let lie = || [&a, &b].iter().for_each(|file| std::fs::write(file, "Welt").unwrap());
        lie();
        game.finish();
        assert!(!a.is_file() && b.is_file(), "es liegt die falsche");
        lie();
        game.act(Action::Rewind(Way::Last));
        game.finish();
        assert!(!a.is_file() && b.is_file(), "beim Beenden mitten im Tausch ging eine Welt verloren");
        // Die nächste Sitzung bietet beide an und überschreibt keine.
        lie();
        took();
        let later = std::time::SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options().append(true).open(&b).unwrap().set_modified(later).unwrap();
        (game.tasks, game.folder) = (Tasks::default(), Err(String::new()));
        game.begin_with(0, None, false);
        assert_eq!(ways(&game), ["Zur Sicherung vom letzten Mal", "Zur Sicherung davor"]);
        game.tasks.touch();
        game.act(Action::Rewind(Way::Other));
        let c = crate::saves::back(&game.saves, 2);
        assert_eq!(took(), [Command::Save(c.clone())]);
        reply(&mut game, saved(&c));
        assert_eq!(took(), [Command::Load(b.clone())]);
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Auf allen Plätzen liegen geformte Inseln: Vor jedem Weg, der einen braucht, fragt das Spiel, welche weicht. Abbrechen
    /// ändert nichts, und scheitert das Schreiben, liegt jede noch da. Auch die im Bild sichert es erst nach einer Antwort.
    /// Springt es ohne Sicherung, sagt es das nur, wenn damit etwas verloren ist.
    #[test]
    fn full_places_ask_which_world_goes() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("voll");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let (mut game, _, log) = playing(scene, "voll");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-voll-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        let took = || -> Vec<Command> {
            let all = std::mem::take(&mut *sent.lock().unwrap());
            all.into_iter().filter(|c| !matches!(c, Command::Rate(_) | Command::RequestFull)).collect()
        };
        let reply = |game: &mut Game, packet: Packet| {
            packets.send(packet).unwrap();
            game.receive();
        };
        let notice = |game: &Game| game.hud().notice.map_or(String::new(), |n| n.text);
        let slots = |game: &Game| {
            let mut all: Vec<_> = game.ways().iter().filter_map(|e| game.tasks.left(e.way)).map(|l| l.slot).collect();
            all.sort();
            all
        };
        let asks = |game: &Game| game.hud().choice.map_or(0, |choice| choice.rows.len());
        let give = |game: &mut Game, row: usize| {
            let answer = game.hud().choice.expect("fragt nicht").rows[row].2;
            game.act(Action::Yield(answer));
            if let Yield::World(slot) = answer { Some(slot) } else { None }
        };
        let back = |slot: usize| crate::saves::back(&folder.join("welt.rsworld"), slot);
        let (saves, new) = (crate::saves::SLOTS, sim::next_seed(0));
        let every: Vec<_> = (0..saves).collect();
        game.tasks.adopt(&every.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
        game.tasks.touch();

        // Der Weg auf eine von ihnen macht deren Platz frei, also steht sie nicht zur Wahl.
        for (action, rows) in [
            (Action::NewIsland, saves),
            (Action::Jump(100.0), saves),
            (Action::Rewind(Way::Other), saves - 1),
            (Action::Rewind(Way::Waiting(4)), saves - 1),
        ] {
            game.act(action);
            assert_eq!((asks(&game), took(), game.tasks.free()), (rows + 1, vec![], true), "{action:?}");
            game.act(Action::Yield(Yield::Nothing));
            assert_eq!((asks(&game), took(), slots(&game)), (0, vec![], every.clone()), "{action:?}");
        }
        // Hergegeben, doch die Platte ist voll.
        game.act(Action::NewIsland);
        let slot = give(&mut game, 1).unwrap();
        assert_eq!(took(), [Command::Save(back(slot))]);
        assert!(notice(&game).starts_with('„') && notice(&game).ends_with("“ weicht"), "{}", notice(&game));
        reply(&mut game, Packet::Error(Failed::Save, "Platte voll".into()));
        assert_eq!((took(), slots(&game), game.hud().change), (vec![], every.clone(), None));
        assert_eq!(notice(&game), "Platte voll. Diese Welt bleibt");
        // Geschrieben, doch die neue Insel kommt nicht. Der nächste Versuch fragt für sie.
        game.act(Action::NewIsland);
        assert_eq!((give(&mut game, 1), took()), (Some(slot), vec![Command::Save(back(slot))]));
        reply(&mut game, Packet::Saved { path: back(slot), bytes: 1 });
        assert_eq!(took(), [Command::Generate { seed: new }]);
        reply(&mut game, Packet::Error(Failed::World, "Keine neue Insel".into()));
        let rest: Vec<_> = every.iter().copied().filter(|s| *s != slot).collect();
        assert_eq!((slots(&game), game.hud().change), (rest.clone(), None));
        game.act(Action::NewIsland);
        assert_eq!(asks(&game), saves);
        game.act(Action::Yield(Yield::Nothing));

        // Bei der Antwort ist der Ordner fort, und die Welt bleibt. Das nächste Mal gilt die Antwort nicht mehr.
        game.tasks.adopt(&every.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
        game.act(Action::NewIsland);
        let mine = std::mem::replace(&mut game.folder, Err("Kein Ordner".into()));
        game.act(Action::Yield(Yield::Shown));
        assert!(notice(&game).starts_with("Kein Ordner. Diese Welt bleibt"), "{}", notice(&game));
        game.folder = mine;
        game.act(Action::NewIsland);
        assert_eq!((asks(&game), took()), (saves + 1, vec![]), "die geformte Welt ist fort");
        game.act(Action::Yield(Yield::Nothing));

        // Ein Strich auf der ersten Insel, und alle Plätze sind voll: Das Spiel fragt einmal, sobald er ruht. Endet es, bevor der
        // Spieler antwortet, liegt die Welt auf dem Platz dafür. Wer keine hergeben will, hat auf sie verzichtet.
        for (answer, writes) in [(0, true), (saves, false), (saves + 1, false)] {
            game.tasks = Tasks::default();
            game.tasks.adopt(&every.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
            game.tasks.meet(Stamp { world: 1, state: 0, year: 0.0 }, false, Instant::now());
            game.tasks.touch();
            let stroke = |state: u64| {
                let (stamp, trigger) = (Stamp { world: 1, state, year: 0.0 }, Trigger::Stroke);
                Packet::Fast { stamp, trigger, heights: heights.clone(), filled: None, fields: Vec::new() }
            };
            reply(&mut game, stroke(1));
            assert_eq!((asks(&game), took()), (saves + 1, vec![]));
            if answer == saves + 1 {
                game.finish();
                assert_eq!(took(), [Command::Save(back(crate::saves::RESERVE))], "die Welt im Bild ist fort");
                assert_eq!(slots(&game), every);
                game.act(Action::Yield(Yield::Nothing));
                break;
            }
            let slot = give(&mut game, answer);
            assert_eq!((slot.is_some(), took()), (writes, slot.map(|s| Command::Save(back(s))).into_iter().collect()));
            if let Some(slot) = slot {
                // Scheitert sie, fragt es erst beim nächsten Versuch wieder.
                reply(&mut game, Packet::Error(Failed::Save, "Platte voll".into()));
                assert_eq!((asks(&game), took(), slots(&game)), (0, vec![], every.clone()));
                let failed = "Automatische Sicherung gescheitert: Platte voll";
                for fails in [true, false] {
                    game.told = None;
                    game.tasks.skip_autosave(Instant::now().checked_sub(Duration::from_secs(600)).unwrap());
                    game.receive();
                    assert_eq!((give(&mut game, answer), took()), (Some(slot), vec![Command::Save(back(slot))]));
                    if fails {
                        reply(&mut game, Packet::Error(Failed::Save, "Platte voll".into()));
                        assert_eq!(notice(&game), failed, "was er hergab, liegt noch da, und er erfährt es nicht");
                    }
                }
                assert_eq!(slots(&game), every, "erst die geschriebene ersetzt sie");
                reply(&mut game, Packet::Saved { path: back(slot), bytes: 1 });
                assert!(!slots(&game).contains(&slot));
            }
            assert_eq!(notice(&game).ends_with("Fest hält sie nur F5"), !writes, "{}", notice(&game));
            reply(&mut game, stroke(2));
            assert_eq!((asks(&game), took()), (0, vec![]), "{answer}: fragt noch einmal");
            if !writes {
                game.finish();
                assert_eq!(took(), [], "er hat verzichtet");
            }
        }

        // Ein Sprung, für den eine weicht: Danach fragt es nicht gleich wieder, sondern beim nächsten Strich, oder wenn eine
        // Sicherung fällig ist.
        for shapes in [true, false] {
            let (here, now) = (Stamp { world: 1, state: 1, year: 0.0 }, Instant::now());
            game.tasks = Tasks::default();
            game.tasks.adopt(&every.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
            game.tasks.meet(Stamp { state: 0, ..here }, false, now);
            game.tasks.touch();
            game.latest = Some(here);
            game.act(Action::Jump(100.0));
            let slot = give(&mut game, 0).unwrap();
            assert_eq!(took(), [Command::Save(back(slot)), Command::Jump(100.0)]);
            reply(&mut game, Packet::Saved { path: back(slot), bytes: 1 });
            let (stamp, trigger) = (Stamp { world: 1, state: 2, year: 100.0 }, Trigger::JumpEnd);
            let fast = |stamp, trigger| Packet::Fast {
                stamp,
                trigger,
                heights: heights.clone(),
                filled: None,
                fields: Vec::new(),
            };
            reply(&mut game, fast(stamp, trigger));
            assert!(notice(&game).contains("Im Menü Zeitsprung geht es zurück"), "{}", notice(&game));
            assert_eq!((asks(&game), took(), slots(&game)), (0, vec![], every.clone()), "fragt gleich noch einmal");
            if shapes {
                game.tasks.touch();
                reply(&mut game, fast(Stamp { state: 3, ..stamp }, Trigger::Stroke));
            } else {
                game.tasks.skip_autosave(now.checked_sub(Duration::from_secs(600)).unwrap());
                game.receive();
            }
            assert_eq!((asks(&game), took()), (saves + 1, vec![]), "neuer Strich: {shapes}");
            game.act(Action::Yield(Yield::Nothing));
        }

        // Auch der Platz fürs Beenden ist belegt: Das Spiel fragt, bevor etwas entsteht, und schreibt dafür nichts.
        for answer in [0, saves + 1] {
            let all: Vec<_> = (0..crate::saves::PLACES).collect();
            game.tasks = Tasks::default();
            game.tasks.adopt(&all.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
            game.tasks.meet(Stamp { world: 1, state: 0, year: 0.0 }, false, Instant::now());
            game.latest = Some(Stamp { world: 1, state: 0, year: 0.0 });
            game.receive();
            assert_eq!((asks(&game), took()), (all.len() + 1, vec![]));
            let slot = give(&mut game, answer);
            game.receive();
            assert_eq!((asks(&game), took()), (0, vec![]), "fragt noch einmal");
            assert_eq!(slots(&game).len(), all.len() - usize::from(slot.is_some()));
            game.tasks.touch();
            game.latest = Some(Stamp { world: 1, state: 1, year: 0.0 });
            game.finish();
            assert_eq!(took(), slot.map(|slot| Command::Save(back(slot))).into_iter().collect::<Vec<_>>());
        }

        // Ein Sprung ohne Sicherung: Verloren ist nur die geformte Welt, die auch F9 nicht bringt.
        let why = ". Davor geht es nicht zurück: Alle Plätze für Sicherungen sind belegt";
        for (what, year, says) in [
            ("unberührt", 100.0, ""),
            ("im Spielstand", 100.0, ". F9 führt davor zurück"),
            ("darauf verzichtet", 100.0, why),
            ("darauf verzichtet, doch nichts verging", 0.0, ""),
        ] {
            let lost = says == why;
            let (mut here, now) = (Stamp { world: 1, state: 0, year: 0.0 }, Instant::now());
            game.tasks = Tasks::default();
            game.tasks.adopt(&every.iter().map(|&slot| (slot, true)).collect::<Vec<_>>(), false);
            game.tasks.meet(here, false, now);
            if what != "unberührt" {
                game.tasks.touch();
                here.state = 1;
            }
            game.latest = Some(here);
            if what == "im Spielstand" {
                game.tasks.begin_save(0.0);
                game.tasks.end_save(true);
                game.tasks.secured(here, now);
            }
            game.act(Action::Jump(100.0));
            assert_eq!(asks(&game) > 0, what.starts_with("darauf"), "{what}");
            game.act(Action::Yield(Yield::Shown));
            assert_eq!(took(), [Command::Jump(100.0)], "{what}");
            let (stamp, trigger) = (Stamp { world: 1, state: 2, year }, Trigger::JumpEnd);
            let fields = Vec::new();
            reply(&mut game, Packet::Fast { stamp, trigger, heights: heights.clone(), filled: None, fields });
            let says = format!("Zeitsprung zu Ende: Jahr {year}{says}");
            assert_eq!((notice(&game), game.hud().notice.unwrap().error), (says, lost), "{what}");
        }
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// F5, dann ein Zeitsprung, und alle Plätze sind belegt oder die Sicherung davor scheitert: F9 führt davor zurück, das
    /// sagt die Meldung. Das nächste F5 hebt diesen Stand auf, statt ihn zu ersetzen. Liegt schon einer aufgehoben, fragt das
    /// Spiel vor dem Sprung.
    #[test]
    fn a_save_before_a_jump_is_the_way_back() {
        let Some(_turn) = crate::gpu_turn() else { return };
        for full in [true, false] {
            let scene = island("davor");
            let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
            let (mut game, _, log) = playing(scene, "davor");
            let (packets, from) = std::sync::mpsc::channel();
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            game.source = Box::new(Noted(Fed(from), sent.clone()));
            let folder = std::env::temp_dir().join(format!("riversim-davor-{}", std::process::id()));
            game.saves = folder.join("welt.rsworld");
            game.folder = crate::saves::claim(&game.saves);
            let slots = if full { crate::saves::SLOTS } else { 0 };
            game.tasks.adopt(&(0..slots).map(|slot| (slot, true)).collect::<Vec<_>>(), false);
            let mut says = Vec::new();
            for year in [100.0, 200.0] {
                // Ein Strich, und das Spiel fragt noch nicht nach dem Platz dafür.
                game.tasks.touch();
                game.latest = Some(Stamp { world: 1, state: year as u64 - 1, year: year - 100.0 });
                game.act(Action::Save);
                // So schreibt es die Simulation: neue Datei, dann umbenennen.
                std::fs::write(folder.join("neu"), format!("vor {year}")).unwrap();
                std::fs::rename(folder.join("neu"), &game.saves).unwrap();
                packets.send(Packet::Saved { path: game.saves.clone(), bytes: 1 }).unwrap();
                game.receive();
                sent.lock().unwrap().clear();
                game.act(Action::Jump(100.0));
                assert_eq!(game.hud().choice.is_some(), full && year > 100.0, "{year}");
                game.act(Action::Yield(Yield::Shown));
                assert_eq!(sent.lock().unwrap().iter().filter(|c| **c == Command::Jump(100.0)).count(), 1, "{year}");
                if !full {
                    packets.send(Packet::Error(Failed::Save, "Platte voll".into())).unwrap();
                }
                let (stamp, trigger) = (Stamp { world: 1, state: year as u64, year }, Trigger::JumpEnd);
                let heights = heights.clone();
                packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
                game.receive();
                says.push(game.hud().notice.unwrap().text);
                game.act(Action::Yield(Yield::Nothing));
            }
            assert_eq!(std::fs::read_to_string(crate::saves::former(&game.saves)).unwrap(), "vor 100", "fort");
            assert_eq!(says, [100, 200].map(|year| format!("Zeitsprung zu Ende: Jahr {year}. F9 führt davor zurück")));
            let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
        }
    }

    /// Beginnt das Spiel mit dem eigenen Spielstand, gleich wie der Weg dorthin geschrieben ist, kennt es ihn: F5 ersetzt ihn,
    /// ohne ihn aufzuheben, und von dort geht es auch ohne freien Platz weiter, F9 führt ja zurück. Bei einer anderen Datei
    /// ist ihm der Spielstand fremd.
    #[test]
    fn a_session_that_opens_its_save_knows_it() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let folder = std::env::temp_dir().join(format!("riversim-eigener-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("daneben")).unwrap();
        let files = || std::fs::read_dir(&folder).unwrap().count();
        for (start, own) in [("daneben/../welt.rsworld", true), ("andere.rsworld", false)] {
            for name in ["welt.rsworld", "andere.rsworld"] {
                std::fs::write(folder.join(name), "Welt").unwrap();
            }
            let begin = || {
                let (mut game, _, log) = loading(island("eigener"), "eigener");
                game.saves = folder.join("welt.rsworld");
                game.begin_with(0, Some(&folder.join(start)), false);
                show(&mut game);
                (game, log)
            };
            let (mut game, log) = begin();
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            game.source = Box::new(Noted(Fed(std::sync::mpsc::channel().1), sent.clone()));
            game.tasks.adopt(&(0..crate::saves::SLOTS).map(|slot| (slot, true)).collect::<Vec<_>>(), false);
            game.act(Action::NewIsland);
            assert_eq!(game.hud().choice.is_none(), own, "{start}");
            assert_eq!(sent.lock().unwrap().contains(&Command::Generate { seed: sim::next_seed(0) }), own, "{start}");
            drop(game);
            let (mut game, _) = begin();
            let before = files();
            game.act(Action::Save);
            assert_eq!(files() - before, usize::from(!own), "{start}: aufgehoben oder nicht");
            let _ = std::fs::remove_file(log);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    /// So viele Sitzungen auf derselben Startinsel, wie es Plätze gibt, jede formt sie anders und endet ohne F5: Beim nächsten
    /// Start führt das Menü zu jeder, mit bitgleichen Höhen. Formt der Spieler noch eine und sagt die Frage danach ab, liegen
    /// die anderen alle noch da. Mit der echten Simulation auf kleinem Gitter.
    #[cfg(feature = "bridge")]
    #[test]
    fn islands_of_one_seed_come_back_from_every_place() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let folder = std::env::temp_dir().join(format!("riversim-jede-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        let start = || {
            let (mut game, log) = showing(Box::new(sim::LiveWorld::with_grid(1337, 128, Some(400.0))), "jede");
            game.saves = file.clone();
            game.begin_with(1337, None, false);
            show(&mut game);
            (game, log)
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
            until(game, &|game| !game.striking());
        };
        const SLOTS: usize = crate::saves::SLOTS;
        let mut built: Vec<Vec<f32>> = Vec::new();
        for k in 0..SLOTS {
            let (mut game, _) = start();
            assert_eq!(game.ways().len(), k);
            shape(&mut game, k);
            game.finish();
            let order = game.tasks.order();
            assert_eq!(order.len(), k + 1);
            let new = heights(&crate::saves::back(&file, order[0].0));
            assert!(built.iter().all(|old| *old != new), "Sitzung {k} formt nichts Neues");
            built.push(new);
        }
        let all_there = || {
            let lie: Vec<_> = (0..SLOTS).map(|slot| heights(&crate::saves::back(&file, slot))).collect();
            assert!(built.iter().all(|world| lie.contains(world)), "eine fehlt");
        };
        let (began, (mut game, log)) = (SystemTime::now(), start());
        let mut seen = Vec::new();
        for _ in 0..SLOTS {
            // Wer geht, bekommt eine neue Datei: Was von vorhin ist, war noch nicht im Bild.
            let ways = game.ways();
            let old = ways.iter().find(|entry| entry.at.is_some_and(|at| at < began));
            let old = old.unwrap_or_else(|| panic!("zu einer führt kein Weg: {ways:?}, {seen:?}"));
            assert!(old.name.starts_with("Insel 1337, Jahr "), "{}", old.name);
            game.act(Action::Rewind(old.way));
            assert!(game.tasks.change().is_some(), "{:?}", game.hud().notice);
            until(&mut game, &|game| game.tasks.free());
            let scene = game.shown.as_ref().unwrap().renderer.scene();
            let shown = scene.buffer("heights").unwrap().f32s().unwrap();
            let which = built.iter().position(|b| b[..] == shown[..]).expect("die Höhen sind andere");
            assert!(!seen.contains(&which), "zweimal dieselbe");
            seen.push(which);
        }
        game.finish();
        drop(game);
        all_there();
        // Sagt er ab, ist nur seine neue fort. Endet das Spiel vor der Antwort, liegt auch die da, und das Menü führt hin.
        for answered in [true, false] {
            let (mut game, _) = start();
            assert_eq!(game.ways().len(), SLOTS);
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
        }
        let new = heights(&crate::saves::back(&file, crate::saves::RESERVE));
        assert!(!built.contains(&new));
        let (mut game, _) = start();
        assert_eq!(game.ways().len(), SLOTS + 1);
        game.act(Action::Rewind(game.ways()[0].way));
        until(&mut game, &|game| game.tasks.free());
        let scene = game.shown.as_ref().unwrap().renderer.scene();
        assert!(scene.buffer("heights").unwrap().f32s().unwrap()[..] == new[..], "die zuletzt geformte ist fort");
        drop(game);
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Neben einem zweiten Spiel schreibt dieses auf keinen Platz, dort liegen dessen Welten, und sagt es beim ersten Bild.
    /// Es springt ohne Sicherung, und eine geformte Welt weicht erst nach F5. Ein Ablauf schreibt auch nichts und schweigt.
    #[test]
    fn a_second_game_writes_over_nobody() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let folder = std::env::temp_dir().join(format!("riversim-zweites-{}", std::process::id()));
        let file = folder.join("welt.rsworld");
        let first = crate::saves::claim(&file);
        for scripted in [false, true] {
            let scene = island("zweites");
            let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
            let (mut game, _packets, log) = loading(scene, "zweites");
            game.saves = file.clone();
            game.begin_with(0, None, scripted);
            show(&mut game);
            let notice = |game: &Game| game.hud().notice.map_or(String::new(), |n| n.text);
            assert_eq!(notice(&game).starts_with("Ein anderes RiverSim läuft schon"), !scripted, "{}", notice(&game));
            assert_eq!(game.hud().unguarded, !scripted);

            let (packets, from) = std::sync::mpsc::channel();
            let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
            game.source = Box::new(Noted(Fed(from), sent.clone()));
            let took = || -> Vec<Command> {
                let all = std::mem::take(&mut *sent.lock().unwrap());
                all.into_iter().filter(|c| !matches!(c, Command::Rate(_) | Command::RequestFull)).collect()
            };
            game.act(Action::Jump(1000.0));
            assert_eq!(took(), [Command::Jump(1000.0)], "schreibt auf den Platz des anderen");
            let stamp = Stamp { world: 1, state: 1, year: 1000.0 };
            let (trigger, fields) = (Trigger::JumpEnd, Vec::new());
            packets.send(Packet::Fast { stamp, trigger, heights: heights.clone(), filled: None, fields }).unwrap();
            game.receive();
            assert_eq!(notice(&game).contains("Davor geht es nicht zurück"), !scripted, "{}", notice(&game));

            game.tasks.touch();
            if !scripted {
                std::fs::write(&file, "Spielstand").unwrap();
                game.act(Action::Load);
                assert_eq!((took(), game.hud().change), (vec![], None), "die geformte Welt ist fort");
                assert!(notice(&game).ends_with("Diese Welt bleibt"), "{}", notice(&game));
                std::fs::remove_file(&file).unwrap();
                game.act(Action::NewIsland);
                assert_eq!((took(), game.hud().change), (vec![], None), "die geformte Welt ist fort");
                assert!(notice(&game).ends_with("speichern (F5)"), "{}", notice(&game));
                game.act(Action::Save);
                assert_eq!(took(), [Command::Save(file.clone())]);
                packets.send(Packet::Saved { path: file.clone(), bytes: 1 }).unwrap();
                game.receive();
                // Danach führt F9 nicht vor einen Sprung, dabei wiche die neue Welt. Die davor hebt das nächste F5 auf.
                game.act(Action::Jump(1000.0));
                assert_eq!(took(), [Command::Jump(1000.0)]);
                let stamp = Stamp { world: 1, state: 2, year: 2000.0 };
                let (trigger, fields) = (Trigger::JumpEnd, Vec::new());
                packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields }).unwrap();
                game.receive();
                assert!(notice(&game).ends_with(". Die Welt davor steht im Spielstand"), "{}", notice(&game));
                std::fs::write(&file, "davor").unwrap();
                game.act(Action::Load);
                assert_eq!((took(), game.hud().change), (vec![], None), "die neue Welt ist fort");
                game.act(Action::Save);
                assert_eq!(took(), [Command::Save(file.clone())]);
                std::fs::remove_file(&file).unwrap();
                packets.send(Packet::Saved { path: file.clone(), bytes: 1 }).unwrap();
                game.receive();
                assert_eq!(std::fs::read(crate::saves::former(&file)).unwrap(), b"davor", "die Welt davor ist fort");
                std::fs::remove_file(crate::saves::former(&file)).unwrap();
                // Der Strich danach steht nicht im Spielstand, auch wenn die Simulation ihn noch nicht meldete.
                game.last_stroke = Some(LastStroke { ended: Instant::now(), state: None });
                game.act(Action::NewIsland);
                assert_eq!((took(), game.hud().change), (vec![], None), "der letzte Strich ist fort");
                game.last_stroke = None;
            }
            game.act(Action::NewIsland);
            assert!(matches!(took()[..], [Command::Generate { .. }]), "Ablauf: {scripted}");
            game.finish();
            assert_eq!(took(), [], "beim Beenden");
            let _ = std::fs::remove_file(log);
        }
        assert!(first.is_ok() && folder.read_dir().unwrap().count() == 0);
        let _ = std::fs::remove_dir_all(folder);
    }

    /// Die Sitzung beginnt mit einer Insel, und das erste F5 trifft einen Spielstand, den sie nicht kennt: Er bleibt
    /// liegen, und das Spiel sagt, wo. Danach ersetzt F5 nur noch den eigenen. Scheitert es, bleibt auch der davor.
    #[test]
    fn the_first_save_keeps_a_strange_one() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _, log) = playing(island("fremd"), "fremd");
        let (packets, from) = std::sync::mpsc::channel();
        game.source = Box::new(Fed(from));
        let folder = std::env::temp_dir().join(format!("riversim-fremd-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        crate::saves::prepare(&game.saves).unwrap();
        std::fs::write(&game.saves, "fremd").unwrap();
        std::fs::write(crate::saves::former(&game.saves), "davor").unwrap();
        game.act(Action::Save);
        assert_eq!(folder.read_dir().unwrap().count(), 3, "er ist nicht aufgehoben");
        packets.send(Packet::Error(Failed::Save, "Platte voll".into())).unwrap();
        game.receive();
        assert_eq!(folder.read_dir().unwrap().count(), 2, "es bleibt etwas liegen");
        assert_eq!(std::fs::read(crate::saves::former(&game.saves)).unwrap(), b"davor");
        for (lies, first) in [("fremd", true), ("eigen", false)] {
            std::fs::write(folder.join("neu"), lies).unwrap();
            std::fs::rename(folder.join("neu"), &game.saves).unwrap();
            game.act(Action::Save);
            packets.send(Packet::Saved { path: game.saves.clone(), bytes: 1 }).unwrap();
            game.receive();
            assert_eq!(std::fs::read(crate::saves::former(&game.saves)).unwrap(), b"fremd");
            let says = game.hud().notice.unwrap().text;
            assert_eq!(says.ends_with(ASIDE), first, "{says}");
            assert!(game.ways().iter().any(|entry| entry.way == Way::Former));
        }
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Eine Welt steht im Spielstand und auf einem Platz, der deshalb nichts zählt. Ein F5 auf der nächsten Insel ersetzt den
    /// Spielstand: Schon bevor es schreibt, fände der nächste Start sie auf ihrem Platz.
    #[test]
    fn a_save_counts_what_it_replaces() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let (mut game, _packets, log) = playing(island("zaehlt"), "zaehlt");
        let folder = std::env::temp_dir().join(format!("riversim-zaehlt-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        game.tasks.begin_change(Change::Island(3));
        let slot = game.tasks.begin_backup(Worth::Built).unwrap();
        std::fs::write(crate::saves::back(&game.saves, slot), "Welt").unwrap();
        game.tasks.end_save(true);
        let world = World { island: 7, year: 0.0, from_file: false, filed: true, at: None };
        game.tasks.backed_up(slot, Worth::Built, world);
        game.tasks.end_change(3);
        game.rank_backups();
        assert_eq!(crate::saves::left(&game.saves), []);
        game.act(Action::Save);
        assert_eq!(crate::saves::left(&game.saves), [(slot, true)]);
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Eine veränderte Welt sichert sich von selbst, ohne ein Wort und nie auf den Rückweg. Ein Strich schiebt es auf.
    /// Scheitert es, sagt das Spiel es einmal. Beim Beenden bleibt die Datei liegen.
    #[test]
    fn a_changed_world_saves_itself() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("selbst");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let (mut game, _, log) = playing(scene, "selbst");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-selbst-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        let [a, b] = [0, 1].map(|slot| crate::saves::back(&game.saves, slot));
        game.tasks.adopt(&[(0, true)], false);
        let took = || -> Vec<Command> {
            let all = std::mem::take(&mut *sent.lock().unwrap());
            all.into_iter().filter(|c| matches!(c, Command::Save(_))).collect()
        };
        let reply = |game: &mut Game, packet: Packet| {
            packets.send(packet).unwrap();
            game.receive();
        };
        let stamp = |state: u64| Stamp { world: 1, state, year: state as f64 };
        // Stand `state` kommt, der davor ist seit zehn Minuten die letzte Datei.
        let build = |game: &mut Game, state: u64| {
            let long_ago = Instant::now().checked_sub(Duration::from_secs(600)).unwrap();
            game.tasks.secured(stamp(state - 1), long_ago);
            let (trigger, heights) = (Trigger::Timelapse, heights.clone());
            reply(game, Packet::Fast { stamp: stamp(state), trigger, heights, filled: None, fields: Vec::new() });
        };
        let notice = |game: &Game| game.hud().notice.map(|n| n.text);

        build(&mut game, 1);
        game.receive();
        assert_eq!(took(), [Command::Save(b.clone())], "einmal, neben den Rückweg");
        reply(&mut game, Packet::Saved { path: b.clone(), bytes: 1 });
        assert_eq!((took(), notice(&game)), (vec![], None));
        let ways: Vec<_> = game.hud().rewind.into_iter().map(|entry| (entry.way, entry.name)).collect();
        assert_eq!(ways, [(Way::Other, "Zur Sicherung vom letzten Mal".to_string())]);

        game.stroke = Some(tools::Stroke::new());
        build(&mut game, 2);
        assert_eq!(took(), [], "mitten im Strich");
        (game.stroke, game.last_stroke) = (None, Some(LastStroke { ended: Instant::now(), state: None }));
        game.receive();
        assert_eq!(took(), [], "gleich nach dem Strich");
        game.last_stroke = None;
        for (state, says) in [(2, Some("Automatische Sicherung gescheitert: Platte voll".to_string())), (3, None)] {
            game.told = None;
            build(&mut game, state);
            assert_eq!(took(), [Command::Save(b.clone())]);
            reply(&mut game, Packet::Error(Failed::Save, "Platte voll".into()));
            assert_eq!((notice(&game), took()), (says, vec![]), "{state}");
        }

        // Ein Tausch, der nur auf sie wartet, geht auch weiter, wenn sie scheitert. Eine Insel, auf der nur Zeit verging,
        // bekommt neben einer geformten keine eigene Sicherung.
        game.tasks.adopt(&[(0, true), (2, true)], false);
        for fails in [true, false] {
            build(&mut game, 4);
            assert_eq!(took(), [Command::Save(b.clone())]);
            game.act(Action::NewIsland);
            assert!(sent.lock().unwrap().is_empty(), "wartet nicht auf das Speichern: {fails}");
            assert_eq!(game.hud().change, Some("Neue Insel entsteht"));
            let full = Packet::Error(Failed::Save, "Platte voll".into());
            reply(&mut game, if fails { full } else { Packet::Saved { path: b.clone(), bytes: 1 } });
            let went = |c: &Command| matches!(c, Command::Generate { .. });
            assert_eq!(sent.lock().unwrap().iter().filter(|c| went(c)).count(), 1, "{fails}: Der Tausch bleibt hängen");
            reply(&mut game, Packet::Error(Failed::World, "Keine neue Insel".into()));
            assert_eq!((game.hud().change, took()), (None, vec![]));
        }
        build(&mut game, 5);
        assert_eq!(took(), [Command::Save(b.clone())]);
        reply(&mut game, Packet::Error(Failed::Save, "Platte voll".into()));

        [&a, &b].iter().for_each(|file| std::fs::write(file, "Welt").unwrap());
        game.finish();
        assert_eq!(took(), [Command::Save(b.clone())], "das Fenster schließt, und die letzte Welt ist fort");
        assert!(a.is_file() && b.is_file(), "das Beenden löscht die jüngste Fassung");
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Springt mitten im Werkzeugzug die Zeit, die Welt oder der Blick, endet der Zug davor. Die Taste bleibt unten und
    /// die Maus wandert: Daraus wird unterwegs und nach der Ankunft kein Hieb, erst aus dem nächsten Druck.
    #[test]
    fn a_drag_ends_at_every_leap() {
        let Some(_turn) = crate::gpu_turn() else { return };
        let scene = island("zug");
        let heights: Arc<[f32]> = scene.buffer("heights").unwrap().f32s().unwrap().into();
        let (mut game, _, log) = playing(scene, "zug");
        let (packets, from) = std::sync::mpsc::channel();
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        game.source = Box::new(Noted(Fed(from), sent.clone()));
        let folder = std::env::temp_dir().join(format!("riversim-zug-{}", std::process::id()));
        game.saves = folder.join("welt.rsworld");
        game.folder = crate::saves::claim(&game.saves);
        let [first, second] = [0, 1].map(|slot| crate::saves::back(&game.saves, slot));
        crate::saves::prepare(&game.saves).unwrap();
        std::fs::write(&game.saves, "Spielstand").unwrap();
        let took = || -> Vec<Command> {
            let all = std::mem::take(&mut *sent.lock().unwrap());
            all.into_iter().filter(|c| !matches!(c, Command::Rate(_) | Command::RequestFull)).collect()
        };
        let view = renderer::Offscreen::new(&game.gpu.device, [64, 36]);
        let drag = |game: &mut Game| {
            for x in [20.0, 32.0, 44.0] {
                game.cursor = Some(Vec2::new(x, 18.0));
                game.frame(Instant::now(), Duration::ZERO, &view.view, &|_, _| false);
            }
        };
        let (saves, mut world) = (game.saves.clone(), 1);
        for (action, then) in [
            (Action::Jump(1000.0), vec![Command::Save(first.clone()), Command::Jump(1000.0)]),
            (Action::Rewind(Way::Last), vec![Command::Save(second.clone())]),
            (Action::Load, vec![Command::Save(first.clone())]),
        ] {
            game.cursor = Some(Vec2::new(32.0, 18.0));
            game.begin_stroke();
            drag(&mut game);
            let before = took();
            assert!(matches!(before[..], [Command::StrokeBegin, Command::Dab(_), ..]), "{action:?}: {before:?}");
            game.act(action);
            assert!(!game.stroking(), "{action:?}: der Zug geht weiter");
            assert_eq!(took(), [vec![Command::StrokeEnd], then].concat(), "{action:?}");
            drag(&mut game);
            if game.tasks.change().is_some() {
                game.begin_stroke();
                assert!(!game.stroking() && !game.aiming(), "{action:?}: ein Klick formt unterwegs");
            }

            // Ankommen: der Sprung ist gerechnet, die andere Welt da, die Kamera am Ziel.
            if game.tasks.jump().is_some() {
                packets.send(Packet::Saved { path: first.clone(), bytes: 1 }).unwrap();
                let stamp = Stamp { world, state: 1, year: 1000.0 };
                let (trigger, heights) = (Trigger::JumpEnd, heights.clone());
                packets.send(Packet::Fast { stamp, trigger, heights, filled: None, fields: Vec::new() }).unwrap();
            }
            if game.tasks.change().is_some() {
                packets.send(Packet::Saved { path: first.clone(), bytes: 1 }).unwrap();
                game.receive();
                let file = if action == Action::Load { &saves } else { &first };
                assert_eq!(took(), [Command::Load(file.clone())], "{action:?}");
                world += 1;
                let stamp = Stamp { world, state: 0, year: 0.0 };
                let trigger = Trigger::Settled;
                packets.send(Packet::Full { stamp, trigger, scene: island("zug-danach") }).unwrap();
            }
            let end = Instant::now() + Duration::from_secs(60);
            while !game.tasks.free() {
                assert!(Instant::now() < end, "{action:?} kommt nicht an");
                drag(&mut game);
            }
            drag(&mut game);
            game.end_stroke();
            assert_eq!(took(), [], "{action:?}: ein Hieb, den niemand wollte");
        }
        let _ = (std::fs::remove_file(log), std::fs::remove_dir_all(folder));
    }

    /// Ein gehaltener Strich trifft in jedem Bild den Boden, den der Spieler sieht, auch wo der gerade
    /// anders steht als die Höhe der Simulation und das Paket des vorigen Hiebs dazwischenkommt.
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
