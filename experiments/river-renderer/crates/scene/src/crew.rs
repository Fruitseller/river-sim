//! Verteilt Rechnungen auf Fäden, während nebenher gezeichnet wird.
//!
//! Gerinne und Aue rechnen vieles nebeneinander, und manche dieser Rechnungen verteilt sich noch
//! einmal. Mit eigenen Fäden je Rechnung liefen zeitweise weit mehr, als es Kerne gibt, und das Bild
//! stockte daneben. Deshalb teilen sich alle, die sich verteilen, dieselben Plätze. Was auf einem
//! einzelnen Faden daneben läuft, zählt nicht mit, außer es nimmt sich einen (`seated`).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, LazyLock, Mutex};

static RESERVED: AtomicUsize = AtomicUsize::new(0);
static SPARING: AtomicBool = AtomicBool::new(false);
static TAKEN: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

thread_local! {
    /// Arbeitet dieser Faden für `share` oder in `seated`? Dann verteilt er nichts weiter.
    static WORKER: Cell<bool> = const { Cell::new(false) };
}

/// So viele Kerne lassen die Plätze (`share`) ab jetzt frei, höchstens aber die Hälfte. Das Spiel
/// baut neue Stände, während es zeichnet; auf allen Kernen stockte dabei das Bild.
pub fn reserve_cores(count: usize) {
    RESERVED.store(count, Relaxed);
}

/// Sollen ab jetzt nur ein Viertel der Kerne rechnen, unter Windows sparsam (EcoQoS)? Wo Prozessor und GPU sich
/// Leistung und Speicher teilen, zeichnet die GPU neben einem neuen Stand sonst nur halb so schnell. Er braucht dann
/// länger, dafür bleibt das Bild gleichmäßig.
pub fn spare_power(on: bool) {
    SPARING.store(on, Relaxed);
}

/// Stuft den eigenen Faden hinter das Bild zurück (macOS: QoS „default"), wenn nebenher
/// gezeichnet wird. Jeder Faden einer Rechnung ruft das selbst: Die Stufe vererbt sich nicht
/// verlässlich. „utility" ist zu tief: Das Gerinne schwankte damit zwischen 0,6 und 2,3 s,
/// so blieb es bei 0,6 s, ohne ein langsames Bild mehr (je zwei Läufe im Wechsel). Windows: eine Stufe unter normal.
pub fn step_back() {
    #[cfg(target_os = "macos")]
    if RESERVED.load(Relaxed) > 0 {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        const DEFAULT: u32 = 0x15;
        // SAFETY: betrifft nur den eigenen Faden; ein Fehler lässt ihn, wie er ist.
        unsafe { pthread_set_qos_class_self_np(DEFAULT, 0) };
    }
    #[cfg(windows)]
    if RESERVED.load(Relaxed) > 0 {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
            fn SetThreadInformation(thread: *mut std::ffi::c_void, class: i32, what: *const u32, size: u32) -> i32;
        }
        const BELOW_NORMAL: i32 = -1;
        const POWER_THROTTLING: i32 = 3;
        // Version, was gesetzt wird, worauf: Mit `spare_power` rechnet der Faden sparsam, sonst entscheidet Windows.
        let spare = SPARING.load(Relaxed) as u32;
        let state = [1, spare, spare];
        // SAFETY: betrifft nur den eigenen Faden; ein Fehler lässt ihn, wie er ist. `state` ist ein
        // THREAD_POWER_THROTTLING_STATE und lebt über den Aufruf hinaus.
        unsafe {
            SetThreadPriority(GetCurrentThread(), BELOW_NORMAL);
            SetThreadInformation(GetCurrentThread(), POWER_THROTTLING, state.as_ptr(), size_of_val(&state) as u32);
        }
    }
}

/// Plätze für alle verteilten Rechnungen zusammen.
pub(crate) fn seats() -> usize {
    // Nur einmal gefragt: `take` ruft das je Auftrag, und unter Linux liest jede Abfrage die cgroup-Dateien.
    static CORES: LazyLock<usize> = LazyLock::new(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    let seats = seats_on(*CORES, RESERVED.load(Relaxed));
    if SPARING.load(Relaxed) { seats.min(CORES.div_ceil(4)) } else { seats }
}

/// Mindestens die halbe Maschine: Mit vier Kernen bliebe dem neuen Stand sonst nur einer.
fn seats_on(cores: usize, reserved: usize) -> usize {
    cores.saturating_sub(reserved).max(cores.div_ceil(2)).max(1)
}

/// Einer der `seats()`, frei beim Fallenlassen, auch nach einer Panik.
struct Seat;

impl Seat {
    /// Wartet auf einen Platz, höchstens bis `done`: Dann ist nichts mehr zu tun.
    fn take(done: &AtomicBool) -> Option<Seat> {
        let mut taken = TAKEN.lock().expect("Plätze");
        loop {
            if done.load(Relaxed) {
                // Der Weckruf galt vielleicht einem freien Platz.
                FREED.notify_one();
                return None;
            }
            if *taken < seats() {
                *taken += 1;
                return Some(Seat);
            }
            taken = FREED.wait(taken).expect("Plätze");
        }
    }

    /// Gibt den Platz frei und weckt alle, die nur noch erfahren müssen, dass nichts mehr zu tun ist.
    fn finish(self, done: &AtomicBool) {
        done.store(true, Relaxed);
        drop(self);
        FREED.notify_all();
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        *TAKEN.lock().expect("Plätze") -= 1;
        FREED.notify_one();
    }
}

/// Ruft `job` auf bis zu `most` Fäden immer wieder auf, bis er `false` liefert: nichts mehr da.
/// Jeder Aufruf braucht einen Platz und sollte kurz sein: Erst danach kommen andere Rechnungen zum
/// Zug, ohne feste Reihenfolge. `buffers` legt je Faden an, was er von Aufruf zu Aufruf wiederverwendet.
///
/// Verteilt ein `job` selbst wieder, rechnet er das allein auf seinem Platz. Auf andere Fäden darf
/// er nicht warten: Brauchen die einen Platz, warten am Ende alle.
pub(crate) fn share<B>(most: usize, buffers: impl Fn() -> B + Sync, job: impl Fn(&mut B) -> bool + Sync) {
    if WORKER.get() {
        let mut own = buffers();
        while job(&mut own) {}
        return;
    }
    let done = AtomicBool::new(false);
    let work = || {
        step_back();
        WORKER.set(true);
        let mut own = buffers();
        while let Some(seat) = Seat::take(&done) {
            if !job(&mut own) {
                return seat.finish(&done);
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..seats().min(most) {
            scope.spawn(work);
        }
    });
}

/// Rechnet `run` auf dem eigenen Faden und belegt dabei einen Platz, für eine lange Rechnung neben verteilten.
/// Für `run` gilt dasselbe wie für einen Auftrag von `share`: Was es verteilt, rechnet es allein, und auf andere
/// Fäden darf es nicht warten.
pub fn seated<T>(run: impl FnOnce() -> T) -> T {
    /// Auch nach einer Panik verteilt der Faden wieder.
    struct Working;
    impl Drop for Working {
        fn drop(&mut self) {
            WORKER.set(false);
        }
    }
    if WORKER.get() {
        return run(); // hat schon einen; hielte er ihn und wartete auf einen zweiten, warteten am Ende alle
    }
    step_back();
    let _seat = Seat::take(&AtomicBool::new(false));
    WORKER.set(true);
    let _working = Working;
    run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Barrier, mpsc};
    use std::time::Duration;

    /// Wer alle Plätze zugleich braucht, sammelt sie allein ein: Zwei nähmen sie einander weg.
    static ALL_SEATS: Mutex<()> = Mutex::new(());

    /// Wer hängt, soll den Test rot machen und ihn nicht anhalten.
    fn in_time<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
        let (send, done) = mpsc::channel();
        std::thread::spawn(move || send.send(run()));
        done.recv_timeout(Duration::from_secs(60)).expect("hängt oder ist abgebrochen")
    }

    /// `count` Aufträge, jeder mit seiner Nummer.
    fn count_up(count: usize, job: impl Fn(usize) + Sync) {
        let next = AtomicUsize::new(0);
        share(
            count,
            || (),
            |_| {
                let k = next.fetch_add(1, Relaxed);
                if k < count {
                    job(k);
                }
                k < count
            },
        );
    }

    #[test]
    fn small_machines_keep_half_their_cores() {
        let game = |cores| seats_on(cores, 3);
        assert_eq!([1, 2, 4, 6, 8, 10, 16].map(game), [1, 1, 2, 3, 5, 7, 13]);
        // Ohne Bild nebenher rechnet alles auf allen Kernen.
        assert_eq!([0, 1, 4, 16].map(|cores| seats_on(cores, 0)), [1, 1, 4, 16]);
    }

    #[test]
    fn calculations_side_by_side_share_the_seats() {
        let [now, most, done] = in_time(|| {
            let [now, most, done] = [0; 3].map(AtomicUsize::new);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        count_up(8 * seats(), |_| {
                            most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
                            std::thread::sleep(Duration::from_millis(1));
                            now.fetch_sub(1, Relaxed);
                            done.fetch_add(1, Relaxed);
                        });
                    });
                }
            });
            [now, most, done].map(AtomicUsize::into_inner)
        });
        assert_eq!((now, done), (0, 32 * seats()));
        assert!(most <= seats(), "{most} Aufträge zugleich auf {} Plätzen", seats());
    }

    /// Alle Plätze sind besetzt, wenn jeder Auftrag selbst wieder verteilt.
    #[test]
    fn a_job_may_share_its_own_work() {
        let done = in_time(|| {
            let _alone = ALL_SEATS.lock();
            let (full, done) = (Barrier::new(seats()), AtomicUsize::new(0));
            count_up(seats(), |_| {
                full.wait();
                count_up(3, |_| {
                    done.fetch_add(1, Relaxed);
                });
            });
            done.into_inner()
        });
        assert_eq!(done, 3 * seats());
    }

    #[test]
    fn a_seated_calculation_counts_as_one_of_them() {
        let most = in_time(|| {
            let _alone = ALL_SEATS.lock();
            let [now, most] = [0; 2].map(AtomicUsize::new);
            let busy = |ms| {
                most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
                std::thread::sleep(Duration::from_millis(ms));
                now.fetch_sub(1, Relaxed);
            };
            std::thread::scope(|scope| {
                scope.spawn(|| seated(|| busy(50)));
                count_up(8 * seats(), |_| busy(1));
            });
            most.into_inner()
        });
        assert!(most <= seats(), "{most} Aufträge zugleich auf {} Plätzen", seats());
    }

    /// Alle Plätze sind besetzt, wenn jede selbst wieder verteilt oder sich noch einen nähme.
    #[test]
    fn a_seated_calculation_never_waits_for_a_second_seat() {
        let done = in_time(|| {
            let _alone = ALL_SEATS.lock();
            let (full, done) = (Barrier::new(seats()), AtomicUsize::new(0));
            let run = || {
                full.wait();
                count_up(3, |_| {
                    done.fetch_add(1, Relaxed);
                });
                seated(|| done.fetch_add(1, Relaxed));
            };
            std::thread::scope(|scope| {
                for _ in 0..seats() {
                    scope.spawn(|| seated(run));
                }
            });
            count_up(seats(), |_| run());
            done.into_inner()
        });
        assert_eq!(done, 8 * seats());
    }

    /// Sonst wartete eine fertige Rechnung, bis eine andere ihre Plätze hergibt.
    #[test]
    fn nobody_waits_for_a_seat_when_the_work_is_done() {
        let left = in_time(|| {
            let _alone = ALL_SEATS.lock();
            let (never, done) = (AtomicBool::new(false), AtomicBool::new(false));
            let mut all: Vec<Seat> = (0..seats()).filter_map(|_| Seat::take(&never)).collect();
            std::thread::scope(|scope| {
                let waiting: Vec<_> = (0..3).map(|_| scope.spawn(|| Seat::take(&done).is_none())).collect();
                std::thread::sleep(Duration::from_millis(20));
                all.pop().expect("ein Platz").finish(&done);
                // Den einen freien nimmt gleich wieder jemand, die übrigen bleiben besetzt.
                let _again = Seat::take(&never);
                waiting.into_iter().map(|w| w.join().expect("Faden")).filter(|&left| left).count()
            })
        });
        assert_eq!(left, 3);
    }

    /// Das Spiel überlebt eine Panik beim Bau eines Stands, der nächste braucht die Plätze wieder.
    #[test]
    fn a_panic_gives_the_seat_back() {
        let done = in_time(|| {
            for _ in 0..2 {
                let broken = || count_up(seats(), |_| panic!("gewollt"));
                assert!(std::panic::catch_unwind(broken).is_err());
            }
            assert!(std::panic::catch_unwind(|| seated(|| panic!("gewollt"))).is_err());
            assert!(!WORKER.get(), "der Faden verteilt nichts mehr");
            let done = AtomicUsize::new(0);
            count_up(seats(), |_| {
                done.fetch_add(1, Relaxed);
            });
            done.into_inner()
        });
        assert_eq!(done, seats());
    }
}
