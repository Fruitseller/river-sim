//! Unabhängige Prüfung der FFI-Grenze: rohe C-ABI mit unsinnigen Argumenten, kaputte
//! Dateien, Abbrüche. Tests mit `#[ignore = "Befund …"]` verlangen das SOLL und
//! scheitern heute; `cargo test --release -p simbridge --test check_ffi -- --ignored`.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};

use simbridge::{Tool, World, fields};

#[repr(C)]
struct Raw([u8; 0]);

// Eigene Deklaration nach dem HEADER, nicht nach src/ffi.rs.
unsafe extern "C" {
    fn rsb_last_error(buffer: *mut c_char, capacity: i64) -> i64;
    fn rsb_create(seed: u32, n: i32, settle: f64) -> *mut Raw;
    fn rsb_destroy(w: *mut Raw);
    fn rsb_generate(w: *mut Raw, seed: u32, settle: f64) -> i32;
    fn rsb_step(w: *mut Raw, years: f64) -> i32;
    fn rsb_begin_step(w: *mut Raw, years: f64) -> i32;
    fn rsb_step_ready(w: *const Raw) -> i32;
    fn rsb_step_in_flight(w: *const Raw) -> i32;
    fn rsb_finish_step(w: *mut Raw) -> i32;
    fn rsb_brush(w: *mut Raw, tool: i32, x: f64, z: f64, r: f64, s: f64, t: f64) -> i32;
    fn rsb_recompute_flow(w: *mut Raw) -> i32;
    fn rsb_save(w: *mut Raw, path: *const c_char) -> i64;
    fn rsb_load(w: *mut Raw, path: *const c_char) -> i32;
    fn rsb_saved_grid_size(path: *const c_char) -> i32;
    fn rsb_seed(w: *const Raw) -> u32;
    fn rsb_year(w: *const Raw) -> f64;
    fn rsb_grid_size(w: *const Raw) -> i32;
    fn rsb_world_size(w: *const Raw) -> f64;
    fn rsb_cell_size(w: *const Raw) -> f64;
    fn rsb_sea_level(w: *const Raw) -> f64;
    fn rsb_height_floor(w: *const Raw) -> f64;
    fn rsb_fingerprint(w: *const Raw, out: *mut u64) -> i32;
    fn rsb_prepare_frame(w: *mut Raw) -> i32;
    fn rsb_field_count() -> i32;
    fn rsb_field_info(i: i32, name: *mut *const c_char, e: *mut i32, c: *mut i32, g: *mut i32) -> i32;
    fn rsb_read_field(w: *const Raw, name: *const c_char, buffer: *mut c_void, capacity: i64) -> i64;
}

fn error() -> String {
    let mut buffer = vec![0x55u8; 4096];
    let len = unsafe { rsb_last_error(buffer.as_mut_ptr().cast(), 4096) };
    CStr::from_bytes_with_nul(&buffer[..len as usize]).unwrap().to_str().unwrap().to_owned()
}

fn small() -> World {
    World::with_grid(1337, 64, Some(200.0)).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn null_everywhere() {
    unsafe {
        let w = null_mut();
        rsb_destroy(w);
        let mut out = 0u64;
        let codes = [
            rsb_generate(w, 1, 0.0),
            rsb_step(w, 1.0),
            rsb_begin_step(w, 1.0),
            rsb_step_ready(w),
            rsb_step_in_flight(w),
            rsb_finish_step(w),
            rsb_brush(w, 0, 0.0, 0.0, 1.0, 1.0, 0.0),
            rsb_recompute_flow(w),
            rsb_save(w, null()) as i32,
            rsb_load(w, null()),
            rsb_saved_grid_size(null()),
            rsb_grid_size(w),
            rsb_fingerprint(w, &mut out),
            rsb_prepare_frame(w),
            rsb_read_field(w, null(), null_mut(), 0) as i32,
        ];
        assert!(codes.iter().all(|c| *c == -1), "{codes:?}");
        assert_eq!(rsb_seed(w), 0);
        for v in [rsb_year(w), rsb_world_size(w), rsb_cell_size(w), rsb_sea_level(w), rsb_height_floor(w)] {
            assert!(v.is_nan());
        }
        let real = rsb_create(1, 64, 0.0);
        assert_eq!(rsb_save(real, null()), -1);
        assert_eq!(rsb_load(real, null()), -1);
        assert_eq!(rsb_fingerprint(real, null_mut()), -1);
        assert_eq!(rsb_read_field(real, null(), null_mut(), 0), -1);
        assert!(error().contains("NULL"));
        assert_eq!(rsb_finish_step(real), -2);
        for i in [-1, rsb_field_count(), i32::MAX, i32::MIN] {
            assert_eq!(rsb_field_info(i, null_mut(), null_mut(), null_mut(), null_mut()), -1);
        }
        assert_eq!(rsb_field_info(0, null_mut(), null_mut(), null_mut(), null_mut()), 0);
        rsb_destroy(real);
    }
}

/// Zu kleine, negative und genau passende Puffer: nie ein Byte zu viel.
#[test]
fn read_field_never_writes_past_capacity() {
    unsafe {
        let w = rsb_create(3, 64, 100.0);
        assert_eq!(rsb_prepare_frame(w), 0);
        for field in fields() {
            let name = CString::new(field.name).unwrap();
            let need = rsb_read_field(w, name.as_ptr(), null_mut(), i64::MAX);
            assert!(need >= 0, "{}", field.name);
            let mut buffer = vec![0xA5u8; need as usize + 65];
            // +1: der Header verspricht, dass keine Ausrichtung nötig ist.
            let at = buffer.as_mut_ptr().add(1);
            for short in [need - 1, 0, -1, i64::MIN] {
                if short < need {
                    assert_eq!(rsb_read_field(w, name.as_ptr(), at.cast(), short), need);
                }
            }
            assert!(buffer.iter().all(|b| *b == 0xA5), "{} schreibt trotz zu kleinem Puffer", field.name);
            assert_eq!(rsb_read_field(w, name.as_ptr(), at.cast(), need), need);
            assert!(buffer[need as usize + 1..].iter().all(|b| *b == 0xA5), "{} schreibt darüber", field.name);
        }
        rsb_destroy(w);
    }
}

#[test]
fn error_text_is_per_thread_and_bounded() {
    unsafe {
        rsb_brush(null_mut(), 0, 0.0, 0.0, 1.0, 1.0, 0.0);
        let need = rsb_last_error(null_mut(), 0);
        let mut buffer = vec![0x55u8; need as usize];
        assert_eq!(rsb_last_error(buffer.as_mut_ptr().cast(), need - 1), need);
        assert!(buffer.iter().all(|b| *b == 0x55));
        assert_eq!(rsb_last_error(buffer.as_mut_ptr().cast(), -5), need);
        std::thread::spawn(|| assert_eq!(error(), "")).join().unwrap();
        assert!(error().contains("NULL"));
    }
}

#[test]
fn nonsense_brushes_are_refused_and_change_nothing() {
    unsafe {
        let w = rsb_create(5, 64, 100.0);
        let print = || {
            let mut out = 0;
            assert_eq!(rsb_fingerprint(w, &mut out), 0);
            out
        };
        let before = print();
        let nan = f64::NAN;
        let inf = f64::INFINITY;
        for (tool, x, z, r, s, t) in [
            (0, 0.0, 0.0, 0.0, 1.0, 0.0),
            (0, 0.0, 0.0, -1.0, 1.0, 0.0),
            (0, 0.0, 0.0, nan, 1.0, 0.0),
            (0, 0.0, 0.0, inf, 1.0, 0.0),
            (0, 0.0, 0.0, 1e9, 1.0, 0.0),
            (0, nan, 0.0, 1.0, 1.0, 0.0),
            (0, 0.0, -inf, 1.0, 1.0, 0.0),
            (0, 0.0, 0.0, 1.0, nan, 0.0),
            (3, 0.0, 0.0, 1.0, 1.0, nan),
            (6, 0.0, 0.0, 1.0, 1.0, 0.0),
            (-1, 0.0, 0.0, 1.0, 1.0, 0.0),
            (i32::MAX, 0.0, 0.0, 1.0, 1.0, 0.0),
        ] {
            assert_eq!(rsb_brush(w, tool, x, z, r, s, t), -1, "{tool} {x} {z} {r} {s} {t}");
            assert!(!error().is_empty());
        }
        assert_eq!(before, print());
        // Neben der Karte: gültig, ohne Wirkung.
        for tool in 0..6 {
            assert_eq!(rsb_brush(w, tool, 500.0, -500.0, 3.0, 1.0, 0.1), 0);
        }
        assert_eq!(before, print());
        rsb_destroy(w);
    }
}

/// Endliche, aber riesige Werte dürfen die Höhe nie sprengen; danach rechnet die Welt weiter.
#[test]
fn huge_strengths_stay_inside_the_height_range() {
    let mut w = small();
    for tool in [Tool::Raise, Tool::Lower, Tool::Smooth, Tool::Flatten { target: 1e8 }, Tool::Roughen, Tool::Pickaxe] {
        for strength in [9e8, -9e8, 1e-300] {
            w.brush(tool, 0.3, -0.7, 4.0, strength).unwrap();
        }
    }
    w.recompute_flow().unwrap();
    w.step(50.0).unwrap();
    let (lo, hi) = (w.height_floor() as f32 - 1e-3, simbridge::height_ceiling() as f32 + 1e-3);
    for h in w.field::<f32>("sim_h").unwrap() {
        assert!(h.is_finite() && (lo..=hi).contains(&h), "{h}");
    }
}

/// Bridge.swift sagt an der Prüfung „Außerhalb dieser Grenzen macht `BrushTool.apply`
/// still nichts", prüft aber dessen Schranke 1e9 nicht.
#[test]
#[ignore = "Befund: Werte ab 1e9 melden Erfolg, ohne zu wirken"]
fn brush_out_of_range_is_an_error_not_a_silent_success() {
    let mut w = small();
    let before = w.fingerprint().unwrap();
    let result = w.brush(Tool::Raise, 0.0, 0.0, 3.0, 1e10);
    assert_eq!(before, w.fingerprint().unwrap());
    assert!(result.is_err(), "Ok gemeldet, nichts geschehen");
}

#[test]
fn saving_to_bad_places_is_an_error_and_keeps_the_world() {
    let dir = scratch("save");
    let mut w = small();
    let before = w.fingerprint().unwrap();
    std::fs::write(dir.join("datei"), b"x").unwrap();
    let long = dir.join("a".repeat(300));
    for path in
        [Path::new(""), &dir, Path::new("/proc/welt.rsworld"), Path::new("/dev/full"), &dir.join("datei/welt"), &long]
    {
        match w.save(path) {
            Err(e) => assert!(!e.to_string().is_empty()),
            Ok(n) => panic!("{} angenommen: {n} Byte", path.display()),
        }
    }
    assert_eq!(before, w.fingerprint().unwrap());
    // Umlaute, Leerzeichen, Prozent: der Pfad ist ein Pfad, keine URL.
    let odd = dir.join("Größe 50%20 ~ #1?.rsworld");
    let bytes = w.save(&odd).unwrap();
    assert_eq!(std::fs::metadata(&odd).unwrap().len(), bytes as u64);
    w.load(&odd).unwrap();
    assert_eq!(before, w.fingerprint().unwrap());
}

/// Jede Verkürzung und jedes gekippte Byte wird abgelehnt, die Welt bleibt.
#[test]
fn damaged_files_are_refused() {
    let dir = scratch("load");
    let path = dir.join("gut.rsworld");
    let mut w = small();
    w.save(&path).unwrap();
    let good = std::fs::read(&path).unwrap();
    let before = w.fingerprint().unwrap();
    let bad = dir.join("kaputt.rsworld");
    let mut refuse = |bytes: &[u8], what: &str| {
        std::fs::write(&bad, bytes).unwrap();
        assert!(simbridge::saved_grid_size(&bad).is_err(), "{what}");
        assert!(w.load(&bad).is_err(), "{what}");
        assert_eq!(before, w.fingerprint().unwrap(), "{what}");
    };
    for len in [0, 1, 7, 8, 11, 12, 19, 20, 27, 28, 31, 40, 1000, good.len() / 2, good.len() - 1] {
        refuse(&good[..len], &format!("gekürzt auf {len}"));
    }
    let step = good.len() / 60;
    for at in (0..64).chain((64..good.len()).step_by(step)) {
        let mut bytes = good.clone();
        bytes[at] ^= 0x41;
        refuse(&bytes, &format!("Byte {at} gekippt"));
    }
    refuse(&[0u8; 100], "Nullen");
    let mut huge = good.clone();
    huge[12..20].fill(0xFF);
    refuse(&huge, "Länge 2^64-1");
    assert!(w.load(&dir).is_err(), "Ordner geladen");
}

/// Der Header zu rsb_load: „Bei Fehler bleibt alles, wie es war."
#[test]
#[ignore = "Befund: ein gescheiterter Aufruf verwirft den vorbereiteten Frame"]
fn failed_calls_keep_the_prepared_frame() {
    let mut w = small();
    w.prepare_frame().unwrap();
    assert!(w.load(Path::new("/gibt/es/nicht")).is_err());
    w.field::<f32>("heights").unwrap();
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01B3))
}

/// Ersetzt im Feld `name` jedes siebte Element durch `value` und rechnet die Prüfsumme neu.
fn patch(good: &[u8], name: &str, value: &[u8]) -> Vec<u8> {
    let mut key = (name.len() as u32).to_le_bytes().to_vec();
    key.extend(name.as_bytes());
    let pos = good.windows(key.len()).position(|w| w == key).expect(name) + key.len();
    assert_eq!(good[pos + 1], 0, "{name} ist konstant kodiert");
    let mut out = good.to_vec();
    for at in (0..64 * 64).step_by(7) {
        let start = pos + 2 + 4 + at * value.len();
        out[start..start + value.len()].copy_from_slice(value);
    }
    let sum = fnv(&out[28..]);
    out[20..28].copy_from_slice(&sum.to_le_bytes());
    out
}

/// Kindprozess: laden, rechnen, zeichnen. Nur über `run_child`.
#[test]
#[ignore = "Kindprozess von inconsistent_files_do_not_kill_the_process"]
fn child() {
    let Ok(what) = std::env::var("CHECK_CHILD") else { return };
    let mut w = small();
    if let Some(years) = what.strip_prefix("step:") {
        let _ = w.step(years.parse().unwrap());
        return;
    }
    if w.load(Path::new(&what)).is_ok() {
        let _ = w.prepare_frame();
        let _ = w.recompute_flow();
        let _ = w.step(10.0);
    }
}

fn run_child(what: &str) -> std::process::Output {
    Command::new("timeout")
        .arg("10")
        .arg(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "child", "--test-threads=1"])
        .env("CHECK_CHILD", what)
        .output()
        .unwrap()
}

/// Prüfsumme stimmt, Inhalt nicht (von Hand geänderte oder von einem fehlerhaften Stand
/// geschriebene Datei). Laden darf scheitern, aber nicht den Prozess beenden.
#[test]
#[ignore = "Befund: gültige Prüfsumme, unmögliche Werte: Swift-Trap beendet den Prozess"]
fn inconsistent_files_do_not_kill_the_process() {
    let dir = scratch("inkonsistent");
    let path = dir.join("gut.rsworld");
    small().save(&path).unwrap();
    let good = std::fs::read(&path).unwrap();
    let mut dead = Vec::new();
    for (name, value) in [
        ("receiver", 1_000_000i32.to_le_bytes().to_vec()),
        ("order", 1_000_000i32.to_le_bytes().to_vec()),
        ("floodParent", 1_000_000i32.to_le_bytes().to_vec()),
        ("h", f64::NAN.to_le_bytes().to_vec()),
        ("h", 1e300f64.to_le_bytes().to_vec()),
        ("area", f64::NAN.to_le_bytes().to_vec()),
        ("ice", f64::INFINITY.to_le_bytes().to_vec()),
    ] {
        if name == "ice" && !good.windows(3).any(|w| w == b"ice") {
            continue;
        }
        let file = dir.join(format!("{name}-{value:?}.rsworld"));
        let bytes = match std::panic::catch_unwind(|| patch(&good, name, &value)) {
            Ok(bytes) => bytes,
            Err(_) => continue, // konstant kodiert
        };
        std::fs::write(&file, bytes).unwrap();
        let out = run_child(file.to_str().unwrap());
        println!("{name} = {value:?}: {:?}", out.status);
        if !out.status.success() {
            dead.push(format!("{name}: {:?}", out.status));
        }
    }
    assert!(dead.is_empty(), "{dead:?}");
}

/// Endlich und positiv laut Prüfung, also angenommen.
#[test]
#[ignore = "Befund: riesige Zeitschritte beenden den Prozess oder kehren nicht zurück"]
fn huge_steps_do_not_kill_the_process() {
    let dead: Vec<String> = std::thread::scope(|s| {
        let runs = ["1e-300", "1e6", "1e9", "1e20", "1e300"]
            .map(|years| s.spawn(move || (years, run_child(&format!("step:{years}")).status)));
        runs.into_iter().map(|t| t.join().unwrap()).filter(|r| !r.1.success()).map(|r| format!("{r:?}")).collect()
    });
    assert!(dead.is_empty(), "{dead:?}");
}

/// Handles auf verschiedenen Threads sind laut Header unabhängig.
#[test]
fn parallel_worlds_do_not_influence_each_other() {
    let run = |seed: u32| {
        let mut w = World::with_grid(seed, 64, Some(200.0)).unwrap();
        for k in 0..6 {
            w.begin_step(40.0).unwrap();
            w.finish_step().unwrap();
            w.brush(Tool::Raise, f64::from(k) - 3.0, 0.5, 1.5, 1.0).unwrap();
            w.recompute_flow().unwrap();
            w.prepare_frame().unwrap();
        }
        w.fingerprint().unwrap()
    };
    let alone: Vec<u64> = (0..4).map(run).collect();
    let together: Vec<u64> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4).map(|k| s.spawn(move || run(k))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(alone, together);
}

/// Gegenprobe für den Thread-Sanitizer: zwei Threads benutzen vertragswidrig DASSELBE
/// Handle. Meldet er hier nichts, beweist sein Schweigen sonst auch nichts.
#[test]
#[ignore = "Gegenprobe, absichtlich ein Datenrennen; nur unter dem Thread-Sanitizer"]
fn control_two_threads_on_one_handle_race() {
    struct Shared(*mut Raw);
    unsafe impl Sync for Shared {}
    let shared = Shared(unsafe { rsb_create(1, 64, 0.0) });
    let shared = &shared;
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(move || {
                for k in 0..200 {
                    unsafe { rsb_brush(shared.0, 0, f64::from(k % 5), 0.0, 2.0, 1.0, 0.0) };
                }
            });
        }
    });
    unsafe { rsb_destroy(shared.0) };
}
