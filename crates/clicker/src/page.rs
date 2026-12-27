//! The window with everything that can be set. What is changed is kept at once.
use crate::clicker::Phase;
use crate::model::Model;
use crate::plan::*;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{App, Handle};
use mantel_kit::{Act, Button as Push, Field, Height, Id, Ink, Key, Line, Mods, Row, Space, State, Tone, Type, Ui, Value};
use std::sync::Arc;
use std::time::Duration;

pub const SIZE: (f32, f32) = (440.0, 700.0);
pub const LEAST: (f32, f32) = (380.0, 320.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Button,
    Kind,
    Rate,
    Per,
    Spread,
    At,
    Choose,
    End,
    Amount,
    Mouse,
    Use(u64),
    /// Asks first.
    Delete(u64),
    Sure(u64),
    Name,
    Save,
    Go,
}

pub struct Page {
    model: Arc<Model>,
    rate: Line,
    amount: Line,
    name: Line,
    /// The preset that is about to be deleted.
    sure: Option<u64>,
    pub trouble: Option<String>,
    choose: Box<dyn Fn()>,
    closed: Box<dyn Fn()>,
}

/// "90", "90 s", "5 min" or "1.5 h", in seconds.
fn seconds(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let digits = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
    let k = match s[digits..].trim() {
        "" | "s" | "sec" => 1.0,
        "m" | "min" => 60.0,
        "h" => 3600.0,
        _ => return None,
    };
    s[..digits].parse::<f64>().ok().map(|v| (v * k).round() as u64).filter(|v| *v > 0)
}
fn amount(e: End) -> String {
    match e {
        End::Never => String::new(),
        End::Clicks(n) => n.to_string(),
        End::Seconds(s) => length(s),
    }
}
/// Such as "100 ms" or "1.5 s".
fn short(d: Duration) -> String {
    if d < Duration::from_secs(1) {
        format!("{} ms", number(d.as_secs_f64() * 1000.0))
    } else {
        length_of(d.as_secs_f64())
    }
}
fn length_of(s: f64) -> String {
    if s < 120.0 {
        format!("{} s", number(s))
    } else {
        format!("{} min", number(s / 60.0))
    }
}

impl Page {
    pub fn new(model: Arc<Model>, choose: Box<dyn Fn()>, closed: Box<dyn Fn()>) -> Page {
        Page { model, rate: Line::default(), amount: Line::default(), name: Line::default(), sure: None, trouble: None, choose, closed }
    }

    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        let plan = self.model.plan();
        // Only while something is written there may it differ from what counts.
        if !ui.has_focus("rate") {
            self.rate = Line::new(&number(plan.rate));
        }
        if !ui.has_focus("amount") {
            self.amount = Line::new(&amount(plan.end));
        }
        let t = *ui.t;
        let (edge, gap, tight) = (t.space(Space::Edge), t.space(Space::Gap), t.space(Space::Tight));
        let mut a = rect(area.x + edge, area.y, area.w - 2.0 * edge, area.h - edge);
        self.foot(ui, &mut a);
        a.cut_bottom(gap);
        // Room for the scroll bar.
        let view = rect(a.x, a.y, a.w + edge - 2.0, a.h);
        let (w, presets, current) = (a.w, self.model.look(|s| s.presets().into_iter().cloned().collect::<Vec<_>>()), self.model.look(|s| s.current()));
        ui.scroll("all", view, |ui| {
            let mut a = rect(0.0, 0.0, w, 1e5);
            let (one, field) = (t.height(Height::Choice), t.height(Height::Field));
            let within = |r: Rect| r.inset(tight, tight);
            let height = |rows: f32, n: f32| rows + (n - 1.0) * gap + 2.0 * tight;

            let mut c = within(ui.section(&mut a, "Click", height(2.0 * one, 2.0)));
            ui.choice("button", c.cut_top(one), "Button", &BUTTONS.map(|b| b.2), plan.button as usize, Do::Button);
            c.cut_top(gap);
            ui.choice("kind", c.cut_top(one), "How", &KINDS.map(|k| k.2), plan.kind as usize, Do::Kind);

            let mut c = within(ui.section(&mut a, "Rate", height(field + one, 2.0)));
            let mut line = c.cut_top(field);
            write(ui, "rate", line.cut_left(line.w * 0.28), "Rate", &self.rate, Do::Rate);
            line.cut_left(tight);
            ui.choice("per", line, "Rate for", &PERS.map(|p| p.1), plan.per as usize, Do::Per);
            c.cut_top(gap);
            let mut line = c.cut_top(one);
            let word = "Variation";
            ui.text(line.cut_left(ui.width(word, Type::Body) + gap), word, Type::Body, Ink::Text);
            let (step, held) = (plan.every(), plan.beat(plan.every()).presses()[0].1);
            // How far apart they are, or how long it is held.
            let far = if plan.kind == Kind::Hold { short(held) } else { short(step) };
            let far = if plan.spread == 0 { far } else { format!("{far} \u{b1}{}%", plan.spread) };
            let end = line.cut_right(ui.width("1000.5 ms \u{b1}50%", Type::Caption));
            ui.text_as(end, &far, Type::Caption, Ink::Dim, mantel_kit::compose::Align::Right);
            line.cut_right(gap);
            let range = mantel_kit::record::Range { value: plan.spread as f32, min: 0.0, max: MOST_SPREAD as f32, step: 5.0 };
            let (cx, cy) = line.center_point();
            ui.slider("spread", rect(cx - line.w / 2.0, cy - 11.0, line.w, 22.0), word, None, range, Do::Spread);

            let places = plan.at == At::Places;
            let mut c = within(ui.section(&mut a, "Where", if places { height(one + t.height(Height::Control), 2.0) } else { height(one, 1.0) }));
            ui.choice("at", c.cut_top(one), "Where", &["At the pointer", "At places"], places as usize, Do::At);
            if places {
                c.cut_top(gap);
                let b = Push::new("Choose").glyph("cursor");
                let r = c.cut_right(ui.button_width(&b));
                ui.button("choose", r, b, Do::Choose);
                let n = plan.places.len();
                ui.text(rect(c.x + 4.0, c.y, c.w - 4.0, c.h), &if n == 0 { "None yet".into() } else { crate::plan::places(n) }, Type::Body, if n == 0 { Ink::Dim } else { Ink::Text });
            }

            let some = plan.end != End::Never;
            let row = t.height(Height::Control);
            let mut c = within(ui.section(&mut a, "Stops", height(one + row + if some { field } else { 0.0 }, if some { 3.0 } else { 2.0 })));
            let which = match plan.end {
                End::Never => 0,
                End::Clicks(_) => 1,
                End::Seconds(_) => 2,
            };
            ui.choice("end", c.cut_top(one), "Stops", &["By hand", "After clicks", "After a time"], which, Do::End);
            c.cut_top(gap);
            if some {
                write(ui, "amount", c.cut_top(field), if which == 1 { "Clicks" } else { "Time" }, &self.amount, Do::Amount);
                c.cut_top(gap);
            }
            let line = c.cut_top(row);
            let name = "When I use the mouse";
            ui.text(rect(line.x + 4.0, line.y, line.w - 4.0 - ui.switch_size().0, line.h), name, Type::Body, Ink::Text);
            ui.switch("mouse", line, name, plan.mouse_stops, false, Do::Mouse);

            let tall = ui.row_height(true);
            let mut c = within(ui.section(&mut a, "Presets", presets.len() as f32 * (tall + 2.0) + gap - 2.0 + field + 2.0 * tight));
            for p in &presets {
                let r = c.cut_top(tall);
                c.cut_top(2.0);
                let sure = self.sure == Some(p.id);
                let b = Push::danger("Delete");
                let end = if sure { ui.button_width(&b) } else { t.height(Height::Control) };
                let id = Id::from("preset").with(p.id);
                let words = p.plan.words();
                let what = Row { title: &p.name, detail: &words, chosen: current == Some(p.id), end, ..Row::default() };
                ui.row(id, r, what, Some(Do::Use(p.id)), |ui, r| {
                    let (x, y) = r.center_point();
                    let r = rect(x - r.w / 2.0, y - t.height(Height::Control) / 2.0, r.w, t.height(Height::Control));
                    if sure {
                        ui.button(id.with(2), r, b, Do::Sure(p.id));
                    } else {
                        ui.icon_button(id.with(1), r, "trash", &format!("Delete {}", p.name), false, Do::Delete(p.id));
                    }
                });
            }
            c.cut_top(gap - 2.0);
            let mut line = c.cut_top(field);
            let b = Push::new("Save").disabled(self.name.text().trim().is_empty());
            let r = line.cut_right(ui.button_width(&b));
            line.cut_right(tight);
            ui.button("save", r, b, Do::Save);
            write(ui, "name", line, "Name", &self.name, Do::Name);
            a.y - edge + 2.0
        });
    }

    fn foot(&self, ui: &mut Ui<Do>, a: &mut Rect) {
        let t = *ui.t;
        let (face, h) = (self.model.face(), t.height(Height::Control));
        let mut line = a.cut_bottom(h);
        let go = if face.on() { Push::danger("Stop").glyph("stop") } else { Push::primary("Start").glyph("play") };
        ui.button("go", line.cut_right(ui.button_width(&go)), go, Do::Go);
        line.cut_right(t.space(Space::Gap));
        let key = self.model.settings().key.name();
        match face.phase {
            Phase::Still => {}
            Phase::Counting(until) => {
                let left = until.saturating_sub(ui.now);
                if left > 0 {
                    ui.wake(ui.now + (left - 1) % 1000 + 1);
                }
                ui.text(line, &format!("Starts in {} \u{b7} {key} stops it", left.div_ceil(1000)), Type::Body, Ink::Text);
            }
            Phase::Running { .. } => ui.text(line, &format!("Clicking \u{b7} {key} stops it"), Type::Strong, Ink::Bad),
        }
        let why = self.trouble.as_deref().map(|t| (Tone::Bad, t)).or_else(|| face.why.and_then(|w| w.text()).map(|t| (Tone::Warning, t)));
        if let Some((tone, text)) = why.filter(|_| !face.on()) {
            // A note is cut off the top, and this one stands above the button.
            let pad = t.space(Space::Gap);
            let high = ui.lines(text, Type::Body, a.w - 3.0 * pad - t.glyph()).max(t.line(Type::Body)) + 2.0 * pad - 4.0;
            a.cut_bottom(t.space(Space::Gap));
            ui.note(&mut a.cut_bottom(high), tone, text);
        }
    }

    fn line(&mut self, d: Do) -> Option<&mut Line> {
        match d {
            Do::Rate => Some(&mut self.rate),
            Do::Amount => Some(&mut self.amount),
            Do::Name => Some(&mut self.name),
            _ => None,
        }
    }
    /// What is written counts as soon as it makes sense.
    fn written(&mut self, d: Do) -> Result<(), String> {
        match d {
            Do::Rate => match self.rate.text().trim().replace(',', ".").parse::<f64>() {
                Ok(v) if v > 0.0 && v.is_finite() => self.model.change(|p| p.rate = v),
                _ => Ok(()),
            },
            Do::Amount => {
                let text = self.amount.text();
                self.model.change(|p| {
                    p.end = match p.end {
                        End::Clicks(n) => End::Clicks(text.replace([',', ' '], "").parse().ok().filter(|v| *v > 0).unwrap_or(n)),
                        End::Seconds(s) => End::Seconds(seconds(&text).unwrap_or(s)),
                        End::Never => End::Never,
                    }
                })
            }
            _ => Ok(()),
        }
    }
    pub fn done(&mut self, d: Do, value: Option<Value>) {
        self.trouble = None;
        if !matches!(d, Do::Delete(_)) {
            self.sure = None;
        }
        let m = self.model.clone();
        let r = match (d, value) {
            (Do::Rate | Do::Amount | Do::Name, Some(Value::Letter(at, mark))) => {
                self.line(d).into_iter().for_each(|l| l.go(at, mark));
                Ok(())
            }
            (Do::Rate | Do::Amount | Do::Name, Some(Value::Text(text))) => {
                self.line(d).into_iter().for_each(|l| *l = Line::new(&text));
                self.written(d)
            }
            (Do::Button, Some(Value::Pick(i))) => m.change(|p| p.button = BUTTONS[i.min(2)].0),
            (Do::Kind, Some(Value::Pick(i))) => m.change(|p| p.kind = KINDS[i.min(2)].0),
            (Do::Per, Some(Value::Pick(i))) => m.change(|p| p.per = PERS[i.min(2)].0),
            (Do::Spread, Some(Value::At(v))) => m.change(|p| p.spread = v.round() as u32),
            (Do::At, Some(Value::Pick(i))) => m.change(|p| p.at = if i == 1 { At::Places } else { At::Pointer }),
            (Do::End, Some(Value::Pick(i))) => m.change(|p| {
                p.end = match (i, p.end) {
                    (0, _) => End::Never,
                    (1, End::Clicks(n)) => End::Clicks(n),
                    (1, _) => End::Clicks(100),
                    (_, End::Seconds(s)) => End::Seconds(s),
                    _ => End::Seconds(60),
                }
            }),
            (Do::Mouse, Some(Value::On(on))) => m.change(|p| p.mouse_stops = on),
            (Do::Choose, _) => {
                (self.choose)();
                Ok(())
            }
            (Do::Use(id), _) => m.edit(|s| s.take(id)),
            (Do::Delete(id), _) => {
                self.sure = Some(id);
                Ok(())
            }
            (Do::Sure(id), _) => m.edit(|s| s.delete(id)),
            (Do::Save, _) => m.edit(|s| s.save(&self.name.text())).map(|_| self.name = Line::default()),
            (Do::Go, _) if m.face().on() => {
                m.stop();
                Ok(())
            }
            (Do::Go, _) => m.start(),
            _ => Ok(()),
        };
        self.trouble = r.err();
    }
}

fn write(ui: &mut Ui<Do>, id: &str, r: Rect, label: &str, line: &Line, action: Do) {
    let text = line.text();
    ui.field(id, r, Field { label, text: &text, caret: line.caret(), select: Some(line.marked()), ..Field::default() }, action);
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area);
    }
    fn act(&mut self, act: Act<Do>, _: &mut State, _: Handle) {
        self.done(act.action, act.value);
    }
    fn key(&mut self, key: Key, m: Mods, st: &mut State, window: Handle) -> bool {
        let Some(d) = [("rate", Do::Rate), ("amount", Do::Amount), ("name", Do::Name)].into_iter().find(|f| st.focus() == Some(f.0.into())).map(|f| f.1) else { return false };
        match key {
            Key::Enter if d == Do::Name => self.done(Do::Save, None),
            // What counts is shown, which may be less than what was written.
            Key::Enter => {
                let plan = self.model.plan();
                (self.rate, self.amount) = (Line::new(&number(plan.rate)), Line::new(&amount(plan.end)));
            }
            Key::Char('v') if m.ctrl => {
                let Some(text) = window.copied() else { return false };
                self.line(d).into_iter().for_each(|l| l.insert(text.trim()));
                self.trouble = self.written(d).err();
            }
            _ => {
                if !self.line(d).is_some_and(|l| l.key(key, m)) {
                    return false;
                }
                self.trouble = self.written(d).err();
            }
        }
        true
    }
    fn closed(&mut self) {
        (self.closed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::model;
    use crate::store::tests::Folder;

    #[test]
    fn times_can_be_written_as_one_says_them() {
        for (s, v) in [("90", Some(90)), ("90 s", Some(90)), ("5 min", Some(300)), ("1.5h", Some(5400)), ("0", None), ("soon", None), ("", None), ("5 days", None)] {
            assert_eq!(seconds(s), v, "{s}");
        }
        assert_eq!([0.5, 1.5, 30.0, 300.0].map(|s| short(Duration::from_secs_f64(s))), ["500 ms", "1.5 s", "30 s", "5 min"]);
    }
    #[test]
    fn what_is_written_counts_once_it_makes_sense() {
        let f = Folder::new();
        let m = Arc::new(model(&f).0);
        let mut p = Page::new(m.clone(), Box::new(|| {}), Box::new(|| {}));
        let text = |s: &str| Some(Value::Text(s.into()));
        p.done(Do::Rate, text("12.5"));
        p.done(Do::Rate, text("12.5x"));
        p.done(Do::Rate, text("0"));
        assert_eq!(m.plan().rate, 12.5);
        p.done(Do::Rate, text("99999"));
        assert_eq!(m.plan().rate, 500.0);
        p.done(Do::End, Some(Value::Pick(2)));
        p.done(Do::Amount, text("5 min"));
        assert_eq!(m.plan().end, End::Seconds(300));
        p.done(Do::End, Some(Value::Pick(1)));
        p.done(Do::Amount, text("2,000"));
        assert_eq!(m.plan().end, End::Clicks(2000));
        p.done(Do::Name, text("Boat"));
        p.done(Do::Save, None);
        let id = m.look(|s| s.current()).unwrap();
        assert_eq!((m.look(|s| s.get(id).unwrap().name.clone()), p.name.text()), ("Boat".into(), String::new()));
        // It asks before it deletes, and anything else means no.
        p.done(Do::Delete(id), None);
        p.done(Do::Mouse, Some(Value::On(false)));
        assert!(p.sure.is_none() && m.look(|s| s.get(id).is_some()));
        p.done(Do::Delete(id), None);
        p.done(Do::Sure(id), None);
        assert!(m.look(|s| s.get(id).is_none()));
        // The bar is not there.
        p.done(Do::Go, None);
        assert!(p.trouble.is_some() && !m.face().on());
    }
}
