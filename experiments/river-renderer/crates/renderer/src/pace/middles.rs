//! Zwischenbilder neben dem Regler. [`Governor`] rechnet weiter, als gäbe es sie nicht, und wählt damit allein, wie
//! viele echte Bilder kommen. Hier steht nur, ob dazwischen noch welche hineinpassen und wie viel Auflösung die Szene
//! dafür abgibt. Ausgeschaltet gilt sofort die Wahl des Reglers.

use super::*;

/// GPU-Zeit (ms) je Runde für ein und für zwei Zwischenbilder samt allem, was sie kosten, solange sie niemand gemessen
/// hat. Zwei kosten 1,5 ms bei 2316×1410 → 3456×2104 (M4 Max), dazu Kopien und Reserve. Eines trägt auch MetalFX
/// (`between=2`): rund 3,4 ms bei 2592×1578 → 3456×2104 (M4 Max, leere Texturen), dazu zwei Kopien. Der eigene kostet
/// weniger. Mit 3,0 liefen seine aber auch knapp unter der Grenze: Im Zeitraffer wechselten dort 40 und 60 echte je
/// Weltstand, und einzelne Bilder rutschten (`slices_of_the_next_state_do_not_flip_the_rate`, 14 ms).
const BETWEEN_MS: [f64; 2] = [4.0, 3.0];
/// Zwischenbilder gehen nur mit so viel Luft (ms) an.
const ENTER_MS: f64 = 0.3;
/// Nach einem Rückfall: Luft (ms), Sperre (s), die sich bei jedem weiteren verdoppelt, höchstens so oft. Hielten sie
/// zuletzt so lange (s), zählt es wieder von vorn.
const RETURN_MS: f64 = 1.0;
const LOCK: f64 = 4.0;
const LOCKS: u32 = 6;
const LASTING: f64 = 30.0;
/// So lange (s) nach der letzten Scheibe eines Weltstands rechnet niemand mehr mit einer. Im Zeitraffer kommt der
/// nächste Stand nach zwei bis vier Sekunden: Bis er vorbei ist, bleibt es bei derselben Wahl.
const QUIET: f64 = 6.0;
/// So lange (s) nach der letzten Scheibe kommen noch Messungen aus ihren Runden an.
const BESIDE: f64 = 0.1;
/// So lange (s) gelten gemessene Kosten für den nächsten Versuch. Waren sie höher als geschätzt, begänne er sonst alle
/// paar Sekunden von vorn.
const REMEMBER: f64 = 120.0;

/// Was gerade gilt.
#[derive(Clone, Copy, Debug)]
pub struct Choice {
    pub(super) stage: usize,
    pub(super) scale: usize,
    between: usize,
    interval: f64,
    mean: Option<f64>,
}

impl Choice {
    pub fn scale(&self) -> f32 {
        SCALES[self.scale]
    }

    /// Abstand der echten Bilder (ms).
    pub fn interval(&self) -> f64 {
        self.interval
    }

    /// Geglättete GPU-Zeit der Szene (ms).
    pub fn mean(&self) -> Option<f64> {
        self.mean
    }

    /// Zwischenbilder je echtem Bild.
    pub fn between(&self) -> usize {
        self.between
    }

    pub(super) fn same(&self, other: &Choice) -> bool {
        (self.stage, self.scale, self.between) == (other.stage, other.scale, other.between)
    }
}

/// Weshalb der Takt keine Zwischenbilder vorsieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// Der Takt ist aus (`dyn_scale`).
    Free,
    /// Auf diesem Schirm stünden die Bilder verschieden lange.
    Screen,
    /// Eben verpassten zu viele ihren Bildwechsel, der nächste Versuch kommt von selbst.
    Locked,
    /// Die GPU hat keine Zeit dafür.
    Load,
}

pub(super) struct Middles {
    /// Takt des Schirms (ms).
    period: f64,
    /// So viele gibt es höchstens zwischen zwei echten Bildern, 0 = aus.
    pub most: usize,
    /// 40 → 120 auch da, wo sonst 60 echte liefen, s. [`Pace::force`].
    pub forced: bool,
    /// Meldet jemand die Bildwechsel des Schirms?
    pub known: bool,
    /// Ein Strich dauert an, der Interpolator ruht.
    pub idle: bool,
    /// Stufe und Auflösung der Szene, solange sie laufen.
    run: Option<(usize, usize)>,
    /// Statt dieser Auflösung, solange die GPU nebenher rechnet.
    side: Option<usize>,
    /// GPU-Zeit (ms) der letzten Scheibe und wann (s) sie kam.
    slice: (f64, f64),
    /// Zeitpunkt (s) der letzten Messung.
    now: f64,
    /// Gemessene Kosten (ms) je Runde, für ein und für zwei, und wann (s) zuletzt.
    paid: [Option<(f64, f64)>; 2],
    /// Wie im Regler: seit wann (s) es zu eng ist, eine Auflösung mehr passte, Zwischenbilder passten.
    slow: Option<f64>,
    roomy: Option<f64>,
    ready: Option<f64>,
    /// Wie im Regler, für Auflösung und Einstieg.
    raised: [f64; 2],
    patience: [f64; 2],
    /// Seit wann (s) sie laufen, Rückfälle in Folge, und bis wann (s) sie danach gesperrt sind.
    entered: f64,
    falls: u32,
    locked: f64,
}

impl Middles {
    pub fn new(period: f64) -> Middles {
        Middles {
            period,
            most: 0,
            forced: false,
            known: false,
            idle: false,
            run: None,
            side: None,
            slice: (0.0, f64::MIN),
            now: 0.0,
            paid: [None; 2],
            slow: None,
            roomy: None,
            ready: None,
            raised: [f64::MIN; 2],
            patience: [1.0; 2],
            entered: f64::MIN,
            falls: 0,
            locked: f64::MIN,
        }
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    pub fn choice(&self, g: &Governor) -> Choice {
        let stage = if self.running() { self.stage(g) } else { g.stage };
        let scale = match self.run {
            // In Ruhe zählt nur die Schärfe.
            Some((_, k)) if g.rest.is_none() => {
                let k = self.side.unwrap_or(k);
                if stage == g.stage { k.min(g.scale) } else { k }
            }
            _ => g.scale,
        };
        Choice {
            stage,
            scale,
            between: if self.running() { self.fits(g, stage) } else { 0 },
            interval: g.stages[stage],
            mean: g.mean.map(|m| g.predict(m, scale)),
        }
    }

    /// Stufe, auf der sie laufen oder laufen sollten: die des Reglers, außer jemand erzwingt die langsame.
    fn stage(&self, g: &Governor) -> usize {
        let forced = self.forced && !self.idle && g.rest.is_none();
        if forced && self.fits(g, 1) > 0 { 1 } else { g.stage }
    }

    /// So viele passen auf einer Stufe dazwischen: Alle Bilder müssen gleich viele ganze Takte stehen. Ohne die Uhr des
    /// Schirms genau einen, denn dann hält nur seine Schlange den Abstand.
    fn fits(&self, g: &Governor, stage: usize) -> usize {
        let ticks = (g.stages[stage] / self.period).round() as usize;
        let most = if g.stages[stage] <= LONGEST_MS { self.most } else { 0 };
        let even = |n: &usize| ticks.is_multiple_of(n + 1) && (self.known || ticks == n + 1);
        (1..=most).rev().find(even).unwrap_or(0)
    }

    /// Weshalb keine laufen, obwohl der Interpolator könnte.
    pub fn lack(&self, g: &Governor) -> Lack {
        if self.fits(g, self.stage(g)) == 0 {
            Lack::Screen
        } else if self.now < self.locked {
            Lack::Locked
        } else {
            Lack::Load
        }
    }

    /// GPU-Zeit (ms), die `n` Zwischenbilder je Runde kosten. Laufen sie, zählt die Messung, vorher auch die Schätzung.
    pub fn price(&self, n: usize) -> f64 {
        let k = n.clamp(1, 2) - 1;
        match self.paid[k].filter(|(_, at)| self.now - at < REMEMBER) {
            Some((ms, _)) if self.running() => ms,
            Some((ms, _)) => ms.max(BETWEEN_MS[k]),
            None => BETWEEN_MS[k],
        }
    }

    /// Rechnet die GPU gerade oder eben noch an einer Scheibe? Deren Zeit steckt dann in den Stempeln daneben.
    pub fn shares(&self) -> bool {
        self.now - self.slice.1 < BESIDE
    }

    /// Gemessene GPU-Zeit (ms) von `n` Zwischenbildern einer Runde. Geglättet wird von der Schätzung aus, und keine
    /// Runde zählt mehr als doppelt so viel wie die bisherigen: Beendete eine einzelne teure den Betrieb, mäße danach
    /// niemand mehr nach, und ihr Wert sperrte den Einstieg `REMEMBER` lang.
    pub fn paid(&mut self, n: usize, ms: f64) {
        let known = self.paid[n - 1].filter(|(_, at)| self.now - at < REMEMBER);
        let before = known.map_or(BETWEEN_MS[n - 1], |(ms, _)| ms);
        self.paid[n - 1] = Some((before + (ms.min(2.0 * before) - before) * COST, self.now));
    }

    /// Gemessene Kosten (ms) je Runde, solange sie laufen.
    pub fn cost(&self, g: &Governor) -> Option<f64> {
        let n = self.choice(g).between;
        (n > 0).then(|| self.paid[n - 1]).flatten().map(|p| p.0)
    }

    /// Was der Szene auf einer Stufe neben den Zwischenbildern bleibt (ms), wenn `spare` frei sein soll und die GPU
    /// `beside` nebenher rechnet. `None`: Dort passen keine.
    fn room(&self, g: &Governor, stage: usize, spare: f64, beside: f64) -> Option<f64> {
        let n = self.fits(g, stage);
        (n > 0).then(|| g.stages[stage] - spare - beside - self.price(n))
    }

    /// Größte Auflösung, bei der sie auf dieser Stufe passen, nie mehr als ohne sie. Die kleinste darf knapp sein.
    fn best(&self, g: &Governor, stage: usize, mean: f64) -> Option<usize> {
        let most = if stage == g.stage { g.scale } else { SCALES.len() - 1 };
        let room = |spare| self.room(g, stage, spare, g.background);
        let (calm, tight) = (room(SPARE_MS)?, room(TIGHT_MS)?);
        let sharp = (g.least..=most).rev().find(|&k| g.predict(mean, k) <= calm);
        sharp.or((g.predict(mean, g.least) <= tight).then_some(g.least))
    }

    /// Passen sie mit der kleinsten Auflösung und so viel Luft (ms)? Kam eben noch eine Scheibe des nächsten
    /// Weltstands, dann auch neben der nächsten: Sonst wechselte die Bildrate zweimal je Stand.
    fn enters(&self, g: &Governor, mean: f64, spare: f64) -> bool {
        let least = g.predict(mean, g.least);
        let fits = |stage, spare, beside| self.room(g, stage, spare, beside).is_some_and(|room| least <= room);
        let stage = self.stage(g);
        let beside = self.slice.0;
        // So weicht der Regler ihr aus (`Governor::background`).
        let aside = if stage == 0 && least <= g.stages[0] - SPARE_MS - beside { 0 } else { 1 };
        fits(stage, SPARE_MS + spare, 0.0) && (self.now - self.slice.1 > QUIET || fits(aside, TIGHT_MS + spare, beside))
    }

    /// Nach jeder Messung und jeder anderen Wahl des Reglers. `now` wie in `Governor::measured`.
    pub fn follow(&mut self, g: &Governor, now: f64) {
        self.now = now;
        let since = |mark: &mut Option<f64>, holds: bool| {
            *mark = holds.then(|| mark.unwrap_or(now));
            mark.map_or(0.0, |t| now - t)
        };
        let Some(mean) = g.mean.filter(|_| self.most > 0 && g.rest.is_none() && !(self.forced && self.idle)) else {
            (self.slow, self.roomy, self.ready) = (None, None, None);
            return;
        };
        let stage = self.stage(g);
        let Some((at, scale)) = self.run else {
            // Eine Scheibe hält die Zeit nur an: Im Zeitraffer kommt sie öfter, als die Wartezeit lang ist.
            if g.background > 0.0 {
                return;
            }
            let spare = if self.falls > 0 { RETURN_MS } else { ENTER_MS };
            let enters = now >= self.locked && self.enters(g, mean, spare);
            let ready = since(&mut self.ready, enters);
            // Beim ersten Mal so bald, wie die Auflösung sinken könnte.
            let new = self.entered == f64::MIN;
            if enters
                && ready >= if new { DOWN_AFTER } else { FASTER_AFTER * self.patience[1] }
                && let Some(scale) = self.best(g, stage, mean)
            {
                (self.raised[1], self.entered) = (now, now);
                self.set(stage, scale);
            }
            return;
        };
        if at != stage && g.background == 0.0 {
            // Der Regler hat die Stufe gewechselt: Dort gilt eine andere Rechnung.
            match self.best(g, stage, mean) {
                Some(scale) => self.set(stage, scale),
                None => self.stop(),
            }
            return;
        }
        let tight = self.tight(g, mean);
        let tight = since(&mut self.slow, tight);
        if tight > 0.0 {
            self.roomy = None;
            if tight >= DOWN_AFTER {
                self.lower(g, mean);
            }
            return;
        }
        if g.background > 0.0 {
            return;
        }
        let most = if stage == g.stage { g.scale } else { SCALES.len() - 1 };
        let room = self.room(g, stage, SPARE_MS, 0.0).unwrap_or(0.0);
        let sharper = scale < most && g.predict(mean, scale + 1) <= room;
        if since(&mut self.roomy, sharper) >= UP_AFTER * self.patience[0] && sharper {
            self.raised[0] = now;
            self.set(stage, scale + 1);
        }
    }

    /// Ist die Szene zu teuer für die Zwischenbilder, die laufen?
    pub fn dear(&self, g: &Governor) -> bool {
        self.running() && g.mean.is_some_and(|mean| self.tight(g, mean))
    }

    /// Ist die Szene zu teuer?
    fn tight(&self, g: &Governor, mean: f64) -> bool {
        let Choice { stage, scale, .. } = self.choice(g);
        self.room(g, stage, TIGHT_MS, g.background).is_none_or(|room| g.predict(mean, scale) > room)
    }

    /// Weniger Auflösung oder, wenn auch die kleinste nicht reicht, keine Zwischenbilder mehr.
    fn lower(&mut self, g: &Governor, mean: f64) {
        let Some((at, _)) = self.run else { return };
        let to = self.best(g, self.stage(g), mean);
        if g.background > 0.0 && to.is_some() {
            (self.side, self.slow) = (to, None);
            return;
        }
        let kind = to.is_none() as usize;
        let patience = &mut self.patience[kind];
        let hasty = self.now - self.raised[kind] < 8.0;
        *patience = if hasty { (*patience * 2.0).min(8.0) } else { (*patience * 0.5).max(1.0) };
        match to {
            Some(scale) => self.set(at, scale),
            None => self.stop(),
        }
    }

    fn set(&mut self, stage: usize, scale: usize) {
        self.run = Some((stage, scale));
        (self.slow, self.roomy, self.ready) = (None, None, None);
    }

    fn stop(&mut self) {
        (self.run, self.side) = (None, None);
        (self.slow, self.roomy, self.ready) = (None, None, None);
    }

    /// Nach `Governor::background`. Eine Scheibe macht sofort Platz: erst über die Auflösung, sonst gibt es nur noch
    /// echte Bilder, bis `QUIET` lang keine mehr kam.
    pub fn sliced(&mut self, g: &Governor, before: f64) {
        if g.background > 0.0 {
            self.slice = (g.background, self.now);
        }
        if (g.background > 0.0) == (before > 0.0) {
            return;
        }
        (self.side, self.slow, self.roomy) = (None, None, None);
        let (Some((_, scale)), Some(mean)) = (self.run, g.mean) else { return };
        if g.background > 0.0 {
            match self.best(g, self.stage(g), mean) {
                Some(k) => self.side = Some(k.min(scale)),
                None => self.stop(),
            }
        }
    }

    /// Zu viele verpasste Bildwechsel. Ist die Szene zu teuer geworden, wird sofort sie billiger, sonst (`true`) gibt es
    /// eine Weile nur noch echte Bilder.
    pub fn fall(&mut self, g: &Governor) -> bool {
        if let Some(mean) = g.mean.filter(|m| self.tight(g, *m)) {
            self.lower(g, mean);
            return false;
        }
        self.falls = if self.now - self.entered < LASTING { (self.falls + 1).min(LOCKS) } else { 1 };
        self.locked = self.now + LOCK * (1 << (self.falls - 1)) as f64;
        self.stop();
        true
    }
}
