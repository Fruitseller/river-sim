//! Sieht jemand zu? Davon hängen drei Dinge ab, alle nur unter macOS:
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
//! `RR_ACTIVITY=0` lässt die Meldung weg (Vergleich).
//!
//! Dazu [`FullRate`]: Mit Zwischenbildern soll der Schirm auch im Fenster bei seiner vollen Rate bleiben.

use winit::window::Window;

pub struct Presence {
    allowed: bool,
    #[cfg(target_os = "macos")]
    activity: Option<objc2::rc::Retained<objc2_foundation::NSObject>>,
    #[cfg(target_os = "macos")]
    window: Option<objc2::rc::Retained<objc2_app_kit::NSWindow>>,
    /// Zuletzt gemeldet, dass jemand spielt, s. `used`.
    #[cfg(target_os = "macos")]
    declared: Option<(std::time::Instant, u32)>,
    /// Außerhalb von macOS, was winit zuletzt meldete.
    covered: bool,
}

impl Presence {
    pub fn new(window: &Window) -> Presence {
        let allowed = std::env::var_os("RR_ACTIVITY").is_none_or(|v| v != "0");
        #[cfg(not(target_os = "macos"))]
        let _ = window;
        Presence {
            allowed,
            #[cfg(target_os = "macos")]
            activity: None,
            #[cfg(target_os = "macos")]
            window: mac::ns_window(window).inspect(|w| mac::ask_before_quitting(w)),
            #[cfg(target_os = "macos")]
            declared: None,
            covered: false,
        }
    }

    /// `WindowEvent::Occluded`. Unter macOS zählt, was das Fenster selbst sagt: winit meldet nur
    /// Wechsel, ein Fenster, das nie zu sehen war, also gar nicht.
    pub fn covered(&mut self, covered: bool) {
        self.covered = covered;
    }

    /// Ist etwas vom Fenster zu sehen? Billig genug für jedes Bild.
    pub fn seen(&self) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(window) = &self.window {
            return mac::seen(window);
        }
        !self.covered
    }

    /// Jemand spielt mit dem Controller. macOS zählt für den Ruhezustand des Schirms nur Maus und Tastatur, ohne diese
    /// Meldung ginge er mitten im Spiel aus. Sie verschiebt ihn um die eingestellte Zeit, wie eine Taste.
    pub fn used(&mut self, now: std::time::Instant) {
        #[cfg(target_os = "macos")]
        {
            const EVERY: std::time::Duration = std::time::Duration::from_secs(10);
            let due = self.declared.is_none_or(|(at, _)| now.duration_since(at) > EVERY);
            if due && self.allowed {
                let id = self.declared.map_or(0, |(_, id)| id);
                self.declared = Some((now, mac::declare_user(id)));
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = now;
    }

    /// Meldet die Tätigkeit an oder ab. `true`, wenn sich das geändert hat.
    pub fn watch(&mut self, watching: bool) -> bool {
        #[cfg(target_os = "macos")]
        {
            let on = watching && self.allowed;
            if on == self.activity.is_some() {
                return false;
            }
            match self.activity.take() {
                Some(activity) => mac::end(&activity),
                None => self.activity = Some(mac::begin()),
            }
            true
        }
        #[cfg(not(target_os = "macos"))]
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
