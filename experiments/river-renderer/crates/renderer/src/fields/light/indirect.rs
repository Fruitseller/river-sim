//! Das indirekte Licht über mehrere Bilder verteilt. Drei Stände: der vorige und
//! der gezeigte werden im Shader überblendet, der dritte ist in Arbeit. Ein Stand belegt 163 MiB; ist der Speicher
//! knapp (`super::tight`), sind es zwei, und die Arbeit beginnt erst, wenn der vorige ausgeblendet ist. Ein
//! Stand wird erst gezeigt, wenn er vollständig ist; die Blende dauert so
//! lange wie die Arbeit am nächsten, beim Gleiten in einen neuen Weltstand (`frame.settle`)
//! bis zu dessen Ende: Licht und Gelände kommen zugleich an. Wandert die Sonne oder wächst das Gelände
//! im Zeitraffer, läuft das Licht damit stetig mit, ohne Bildzeitspitzen.
//! Sonnenschatten und Himmel rechnet jedes Bild selbst (`STAGES`).
//!
//! Bei der Übernahme eines Weltstands erbt der neue Renderer die Texturen des alten samt
//! Inhalt (`crate::pool`). Er zeigt dessen Licht weiter und rechnet seins danach in
//! Stücken: `mark` sagt ihm, welcher Stand der gezeigte war.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{Step, run};
use crate::frame::FrameCtx;

/// Ein unteilbares Stück Arbeit.
pub(super) struct Job {
    /// Grob in ms auf dem M4 Max, für `light_budget`. Was es hier kostet, sagt `FrameCtx::rate`.
    pub cost: f32,
    /// Nur ab so vielen Abprallern (`gi_bounce`).
    pub min_bounce: u32,
    /// Horizonte: nur bei neuem Gelände.
    pub horizon: bool,
    pub steps: Vec<Step>,
}

/// Kürzeste Blende in Bildern.
const MIN_BLEND: u32 = 6;
/// Danach beginnt keine Blende mehr mit dem Weltstand: der Rest seines Wegs wäre ein Sprung.
const LATEST: f32 = 0.8;

pub(super) struct Indirect {
    jobs: Vec<Vec<Job>>,
    shown: Cell<usize>,
    /// Nächstes Stück im Stand `shown + 1`; None = nichts in Arbeit.
    next: Cell<Option<usize>>,
    /// Fertig, wartet auf das Ende der Blende.
    ready: Cell<bool>,
    /// Ein neuer Durchgang ist nötig (samt Horizonten?).
    wanted: Cell<bool>,
    horizon: Cell<bool>,
    working_horizon: Cell<bool>,
    blend: Cell<f32>,
    blend_step: Cell<f32>,
    /// Fortschritt des Weltstands (`frame.settle`), bei dem die Blende begann: sie folgt ihm.
    glide: Cell<Option<f32>>,
    /// Bilder, die der laufende Durchgang schon braucht.
    frames: Cell<u32>,
    slow: Cell<bool>,
    /// Gezeigter Stand + 1, 0 = noch keiner gerechnet. Überlebt den Renderer.
    mark: Arc<AtomicU32>,
}

impl Indirect {
    pub fn new(jobs: Vec<Vec<Job>>, mark: Arc<AtomicU32>) -> Indirect {
        Indirect {
            jobs,
            shown: Cell::new(0),
            next: Cell::new(None),
            ready: Cell::new(false),
            wanted: Cell::new(false),
            horizon: Cell::new(false),
            working_horizon: Cell::new(false),
            blend: Cell::new(1.0),
            blend_step: Cell::new(1.0),
            glide: Cell::new(None),
            frames: Cell::new(0),
            slow: Cell::new(false),
            mark,
        }
    }

    /// Im ersten Bild eines Nachfolgers: den geerbten Stand zeigen. false = es gibt keinen.
    pub fn inherit(&self) -> bool {
        let Some(set) = self.mark.load(Ordering::Relaxed).checked_sub(1) else { return false };
        self.shown.set(set as usize % self.jobs.len());
        true
    }

    /// Stand, der ab diesem Bild gezeigt wird (nach `advance`).
    pub fn shown(&self) -> usize {
        self.shown.get()
    }

    /// Anteil des gezeigten Stands, der Rest ist der vorige.
    pub fn blend(&self) -> f32 {
        // Weich an beiden Enden wäre bei Dauerlauf ein Pulsieren: linear.
        self.blend.get().min(1.0)
    }

    /// `slow`: nur Wolken sind gezogen, es genügt ein Bruchteil des Budgets.
    pub fn request(&self, horizon: bool, slow: bool) {
        self.slow.set(slow && (self.slow.get() || !self.wanted.get() && self.next.get().is_none()));
        self.wanted.set(true);
        self.horizon.set(self.horizon.get() || horizon);
    }

    pub fn advance(&self, encoder: &mut wgpu::CommandEncoder, ctx: &FrameCtx) {
        let settle = ctx.uniforms.settle.x;
        self.blend.set(match self.glide.get() {
            Some(from) => (settle - from) / (1.0 - from) * ctx.uniforms.camera.w,
            None => self.blend.get() + self.blend_step.get(),
        });
        let budget = ctx.switches.get("light_budget");
        // Erstes Bild, Referenzbild, Budget 0 oder noch gar kein Licht: vollständig, ohne Blende.
        let at_once = ctx.world_dirty || ctx.accumulate || budget <= 0.0 || self.mark.load(Ordering::Relaxed) == 0;
        let free = self.jobs.len() > 2 || at_once || self.blend.get() >= 1.0;
        if free && self.next.get().is_none() && !self.ready.get() && self.wanted.get() {
            self.wanted.set(false);
            self.working_horizon.set(self.horizon.replace(false));
            self.next.set(Some(0));
            self.frames.set(0);
        }
        if let Some(first) = self.next.get() {
            self.frames.set(self.frames.get() + 1);
            let jobs = &self.jobs[(self.shown.get() + 1) % self.jobs.len()];
            let bounces = ctx.switches.get("gi_bounce") as u32;
            let budget = if self.slow.get() { 0.25 * budget } else { budget };
            let mut left = if at_once { f32::MAX } else { budget * ctx.share };
            let mut k = first;
            let mut steps: Vec<&Step> = Vec::new();
            while k < jobs.len() && left > 0.0 {
                let job = &jobs[k];
                k += 1;
                if job.min_bounce > bounces || (job.horizon && !self.working_horizon.get()) {
                    continue;
                }
                let pass = job.steps[0].pass;
                let rate = ctx.rate(pass);
                // Wo ein Stück ein Mehrfaches kostet, überzöge es das Budget zu weit. Eines kommt immer dran.
                if rate > 1.0 && job.cost * rate > left && !steps.is_empty() && !at_once {
                    k -= 1;
                    break;
                }
                left -= job.cost * rate;
                ctx.expect(pass, job.cost);
                steps.extend(&job.steps);
            }
            for part in steps.chunk_by(|a, b| a.pass == b.pass) {
                run(encoder, ctx, part[0].pass, part);
            }
            let done = k == jobs.len();
            self.next.set((!done).then_some(k));
            self.ready.set(done);
        }
        if self.ready.get() && (at_once || self.blend.get() >= 1.0) {
            self.ready.set(false);
            self.shown.set((self.shown.get() + 1) % self.jobs.len());
            self.mark.store(self.shown.get() as u32 + 1, Ordering::Relaxed);
            self.blend.set(if at_once { 1.0 } else { 0.0 });
            self.blend_step.set(1.0 / self.frames.get().max(MIN_BLEND) as f32);
            self.glide.set((!at_once && settle < LATEST).then_some(settle));
        }
    }
}
