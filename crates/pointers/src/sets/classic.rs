//! The arrow that everybody knows, with a tail and sharp corners.
use super::kit::*;
use crate::form::{rounded, Form};
use crate::shapes::{Shape, Sketch, Stand};

fn arrow() -> Form {
    let r = 0.25;
    rounded(&[(0.0, 0.0, 0.1), (11.6, 11.6, r), (6.7, 11.9, r), (9.5, 18.1, r), (6.6, 19.4, r), (3.9, 13.2, r), (0.0, 16.6, r)])
}

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let stand = Stand::new(k, 1.0);
    let kit = Kit { stand, wide: 1.9, soft: 0.25, head: (4.8, 4.6), open: false, reach: 10.6 };
    match shape {
        Shape::Arrow => kit.with(arrow(), vec![]),
        Shape::Help => kit.with(arrow(), vec![question([19.6, 8.4], 2.2)]),
        Shape::Starting => {
            let (track, lit) = clock([18.8, 19.6], 5.2, 0.3);
            moving(kit.with(arrow(), vec![track]), lit)
        }
        Shape::Wait => {
            let (track, lit) = clock([0.0, 0.0], 9.0, 0.3);
            moving(stand.centred(vec![track]), lit)
        }
        Shape::Person => kit.with(arrow(), person([19.4, 13.8], 0.95, 0.3)),
        Shape::Pin => kit.with(arrow(), vec![pin([19.4, 13.8], 0.95)]),
        Shape::Cross => Kit { wide: 1.2, ..kit }.cross(0.0, 10.4),
        Shape::Text => Kit { wide: 1.2, ..kit }.text(8.6, 2.9),
        Shape::No => kit.no(8.4, 2.4),
        Shape::Hand => kit.hand(4, 3.7, 1.4, true),
        Shape::Pen => kit.pen(2.5, 22.0),
        other => kit.plain(other),
    }
}
