//! Everything of a capture that is on the screens: a scene for each screen and the bars on top. Pointer and keys come in here, in
//! pixels of the desktop, and go to the bar they mean or to the session. No window is needed for any of it.
use crate::bars::{place, Place, Said, Which, ALL};
use crate::geom::*;
use crate::scene::Scene;
use crate::session::*;
use mantel_kit::compose::glass::{fade, go};
use mantel_kit::compose::Gfx;
use mantel_kit::stage::Stage;
use mantel_kit::{Act, Id, Key, Mods, Move, Record, Role, State, Step, Tokens, Value};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows_numerics::Vector3;

/// How long the pointer rests on a button before its name comes up.
const REST: Duration = Duration::from_millis(450);

struct Bar {
    stage: Stage,
    state: State,
    rec: Record<Do>,
    /// `None` while it is not there.
    said: Option<Said>,
    place: Place,
    on: usize,
}
impl Bar {
    fn local(&self, x: i32, y: i32) -> (f32, f32) {
        let a = self.place.area;
        ((x - a.x) as f32 / self.place.scale, (y - a.y) as f32 / self.place.scale)
    }
}

pub struct Front {
    gfx: Rc<Gfx>,
    pub session: Session,
    tokens: Tokens,
    /// See-through glass. Otherwise it is solid.
    glass: bool,
    pub scenes: Vec<Scene>,
    bars: HashMap<Which, Bar>,
    over: Option<Which>,
    held: Option<Which>,
    /// The keyboard is in this bar, since the Tab key was pressed.
    keys: Option<Which>,
    /// The button the pointer rests on, and since when. The name of the next one comes at once.
    rest: Option<(Which, Id, Instant)>,
    warm: bool,
    copied: bool,
    /// What went wrong, until something is done.
    trouble: Option<String>,
}

impl Front {
    pub fn new(gfx: &Rc<Gfx>, session: Session, tokens: Tokens, glass: bool) -> Result<Front> {
        let scenes = (0..session.screens.len()).map(|i| Scene::new(gfx, &session.shots.0[i], session.screens[i], &tokens)).collect::<Result<_>>()?;
        let mut f = Front { gfx: gfx.clone(), session, tokens, glass, scenes, bars: HashMap::new(), over: None, held: None, keys: None, rest: None, warm: false, copied: false, trouble: None };
        f.refresh()?;
        Ok(f)
    }

    /// Bring everything on the screens to what the session says.
    pub fn refresh(&mut self) -> Result<()> {
        let loupe = self.over.is_none();
        for s in &mut self.scenes {
            s.show(&self.session, &self.tokens, loupe, self.copied)?;
        }
        let tip = self.tip();
        for which in ALL {
            let text = if which == Which::Trouble { self.trouble.as_deref() } else { tip.as_ref().map(|t| t.0.as_str()) };
            let said = Said::of(which, &self.session, text);
            self.bar(which, said, tip.as_ref().map(|t| t.1))?;
        }
        Ok(())
    }
    fn bar(&mut self, which: Which, said: Option<Said>, tip: Option<Area>) -> Result<()> {
        let t = &self.tokens;
        let Some(said) = said else {
            if let Some(b) = self.bars.get_mut(&which).filter(|b| b.said.is_some()) {
                b.said = None;
                b.state.pointer_gone();
                fade(&b.stage.root, None, 0.0, if t.motion.reduced { Duration::ZERO } else { Duration::from_millis(90) }, Duration::ZERO)?;
            }
            return Ok(());
        };
        let shared = self.gfx.shared.clone();
        let to = place(which, &self.session, |s, _| s.size(&shared, t), &said, tip);
        let on = screen_of(&self.session.screens, to.area);
        if !self.bars.contains_key(&which) {
            let mut stage = Stage::over(&self.gfx)?;
            // These two lie next to what is chosen or on it, and a shadow would look like a part of the picture.
            stage.shade = if matches!(which, Which::Size | Which::Tip) { 0.0 } else { 1.0 };
            let b = Bar { stage, state: State::default(), rec: Record::default(), said: None, place: Place { area: Area::default(), scale: 0.0 }, on: usize::MAX };
            fade(&b.stage.root, None, 0.0, Duration::ZERO, Duration::ZERO)?;
            self.bars.insert(which, b);
        }
        let b = self.bars.get_mut(&which).expect("it was just put there");
        if b.on != on {
            if let Some(s) = self.scenes.get(b.on) {
                s.bars.Children()?.Remove(&b.stage.root)?;
            }
            self.scenes[on].bars.Children()?.InsertAtTop(&b.stage.root)?;
            b.on = on;
        }
        let size = said.size(&shared, t);
        if b.said.as_ref() != Some(&said) || b.place.scale != to.scale {
            let corner = t.round(match which {
                Which::Size | Which::Tip => 9.0,
                Which::Options => 16.0,
                _ => 18.0,
            });
            b.stage.resize(size, to.scale, corner)?;
            b.rec = b.stage.paint(t, self.glass, &mut b.state, 0, &mut |ui| said.view(ui, size))?;
        } else {
            b.stage.look(t, &b.state, &b.rec)?;
        }
        let fresh = b.said.is_none();
        if fresh || b.place != to {
            let s = self.scenes[on].screen.area;
            let (x, y) = ((to.area.x - s.x) as f32, (to.area.y - s.y) as f32);
            b.stage.root.SetOffset(Vector3 { X: x, Y: y, Z: 0.0 })?;
            // The large ones come up a little, out of the bar below or from the area.
            let rise = if matches!(which, Which::Start | Which::Tools) && !t.motion.reduced { 14.0 * to.scale } else { 0.0 };
            go(&b.stage.root, h!("Offset.Y"), Some(if fresh { y + rise } else { y }), y, t.motion.panel().filter(|_| fresh && rise > 0.0), Duration::ZERO)?;
            go(&b.stage.root, h!("Offset.X"), None, x, None, Duration::ZERO)?;
        }
        if fresh {
            fade(&b.stage.root, None, 1.0, if t.motion.reduced { Duration::ZERO } else { Duration::from_millis(130) }, Duration::ZERO)?;
        }
        (b.said, b.place) = (Some(said), to);
        Ok(())
    }

    /// The name of the button the pointer rests on, and where the button is.
    fn tip(&mut self) -> Option<(String, Area)> {
        let (which, id, since) = self.rest?;
        if !self.warm && since.elapsed() < REST {
            return None;
        }
        self.warm = true;
        let b = self.bars.get(&which).filter(|b| b.said.is_some())?;
        let s = b.rec.spot(id)?;
        let keys = match s.action? {
            Do::Tool(t) => TOOLS.iter().find(|x| x.0 == t).map(|x| x.3.to_ascii_uppercase().to_string()),
            Do::Undo => Some("Ctrl+Z".into()),
            Do::Redo => Some("Ctrl+Y".into()),
            Do::Copy => Some("Ctrl+C".into()),
            Do::Save => Some("Ctrl+S".into()),
            Do::SaveAs => Some("Ctrl+Shift+S".into()),
            Do::Pin => Some("Ctrl+P".into()),
            Do::Record | Do::Places => Some("Enter".into()),
            Do::Discard => Some("Esc".into()),
            _ => None,
        };
        let k = b.place.scale;
        let r = Area::touched(s.area.scale(k)).offset(b.place.area.x, b.place.area.y);
        Some((keys.map_or(s.name.clone(), |k| format!("{}   {k}", s.name)), area(r.x, b.place.area.y, r.w, b.place.area.h)))
    }
    /// When to call `refresh` again although nothing happens.
    pub fn due(&self) -> Option<Instant> {
        self.rest.filter(|_| !self.warm).map(|r| r.2 + REST)
    }

    fn at(&self, x: i32, y: i32) -> Option<Which> {
        // While something is being drawn, the bars are in nobody's way.
        if self.session.busy() {
            return None;
        }
        [Which::Tools, Which::Options, Which::Start].into_iter().find(|w| self.bars.get(w).is_some_and(|b| b.said.is_some() && b.place.area.contains(x, y)))
    }
    fn after(&mut self, step: Step<Do>) -> Option<Out> {
        let Act { action, value, .. } = step.act?;
        match value {
            Some(Value::Pick(i)) => {
                self.session.pick(action, i);
                None
            }
            _ => self.session.act(action),
        }
    }
    fn look(&mut self, x: i32, y: i32) {
        let over = self.held.or_else(|| self.at(x, y));
        if self.over != over {
            if let Some(b) = self.over.and_then(|w| self.bars.get_mut(&w)) {
                b.state.pointer_gone();
            }
            self.over = over;
        }
        // Names are for buttons that have none on them.
        let id = over.and_then(|w| {
            let b = &self.bars[&w];
            let s = b.rec.spot(b.state.hover()?).filter(|s| s.role == Role::Button)?;
            Some((w, s.id))
        });
        if self.rest.map(|r| (r.0, r.1)) != id {
            self.rest = id.map(|(w, i)| (w, i, Instant::now()));
            self.warm &= id.is_some();
        }
    }

    pub fn moved(&mut self, x: i32, y: i32, m: Mods) -> Option<Out> {
        self.copied &= self.session.pointer == (x, y);
        self.look(x, y);
        let Some(w) = self.over else {
            self.session.moved(x, y, m);
            return None;
        };
        let b = self.bars.get_mut(&w)?;
        let (u, v) = b.local(x, y);
        let step = b.state.pointer_move(&b.rec, u, v);
        self.look(x, y);
        self.after(step)
    }
    pub fn down(&mut self, x: i32, y: i32, m: Mods) -> Option<Out> {
        (self.keys, self.trouble) = (None, None);
        self.look(x, y);
        // A press answers what one wanted to know.
        (self.rest, self.warm) = (None, false);
        let Some(w) = self.over else {
            self.session.down(x, y, m);
            return None;
        };
        self.held = Some(w);
        let b = self.bars.get_mut(&w)?;
        let (u, v) = b.local(x, y);
        let step = b.state.pointer_down(&b.rec, u, v, m);
        self.after(step)
    }
    pub fn up(&mut self, x: i32, y: i32, m: Mods) -> Option<Out> {
        let Some(w) = self.held.take() else {
            self.session.up(x, y, m);
            self.look(x, y);
            return None;
        };
        let b = self.bars.get_mut(&w)?;
        let (u, v) = b.local(x, y);
        let step = b.state.pointer_up(&b.rec, u, v);
        self.after(step)
    }
    /// The pointer went to another program in the middle of something.
    pub fn lost(&mut self) {
        if let Some(b) = self.held.take().and_then(|w| self.bars.get_mut(&w)) {
            b.state.pointer_lost();
        }
        self.session.cancel();
    }
    pub fn key(&mut self, key: Key, m: Mods) -> Option<Out> {
        self.trouble = None;
        // Tab goes through the bars; from then on Enter and the like are for the button with the ring.
        let shown = |f: &Front, w: Which| f.bars.get(&w).is_some_and(|b| b.said.is_some());
        if key == Key::Tab && !self.session.typing() && self.keys.is_none_or(|w| !shown(self, w)) {
            self.keys = [Which::Start, Which::Tools].into_iter().find(|w| shown(self, *w));
            // From the first one, and not from the button after the one that was clicked last, which may be Discard.
            if let Some(b) = self.keys.and_then(|w| self.bars.get_mut(&w)) {
                b.state = State::default();
            }
        }
        if key == Key::Escape && self.keys.take().is_some() {
            self.bars.values_mut().for_each(|b| b.state = State::default());
            return None;
        }
        if let Some(b) = self.keys.filter(|w| shown(self, *w)).and_then(|w| self.bars.get_mut(&w)) {
            let step = b.state.key(&b.rec, key, m);
            if step.used {
                return self.after(step);
            }
        }
        // A letter comes a second time as text; the space bar comes as a key first.
        if key == Key::Space {
            return None;
        }
        let out = self.session.key(key, m);
        if let Some(Out::Color(_)) = out {
            self.copied = true;
        }
        out
    }
    pub fn cursor(&self) -> Pointer {
        if self.over.is_some() {
            Pointer::Arrow
        } else {
            self.session.cursor()
        }
    }
    /// Everything goes. Returns how long that takes.
    pub fn leave(&self) -> Result<Duration> {
        let time = if self.tokens.motion.reduced { Duration::ZERO } else { self.tokens.time(Move::Glide).min(Duration::from_millis(120)) };
        self.scenes.iter().try_for_each(|s| fade(&s.root, None, 0.0, time, Duration::ZERO))?;
        Ok(time)
    }
    /// It did not work, so all is there again as it was, and says why.
    pub fn back(&mut self, why: String) -> Result<()> {
        self.trouble = Some(why);
        self.scenes.iter().try_for_each(|s| fade(&s.root, None, 1.0, Duration::ZERO, Duration::ZERO))?;
        self.refresh()
    }
    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }
    /// Where a button is on the desktop, for pictures and tests.
    pub fn button(&self, id: &str) -> Option<(i32, i32)> {
        self.bars.values().filter(|b| b.said.is_some()).find_map(|b| {
            let r = b.rec.spot(id.into())?.area.scale(b.place.scale);
            Some((b.place.area.x + r.cx() as i32, b.place.area.y + r.cy() as i32))
        })
    }
    /// The name under the pointer comes at once, for pictures.
    pub fn hurry(&mut self) {
        self.warm = self.rest.is_some();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shots::{Shot, Shots};
    use mantel_kit::shapes::color::rgb;

    #[test]
    fn buttons_reach_the_session_and_the_rest_draws() {
        let _drawing = mantel_kit::system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        // The tools are on the second screen, which is at 150 percent and begins at negative numbers.
        let shot = |a: Area, scale: f32| Shot { screen: Screen { area: a, scale }, bgra: vec![200; (a.w * a.h * 4) as usize] };
        let shots = Shots::new(vec![shot(area(0, 0, 1000, 700), 1.0), shot(area(-1500, -100, 1500, 1000), 1.5)]);
        let measure = gfx.shared.clone();
        let s = Session::new(shots, vec![], Rc::new(move |t, size| measure.measure(t, size, 600, None)), (10, 10));
        let mut f = Front::new(&gfx, s, Tokens::new(true, rgb(0x8b7cff)), true).unwrap();
        let none = Mods::default();
        assert!(f.button("copy").is_none() && f.button("close").is_some());
        let go = |f: &mut Front, from: (i32, i32), to: (i32, i32)| {
            f.moved(from.0, from.1, none);
            f.down(from.0, from.1, none);
            f.refresh().unwrap();
            f.moved(to.0, to.1, none);
            f.refresh().unwrap();
            let out = f.up(to.0, to.1, none);
            f.refresh().unwrap();
            out
        };
        go(&mut f, (-1000, 100), (-601, 299));
        assert_eq!(f.session.lit(), Some(area(-1000, 100, 400, 200)));
        let pen = f.button("Pen").unwrap();
        go(&mut f, pen, pen);
        assert_eq!(f.session.tool, Tool::Pen);
        go(&mut f, (-900, 150), (-800, 200));
        assert_eq!(f.session.marks().len(), 1);
        let undo = f.button("undo").unwrap();
        go(&mut f, undo, undo);
        assert!(f.session.marks().is_empty());
        let copy = f.button("copy").unwrap();
        assert_eq!(go(&mut f, copy, copy), Some(Out::Copy));
        assert_eq!(go(&mut f, copy, (-900, 150)), None, "let go somewhere else");
        // The keyboard: Enter copies, but on the button with the ring it presses that.
        assert_eq!(f.key(Key::Enter, none), Some(Out::Copy));
        f.key(Key::Tab, none);
        assert_eq!(f.key(Key::Enter, none), None);
        assert_eq!(f.session.tool, Tool::Cursor, "the first button");
        assert_eq!((f.key(Key::Escape, none), f.key(Key::Enter, none)), (None, Some(Out::Copy)));
    }
}
