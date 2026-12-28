//! Thick, soft and friendly, with a glove for a hand.
use super::kit::*;
use crate::form::{rounded, Form};
use crate::shapes::{Shape, Sketch, Stand};

fn arrow() -> Form {
    rounded(&[(0.0, 0.0, 1.9), (17.4, 9.9, 3.1), (8.5, 11.4, 1.0), (4.0, 19.4, 3.1)])
}

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let stand = Stand::new(k, 1.45);
    let kit = Kit { stand, wide: 3.4, soft: 1.7, head: (6.2, 5.9), open: false, reach: 11.4 };
    match shape {
        Shape::Arrow => kit.with(arrow(), vec![]),
        Shape::Help => kit.with(arrow(), vec![question([19.4, 14.2], 2.9)]),
        Shape::Starting => {
            let (track, lit) = ring([18.8, 19.2], 4.7, 1.6, 0.25);
            moving(kit.with(arrow(), vec![track]), lit)
        }
        Shape::Wait => {
            let (track, lit) = ring([0.0, 0.0], 8.0, 2.0, 0.25);
            moving(stand.centred(vec![track]), lit)
        }
        Shape::Person => kit.with(arrow(), person([19.6, 15.2], 0.95, 2.0)),
        Shape::Pin => kit.with(arrow(), vec![pin([19.6, 15.4], 0.95)]),
        Shape::Cross => Kit { wide: 2.8, ..kit }.cross(4.8, 10.2),
        Shape::Text => Kit { wide: 2.6, ..kit }.text(8.0, 2.6),
        Shape::No => kit.no(8.0, 3.7),
        Shape::Hand => kit.hand(3, 5.2, 4.2, false),
        Shape::Pen => kit.pen(3.3, 22.0),
        other => kit.plain(other),
    }
}
