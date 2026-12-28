//! Thin and quiet: a narrow arrow, and lines instead of filled heads.
use super::kit::*;
use crate::form::{rounded, Form};
use crate::shapes::{Shape, Sketch, Stand};

/// Half the angle of the tip, in turns. The left side stands upright.
const LEAN: f32 = 18.0 / 360.0;
fn arrow() -> Form {
    let (s, c) = (LEAN * std::f32::consts::TAU).sin_cos();
    let (x, y) = (17.6 * s, 17.6 * c);
    rounded(&[(0.0, 0.0, 0.2), (x, y, 0.6), (0.0, y - 4.6, 0.7), (-x, y, 0.6)]).turned(-LEAN)
}

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let stand = Stand::new(k, 0.85);
    let kit = Kit { stand, wide: 1.3, soft: 0.6, head: (3.9, 3.9), open: true, reach: 9.4 };
    match shape {
        Shape::Arrow => kit.with(arrow(), vec![]),
        Shape::Help => kit.with(arrow(), vec![question([16.8, 10.6], 1.5)]),
        Shape::Starting => {
            let (track, lit) = ring([16.6, 17.4], 4.2, 0.8, 0.3);
            moving(kit.with(arrow(), vec![track]), lit)
        }
        Shape::Wait => {
            let (track, lit) = ring([0.0, 0.0], 7.8, 0.95, 0.3);
            moving(stand.centred(vec![track]), lit)
        }
        Shape::Person => kit.with(arrow(), person([17.0, 13.4], 0.8, 0.8)),
        Shape::Pin => kit.with(arrow(), vec![pin([17.0, 13.4], 0.82)]),
        Shape::Cross => kit.cross(2.6, 9.4),
        Shape::Text => kit.text(7.8, 1.8),
        Shape::No => kit.no(7.4, 1.5),
        Shape::Hand => kit.hand(4, 3.1, 2.6, true),
        Shape::Pen => kit.pen(1.8, 20.0),
        other => kit.plain(other),
    }
}
