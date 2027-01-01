//! Sieht jemand zu? Davon hängen unter macOS drei Dinge ab:
//!
//! - **Zuschauen** (Fenster zu sehen, Schirm an, und die Welt bewegt sich oder vor weniger als 60 s
//!   kam eine Eingabe vom Controller): Das Spiel meldet macOS eine Tätigkeit des Nutzers
//!   (`NSProcessInfo.beginActivity`). Ohne sie darf macOS eine App, die es für unbeteiligt hält, auf
//!   Priorität 4 setzen (App Nap): Ein Weltstand braucht dann zehnmal so lang, und der Hauptfaden
//!   wacht bis 0,2 s zu spät auf.
//! - **Niemand da** (Fenster ganz verdeckt oder minimiert, Schirm aus): Die Meldung endet, das
//!   Spiel zeichnet nicht und hält die Simulation an. macOS darf es dann drosseln, und der Rechner
//!   darf einschlafen; auch beim Zuschauen verhindert das Spiel den Ruhezustand nicht.
//! - **Spielen mit dem Controller**: Jede Eingabe schiebt den Ruhezustand auf wie eine Taste, s. [`Presence::used`].
//!
//! Windows macht es ebenso, mit einem Unterschied: Beim Zuschauen bleibt auch der Schirm an (`SetThreadExecutionState`),
//! sonst ginge er mitten im Zeitraffer aus. Die Meldung schützt außerdem vor EcoQoS, dem sparsamen Takt, auf den Windows im
//! Akkubetrieb auch das Programm im Vordergrund setzt, wenn lange keine Eingabe kam. Als unsichtbar zählt dort minimiert
//! oder Schirm aus. Ein nur verdecktes Fenster meldet Windows nicht, das Spiel zeichnet dahinter weiter, ohne Fokus aber
//! ohne diese Meldung: Dann darf Windows drosseln und einschlafen.
//!
//! `RR_ACTIVITY=0` lässt die Meldung weg (Vergleich).
//!
//! Dazu [`FullRate`]: Mit Zwischenbildern soll der Schirm auch im Fenster bei seiner vollen Rate bleiben.

#[cfg(target_os = "macos")]
use mac as system;
#[cfg(windows)]
use win as system;
use winit::window::Window;

pub struct Presence {
    allowed: bool,
    #[cfg(any(target_os = "macos", windows))]
    activity: Option<system::Activity>,
    #[cfg(any(target_os = "macos", windows))]
    window: Option<system::Handle>,
    /// Zuletzt gemeldet, dass jemand spielt, s. `used`.
    #[cfg(any(target_os = "macos", windows))]
    declared: Option<(std::time::Instant, u32)>,
    /// Was winit zuletzt meldete, zählt nur unter Linux.
    covered: bool,
}

impl Presence {
    pub fn new(window: &Window) -> Presence {
        let allowed = std::env::var_os("RR_ACTIVITY").is_none_or(|v| v != "0");
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = window;
        Presence {
            allowed,
            #[cfg(any(target_os = "macos", windows))]
            activity: None,
            #[cfg(target_os = "macos")]
            window: mac::ns_window(window).inspect(|w| mac::ask_before_quitting(w)),
            #[cfg(windows)]
            window: win::handle(window).inspect(|_| win::begin_session()),
            #[cfg(any(target_os = "macos", windows))]
            declared: None,
            covered: false,
        }
    }

    /// `WindowEvent::Occluded`. Unter macOS zählt, was das Fenster selbst sagt: winit meldet nur
    /// Wechsel, ein Fenster, das nie zu sehen war, also gar nicht, und unter Windows nichts davon.
    pub fn covered(&mut self, covered: bool) {
        self.covered = covered;
    }

    /// Ist etwas vom Fenster zu sehen? Billig genug für jedes Bild.
    pub fn seen(&self) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        if let Some(window) = &self.window {
            return system::seen(window);
        }
        !self.covered
    }

    /// Jemand spielt mit dem Controller. macOS zählt für den Ruhezustand des Schirms nur Maus und Tastatur, ohne diese
    /// Meldung ginge er mitten im Spiel aus. Sie verschiebt ihn um die eingestellte Zeit, wie eine Taste.
    pub fn used(&mut self, now: std::time::Instant) {
        #[cfg(any(target_os = "macos", windows))]
        {
            const EVERY: std::time::Duration = std::time::Duration::from_secs(10);
            let due = self.declared.is_none_or(|(at, _)| now.duration_since(at) > EVERY);
            if due && self.allowed {
                let id = self.declared.map_or(0, |(_, id)| id);
                self.declared = Some((now, system::declare_user(id)));
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = now;
    }

    /// Meldet die Tätigkeit an oder ab. `true`, wenn sich das geändert hat.
    pub fn watch(&mut self, watching: bool) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        {
            let on = watching && self.allowed;
            if on == self.activity.is_some() {
                return false;
            }
            match self.activity.take() {
                Some(activity) => system::end(&activity),
                None => self.activity = Some(system::begin()),
            }
            true
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (watching, self.allowed);
            false
        }
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.watch(false);
    }
}

/// Hält einen Schirm mit wechselnder Bildrate (ProMotion) auf der vollen, solange es lebt: Einem Fenster, das
/// nichts dazu sagt, gibt macOS nach rund zwei Sekunden nur noch 60 Hz (Probe auf dem M4 Max, 25.12.2026). Es ist nur
/// die Ansage, getaktet wird weiter in `renderer::pace`.
pub struct FullRate(#[cfg(target_os = "macos")] objc2::rc::Retained<objc2::runtime::AnyObject>);

impl FullRate {
    /// `None` vor macOS 14 und auf anderen Systemen.
    pub fn hold(window: &Window, hertz: f64) -> Option<FullRate> {
        #[cfg(target_os = "macos")]
        return mac::link(window, hertz as f32).map(FullRate);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (window, hertz);
            None
        }
    }
}

impl Drop for FullRate {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        mac::unlink(&self.0);
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{Encode, Encoding, class, msg_send, msg_send_id, sel};
    use objc2_app_kit::{NSApplication, NSView, NSWindow, NSWindowOcclusionState};
    use objc2_foundation::{MainThreadMarker, NSActivityOptions, NSObject, NSProcessInfo, NSString};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    pub type Activity = Retained<NSObject>;
    pub type Handle = Retained<NSWindow>;

    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayIsAsleep(display: u32) -> u32;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        /// `name` ist ein `CFString`, das ist dasselbe Objekt wie ein `NSString`.
        fn IOPMAssertionDeclareUserActivity(name: *const NSString, kind: u32, id: *mut u32) -> i32;
    }

    /// Jemand ist da. `id` = die Kennung der vorigen Meldung, 0 = keine; liefert die neue.
    pub fn declare_user(id: u32) -> u32 {
        const LOCAL: u32 = 0;
        let (name, mut id) = (NSString::from_str("River Sim: Controller"), id);
        // SAFETY: Name und Kennung leben bis zum Ende des Aufrufs, mehr behält er nicht.
        unsafe { IOPMAssertionDeclareUserActivity(&*name, LOCAL, &mut id) };
        id
    }

    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {
        static NSRunLoopCommonModes: &'static NSString;
    }

    /// `CAFrameRateRange` (Bilder/s).
    #[repr(C)]
    struct RateRange {
        minimum: f32,
        maximum: f32,
        preferred: f32,
    }

    // SAFETY: `repr(C)`, Felder und Name wie in QuartzCore.
    unsafe impl Encode for RateRange {
        const ENCODING: Encoding = Encoding::Struct("CAFrameRateRange", &[f32::ENCODING, f32::ENCODING, f32::ENCODING]);
    }

    /// Laufender `CADisplayLink` der Ansicht, der nur diese Rate verlangt.
    pub fn link(window: &Window, hertz: f32) -> Option<Retained<AnyObject>> {
        let view = ns_window(window)?.contentView()?;
        let range = RateRange { minimum: hertz, maximum: hertz, preferred: hertz };
        // SAFETY: Hauptfaden, dokumentierte Aufrufe mit passenden Typen. Der Link braucht ein Ziel für seinen Takt:
        // `isEqual:` nimmt genau ein Objekt und bewirkt nichts.
        unsafe {
            let known: bool = msg_send![&view, respondsToSelector: sel!(displayLinkWithTarget:selector:)];
            if !known {
                return None;
            }
            let target = NSObject::new();
            let link: Option<Retained<AnyObject>> =
                msg_send_id![&view, displayLinkWithTarget: &*target, selector: sel!(isEqual:)];
            let link = link?;
            let _: () = msg_send![&link, setPreferredFrameRateRange: range];
            let main: Retained<AnyObject> = msg_send_id![class!(NSRunLoop), mainRunLoop];
            let _: () = msg_send![&link, addToRunLoop: &*main, forMode: NSRunLoopCommonModes];
            Some(link)
        }
    }

    pub fn unlink(link: &AnyObject) {
        // SAFETY: stammt aus `link`; nimmt ihn aus der Schleife und gibt sein Ziel frei.
        unsafe { msg_send![link, invalidate] }
    }

    pub fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
        let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else { return None };
        // SAFETY: winit gibt die lebende Ansicht des Fensters heraus, gerufen auf dem Hauptfaden.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        view.window()
    }

    /// Cmd+Q tut, was der rote Knopf tut. Der Menüeintrag von winit ruft sonst `terminate:`, und das
    /// Programm endet ohne die Frage nach dem Speichern. Ziel ist das Delegate, nicht das Fenster:
    /// `performClose:` ist für ein minimiertes Fenster nicht zugesagt.
    pub fn ask_before_quitting(window: &NSWindow) {
        let Some(main) = MainThreadMarker::new() else { return };
        // SAFETY: gewöhnliche Aufrufe auf dem Hauptfaden. Das Delegate ist ein Objekt und lebt so
        // lange wie das Fenster; `windowShouldClose:` nimmt den Absender.
        unsafe {
            let menu = NSApplication::sharedApplication(main)
                .mainMenu()
                .filter(|m| m.numberOfItems() > 0)
                .and_then(|m| m.itemAtIndex(0))
                .and_then(|i| i.submenu());
            let (Some(menu), Some(delegate)) = (menu, window.delegate()) else { return };
            let delegate: Retained<AnyObject> = Retained::cast(delegate);
            for item in (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)) {
                if item.action() == Some(sel!(terminate:)) {
                    item.setTarget(Some(&delegate));
                    item.setAction(Some(sel!(windowShouldClose:)));
                }
            }
        }
    }

    pub fn seen(window: &NSWindow) -> bool {
        // SAFETY: beide nehmen und geben nur Zahlen. Schläft der Hauptschirm, schlafen alle.
        let dark = unsafe { CGDisplayIsAsleep(CGMainDisplayID()) } != 0;
        !dark && window.occlusionState().contains(NSWindowOcclusionState::Visible)
    }

    pub fn begin() -> Retained<NSObject> {
        // Zeitkritisch, aber ohne den Ruhezustand zu sperren.
        let options = NSActivityOptions::NSActivityUserInitiatedAllowingIdleSystemSleep
            | NSActivityOptions::NSActivityLatencyCritical;
        let reason = NSString::from_str("Die Welt bewegt sich im sichtbaren Fenster");
        // SAFETY: gewöhnlicher Aufruf ohne Zeiger; `end` bekommt dasselbe Objekt zurück.
        unsafe { NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason) }
    }

    pub fn end(activity: &NSObject) {
        // SAFETY: stammt aus `begin` und wird genau einmal beendet.
        unsafe { NSProcessInfo::processInfo().endActivity(activity) }
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    pub struct Activity;
    /// `HWND`
    pub type Handle = isize;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn SetProcessInformation(process: *mut c_void, class: i32, info: *const Throttling, size: u32) -> i32;
        fn SetThreadExecutionState(state: u32) -> u32;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsIconic(window: isize) -> i32;
    }

    #[link(name = "powrprof")]
    unsafe extern "system" {
        fn PowerSettingRegisterNotification(
            setting: *const Guid,
            flags: u32,
            recipient: *const Recipient,
            registration: *mut *mut c_void,
        ) -> u32;
    }

    /// `PROCESS_POWER_THROTTLING_STATE`
    #[repr(C)]
    struct Throttling {
        version: u32,
        /// Was das Programm selbst bestimmt, und was davon gedrosselt wird.
        control: u32,
        state: u32,
    }

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);

    /// `DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS`
    #[repr(C)]
    struct Recipient {
        call: unsafe extern "system" fn(usize, u32, *const Setting) -> u32,
        context: usize,
    }

    /// `POWERBROADCAST_SETTING` mit einer Zahl darin.
    #[repr(C)]
    struct Setting {
        which: Guid,
        length: u32,
        value: u32,
    }

    /// Ist der Schirm aus? Windows meldet es auf einem eigenen Faden.
    static DARK: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn screen_changed(_: usize, kind: u32, setting: *const Setting) -> u32 {
        const SETTING_CHANGED: u32 = 0x8013;
        if kind == SETTING_CHANGED && !setting.is_null() {
            // SAFETY: Windows übergibt zu dieser Meldung eine gültige Einstellung, hier die einzige angemeldete: eine Zahl.
            // 0 = aus, 1 = an, 2 = abgedunkelt.
            DARK.store(unsafe { (*setting).value } == 0, Relaxed);
        }
        0
    }

    /// Einmal auf dem Hauptfaden. Er geht der Simulation und dem Weltbau vor (`scene::step_back`), sonst stockt das Bild,
    /// wenn beide alle Kerne belegen.
    pub fn begin_session() {
        const ABOVE_NORMAL: i32 = 1;
        const CALLBACK: u32 = 2;
        /// `GUID_SESSION_DISPLAY_STATUS`. `GUID_CONSOLE_DISPLAY_STATE` meldete bei Remotedesktop den Schirm am Gerät.
        static SCREEN: Guid = Guid(0x2b84c20e, 0xad23, 0x4ddf, [0x93, 0xdb, 0x05, 0xff, 0xbd, 0x7e, 0xfc, 0xa5]);
        static RECIPIENT: Recipient = Recipient { call: screen_changed, context: 0 };
        let mut registration = std::ptr::null_mut();
        // SAFETY: Die Priorität gilt nur dem eigenen Faden. Kennung und Empfänger leben so lange wie das Programm, und so
        // lange bleibt es angemeldet. Scheitert eines davon, läuft das Spiel wie ohne.
        unsafe {
            SetThreadPriority(GetCurrentThread(), ABOVE_NORMAL);
            PowerSettingRegisterNotification(&SCREEN, CALLBACK, &RECIPIENT, &mut registration);
        }
    }

    pub fn handle(window: &Window) -> Option<Handle> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else { return None };
        Some(handle.hwnd.get())
    }

    pub fn seen(window: &Handle) -> bool {
        // SAFETY: nimmt und gibt nur Zahlen; ein Fenster, das es nicht mehr gibt, ist nicht minimiert.
        !DARK.load(Relaxed) && unsafe { IsIconic(*window) } == 0
    }

    const SYSTEM: u32 = 1;
    const DISPLAY: u32 = 2;
    const CONTINUOUS: u32 = 0x8000_0000;

    /// Jemand ist da: Die Zeit, nach der Rechner und Schirm schlafen gehen, beginnt von vorn. Eine Kennung braucht Windows
    /// dafür nicht.
    pub fn declare_user(id: u32) -> u32 {
        // SAFETY: nimmt und gibt nur Zahlen.
        unsafe { SetThreadExecutionState(SYSTEM | DISPLAY) };
        id
    }

    /// Bleiben Rechner und Schirm an, solange dieser Faden nichts anderes sagt? Liefert, was vorher galt, 0 = gescheitert.
    fn awake(on: bool) -> u32 {
        // SAFETY: nimmt und gibt nur Zahlen.
        unsafe { SetThreadExecutionState(CONTINUOUS | if on { SYSTEM | DISPLAY } else { 0 }) }
    }

    /// Verbietet Windows, das Programm zu drosseln, oder überlässt es ihm wieder. `false`: Es nahm das nicht an.
    fn full_speed(on: bool) -> bool {
        const POWER_THROTTLING: i32 = 4;
        const EXECUTION_SPEED: u32 = 1;
        let wanted = Throttling { version: 1, control: if on { EXECUTION_SPEED } else { 0 }, state: 0 };
        // SAFETY: gilt nur dem eigenen Programm; `wanted` lebt bis zum Ende des Aufrufs und hat die genannte Größe.
        let set = unsafe {
            SetProcessInformation(GetCurrentProcess(), POWER_THROTTLING, &wanted, size_of::<Throttling>() as u32)
        };
        set != 0
    }

    pub fn begin() -> Activity {
        awake(true);
        full_speed(true);
        Activity
    }

    pub fn end(_: &Activity) {
        awake(false);
        full_speed(false);
    }

    /// Ob der Schirm wirklich an bleibt und der Takt oben, zeigt nur das Gerät.
    #[test]
    fn windows_accepts_what_the_game_asks_for() {
        let activity = begin();
        assert_eq!(awake(true), CONTINUOUS | SYSTEM | DISPLAY);
        declare_user(0);
        assert_eq!(awake(true), CONTINUOUS | SYSTEM | DISPLAY, "eine Eingabe hebt es auf");
        end(&activity);
        assert_eq!(awake(false), CONTINUOUS);
        assert!(full_speed(true) && full_speed(false));
    }
}
