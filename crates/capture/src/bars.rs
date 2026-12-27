//! What lies on the frozen screens and is no picture: the bar to choose with, the tools, their options, the size, and the name of a
//! button under the pointer. Each is a view of the kit on a piece of glass of its own. Here is also where each one goes.
use crate::geom::*;
use crate::hide::Style;
use crate::mark::{COLORS, COLOR_NAMES};
use crate::session::*;
use mantel_kit::compose::painter::Shared;
use mantel_kit::compose::Align;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::{Button, Glyph, Height, Ink, Space, Tokens, Type, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    Start,
    Size,
    Tools,
    Options,
    Tip,
    /// What went wrong, for as long as nothing else was done.
    Trouble,
}
/// In the order they lie on each other.
pub const ALL: [Which; 6] = [Which::Size, Which::Start, Which::Options, Which::Tools, Which::Tip, Which::Trouble];

/// Words, so that there is one place to translate them.
const MODE_NAMES: [&str; 3] = ["Area", "Window", "Screen"];

const PAD: f32 = 7.0;
const APART: f32 = 13.0;
const SWATCH: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub area: Area,
    pub scale: f32,
}

/// What a bar has to say, which is all it depends on: while this is the same it need not be painted again.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Start(usize),
    Size(String),
    Tools { tool: Tool, undo: bool, redo: bool },
    Record(Hear),
    Places { undo: bool, redo: bool },
    Options { of: Tool, color: usize, level: usize, style: Style },
    Tip(String),
    Trouble(String),
}

/// A button side; larger text makes larger buttons.
fn side(t: &Tokens) -> f32 {
    t.height(Height::Control)
}
fn width(sh: &Shared, t: &Tokens, s: &str, ty: Type) -> f32 {
    let (size, weight) = t.font(ty);
    sh.measure(s, size, weight, None).0.ceil()
}

impl Said {
    /// What is to be shown now, if anything. `text` is for those that only say something.
    pub fn of(which: Which, s: &Session, text: Option<&str>) -> Option<Said> {
        match which {
            Which::Start => (!s.chosen() && !s.busy()).then(|| Said::Start(MODES.iter().position(|m| *m == s.mode).unwrap_or(0))),
            Which::Size if s.choosing_places() => None,
            Which::Size => {
                let a = s.lit()?;
                let still = s.live.is_none() && (s.busy() || !s.chosen() || matches!(s.tool, Tool::Cursor | Tool::Crop));
                still.then(|| Said::Size(format!("{} \u{d7} {}", a.w, a.h)))
            }
            // While something is drawn the tools stay: they do not move, and going and coming would be restless.
            Which::Tools if s.choosing_places() => (!s.busy()).then(|| Said::Places { undo: s.undoes(), redo: s.redoes() }),
            Which::Tools => (s.chosen() && (!s.busy() || s.live.is_some())).then(|| match s.record {
                Some(h) => Said::Record(h),
                None => Said::Tools { tool: s.tool, undo: s.undoes(), redo: s.redoes() },
            }),
            Which::Options if s.record.is_some() || s.choosing_places() => None,
            Which::Options => {
                Said::of(Which::Tools, s, None)?;
                let (c, level, style) = s.look();
                Some(Said::Options { of: s.options()?, color: COLORS.iter().position(|x| *x == c).unwrap_or(0), level, style })
            }
            Which::Tip => text.map(|t| Said::Tip(t.into())),
            Which::Trouble => text.map(|t| Said::Trouble(t.into())),
        }
    }

    pub fn size(&self, sh: &Shared, t: &Tokens) -> (f32, f32) {
        let b = side(t);
        match self {
            Said::Start(_) => {
                let cell = MODE_NAMES.iter().map(|m| width(sh, t, m, Type::Strong)).fold(0.0, f32::max) + 28.0;
                (PAD + 3.0 * cell + 6.0 + 6.0 + b + PAD, t.height(Height::Choice) + 2.0 * PAD)
            }
            Said::Size(s) => (width(sh, t, s, Type::Label) + 22.0, t.line(Type::Label) + 8.0),
            Said::Tip(s) => (width(sh, t, s, Type::Caption) + 20.0, t.line(Type::Caption) + 8.0),
            Said::Trouble(s) => (width(sh, t, s, Type::Body) + 36.0, t.line(Type::Body) + 20.0),
            Said::Tools { .. } => {
                let copy = width(sh, t, "Copy", Type::Strong) + t.glyph() + t.space(Space::Tight) + 2.0 * t.space(Space::Edge);
                (2.0 * PAD + TOOLS.len() as f32 * b + 2.0 * b + 4.0 * b + copy + 4.0 + 3.0 * APART, b + 2.0 * PAD)
            }
            Said::Record(_) => {
                let go = width(sh, t, "Record", Type::Strong) + t.glyph() + t.space(Space::Tight) + 2.0 * t.space(Space::Edge);
                (2.0 * PAD + 2.0 * b + APART + go + 6.0 + b, b + 2.0 * PAD)
            }
            Said::Places { .. } => (2.0 * PAD + 3.0 * b + APART + width(sh, t, "Done", Type::Strong) + 2.0 * t.space(Space::Edge) + 6.0, b + 2.0 * PAD),
            Said::Options { of, .. } => {
                let h = b + 2.0 * PAD - 6.0;
                match of {
                    Tool::Hide => (2.0 * PAD + 2.0 * (width(sh, t, "Squares", Type::Strong) + 28.0) + 6.0, h),
                    _ => (2.0 * PAD + COLORS.len() as f32 * SWATCH + APART + 3.0 * b, h),
                }
            }
        }
    }

    pub fn view(&self, ui: &mut Ui<Do>, size: (f32, f32)) {
        let all = rect(0.0, 0.0, size.0, size.1);
        let b = side(ui.t);
        match self {
            Said::Start(mode) => {
                let mut a = all.inset(PAD, PAD);
                let close = a.cut_right(b);
                a.cut_right(6.0);
                ui.choice("mode", a, "What to take", &MODE_NAMES, *mode, Do::Mode);
                ui.icon_button("close", close.center(b, b), "close", "Close", false, Do::Discard);
            }
            Said::Size(s) => ui.text_as(all, s, Type::Label, Ink::Text, Align::Center),
            Said::Tip(s) => ui.text_as(all, s, Type::Caption, Ink::Text, Align::Center),
            Said::Trouble(s) => ui.text_as(all, s, Type::Body, Ink::Bad, Align::Center),
            Said::Tools { tool, undo, redo } => {
                let mut a = all.inset(PAD, PAD);
                for (t, name, glyph, _) in TOOLS {
                    let r = a.cut_left(b).inset(1.0, 1.0);
                    let g = if glyph.is_empty() { Glyph::BLANK } else { glyph.into() };
                    ui.tool("tools", name, r, g, name, t == *tool, Do::Tool(t));
                    if glyph.is_empty() {
                        sign(ui, t, r, t == *tool);
                    }
                }
                line(ui, a.cut_left(APART));
                ui.icon_button("undo", a.cut_left(b).inset(1.0, 1.0), "undo", "Undo", !undo, Do::Undo);
                ui.icon_button("redo", a.cut_left(b).inset(1.0, 1.0), "redo", "Redo", !redo, Do::Redo);
                line(ui, a.cut_left(APART));
                let end = a.cut_right(b);
                a.cut_right(4.0);
                for (id, glyph, name, does) in [("pin", "pin", "Pin", Do::Pin), ("save-as", "folder", "Save as", Do::SaveAs), ("save", "save", "Save", Do::Save)] {
                    ui.icon_button(id, a.cut_left(b).inset(1.0, 1.0), glyph, name, false, does);
                }
                a.cut_left(APART / 2.0);
                a.cut_right(APART / 2.0);
                ui.button("copy", a.inset(0.0, 1.0), Button::primary("Copy").glyph("copy"), Do::Copy);
                ui.icon_button("discard", end.inset(1.0, 1.0), "close", "Discard", false, Do::Discard);
            }
            Said::Record(h) => {
                let mut a = all.inset(PAD, PAD);
                for (id, glyph, name, on, does) in [("system", "sound", "Sound", h.system, Do::System), ("microphone", "microphone", "Microphone", h.microphone, Do::Microphone)] {
                    ui.tool(mantel_kit::Id::from("hear").with((id == "system") as u64), id, a.cut_left(b).inset(1.0, 1.0), glyph, name, on, does);
                }
                a.cut_left(APART);
                let end = a.cut_right(b);
                a.cut_right(6.0);
                ui.button("record", a.inset(0.0, 1.0), Button::primary("Record").glyph("record"), Do::Record);
                ui.icon_button("discard", end.inset(1.0, 1.0), "close", "Close", false, Do::Discard);
            }
            Said::Places { undo, redo } => {
                let mut a = all.inset(PAD, PAD);
                ui.icon_button("undo", a.cut_left(b).inset(1.0, 1.0), "undo", "Undo", !undo, Do::Undo);
                ui.icon_button("redo", a.cut_left(b).inset(1.0, 1.0), "redo", "Redo", !redo, Do::Redo);
                a.cut_left(APART);
                let end = a.cut_right(b);
                a.cut_right(6.0);
                ui.button("places", a.inset(0.0, 1.0), Button::primary("Done"), Do::Places);
                ui.icon_button("discard", end.inset(1.0, 1.0), "close", "Close", false, Do::Discard);
            }
            Said::Options { of: Tool::Hide, style, .. } => ui.choice("style", all.inset(PAD, PAD - 1.0), "How to hide it", &["Blur", "Squares"], (*style == Style::Squares) as usize, Do::Style),
            Said::Options { of, color, level, .. } => {
                let mut a = all.inset(PAD, 0.0);
                for (i, c) in COLORS.iter().enumerate() {
                    let r = a.cut_left(SWATCH).center(SWATCH, SWATCH);
                    let ring = ui.t.ink(Ink::Text);
                    // Seen around black on dark glass, and around white on light glass.
                    let rim = ui.t.palette.text.alpha(0.3);
                    ui.paint(|p| {
                        let d = if i == *color { 7.0 } else { 8.5 };
                        p.circle(r.cx(), r.cy(), d + 1.0, rim);
                        p.circle(r.cx(), r.cy(), d, *c);
                        if i == *color {
                            p.stroke(r.center(22.0, 22.0), 11.0, 2.0, ring);
                        }
                    });
                    ui.icon_button(mantel_kit::Id::from("color").with(i as u64), r, Glyph::BLANK, COLOR_NAMES[i], false, Do::Color(i));
                }
                line(ui, a.cut_left(APART));
                for (i, name) in ["Thin", "Medium", "Thick"].iter().enumerate() {
                    let r = a.cut_left(b).center(b - 2.0, b - 6.0);
                    ui.tool("levels", mantel_kit::Id::from("level").with(i as u64), r, Glyph::BLANK, if *of == Tool::Text { ["Small", "Medium", "Large"][i] } else { name }, i == *level, Do::Level(i));
                    let ink = ui.ink(if i == *level { Ink::OnAccent } else { Ink::Text });
                    let style = mantel_kit::compose::TextStyle { size: [11.0, 14.5, 19.0][i], weight: 600, align: Align::Center, color: ink, wrap: false };
                    ui.paint(|p| match of {
                        Tool::Text => p.text("A", r, style),
                        Tool::Step => p.circle(r.cx(), r.cy(), [3.5, 5.0, 7.0][i], ink),
                        _ => p.line(&[(r.cx() - 7.0, r.cy()), (r.cx() + 7.0, r.cy())], false, [1.5, 3.0, 5.5][i], ink),
                    });
                }
            }
        }
    }
}
fn line(ui: &mut Ui<Do>, r: Rect) {
    let c = ui.t.palette.line;
    ui.paint(|p| p.fill(rect(r.cx().floor(), r.cy() - 9.0, 1.0, 18.0), 0.0, c.alpha((c.a * 1.6).min(1.0))));
}
/// The signs that the icon fonts of Windows do not have, as thin as theirs.
fn sign(ui: &mut Ui<Do>, t: Tool, r: Rect, chosen: bool) {
    let ink = ui.ink(if chosen { Ink::OnAccent } else { Ink::Text });
    let k = ui.t.glyph() / 15.0;
    let (x, y) = r.center_point();
    ui.paint(|p| {
        let at = |dx: f32, dy: f32| (x + dx * k, y + dy * k);
        match t {
            Tool::Line => p.line(&[at(-6.0, 6.0), at(6.0, -6.0)], false, 1.2 * k, ink),
            Tool::Arrow => {
                p.line(&[at(-6.0, 6.0), at(6.0, -6.0)], false, 1.2 * k, ink);
                p.line(&[at(-1.5, -6.0), at(6.0, -6.0), at(6.0, 1.5)], false, 1.2 * k, ink);
            }
            _ => {
                p.ellipse(rect(x, y, 0.0, 0.0).inset(-7.5 * k, -7.5 * k), 1.2 * k, ink);
                p.text(
                    "1",
                    rect(x, y, 0.0, 0.0).inset(-7.0 * k, -7.0 * k).offset(0.0, -0.3),
                    mantel_kit::compose::TextStyle { size: 10.0 * k, weight: 600, align: Align::Center, color: ink, wrap: false },
                );
            }
        }
    });
}

/// Where a bar goes, given how large it wants to be.
pub fn place(which: Which, s: &Session, size: impl Fn(&Said, f32) -> (f32, f32) + Copy, said: &Said, tip: Option<Area>) -> Place {
    let px = |v: (f32, f32), k: f32| ((v.0 * k).ceil() as i32, (v.1 * k).ceil() as i32);
    let screen = |i: usize| s.screens[i];
    // All of the screens is chosen there, so beside it there is no room.
    let which = if which == Which::Tools && s.choosing_places() { Which::Start } else { which };
    match which {
        Which::Start => {
            // Above where the taskbar is, on the screen of the pointer.
            let on = screen(screen_at(&s.screens, s.pointer.0, s.pointer.1));
            let (w, h) = px(size(said, on.scale), on.scale);
            let up = (76.0 * on.scale) as i32;
            Place { area: area(on.area.x + (on.area.w - w) / 2, on.area.bottom() - up - h, w, h), scale: on.scale }
        }
        Which::Size => {
            let a = s.lit().unwrap_or_default();
            let on = screen(screen_of(&s.screens, a));
            let (w, h) = px(size(said, on.scale), on.scale);
            let gap = (9.0 * on.scale) as i32;
            let here = a.common(on.area).unwrap_or(on.area);
            let y = if here.y - gap - h >= on.area.y { here.y - gap - h } else { here.y + gap };
            let x = if y < here.y { here.x } else { here.x + gap };
            Place { area: area(x, y, w, h).within(on.area), scale: on.scale }
        }
        Which::Tools | Which::Options => {
            let a = s.lit().unwrap_or_default();
            let on = screen(screen_of(&s.screens, a));
            let k = on.scale;
            if s.record.is_some() {
                let (block, _) = beside(a, px(size(said, k), k), on.area, (14.0 * k) as i32);
                return Place { area: block, scale: k };
            }
            // Room is kept for the options, so that the tools stay where they are when those come and go.
            let tools = px(size(&Said::Tools { tool: Tool::Cursor, undo: false, redo: false }, k), k);
            let options = px(size(&Said::Options { of: Tool::Pen, color: 0, level: 0, style: Style::Blur }, k), k);
            let between = (8.0 * k) as i32;
            let (block, over) = beside(a, (tools.0, tools.1 + between + options.1), on.area, (14.0 * k) as i32);
            // The tools are always next to the area.
            let y = if over { block.bottom() - tools.1 } else { block.y };
            if which == Which::Tools {
                return Place { area: area(block.x, y, tools.0, tools.1), scale: k };
            }
            let (w, h) = px(size(said, k), k);
            Place { area: area(block.x + (block.w - w) / 2, if over { y - between - h } else { y + tools.1 + between }, w, h), scale: k }
        }
        Which::Trouble => {
            // At the top of the screen with the tools, or at the bottom if those are there.
            let tools = place(Which::Tools, s, size, said, None);
            let on = screen(screen_of(&s.screens, tools.area));
            let (w, h) = px(size(said, on.scale), on.scale);
            let gap = (28.0 * on.scale) as i32;
            let top = area(on.area.x + (on.area.w - w) / 2, on.area.y + gap, w, h).within(on.area);
            let free = top.common(tools.area).is_none();
            Place { area: if free { top } else { Area { y: on.area.bottom() - gap - h, ..top } }, scale: on.scale }
        }
        Which::Tip => {
            let b = tip.unwrap_or_default();
            let on = screen(screen_of(&s.screens, b));
            let (w, h) = px(size(said, on.scale), on.scale);
            let gap = (12.0 * on.scale) as i32;
            let y = if b.y - gap - h >= on.area.y { b.y - gap - h } else { b.bottom() + gap };
            Place { area: area(b.x + (b.w - w) / 2, y, w, h).within(on.area), scale: on.scale }
        }
    }
}
