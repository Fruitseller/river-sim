//! Die Swift-Simulation live aus Rust: sichere Hülle [`World`] über der C-ABI
//! der Bibliothek `RiverSimBridge` (`simbridge/include/river_sim_bridge.h`).
//!
//! ```no_run
//! # fn main() -> Result<(), simbridge::Error> {
//! let mut world = simbridge::World::new(1337)?;
//! world.begin_step(100.0)?;
//! while !world.step_ready() { /* zeichnen */ }
//! world.finish_step()?;
//! let heights: Vec<f32> = world.field("sim_h")?;
//! # Ok(()) }
//! ```
//!
//! [`World::step_ready`] und [`World::step_in_flight`] blockieren nie. Jeder
//! andere Zugriff, auch jeder lesende, wartet zuerst einen rechnenden
//! Hintergrund-Schritt ab.

mod ffi;

use std::ffi::{CStr, CString, c_char};
use std::fmt;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::LazyLock;

/// Fehler der Brücke mit deutscher Meldung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Meldung des letzten gescheiterten Aufrufs auf diesem Thread.
fn last_error() -> Error {
    // SAFETY: ein NULL-Puffer fragt nur die Länge ab; der zweite Aufruf bekommt
    // einen Puffer genau dieser Länge.
    let mut text = unsafe {
        let len = ffi::rsb_last_error(ptr::null_mut(), 0);
        let mut text = vec![0u8; len as usize];
        ffi::rsb_last_error(text.as_mut_ptr().cast::<c_char>(), len);
        text
    };
    text.pop(); // Null-Byte
    Error(String::from_utf8_lossy(&text).into_owned())
}

fn check(code: i32) -> Result<()> {
    if code == ffi::RSB_OK { Ok(()) } else { Err(last_error()) }
}

/// Größe oder negativer Fehlercode.
fn size(value: i64) -> Result<usize> {
    usize::try_from(value).map_err(|_| last_error())
}

/// Elementtyp eines Felds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementType {
    F32,
    I32,
    U32,
    U8,
}

impl ElementType {
    pub fn size(self) -> usize {
        if self == ElementType::U8 { 1 } else { 4 }
    }
}

mod sealed {
    pub trait Sealed {}
}

/// Rust-Typen, in die [`World::field`] liest.
pub trait Element: sealed::Sealed + Copy + Default {
    const TYPE: ElementType;
}

macro_rules! element {
    ($($t:ty => $v:ident),*) => {$(
        impl sealed::Sealed for $t {}
        impl Element for $t { const TYPE: ElementType = ElementType::$v; }
    )*};
}
element!(f32 => F32, i32 => I32, u32 => U32, u8 => U8);

/// Beschreibung eines Felds; Namen wie die Puffer in `docs/EXPORT_FORMAT.md`.
/// Ohne Vorsatz `sim_`: nur nach [`World::prepare_frame`] lesbar.
#[derive(Debug, Clone)]
pub struct Field {
    pub name: &'static str,
    pub element: ElementType,
    /// Werte je Eintrag (2 = x, z).
    pub components: usize,
    /// `true` = Karte n×n (row-major, `j*n + i`), `false` = Liste eigener Länge.
    pub is_grid: bool,
}

/// Alle Felder der Brücke, je Bibliothek fest.
pub fn fields() -> &'static [Field] {
    static FIELDS: LazyLock<Vec<Field>> = LazyLock::new(|| {
        // SAFETY: nimmt keine Argumente.
        let count = unsafe { ffi::rsb_field_count() };
        (0..count)
            .map(|index| {
                let (mut name, mut element, mut components, mut is_grid) = (ptr::null(), 0, 0, 0);
                // SAFETY: vier gültige Ausgabe-Zeiger; der Name lebt so lange
                // wie die Bibliothek, die nie entladen wird.
                let name = unsafe {
                    let code = ffi::rsb_field_info(index, &mut name, &mut element, &mut components, &mut is_grid);
                    assert_eq!(code, ffi::RSB_OK, "Feld {index} unter rsb_field_count");
                    CStr::from_ptr(name)
                };
                Field {
                    name: name.to_str().expect("Feldnamen sind ASCII"),
                    element: match element {
                        0 => ElementType::F32,
                        1 => ElementType::I32,
                        2 => ElementType::U32,
                        3 => ElementType::U8,
                        other => panic!("unbekannter Elementtyp {other}: Bibliothek und Crate passen nicht zusammen"),
                    },
                    components: components as usize,
                    is_grid: is_grid != 0,
                }
            })
            .collect()
    });
    &FIELDS
}

fn lookup(name: &str) -> Result<&'static Field> {
    fields().iter().find(|f| f.name == name).ok_or_else(|| Error(format!("unbekanntes Feld „{name}“")))
}

/// Pinsel-Werkzeug, Werte wie `SimCore.BrushTool`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tool {
    Raise,
    Lower,
    Smooth,
    /// Zieht auf die Sim-Höhe `target` (üblich: Höhe am Strich-Beginn).
    Flatten {
        target: f64,
    },
    Roughen,
    /// Spitzer Hieb, Radius höchstens drei Zellen.
    Pickaxe,
}

/// Höhenfaktor der Darstellung: Welt-Y = Sim-Höhe × Faktor.
pub fn height_scale() -> f64 {
    // SAFETY: nimmt keine Argumente.
    unsafe { ffi::rsb_height_scale() }
}

/// Obergrenze der Sim-Höhe, die Werkzeuge erreichen.
pub fn height_ceiling() -> f64 {
    // SAFETY: nimmt keine Argumente.
    unsafe { ffi::rsb_height_ceiling() }
}

/// Passt die geladene Bibliothek zu diesem Crate? Im Bundle immer, beim Entwickeln
/// kann eine alte Datei liegen.
fn check_abi() -> Result<()> {
    // SAFETY: nimmt keine Argumente.
    let found = unsafe { ffi::rsb_abi_version() };
    if found == ffi::RSB_ABI_VERSION {
        return Ok(());
    }
    let own = ffi::RSB_ABI_VERSION;
    Err(Error(format!("RiverSimBridge hat die ABI-Version {found}, das Programm erwartet {own}: beide neu bauen")))
}

/// Gitter `n` eines Spielstands, ohne ihn zu laden: [`World::load`] ersetzt auch
/// Gitter und Weltgröße, wer das nicht will, fragt vorher. Liest nur den Dateianfang;
/// ob der Rest heil ist, sagt erst das Laden.
pub fn saved_grid_size(path: &Path) -> Result<usize> {
    let path = c_path(path)?;
    // SAFETY: gültiger null-terminierter Pfad.
    size(i64::from(unsafe { ffi::rsb_saved_grid_size(path.as_ptr()) }))
}

/// Weltgröße eines Spielstands, wie [`saved_grid_size`].
pub fn saved_world_size(path: &Path) -> Result<f64> {
    let path = c_path(path)?;
    // SAFETY: gültiger null-terminierter Pfad.
    let size = unsafe { ffi::rsb_saved_world_size(path.as_ptr()) };
    if size.is_nan() { Err(last_error()) } else { Ok(size) }
}

/// Eine laufende Welt. `Drop` gibt sie frei und wartet dabei einen rechnenden
/// Schritt ab.
pub struct World(NonNull<ffi::RsbWorld>);

// SAFETY: die Sitzung verlangt EINEN Besitzer zur Zeit, keinen bestimmten
// Thread. So lässt sich eine Welt auf einem Neben-Thread erzeugen (der Einlauf
// dauert) und danach übergeben. Bewusst NICHT `Sync`: auch lesende Zugriffe
// warten auf den Schritt und schreiben dessen Warte-Zähler.
unsafe impl Send for World {}

impl World {
    /// Produktionswelt: `SimConfig.production` samt Einlauf. Blockiert.
    pub fn new(seed: u32) -> Result<Self> {
        Self::with_grid(seed, 0, None)
    }

    /// Kleinere oder kürzer eingelaufene Welt bei gleicher Zellgröße, für
    /// Tests. `n = 0` ist das Produktionsgitter, `settle_years = None` der
    /// Einlauf der Produktion.
    pub fn with_grid(seed: u32, n: i32, settle_years: Option<f64>) -> Result<Self> {
        check_abi()?;
        // SAFETY: nur Werte; NULL heißt Fehler.
        let handle = unsafe { ffi::rsb_create(seed, n, settle_arg(settle_years)?) };
        NonNull::new(handle).map(Self).ok_or_else(last_error)
    }

    /// Welt aus einem Spielstand, ohne vorher eine zu erzeugen; Gitter und Config
    /// aus der Datei.
    pub fn open(path: &Path) -> Result<Self> {
        check_abi()?;
        let path = c_path(path)?;
        // SAFETY: gültiger null-terminierter Pfad; NULL heißt Fehler.
        let handle = unsafe { ffi::rsb_open(path.as_ptr()) };
        NonNull::new(handle).map(Self).ok_or_else(last_error)
    }

    fn ptr(&self) -> *mut ffi::RsbWorld {
        self.0.as_ptr()
    }

    /// Ersetzt die Welt durch eine neu erzeugte. Blockiert.
    pub fn generate(&mut self, seed: u32, settle_years: Option<f64>) -> Result<()> {
        // SAFETY (gilt für alle Aufrufe mit `self.ptr()`): das Handle lebt bis
        // `Drop`, und weil `World` nicht `Sync` ist, ruft nur ein Thread.
        check(unsafe { ffi::rsb_generate(self.ptr(), seed, settle_arg(settle_years)?) })
    }

    /// Rechnet synchron, höchstens 100.000 Jahre auf einmal.
    pub fn step(&mut self, years: f64) -> Result<()> {
        check(unsafe { ffi::rsb_step(self.ptr(), years) })
    }

    /// Startet einen Schritt im Hintergrund und kehrt sofort zurück. Fehler,
    /// solange der vorige nicht mit [`Self::finish_step`] abgeholt ist.
    pub fn begin_step(&mut self, years: f64) -> Result<()> {
        check(unsafe { ffi::rsb_begin_step(self.ptr(), years) })
    }

    /// Ist der Hintergrund-Schritt fertig? Blockiert nie.
    pub fn step_ready(&self) -> bool {
        unsafe { ffi::rsb_step_ready(self.ptr()) == 1 }
    }

    /// Ist ein Schritt gestartet und noch nicht abgeholt? Blockiert nie.
    pub fn step_in_flight(&self) -> bool {
        unsafe { ffi::rsb_step_in_flight(self.ptr()) == 1 }
    }

    /// Holt den Hintergrund-Schritt ab (wartet, falls er noch rechnet).
    /// Fehler, wenn keiner unterwegs ist.
    pub fn finish_step(&mut self) -> Result<()> {
        check(unsafe { ffi::rsb_finish_step(self.ptr()) })
    }

    /// Ein Pinselhieb; `x`, `z` und `radius` in Welteinheiten (Mitte = 0, 0).
    pub fn brush(&mut self, tool: Tool, x: f64, z: f64, radius: f64, strength: f64) -> Result<()> {
        let (tool, target) = match tool {
            Tool::Raise => (0, 0.0),
            Tool::Lower => (1, 0.0),
            Tool::Smooth => (2, 0.0),
            Tool::Flatten { target } => (3, target),
            Tool::Roughen => (4, 0.0),
            Tool::Pickaxe => (5, 0.0),
        };
        check(unsafe { ffi::rsb_brush(self.ptr(), tool, x, z, radius, strength, target) })
    }

    /// Nachzug nach Pinselhieben: Abfluss, Seespiegel, Klima, Höhenbänder.
    pub fn recompute_flow(&mut self) -> Result<()> {
        check(unsafe { ffi::rsb_recompute_flow(self.ptr()) })
    }

    /// Schreibt den Spielstand (`.rsworld`); Rückgabe: Bytes.
    pub fn save(&mut self, path: &Path) -> Result<usize> {
        let path = c_path(path)?;
        size(unsafe { ffi::rsb_save(self.ptr(), path.as_ptr()) })
    }

    /// Ersetzt die Welt samt Config durch den Spielstand; Gitter und Weltgröße
    /// danach neu abfragen. Bei Fehler bleibt die alte Welt stehen.
    pub fn load(&mut self, path: &Path) -> Result<()> {
        let path = c_path(path)?;
        check(unsafe { ffi::rsb_load(self.ptr(), path.as_ptr()) })
    }

    /// Seed der Welt, nach [`Self::load`] der des Spielstands.
    pub fn seed(&self) -> u32 {
        unsafe { ffi::rsb_seed(self.ptr()) }
    }

    pub fn year(&self) -> f64 {
        unsafe { ffi::rsb_year(self.ptr()) }
    }

    /// Kantenlänge `n` des Gitters in Zellen.
    pub fn grid_size(&self) -> usize {
        unsafe { ffi::rsb_grid_size(self.ptr()) as usize }
    }

    /// Kantenlänge der Welt in Welteinheiten.
    pub fn world_size(&self) -> f64 {
        unsafe { ffi::rsb_world_size(self.ptr()) }
    }

    pub fn cell_size(&self) -> f64 {
        unsafe { ffi::rsb_cell_size(self.ptr()) }
    }

    /// Meeresspiegel als Sim-Höhe.
    pub fn sea_level(&self) -> f64 {
        unsafe { ffi::rsb_sea_level(self.ptr()) }
    }

    /// Untergrenze der Sim-Höhe.
    pub fn height_floor(&self) -> f64 {
        unsafe { ffi::rsb_height_floor(self.ptr()) }
    }

    /// Fingerabdruck des kompletten Zustands, nur auf derselben Maschine
    /// vergleichbar.
    pub fn fingerprint(&self) -> Result<u64> {
        let mut out = 0;
        check(unsafe { ffi::rsb_fingerprint(self.ptr(), &mut out) })?;
        Ok(out)
    }

    /// Rechnet die Felder ohne Vorsatz `sim_` (Farben, Masken, Seespiegel, …)
    /// aus dem jetzigen Weltstand. Sie sind lesbar bis zur nächsten Änderung der
    /// Welt. Nach Pinselhieben vorher [`Self::recompute_flow`].
    pub fn prepare_frame(&mut self) -> Result<()> {
        check(unsafe { ffi::rsb_prepare_frame(self.ptr()) })
    }

    /// Kopie eines Felds. Leer, wenn die zugehörige Physik aus ist.
    pub fn field<T: Element>(&self, name: &str) -> Result<Vec<T>> {
        let mut out = Vec::new();
        self.read_field(name, &mut out)?;
        Ok(out)
    }

    /// Rohbytes eines Felds (Little-Endian), gleich welchen Typs.
    pub fn field_bytes(&self, name: &str) -> Result<Vec<u8>> {
        let field = lookup(name)?;
        let mut out = Vec::new();
        self.read_raw(field, &mut out)?;
        Ok(out)
    }

    /// Wie [`Self::field`], aber in einen wiederverwendeten Puffer: ohne neue
    /// Allokation, wenn er schon groß genug ist.
    pub fn read_field<T: Element>(&self, name: &str, out: &mut Vec<T>) -> Result<()> {
        let field = lookup(name)?;
        if field.element != T::TYPE {
            return Err(Error(format!("Feld „{name}“ hat {:?}, verlangt ist {:?}", field.element, T::TYPE)));
        }
        self.read_raw(field, out)
    }

    /// `T` ist der Elementtyp des Felds oder `u8` für dessen Bytes.
    fn read_raw<T: Element>(&self, field: &Field, out: &mut Vec<T>) -> Result<()> {
        let c_name = CString::new(field.name).expect("Name steht in der Feldliste");
        let stride = size_of::<T>();
        // Karten haben eine bekannte Länge: ein Aufruf genügt. Das spart bei
        // nachgerechneten Feldern (Strahler) die zweite Rechnung.
        let guess =
            if field.is_grid { self.grid_size().pow(2) * field.components * field.element.size() / stride } else { 0 };
        out.resize(guess, T::default());
        loop {
            let capacity = out.len() * stride;
            // SAFETY: `out` hat genau `capacity` beschreibbare Bytes, und jedes
            // Bitmuster ist ein gültiger Wert von f32/i32/u32/u8.
            let need = size(unsafe {
                ffi::rsb_read_field(self.ptr(), c_name.as_ptr(), out.as_mut_ptr().cast(), capacity as i64)
            })?;
            out.resize(need / stride, T::default());
            if need <= capacity {
                return Ok(());
            }
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // SAFETY: das Handle gehört uns und wird genau hier freigegeben.
        unsafe { ffi::rsb_destroy(self.ptr()) }
    }
}

/// Negativ heißt in der C-ABI „Einlauf der Produktion“; hier sagt das `None`.
fn settle_arg(years: Option<f64>) -> Result<f64> {
    match years {
        None => Ok(-1.0),
        Some(y) if y >= 0.0 => Ok(y),
        Some(y) => Err(Error(format!("Einlauf {y} ist negativ oder keine Zahl"))),
    }
}

fn c_path(path: &Path) -> Result<CString> {
    path.to_str()
        .and_then(|p| CString::new(p).ok())
        .ok_or_else(|| Error(format!("Pfad „{}“ ist kein UTF-8 oder enthält ein Null-Byte", path.display())))
}
