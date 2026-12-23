//! Gezeichnete Icons im 24×24-Raster, Linien aus `game/scripts/UiIcon.gd`.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use sim::Tool;

#[derive(Clone, Copy)]
pub enum Icon {
    Tool(Tool),
    Play,
    Pause,
}

pub fn draw(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.size().min_elem() / 24.0;
    let at = |p: Pos2| rect.center() + (p - pos2(12.0, 12.0)) * s;
    let thick = |points: &[Pos2], width: f32| {
        painter.add(Shape::line(points.iter().map(|p| at(*p)).collect(), Stroke::new(width * s, color)));
    };
    let line = |points: &[Pos2]| thick(points, 2.0);
    let arrow = |from: Pos2, to: Pos2, head: f32| {
        let d = (to - from).normalized();
        let n = d.rot90();
        line(&[from, to]);
        line(&[to - d * head * 1.1 + n * head, to, to - d * head * 1.1 - n * head]);
    };
    let arc = |center: Pos2, from: f32, to: f32| {
        let turn = |k: i32| from + (to - from) * k as f32 / 16.0;
        line(&(0..=16).map(|k| center + Vec2::angled(turn(k)) * 7.0).collect::<Vec<_>>());
    };
    match icon {
        // Hügel mit Pfeil nach oben.
        Icon::Tool(Tool::Raise) => {
            line(&[pos2(2.0, 21.0), pos2(22.0, 21.0)]);
            arc(pos2(12.0, 21.0), PI, TAU);
            arrow(pos2(12.0, 11.0), pos2(12.0, 2.0), 4.0);
        }
        // Mulde mit Pfeil nach unten.
        Icon::Tool(Tool::Lower) => {
            line(&[pos2(2.0, 12.0), pos2(5.0, 12.0)]);
            arc(pos2(12.0, 12.0), 0.0, PI);
            line(&[pos2(19.0, 12.0), pos2(22.0, 12.0)]);
            arrow(pos2(12.0, 2.0), pos2(12.0, 14.0), 4.0);
        }
        // Welle oben, Pfeil, glatte Linie unten.
        Icon::Tool(Tool::Smooth) => {
            let wave = |k: i32| pos2(2.0 + k as f32, 6.0 - 2.6 * (k as f32 / 20.0 * TAU * 2.0).sin());
            line(&(0..=20).map(wave).collect::<Vec<_>>());
            arrow(pos2(12.0, 10.5), pos2(12.0, 17.0), 3.0);
            line(&[pos2(2.0, 20.5), pos2(22.0, 20.5)]);
        }
        // Pfeil auf eine Ebene.
        Icon::Tool(Tool::Flatten) => {
            arrow(pos2(12.0, 2.0), pos2(12.0, 14.0), 4.0);
            thick(&[pos2(3.0, 17.0), pos2(21.0, 17.0)], 2.6);
            line(&[pos2(6.0, 21.5), pos2(18.0, 21.5)]);
        }
        // Gezackter Grat über dem Boden.
        Icon::Tool(Tool::Roughen) => {
            let ridge = [(2, 18), (5, 11), (8, 15), (11, 5), (14, 13), (17, 8), (20, 14), (22, 11)];
            line(&ridge.map(|(x, y)| pos2(x as f32, y as f32)));
            line(&[pos2(2.0, 21.5), pos2(22.0, 21.5)]);
        }
        // Stiel bis zur Kopfmitte, Kopf als Bogen quer dazu mit hängenden Spitzen.
        Icon::Tool(Tool::Pickaxe) => {
            thick(&[pos2(4.0, 21.5), pos2(14.5, 5.5)], 2.3);
            let (a, bend, b) = (pos2(6.8, 3.5), pos2(15.9, 3.4), pos2(19.4, 11.7));
            let head = |k: i32| {
                let t = k as f32 / 12.0;
                a.lerp(bend, t).lerp(bend.lerp(b, t), t)
            };
            thick(&(0..=12).map(head).collect::<Vec<_>>(), 2.6);
        }
        Icon::Pause => {
            for x in [8.0, 16.0] {
                let bar = Rect::from_center_size(at(pos2(x, 12.0)), vec2(3.4, 14.0) * s);
                painter.rect_filled(bar, s, color);
            }
        }
        Icon::Play => {
            let corners = [pos2(7.0, 4.5), pos2(19.5, 12.0), pos2(7.0, 19.5)].map(at);
            painter.add(Shape::convex_polygon(corners.to_vec(), color, Stroke::NONE));
        }
    }
}
