//! MetalFX: Hochskalieren über die Zeit und Zwischenbilder, beides nur auf macOS und nur, wo das
//! Gerät es kann ([`support`]). Überall sonst liefert `new` `None`, und der Aufrufer nimmt seinen
//! eigenen Weg (TAAU, echte Bilder).
//!
//! Alle Berührung mit Metal steht in `apple.rs`. MetalFX rechnet in eigenen Befehlspuffern auf der
//! Warteschlange von wgpu: Wer es ruft, hat vorher alles eingereicht, was die Eingaben schreibt, und
//! zeichnet danach in einen neuen `CommandEncoder`. Metal verfolgt die Texturen selbst, mehr Ordnung
//! braucht es nicht.
//!
//! Vorzeichen und Einheiten, für beide gleich:
//! - Bewegung wie `gb_motion`: uv jetzt − uv im Vorbild, ohne Jitter. MetalFX will Pixel vom Bild
//!   zum Vorbild, das Umrechnen steckt hier.
//! - Jitter wie `FrameUniforms::jitter`: um so viele Pixel ist das gerasterte Bild nach rechts und
//!   unten verschoben. Genau das will auch MetalFX (WWDC22, 10103: Pixelmitte minus Abtastpunkt).
//! - Tiefe mit umgekehrtem Z.

#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
use apple as imp;
#[cfg(not(target_os = "macos"))]
mod none;
#[cfg(not(target_os = "macos"))]
use none as imp;

pub use imp::{Interpolator, Upscaler, support};

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

/// Was Gerät und System können.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Support {
    /// [`Upscaler`], ab macOS 14.4 (reaktive Maske).
    pub temporal: bool,
    /// [`Interpolator`], ab macOS 26.
    pub between: bool,
}

/// So viele Pixel neben dem Bild wiederholen die Eingaben des Upscalers dessen Rand, sonst stünde dort ein altes.
pub const MARGIN: u32 = 8;

/// Eingaben von [`Upscaler::encode`]. `color`, `motion` und `reactive` haben die Größe, für die der
/// Upscaler gebaut ist (Apple verlangt es so), das Bild steht darin links oben, daneben [`MARGIN`]. Wie
/// groß es ist, sagt `depth`.
pub struct Upscale<'a> {
    /// Rgba16Float, linear.
    pub color: &'a wgpu::Texture,
    /// In interner Auflösung. wgpu kopiert Tiefen nur ganz, deshalb füllt der Upscaler sie selbst auf.
    pub depth: &'a wgpu::Texture,
    /// Rg16Float, s. Modulkopf.
    pub motion: &'a wgpu::Texture,
    /// R8Unorm: 1 = Verlauf hier nicht benutzen.
    pub reactive: &'a wgpu::Texture,
    /// Rgba16Float in Ausgabegröße mit `RENDER_ATTACHMENT | STORAGE_BINDING | TEXTURE_BINDING`.
    pub output: &'a wgpu::Texture,
    pub jitter: glam::Vec2,
    /// Ohne Verlauf beginnen.
    pub reset: bool,
}

/// Eingaben von [`Interpolator::encode`].
pub struct Between<'a> {
    /// Das neue und das vorige echte Bild, fertig belichtet, ohne Oberfläche.
    pub color: &'a wgpu::Texture,
    pub before: &'a wgpu::Texture,
    /// Zum neuen Bild, interne Auflösung.
    pub depth: &'a wgpu::Texture,
    pub motion: &'a wgpu::Texture,
    /// `RENDER_ATTACHMENT | TEXTURE_BINDING`, Format und Größe wie `color`.
    pub output: &'a wgpu::Texture,
    pub camera: &'a crate::Camera,
    pub jitter: glam::Vec2,
    /// Zeit zwischen den beiden echten Bildern (s).
    pub dt: f32,
    /// `before` gehört nicht zu `color`: Das Zwischenbild ist dann nicht zu gebrauchen.
    pub reset: bool,
}

/// So lange muss die Bildgröße stehen, bevor etwas für sie entsteht: Wer am Fenster zieht, baute sonst
/// je Bild einen Scaler, und abbrechen lässt sich keiner.
pub const STEADY: std::time::Duration = std::time::Duration::from_millis(300);

/// Etwas, dessen Bau zu lange für ein Bild dauert (Metal übersetzt Programme): Es entsteht in einem
/// eigenen Thread, bis dahin gilt der bisherige Weg.
pub enum Soon<T> {
    Building(Receiver<Option<T>>),
    Ready(T),
    /// Gerät oder System können es nicht.
    Never,
}

impl<T: Send + 'static> Soon<T> {
    pub fn start(make: impl FnOnce() -> Option<T> + Send + 'static) -> Soon<T> {
        let (tx, rx) = channel();
        std::thread::spawn(move || tx.send(make()));
        Soon::Building(rx)
    }

    /// Wartet nie.
    pub fn get(&mut self) -> Option<&T> {
        if let Soon::Building(rx) = self {
            match rx.try_recv() {
                Ok(Some(t)) => *self = Soon::Ready(t),
                Ok(None) | Err(TryRecvError::Disconnected) => *self = Soon::Never,
                Err(TryRecvError::Empty) => {}
            }
        }
        match self {
            Soon::Ready(t) => Some(t),
            _ => None,
        }
    }

    /// Wartet auf den Bau (Prüfläufe, die jedes Bild gleich brauchen).
    pub fn wait(&mut self) -> Option<&T> {
        if let Soon::Building(rx) = self {
            *self = rx.recv().ok().flatten().map_or(Soon::Never, Soon::Ready);
        }
        self.get()
    }
}

/// GPU-Zeiten (Beginn und Ende in s, Uhr wie `mach_absolute_time`) fertiger Befehlspuffer.
pub type Spans = Vec<(f64, f64)>;

/// Die Zeit EINES Befehlspuffers: leer, bis er fertig ist.
pub type Receipt = Arc<Mutex<Spans>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soon_waits_only_when_asked() {
        let (go, wait) = channel::<()>();
        let mut soon = Soon::start(move || wait.recv().ok().map(|()| 7));
        assert_eq!(soon.get(), None);
        go.send(()).unwrap();
        assert_eq!(soon.wait(), Some(&7));
        assert_eq!(soon.get(), Some(&7));
        let mut never = Soon::<u8>::start(|| None);
        assert_eq!(never.wait(), None);
        assert!(matches!(never, Soon::Never));
    }
}
