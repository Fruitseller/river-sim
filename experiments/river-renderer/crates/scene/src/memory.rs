//! Gedächtnis zwischen zwei Weltständen derselben Welt: was sich nicht aus dem Stand allein
//! ergibt, weil es über Sim-Jahre wächst oder vergeht. Nur CPU-Zustand, je Teil ein Feld.
//!
//! Wer einen neuen Stand baut, reicht das Gedächtnis des vorigen hinein und bekommt seines
//! zurück (`Renderer::following`). Gleiches Gedächtnis und gleicher Stand ergeben gleiche
//! Felder. Leer (`Default`) heißt: alles ausgewachsen, wie bei einem einzelnen Export. Geleert
//! wird es bei „Neu" und Laden, nicht nach einem Pinselstrich. Im Spielstand steht es nicht:
//! wer kurz nach einer Kopplung lädt, sieht ausgewachsene Arme, und ein Fluss, der seinem Durchbruch
//! schon gefolgt ist, liegt nach dem Laden wieder im alten Bett, bis es noch einmal 150 Jahre trocken war.

#[derive(Clone, Default)]
pub struct Memory {
    /// Flussläufe, wie sie zuletzt gezeigt wurden.
    pub channel: crate::channel::Memory,
    /// Die Aue, wie sie zuletzt gezeigt wurde.
    pub floodplain: crate::floodplain::Memory,
    /// Die Deltas, wie sie zuletzt gezeigt wurden.
    pub delta: crate::channel::delta::Memory,
}

/// Kritisch gedämpfte Feder: Rückstand `off` und seine Änderung `rate` (je Jahr) nach `years`.
/// Sie setzt sanft ein, und viele kleine Schritte ergeben dasselbe wie ein großer.
pub(crate) fn ease(off: f32, rate: f32, years: f32, tau: f32) -> (f32, f32) {
    let (pull, left) = (rate + off / tau, (-years / tau).exp());
    ((off + pull * years) * left, (rate - pull * years / tau) * left)
}
