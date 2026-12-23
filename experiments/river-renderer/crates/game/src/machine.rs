//! Was der Rechner nebenher tut, für das Hänger-Protokoll: CPU-Last aller Kerne und Anteil des
//! Spiels, Netz oder Akku, Energiemodus. Ohne eigenen Faden; außerhalb von macOS leer.

use std::time::{Duration, Instant};

/// CPU-Last zwischen zwei Ablesungen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    /// Anteile an allen Kernen, 0…1.
    pub total: f64,
    pub own: f64,
    pub span: Duration,
}

impl Load {
    fn between(a: &Ticks, b: &Ticks, cores: usize) -> Option<Load> {
        // Die Zähler des Kerns sind 32 Bit breit und laufen über.
        let [busy, idle] = [0, 1].map(|k| b.host[k].wrapping_sub(a.host[k]) as f64);
        let span = b.at - a.at;
        let own = (b.own.saturating_sub(a.own)).as_secs_f64() / (span.as_secs_f64() * cores as f64);
        (busy + idle > 0.0 && own.is_finite()).then(|| Load { total: busy / (busy + idle), own, span })
    }

    pub fn describe(&self) -> String {
        let [total, own] = [self.total, self.own].map(|x| 100.0 * x);
        format!("CPU-Last Rechner {total:.0} %, davon Spiel {own:.0} % (über {:.1} s)", self.span.as_secs_f64())
    }
}

/// Zählerstände seit dem Hochfahren bzw. dem Start des Spiels.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Ticks {
    at: Instant,
    /// Belegt, frei: Hundertstelsekunden über alle Kerne.
    host: [u32; 2],
    own: Duration,
}

/// Merkt sich die vorige Ablesung; die Last gilt für die Zeit dazwischen.
pub struct Meter {
    last: Option<Ticks>,
    load: Option<Load>,
    cores: usize,
}

impl Meter {
    pub fn new() -> Meter {
        Meter { last: ticks(), load: None, cores: std::thread::available_parallelism().map_or(1, |n| n.get()) }
    }

    /// Der Kern zählt in Hundertstelsekunden und gibt bei dichten Fragen eine Weile denselben Stand
    /// aus. Bis er weiterzählt, gilt die Last von davor, und die Zeit läuft zur nächsten mit.
    pub fn read(&mut self) -> Option<Load> {
        let now = ticks()?;
        let load = self.last.as_ref().and_then(|last| Load::between(last, &now, self.cores));
        if load.is_some() || self.last.is_none() {
            (self.last, self.load) = (Some(now), load);
        }
        self.load
    }
}

#[cfg(all(test, target_os = "macos"))]
impl Meter {
    /// Rechnet, bis der Kern weiterzählt.
    pub fn wait(&mut self) -> Load {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Some(load) = self.read() {
                return load;
            }
        }
        panic!("der Kern zählt nicht weiter");
    }
}

#[cfg(target_os = "macos")]
fn ticks() -> Option<Ticks> {
    use std::sync::OnceLock;
    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics(host: u32, flavor: i32, info: *mut u32, count: *mut u32) -> i32;
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    const HOST_CPU_LOAD_INFO: i32 = 3;
    const PROCESS_CPUTIME: u32 = 12;
    static HOST: OnceLock<u32> = OnceLock::new();
    // user, system, idle, nice
    let (mut t, mut count) = ([0u32; 4], 4);
    // SAFETY: `t` fasst die vier Werte, die `count` ansagt; die Uhr kennt keine Zeiger.
    let (code, own) = unsafe {
        let host = *HOST.get_or_init(|| mach_host_self());
        (host_statistics(host, HOST_CPU_LOAD_INFO, t.as_mut_ptr(), &mut count), clock_gettime_nsec_np(PROCESS_CPUTIME))
    };
    let host = [t[0].wrapping_add(t[1]).wrapping_add(t[3]), t[2]];
    (code == 0).then(|| Ticks { at: Instant::now(), host, own: Duration::from_nanos(own) })
}

#[cfg(not(target_os = "macos"))]
fn ticks() -> Option<Ticks> {
    None
}

/// Hängt der Rechner am Netz? `None`, wo wir es nicht wissen.
pub fn on_mains() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "IOKit", kind = "framework")]
        unsafe extern "C" {
            fn IOPSGetTimeRemainingEstimate() -> f64;
        }
        const UNLIMITED: f64 = -2.0;
        // SAFETY: ohne Argumente; am Akku eine Restzeit oder −1 (noch unbekannt).
        Some(unsafe { IOPSGetTimeRemainingEstimate() } == UNLIMITED)
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// `Strom: Akku, Energiemodus automatisch`. Fragt `pmset` (rund 10 ms), also nur beim Start und
/// nach einem Wechsel.
pub fn power(mains: Option<bool>) -> String {
    let Some(mains) = mains else { return "Strom: unbekannt".into() };
    let out = std::process::Command::new("/usr/bin/pmset").arg("-g").output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    format!("Strom: {}, Energiemodus {}", if mains { "Netz" } else { "Akku" }, mode(&text))
}

/// Der Modus aus der Ausgabe von `pmset -g`; Macs ohne Hochleistungsmodus nennen nur `lowpowermode`.
fn mode(pmset: &str) -> &'static str {
    let value = |key| pmset.lines().filter_map(|l| l.trim().split_once(char::is_whitespace)).find(|l| l.0 == key);
    match value("powermode").or(value("lowpowermode")).map(|l| l.1.trim()) {
        Some("0") => "automatisch",
        Some("1") => "sparsam",
        Some("2") => "hohe Leistung",
        _ => "unbekannt",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_is_a_share_of_all_cores_between_two_readings() {
        let at = Instant::now();
        let a = Ticks { at, host: [u32::MAX - 99, 1000], own: Duration::from_secs(5) };
        // Zwei Sekunden auf vier Kernen: 600 von 800 Hundertsteln belegt, 4 s davon im Spiel.
        let b = Ticks { at: at + Duration::from_secs(2), host: [500, 1200], own: Duration::from_secs(9) };
        let load = Load::between(&a, &b, 4).unwrap();
        assert_eq!(load, Load { total: 0.75, own: 0.5, span: Duration::from_secs(2) });
        assert_eq!(load.describe(), "CPU-Last Rechner 75 %, davon Spiel 50 % (über 2.0 s)");
        assert_eq!(Load::between(&a, &a, 4), None, "ohne Abstand keine Last");
    }

    #[test]
    fn energy_modes() {
        let text = |mode| format!("Currently in use:\n standby              1\n {mode}\n sleep  1 (prevented by x)\n");
        assert_eq!(mode(&text("powermode            0")), "automatisch");
        assert_eq!(mode(&text("powermode            2")), "hohe Leistung");
        assert_eq!(mode(&text("lowpowermode         1")), "sparsam");
        assert_eq!(mode(""), "unbekannt");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_machine_answers() {
        let mut meter = Meter::new();
        let load = meter.wait();
        assert!((0.0..=1.0).contains(&load.total) && load.own > 0.0, "{load:?}");
        // Gleich danach steht der Zähler noch: Die Last bleibt.
        assert!(meter.read().is_some());
        assert!(power(on_mains()).starts_with("Strom: "));
    }
}
