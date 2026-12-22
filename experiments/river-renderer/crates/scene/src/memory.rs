//! Gedächtnis zwischen zwei Weltständen derselben Welt: was sich nicht aus dem Stand allein
//! ergibt, weil es über Sim-Jahre wächst oder vergeht. Nur CPU-Zustand, je Teil ein Feld.
//!
//! Wer einen neuen Stand baut, reicht das Gedächtnis des vorigen hinein und bekommt seines
//! zurück (`Renderer::following`). Gleiches Gedächtnis und gleicher Stand ergeben gleiche
//! Felder. Leer (`Default`) heißt: alles ausgewachsen, wie bei einem einzelnen Export. Geleert
//! wird es bei „Neu" und Laden, nicht nach einem Pinselstrich. Im Spielstand steht es nicht:
//! wer kurz nach einer Kopplung lädt, sieht ausgewachsene Arme.

#[derive(Clone, Default)]
pub struct Memory {
    /// Flussläufe, wie sie zuletzt gezeigt wurden.
    pub channel: crate::channel::Memory,
}
