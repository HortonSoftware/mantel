//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Edge, Island};
use smooth_core::layout::{fit_apps, grow, row, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let mut order = st.cfg.bar.order.clone();
    // What modules show comes last, but for the button in the corner.
    let end = order.len() - (order.last() == Some(&Island::ShowDesktop)) as usize;
    order.insert(end, Island::Modules);
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let mut items: Vec<_> = order.iter().map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| !matches!(i.kind, Island::Tray | Island::Modules) || i.w > 0.0);
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, room) = (10.0 + bar::SLOT, ctx.w - MARGIN * 2.0 - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // At the end of the row, the button for the desktop goes to the corner, where Windows has its own. The rest stays in the middle.
    let corner = items.pop_if(|i| i.kind == Island::ShowDesktop).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w });
    let mut placed = row(&items, ctx.w, GAP);
    let corner = corner.filter(|c| {
        let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
        if !room {
            items.push(Item { kind: c.kind, w: c.w });
            placed = row(&items, ctx.w, GAP);
        }
        room
    });
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
    }
    // Like everything next to a panel, it leaves when there is no room for both.
    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::PILL_H,
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    placed.into_iter().map(place).collect()
}

/// Keep the whole row clear.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::PILL_H + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// Where notification cards may go on a screen: beside the bar, and out of the way of what is `open`. The stack
/// keeps `MARGIN` from the edges of it and stands at the right.
pub fn cards(edge: Edge, ctx: Ctx, open: &[Rect]) -> Rect {
    let strip = MARGIN + bar::PILL_H;
    let all = rect(0.0, if edge == Edge::Top { strip } else { 0.0 }, ctx.w, ctx.h - strip);
    let wide = crate::views::cards::W + 2.0 * MARGIN;
    let in_the_way = |right: f32| open.iter().filter(move |o| o.x < right && o.right() > right - wide);
    // In the corner, or to the left of what is there.
    let right = std::iter::once(ctx.w).chain(open.iter().map(|o| o.x)).filter(|r| *r >= wide && in_the_way(*r).next().is_none()).fold(0.0, f32::max);
    if right > 0.0 {
        return rect(0.0, all.y, right, all.h);
    }
    // On a narrow screen between that and the other edge, if a card fits there.
    let (top, bottom) = match edge {
        Edge::Bottom => (all.y, in_the_way(ctx.w).map(|o| o.y).fold(all.bottom(), f32::min)),
        Edge::Top => (in_the_way(ctx.w).map(|o| o.bottom()).fold(all.y, f32::max), all.bottom()),
    };
    if bottom - top >= 120.0 {
        rect(0.0, top, ctx.w, bottom - top)
    } else {
        all
    }
}

/// Those of `guests` that are on this screen and at the end of it where the cards come out.
pub fn at_the_corner(edge: Edge, ctx: Ctx, guests: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let on = |g: &Rect| g.x < ctx.w && g.right() > 0.0 && g.y < ctx.h && g.bottom() > 0.0;
    let near = |g: &Rect| if edge == Edge::Bottom { g.bottom() > ctx.h / 2.0 } else { g.y < ctx.h / 2.0 };
    guests.filter(|g| on(g) && near(g)).collect()
}
/// Where the first card stands when nothing is in the way, as a line at the edge it is next to.
pub fn card_corner(edge: Edge, ctx: Ctx) -> Rect {
    let all = cards(edge, ctx, &[]);
    let w = crate::views::cards::W;
    rect(all.right() - MARGIN - w, if edge == Edge::Bottom { all.bottom() - MARGIN } else { all.y + MARGIN }, w, 0.0)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn modules_take_space_only_while_they_show_something() {
        use smooth_core::ext::{read, News};
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let before = islands(&st, &sh, &mut ctx, None);
        assert!(before.iter().all(|i| i.0 != Island::Modules));
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        assert_eq!(islands(&st, &sh, &mut ctx, None), before);
        let one = serde_json::json!({ "item": "island", "label": "Demo", "parts": [{ "part": "text", "text": "A text that is as wide as it may be here" }] });
        let all: serde_json::Map<_, _> = (0..40).map(|i| (i.to_string(), one.clone())).collect();
        st.ext.hear(News::Items("demo".into(), read(&serde_json::Value::Object(all))));
        let row = islands(&st, &sh, &mut ctx, None);
        let r = row.iter().find(|i| i.0 == Island::Modules).unwrap().1;
        assert!(r.w > 100.0 && r.w <= ctx.w * 0.3 + 6.0 && r.right() <= ctx.w);
        st.ext.hear(News::Gone);
        assert_eq!(islands(&st, &sh, &mut ctx, None), before);
    }

    #[test]
    fn one_module_cannot_take_the_bar_from_the_others() {
        use smooth_core::ext::{read, News};
        let sh = shared();
        let text = |i| serde_json::json!({ "part": "text", "text": format!("{i} is a text that is as wide as it may be here") });
        let small = serde_json::json!({ "item": "island", "label": "Small", "parts": [{ "part": "dot", "label": "Fine", "role": "good" }] });
        for w in [2560.0, 1920.0, 1366.0, 1080.0] {
            for n in [1, 3, 5, 12] {
                for kind in ["island", "activity"] {
                    let (mut ctx, mut st) = screen(w, 1080.0);
                    let before = islands(&st, &sh, &mut ctx, None);
                    let item = serde_json::json!({ "item": kind, "label": "Much", "parts": (0..n).map(text).collect::<Vec<_>>() });
                    st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
                    st.ext.hear(News::Items("demo".into(), read(&serde_json::json!({ "a": item, "b": small }))));
                    let row = islands(&st, &sh, &mut ctx, None);
                    for (i, r) in &row {
                        assert!(r.x >= 0.0 && r.right() <= w, "{i:?} {r:?} on {w} with {n} in the {kind}");
                    }
                    let of = |k| row.iter().find(|i| i.0 == k).map(|i| i.1);
                    assert!([Island::Status, Island::Pill, Island::Apps].iter().all(|k| of(*k).is_some()));
                    assert!(of(Island::Modules).is_none_or(|r| r.w <= w * 0.3), "{n} on {w}");
                    if w >= 1920.0 {
                        assert!(of(Island::Modules).is_some() && before.iter().all(|i| of(i.0).is_some()), "all of the bar's own stay, with {n} in the {kind} on {w}");
                    }
                }
            }
        }
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn cards_keep_out_of_the_way() {
        let wide = crate::views::cards::W + 2.0 * MARGIN;
        let at = |w: f32, h: f32, edge, open: &[Rect]| cards(edge, Ctx { apps: 0, monitor: 0, w, h }, open);
        // Beside the bar, on either edge.
        assert_eq!(at(1920.0, 1080.0, Edge::Bottom, &[]), rect(0.0, 0.0, 1920.0, 1026.0));
        assert_eq!(at(1920.0, 1080.0, Edge::Top, &[]), rect(0.0, 54.0, 1920.0, 1026.0));
        // A panel in the middle is not in the way, one in the corner is.
        assert_eq!(at(1920.0, 1080.0, Edge::Bottom, &[rect(700.0, 300.0, 456.0, 726.0)]).right(), 1920.0);
        let corner = rect(1528.0, 300.0, 384.0, 720.0);
        assert_eq!(at(1920.0, 1080.0, Edge::Bottom, &[corner]).right(), 1528.0);
        // Two next to each other.
        let two = at(2560.0, 1080.0, Edge::Bottom, &[rect(2160.0, 300.0, 384.0, 720.0), rect(1800.0, 300.0, 300.0, 720.0)]);
        assert_eq!(two.right(), 1800.0);
        // No room beside it: above, or below on the other edge.
        let panel = rect(100.0, 400.0, 600.0, 300.0);
        assert_eq!(at(800.0, 800.0, Edge::Bottom, &[panel]), rect(0.0, 0.0, 800.0, 400.0));
        assert_eq!(at(800.0, 1000.0, Edge::Top, &[panel]), rect(0.0, 700.0, 800.0, 300.0));
        // No room at all: in the corner after all.
        assert_eq!(at(800.0, 800.0, Edge::Bottom, &[rect(20.0, 20.0, 760.0, 700.0)]).right(), 800.0);
        for w in [540.0, 1366.0, 1920.0] {
            assert!(at(w, 768.0, Edge::Bottom, &[rect(w / 2.0 - 250.0, 60.0, 500.0, 640.0)]).right() >= wide);
        }
    }
    #[test]
    fn cards_make_room_for_those_of_others() {
        let ctx = Ctx { apps: 0, monitor: 0, w: 1920.0, h: 1080.0 };
        let at = |edge, g: &[Rect]| cards(edge, ctx, &at_the_corner(edge, ctx, g.iter().copied())).right();
        let card = rect(1560.0, 922.0, 340.0, 90.0);
        assert_eq!(at(Edge::Bottom, &[card]), 1560.0);
        // The banner of Windows as well, and both.
        assert_eq!(at(Edge::Bottom, &[card, rect(1524.0, 880.0, 396.0, 152.0)]), 1524.0);
        // At the other end of the screen, on the left, or on another screen.
        assert_eq!(at(Edge::Top, &[card]), 1920.0);
        for g in [rect(1560.0, 20.0, 340.0, 90.0), rect(20.0, 922.0, 340.0, 90.0), rect(3500.0, 922.0, 340.0, 90.0), rect(-360.0, 922.0, 340.0, 90.0)] {
            assert_eq!(at(Edge::Bottom, &[g]), 1920.0, "{g:?}");
        }
        assert_eq!(card_corner(Edge::Bottom, ctx), rect(1540.0, 1018.0, 372.0, 0.0));
        assert_eq!(card_corner(Edge::Top, ctx), rect(1540.0, 62.0, 372.0, 0.0));
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
