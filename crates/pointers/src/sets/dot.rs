//! A dot instead of an arrow. It points with its middle.
use super::kit::*;
use crate::draw::Part;
use crate::form::Form;
use crate::shapes::{Shape, Sketch, Stand};

pub fn sketch(shape: Shape, k: f32) -> Sketch {
    let stand = Stand::new(k, 1.1);
    let kit = Kit { stand, wide: 1.8, soft: 1.0, head: (3.6, 3.6), open: true, reach: 9.6 };
    let dot = |r: f32| Part::new(Form::Disc([0.0, 0.0], r));
    let beside = |more: Vec<Part>| stand.centred(std::iter::once(dot(4.0)).chain(more).collect());
    match shape {
        Shape::Arrow => stand.centred(vec![dot(4.4)]),
        // It opens up around what can be pressed.
        Shape::Hand => stand.centred(vec![Part::new(Form::Arc([0.0, 0.0], 7.0, 1.2, 0.0, 1.0)), dot(2.3)]),
        Shape::Help => beside(vec![question([9.6, 1.6], 1.8)]),
        Shape::Starting => {
            let (track, lit) = orbit(9.2, 0.9, 1.8);
            moving(stand.centred(vec![track, dot(4.0)]), lit)
        }
        Shape::Wait => {
            let (track, lit) = orbit(8.4, 1.3, 2.2);
            moving(stand.centred(vec![track]), lit)
        }
        Shape::Person => beside(person([9.4, 5.0], 0.72, 1.0)),
        Shape::Pin => beside(vec![pin([9.4, 4.4], 0.8)]),
        Shape::Cross => kit.cross(3.2, 9.4),
        Shape::Text => Kit { wide: 2.4, ..kit }.text(8.4, 0.0),
        Shape::No => kit.no(7.4, 2.2),
        Shape::Pen => kit.pen(2.2, 20.0),
        other => kit.plain(other),
    }
}
