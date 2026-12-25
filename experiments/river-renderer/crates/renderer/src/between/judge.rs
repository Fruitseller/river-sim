//! Zwischenbild ja oder nein: eine reine Funktion über zwei aufeinanderfolgende echte Bilder.
//!
//! Zwei Sorten Gründe sprechen dagegen. Ein **Ereignis** liegt zwischen den beiden Bildern (Schnitt, andere
//! Welt, Tausch): Das neue ist das erste nach der Unterbrechung ([`Verdict::Begin`]), und schon das nächste Paar
//! bekommt wieder Zwischenbilder. Ein **Zustand** dauert an (Strich, Ruhe, kein Platz im Takt): Solange rechnet kein
//! Interpolator.

use glam::Mat4;

use crate::Camera;
use crate::pace::LONGEST_MS;

/// So weit darf der Abstand vom vorgesehenen abweichen, als Anteil der Zeit, die ein gezeigtes Bild steht. Die
/// Zwischenbilder teilen ihn in gleiche Stücke: Rutschte er um einen ganzen Bildwechsel, liefe die Bewegung erst zu
/// langsam, dann zu schnell.
const EVEN: f32 = 0.8;
/// Mehr Drehung (rad) von Bild zu Bild ist ein Schnitt: ein Viertel des Bilds. Oder mehr Weg, als Anteil des
/// Abstands zu dem, was scharf ist.
const TURN: f32 = 0.24;
const MOVE: f32 = 0.25;

/// Was ein echtes Bild zeigt, soweit es die Entscheidung angeht.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub camera: Camera,
    /// Abstand der Kamera zu dem, worauf sie blickt (Welteinheiten).
    pub reach: f32,
    pub size: [u32; 2],
    /// Welt und Weltstand (`sim::Stamp`). Eine geladene ist eine andere Welt.
    pub world: u32,
    pub state: u64,
    pub running: bool,
    pub speed: usize,
    pub jumping: bool,
    /// Der Pinsel formt.
    pub stroking: bool,
    /// Zählt, wie oft Striche den Boden im Bild geändert haben. Ihr letztes Paket kommt erst nach dem Loslassen, und
    /// ein Klick kann zwischen zwei Bilder passen.
    pub strikes: u64,
    /// Pause, Kamera steht, nichts holt mehr auf.
    pub still: bool,
    /// Der Renderer schloss es an das vorige an (`Moved::follows`).
    pub follows: bool,
    /// Abstand zum vorigen Bild (s).
    pub gap: f32,
}

/// Was der Takt für eine Runde vorsieht: ein echtes Bild und die Zwischenbilder davor, alle gleich lang zu sehen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Zwischenbilder, 1 oder 2.
    pub pictures: u32,
    /// Abstand zum vorigen echten Bild (s), wie der Takt ihn vorsieht (`pace::Round::interval`).
    pub interval: f32,
}

/// Womit gerechnet werden könnte.
#[derive(Clone, Copy, Debug)]
pub struct Means {
    /// Steht der Interpolator für diese Bildgröße? `None` = es wird nie einen geben.
    pub built: Option<bool>,
    /// `None`: Der Takt hat keinen Platz für Zwischenbilder.
    pub plan: Option<Plan>,
    /// Auch zwischen zwei Weltständen (`between=2`).
    pub across_swaps: bool,
}

/// Weshalb es kein Zwischenbild gibt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// Es gibt noch keine Welt zu sehen.
    Loading,
    Unsupported,
    Building,
    /// Kein Platz im Takt, s. [`Means::plan`].
    Room,
    Still,
    Stroke,
    /// Zu lang oder unregelmäßig.
    Gap,
    /// Es ist das erste, oder das vorige gilt nicht mehr (`Flow::interrupt`).
    Start,
    World,
    Size,
    /// Pause oder Tempo umgeschaltet, Zeitsprung begonnen oder beendet.
    Clock,
    Cut,
    /// Der Renderer begann ohne Verlauf (Schalter, Shader, Licht).
    History,
    Swap,
}

impl Why {
    pub fn name(self) -> &'static str {
        match self {
            Why::Loading => "Laden",
            Why::Unsupported => "kann das System nicht",
            Why::Building => "Interpolator im Bau",
            Why::Room => "kein Platz im Takt",
            Why::Still => "Ruhe",
            Why::Stroke => "Strich",
            Why::Gap => "Abstand",
            Why::Start => "Anfang",
            Why::World => "andere Welt",
            Why::Size => "Bildgröße",
            Why::Clock => "Pause oder Tempo",
            Why::Cut => "Schnitt",
            Why::History => "ohne Verlauf",
            Why::Swap => "Weltstand",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nur das echte Bild, und zwar gleich. Der Interpolator rechnet nicht.
    Real(Why),
    /// Nur das echte Bild, das nächste schließt wieder an. Es erscheint an seinem Platz am Ende der Runde,
    /// damit die Runden davor und danach im Takt bleiben.
    Begin(Why),
    /// Erst die Zwischenbilder, am Ende der Runde das echte.
    Between,
}

impl Verdict {
    /// Steht auf den Plätzen von `n` Zwischenbildern das vorige echte Bild noch einmal? Es hält dem neuen in der Schlange
    /// der Fläche seinen Platz frei. Bei einem einzelnen ist das nicht nötig, und zeigen muss es dieselbe Welt in
    /// derselben Größe.
    pub fn repeats(self, n: usize) -> bool {
        n > 1 && matches!(self, Verdict::Begin(why) if !matches!(why, Why::Start | Why::World | Why::Size))
    }
}

/// `now` ist `None`, solange statt einer Welt das Ladebild zu sehen ist.
pub fn judge(before: Option<&Moment>, now: Option<&Moment>, means: &Means) -> Verdict {
    let Some(now) = now else { return Verdict::Real(Why::Loading) };
    let lasting = match means {
        Means { built: None, .. } => Some(Why::Unsupported),
        Means { built: Some(false), .. } => Some(Why::Building),
        Means { plan: None, .. } => Some(Why::Room),
        _ if now.stroking => Some(Why::Stroke),
        _ if now.still => Some(Why::Still),
        Means { plan: Some(p), .. } if !p.keeps(now.gap) => Some(Why::Gap),
        _ => None,
    };
    if let Some(why) = lasting {
        return Verdict::Real(why);
    }
    let Some(before) = before else { return Verdict::Begin(Why::Start) };
    let clock = |m: &Moment| (m.running, m.speed, m.jumping);
    let event = if before.world != now.world {
        Some(Why::World)
    } else if before.size != now.size {
        Some(Why::Size)
    } else if clock(before) != clock(now) {
        Some(Why::Clock)
    } else if cut(before, now) {
        Some(Why::Cut)
    } else if !now.follows {
        Some(Why::History)
    } else if before.strikes != now.strikes {
        Some(Why::Stroke)
    } else if before.state != now.state && !means.across_swaps {
        Some(Why::Swap)
    } else {
        None
    };
    event.map_or(Verdict::Between, Verdict::Begin)
}

impl Plan {
    /// Liegt ein echtes Bild `gap` (s) nach dem vorigen da, wo der Takt es haben will?
    pub(crate) fn keeps(&self, gap: f32) -> bool {
        let shown = self.interval / (self.pictures + 1) as f32;
        self.interval <= (LONGEST_MS * 1e-3) as f32 && (gap - self.interval).abs() <= EVEN * shown
    }
}

fn cut(a: &Moment, b: &Moment) -> bool {
    let turned = a.camera.forward().angle_between(b.camera.forward());
    let moved = a.camera.position().distance(b.camera.position());
    turned > TURN || moved > MOVE * a.reach.min(b.reach)
}

/// Kamera des Zwischenbilds, das den Anteil `t` des Wegs von `a` nach `b` zeigt.
pub fn along(a: &Camera, b: &Camera, t: f32) -> Camera {
    let [(_, ra, pa), (_, rb, pb)] = [a, b].map(|c| c.world_from_camera.to_scale_rotation_translation());
    Camera { world_from_camera: Mat4::from_rotation_translation(ra.slerp(rb, t), pa.lerp(pb, t)), ..*b }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    const HZ60: f32 = 1.0 / 60.0;

    fn camera(yaw: f32, x: f32) -> Camera {
        let world_from_camera = Mat4::from_translation(Vec3::new(x, 5.0, 0.0)) * Mat4::from_rotation_y(yaw);
        Camera { world_from_camera, fov_y: 0.96, near: 0.05, far: 1000.0 }
    }

    fn moment() -> Moment {
        Moment {
            camera: camera(0.0, 0.0),
            reach: 20.0,
            size: [3456, 2104],
            world: 1,
            state: 7,
            running: true,
            speed: 1,
            jumping: false,
            stroking: false,
            strikes: 3,
            still: false,
            follows: true,
            gap: HZ60,
        }
    }

    const PLAN: Plan = Plan { pictures: 1, interval: HZ60 };
    const MEANS: Means = Means { built: Some(true), plan: Some(PLAN), across_swaps: false };

    fn verdict(change: impl Fn(&mut Moment)) -> Verdict {
        let mut now = moment();
        change(&mut now);
        judge(Some(&moment()), Some(&now), &MEANS)
    }

    #[test]
    fn a_steady_pair_gets_a_picture_between() {
        assert_eq!(verdict(|_| ()), Verdict::Between);
        // Schwenk, Fahrt und ein Bild, das 3 ms zu früh oder zu spät begann, sind Alltag.
        assert_eq!(verdict(|m| m.camera = camera(0.05, 0.4)), Verdict::Between);
        for off in [-0.003, 0.003] {
            assert_eq!(verdict(|m| m.gap += off), Verdict::Between);
        }
    }

    type Change = fn(&mut Moment);

    /// Alles, was zwischen zwei Bildern geschieht: dieses ohne, das nächste schließt wieder an.
    #[test]
    fn events_begin_anew() {
        let cases: [(Why, Change); 13] = [
            (Why::World, |m| m.world = 2),
            // Laden bringt mit der Welt auch alles andere mit.
            (Why::World, |m| (m.world, m.state, m.running, m.follows) = (2, 9, false, false)),
            (Why::Size, |m| m.size = [1728, 1052]),
            (Why::Clock, |m| m.running = false),
            (Why::Clock, |m| m.speed = 2),
            (Why::Clock, |m| m.jumping = true),
            (Why::Cut, |m| m.camera = camera(0.5, 0.0)),
            (Why::Cut, |m| m.camera = camera(-0.5, 0.0)),
            (Why::Cut, |m| m.camera = camera(0.0, 6.0)),
            (Why::Cut, |m| (m.camera, m.reach) = (camera(0.0, 2.0), 5.0)),
            (Why::History, |m| m.follows = false),
            // Losgelassen ist der Pinsel schon, erst jetzt springt der Boden.
            (Why::Stroke, |m| m.strikes = 4),
            (Why::Swap, |m| m.state = 8),
        ];
        for (why, change) in cases {
            assert_eq!(verdict(change), Verdict::Begin(why));
            // Vor einer anderen Welt oder Größe erscheint das vorige Bild nicht noch einmal.
            assert_eq!(Verdict::Begin(why).repeats(2), !matches!(why, Why::World | Why::Size), "{why:?}");
        }
    }

    /// Was andauert: Es wird gar nicht erst gerechnet, auch wenn zugleich etwas geschieht.
    #[test]
    fn states_show_real_pictures_only() {
        let cases: [(Why, Change); 6] = [
            (Why::Stroke, |m| m.stroking = true),
            (Why::Stroke, |m| (m.stroking, m.state) = (true, 8)),
            (Why::Still, |m| m.still = true),
            (Why::Gap, |m| m.gap = 0.05),
            (Why::Gap, |m| m.gap = 1.6 * HZ60),
            (Why::Gap, |m| m.gap = 0.4 * HZ60),
        ];
        for (why, change) in cases {
            assert_eq!(verdict(change), Verdict::Real(why));
        }
        let with = |means: Means| judge(Some(&moment()), Some(&moment()), &means);
        assert_eq!(with(Means { built: Some(false), ..MEANS }), Verdict::Real(Why::Building));
        assert_eq!(with(Means { built: None, ..MEANS }), Verdict::Real(Why::Unsupported));
        assert_eq!(with(Means { plan: None, ..MEANS }), Verdict::Real(Why::Room));
        // 30 Bilder/s sind auch dann zu wenig, wenn der Takt sie vorsieht.
        let slow = Moment { gap: 1.0 / 30.0, ..moment() };
        let means = Means { plan: Some(Plan { pictures: 1, interval: 1.0 / 30.0 }), ..MEANS };
        assert_eq!(judge(Some(&slow), Some(&slow), &means), Verdict::Real(Why::Gap));
    }

    /// Bei 40 echten Bildern/s wackelt der Abstand um dieselben 3 ms. Ein ausgelassener Bildwechsel (8,3 ms) zählt
    /// auch dort, obwohl er nur ein Drittel des Abstands ist.
    #[test]
    fn two_pictures_between_follow_the_same_beat() {
        let means = Means { plan: Some(Plan { pictures: 2, interval: 0.025 }), ..MEANS };
        let with = |gap| {
            let m = Moment { gap, ..moment() };
            judge(Some(&m), Some(&m), &means)
        };
        for gap in [0.022, 0.025, 0.028] {
            assert_eq!(with(gap), Verdict::Between, "{gap}");
        }
        for gap in [0.025 - 1.0 / 120.0, 0.025 + 1.0 / 120.0, 0.05] {
            assert_eq!(with(gap), Verdict::Real(Why::Gap), "{gap}");
        }
    }

    /// Am allerersten Bild fehlt das vorige. Nach einem Strich ist es das letzte des Strichs: Hat sich seitdem kein
    /// Boden geändert, geht es gleich weiter.
    #[test]
    fn only_the_first_picture_has_none_before_it() {
        let m = moment();
        assert_eq!(judge(Some(&m), None, &MEANS), Verdict::Real(Why::Loading));
        assert_eq!(judge(None, Some(&m), &MEANS), Verdict::Begin(Why::Start));
        let stroke = Moment { stroking: true, strikes: 5, ..m };
        assert_eq!(judge(Some(&stroke), Some(&Moment { strikes: 5, ..m }), &MEANS), Verdict::Between);
        assert_eq!(judge(Some(&stroke), Some(&Moment { strikes: 6, ..m }), &MEANS), Verdict::Begin(Why::Stroke));
    }

    /// Mit `between=2` läuft es über den Tausch hinweg, aber über nichts sonst.
    #[test]
    fn swaps_can_be_crossed_on_demand() {
        let means = Means { across_swaps: true, ..MEANS };
        let swapped = Moment { state: 8, ..moment() };
        assert_eq!(judge(Some(&moment()), Some(&swapped), &means), Verdict::Between);
        let other = Moment { world: 2, ..swapped };
        assert_eq!(judge(Some(&moment()), Some(&other), &means), Verdict::Begin(Why::World));
        let lost = Moment { follows: false, ..swapped };
        assert_eq!(judge(Some(&moment()), Some(&lost), &means), Verdict::Begin(Why::History));
    }

    #[test]
    fn the_camera_between_is_on_the_way() {
        for t in [1.0 / 3.0, 0.5, 2.0 / 3.0] {
            let c = along(&camera(0.0, 0.0), &camera(0.2, 4.0), t);
            assert!(c.position().distance(Vec3::new(4.0 * t, 5.0, 0.0)) < 1e-5);
            assert!(c.forward().angle_between(camera(0.2 * t, 0.0).forward()) < 1e-3);
        }
        let same = along(&camera(0.3, 1.0), &camera(0.3, 1.0), 0.5);
        assert!(same.world_from_camera.abs_diff_eq(camera(0.3, 1.0).world_from_camera, 1e-6));
    }
}
