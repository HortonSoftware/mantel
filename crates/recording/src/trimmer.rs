//! The window for trimming: the video, all of it in small pictures below with a grip at each end of the part that is kept, and a button
//! that saves this part as a new file. The file it came from stays as it is.
use crate::live::lock;
use crate::read::{Form, Reader};
use crate::store::shrink;
use crate::trim::Cut;
use mantel_capture::shots::Picture;
use mantel_kit::compose::{Align, Bitmap, Gfx};
use mantel_kit::record::Range;
use mantel_kit::shapes::color::Color;
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::window::{App, Handle};
use mantel_kit::{Act, Button, Corner, Fill, Height, Ink, Key, Mods, Space, State, Tone, Type, Ui, Value};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Foundation::{Size, TimeSpan};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlayer, MediaPlayerSurface};
use windows::Storage::StorageFile;
use windows::UI::Composition::{ContainerVisual, SpriteVisual};
use windows_numerics::{Vector2, Vector3};

/// How large the window is at first, and at least.
pub const SIZE: (f32, f32) = (860.0, 640.0);
pub const LEAST: (f32, f32) = (480.0, 380.0);
/// How many small pictures there are.
const FILM: usize = 12;
const STRIP: f32 = 56.0;
const GRIP: f32 = 14.0;
/// So often the line moves while it plays, in milliseconds.
const BEAT: u64 = 40;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Play,
    From,
    To,
    At,
    Save,
}

/// Which part is kept, and where the video stands. All in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub seconds: f64,
    pub cut: Cut,
    pub at: f64,
}
impl Part {
    pub fn new(seconds: f64) -> Part {
        Part { seconds, cut: Cut::near(0.0, seconds, seconds), at: 0.0 }
    }
    /// A grip was pulled to this place. What is seen follows it.
    fn pull(&mut self, what: Do, v: f64) {
        // A cut shorter than this is an accident.
        let least = (0.2f64).min(self.seconds);
        let (from, to) = self.cut.seconds();
        match what {
            Do::From => {
                self.cut = Cut::near(v.min(to - least), to, self.seconds);
                self.at = self.cut.seconds().0;
            }
            Do::To => {
                self.cut = Cut::near(from, v.max(from + least), self.seconds);
                // The last picture of the part, and not the first one after it.
                self.at = (self.cut.seconds().1 - 0.02).clamp(0.0, self.seconds);
            }
            _ => self.at = v.clamp(0.0, self.seconds),
        }
    }
    /// Whether anything is cut away at all.
    fn cuts(&self) -> bool {
        self.cut != Cut::near(0.0, self.seconds, self.seconds)
    }
}
/// "1:23.4", with hours only if there are any.
pub fn clock(seconds: f64) -> String {
    let t = (seconds * 10.0).round() as u64;
    let (h, m, s, d) = (t / 36_000, t / 600 % 60, t / 10 % 60, t % 10);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{d}")
    } else {
        format!("{m}:{s:02}.{d}")
    }
}

/// The video itself, played by Windows and put into the window by the compositor.
struct Player {
    player: MediaPlayer,
    surface: MediaPlayerSurface,
    sprite: SpriteVisual,
    size: (f32, f32),
}
impl Player {
    fn new(gfx: &Gfx, path: &Path, silent: bool) -> Result<Player> {
        let player = MediaPlayer::new()?;
        // The keys for music on the keyboard are not for this.
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetIsMuted(silent)?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        player.SetSource(&MediaSource::CreateFromStorageFile(&file)?)?;
        let surface = player.GetSurface(&gfx.compositor)?;
        let sprite = gfx.compositor.CreateSpriteVisual()?;
        sprite.SetBrush(&gfx.compositor.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?)?;
        Ok(Player { player, surface, sprite, size: (0.0, 0.0) })
    }
    fn place(&mut self, r: Rect) -> Result<()> {
        if self.size != (r.w, r.h) {
            self.size = (r.w, r.h);
            self.player.SetSurfaceSize(Size { Width: r.w.max(1.0), Height: r.h.max(1.0) })?;
            self.sprite.SetSize(Vector2 { X: r.w, Y: r.h })?;
        }
        self.sprite.SetOffset(Vector3 { X: r.x, Y: r.y, Z: 0.0 })
    }
    fn at(&self) -> Result<f64> {
        Ok(self.player.PlaybackSession()?.Position()?.Duration as f64 / 1e7)
    }
    fn go(&self, seconds: f64) -> Result<()> {
        self.player.PlaybackSession()?.SetPosition(TimeSpan { Duration: (seconds * 1e7) as i64 })
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        // It holds the file open.
        let _ = self.player.Close();
        let _ = self.surface.Close();
    }
}

/// How saving went. Whoever saves tells the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Saving {
    #[default]
    No,
    Now,
    Failed(String),
}
/// What other threads bring.
#[derive(Default)]
pub struct Brought {
    film: Mutex<Vec<Picture>>,
    /// What is seen until the video is there.
    first: Mutex<Option<Picture>>,
    saving: Mutex<Saving>,
    closed: AtomicBool,
}
impl Brought {
    pub fn tell(&self, s: Saving) {
        *lock(&self.saving) = s;
    }
}

/// Saves a part, somewhere else. It says through [`Brought::tell`] how it went.
pub type Save = Box<dyn Fn(Cut, Arc<Brought>, Handle)>;

pub struct Page {
    path: PathBuf,
    /// Width by height.
    shape: f32,
    pub part: Part,
    pub brought: Arc<Brought>,
    film: Vec<Rc<Bitmap>>,
    first: Option<Rc<Bitmap>>,
    player: Option<Player>,
    tried: bool,
    playing: bool,
    pub silent: bool,
    video: Rect,
    save: Save,
    closed: Box<dyn Fn()>,
}

impl Page {
    pub fn new(path: &Path, size: (u32, u32), seconds: f64, save: Save, closed: Box<dyn Fn()>) -> Page {
        Page {
            path: path.into(),
            shape: size.0 as f32 / size.1.max(1) as f32,
            part: Part::new(seconds),
            brought: Arc::default(),
            film: vec![],
            first: None,
            player: None,
            tried: false,
            playing: false,
            silent: false,
            video: Rect::default(),
            save,
            closed,
        }
    }
    /// Reads the small pictures. It takes a while, so it is for another thread; `there` is called after each.
    pub fn read(path: &Path, seconds: f64, brought: &Brought, there: impl Fn()) -> Result<()> {
        let mut r = Reader::video(path, Form::Colours)?;
        for i in 0..FILM {
            if brought.closed.load(Ordering::Relaxed) {
                break;
            }
            // The key before is near enough for a small picture, and is there at once.
            r.seek((seconds * i as f64 / FILM as f64 * 1e7) as i64)?;
            let Some(f) = r.frame()? else { break };
            if i == 0 {
                *lock(&brought.first) = Some(shrink(&f.px, f.w, f.h, 1280));
            }
            lock(&brought.film).push(shrink(&f.px, f.w, f.h, 160));
            there();
        }
        Ok(())
    }
    fn fetch(&mut self) {
        let bitmap = |p: Picture| Bitmap::new(p.w, p.h, p.bgra);
        self.film.extend(lock(&self.brought.film).drain(..).map(bitmap));
        if let Some(p) = lock(&self.brought.first).take() {
            self.first = Some(bitmap(p));
        }
        let Some(p) = &self.player else { return };
        if self.playing {
            let to = self.part.cut.seconds().1;
            match p.at() {
                Ok(at) if at < to - 0.005 => self.part.at = at,
                _ => {
                    self.pause();
                    self.seek(Do::At, self.part.cut.seconds().0);
                }
            }
        }
    }
    fn pause(&mut self) {
        self.playing = false;
        if let Some(p) = &self.player {
            let _ = p.player.Pause();
        }
    }
    fn seek(&mut self, what: Do, v: f64) {
        self.part.pull(what, v);
        if let Some(p) = &self.player {
            let _ = p.go(self.part.at);
        }
    }
    fn play(&mut self) {
        if self.playing {
            return self.pause();
        }
        let (from, to) = self.part.cut.seconds();
        if self.part.at < from || self.part.at > to - 0.1 {
            self.seek(Do::At, from);
        }
        if let Some(p) = &self.player {
            self.playing = p.player.Play().is_ok();
        }
    }

    pub fn draw(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.fetch();
        if self.playing {
            ui.wake(millis() + BEAT);
        }
        let t = ui.t;
        let saving = lock(&self.brought.saving).clone();
        let (edge, gap) = (t.space(Space::Edge), t.space(Space::Gap));
        let mut a = area.inset(edge, 0.0);
        a.cut_bottom(edge);
        let mut row = a.cut_bottom(t.height(Height::Control));
        a.cut_bottom(gap);
        let strip = a.cut_bottom(STRIP);
        a.cut_bottom(gap);
        if let Saving::Failed(why) = &saving {
            let mut n = a.cut_top(ui.lines(why, Type::Body, a.w - 60.0) + 2.0 * gap);
            ui.note(&mut n, Tone::Bad, why);
            a.cut_top(gap);
        }

        // The video, as large as fits.
        let k = (a.w / self.shape).min(a.h);
        self.video = a.center(k * self.shape, k);
        let video = self.video;
        ui.surface(video, Corner::Inner, Fill::Well);
        if let Some(b) = &self.first {
            ui.paint(|p| p.image(b, video, 0.0, 1.0));
        }

        self.strip(ui, strip);

        let b = row.h;
        let (glyph, name) = if self.playing { ("pause", "Pause") } else { ("play", "Play") };
        ui.icon_button("play", row.cut_left(b), glyph, name, false, Do::Play);
        row.cut_left(gap);
        let label = if saving == Saving::Now { "Saving" } else { "Save as new file" };
        let button = Button::primary(label).disabled(saving == Saving::Now || !self.part.cuts());
        let w = ui.button_width(&button);
        ui.button("save", row.cut_right(w), button, Do::Save);
        row.cut_right(gap);
        let (from, to) = self.part.cut.seconds();
        let long = format!("{} seconds", (((to - from) * 10.0).round() / 10.0));
        ui.text(row, &format!("{} \u{2013} {}", clock(from), clock(to)), Type::Strong, Ink::Text);
        ui.text_as(row, &long, Type::Body, Ink::Dim, Align::Right);
    }

    fn strip(&mut self, ui: &mut Ui<Do>, strip: Rect) {
        let radius = ui.t.corner(Corner::Inner);
        // The grips are beside what is kept, so there is room for them at both ends.
        let way = strip.inset(GRIP, 0.0);
        let all = self.part.seconds.max(0.001);
        let x = |s: f64| way.x + way.w * (s / all) as f32;
        let (from, to) = self.part.cut.seconds();
        let (a, b) = (x(from), x(to.min(all)));
        ui.surface(strip, Corner::Inner, Fill::Well);
        let (film, accent, line, at) = (&self.film, ui.t.fill(Fill::Accent), ui.t.ink(Ink::OnAccent), x(self.part.at));
        ui.paint(|p| {
            p.clip(way);
            let w = way.w / FILM as f32;
            for (i, f) in film.iter().enumerate() {
                p.image(f, rect(way.x + i as f32 * w, way.y, w + 0.5, way.h), 0.0, 1.0);
            }
            let dim = Color::BLACK.alpha(0.55);
            p.fill(rect(way.x, way.y, a - way.x, way.h), 0.0, dim);
            p.fill(rect(b, way.y, way.right() - b, way.h), 0.0, dim);
            p.unclip();
            // A frame around what is kept, thick where it is pulled.
            p.stroke(rect(a - GRIP, strip.y, b - a + 2.0 * GRIP, strip.h).inset(1.5, 1.5), (radius - 1.0).max(0.0), 3.0, accent);
            for g in [a - GRIP, b] {
                p.fill(rect(g, strip.y, GRIP, strip.h), radius.min(GRIP / 2.0), accent);
                p.fill(rect(g + GRIP / 2.0 - 1.0, strip.cy() - 9.0, 2.0, 18.0), 1.0, line);
            }
            let l = rect(at - 1.0, strip.y + 3.0, 2.0, strip.h - 6.0);
            p.fill(l.inset(-1.0, 0.0), 2.0, Color::BLACK.alpha(0.5));
            p.fill(l, 1.0, Color::WHITE);
        });
        let range = |v: f64| Range { value: v as f32, min: 0.0, max: all as f32, step: if all > 20.0 { 0.1 } else { 0.05 } };
        ui.grip("at", way, way, "Position", range(self.part.at), Do::At);
        // A little wider than they look, because they are pulled.
        ui.grip("from", way, rect(a - GRIP - 4.0, strip.y, GRIP + 6.0, strip.h), "Start", range(from), Do::From);
        ui.grip("to", way, rect(b - 2.0, strip.y, GRIP + 6.0, strip.h), "End", range(to), Do::To);
    }
    /// Where the video is, in the units of the view.
    pub fn video(&self) -> Rect {
        self.video
    }
}
fn millis() -> u64 {
    mantel_capture::store::now()
}

impl App for Page {
    type Action = Do;
    fn view(&mut self, ui: &mut Ui<Do>, area: Rect) {
        self.draw(ui, area)
    }
    fn act(&mut self, act: Act<Do>, _: &mut State, window: Handle) {
        match (act.action, act.value) {
            (Do::Play, _) => self.play(),
            (Do::Save, _) => {
                self.pause();
                self.brought.tell(Saving::Now);
                (self.save)(self.part.cut, self.brought.clone(), window);
            }
            (what, Some(Value::At(v))) => {
                self.pause();
                self.seek(what, v as f64);
            }
            _ => return,
        }
        window.repaint();
    }
    fn key(&mut self, key: Key, m: Mods, _: &mut State, window: Handle) -> bool {
        match key {
            Key::Space if !m.repeat => self.play(),
            Key::Escape => window.close(),
            _ => return false,
        }
        true
    }
    fn guests(&mut self, gfx: &Rc<Gfx>, place: &ContainerVisual, scale: f32) {
        if !self.tried {
            self.tried = true;
            self.player = Player::new(gfx, &self.path, self.silent).ok();
            if let (Some(p), Ok(v)) = (&self.player, place.Children()) {
                let _ = v.InsertAtTop(&p.sprite);
            }
        }
        if let Some(p) = &mut self.player {
            let r = self.video.scale(scale);
            let _ = p.place(rect(r.x.round(), r.y.round(), r.w.round(), r.h.round()));
        }
    }
    fn closed(&mut self) {
        self.brought.closed.store(true, Ordering::Relaxed);
        self.player = None;
        (self.closed)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_kit::shapes::color::rgb;
    use mantel_kit::{offscreen, system, Record, Tokens};

    #[test]
    fn a_clock_with_tenths() {
        assert_eq!([0.0, 9.96, 83.44, 3661.05].map(clock), ["0:00.0", "0:10.0", "1:23.4", "1:01:01.1"]);
    }
    #[test]
    fn grips_never_pass_each_other() {
        let mut p = Part::new(10.0);
        assert!(!p.cuts());
        p.pull(Do::From, 4.0);
        assert!((p.cut.seconds().0 - 4.0).abs() < 0.011 && p.at == p.cut.seconds().0 && p.cuts());
        p.pull(Do::To, 1.0);
        let (from, to) = p.cut.seconds();
        assert!(to > from + 0.18 && to < from + 0.23, "{from} {to}");
        p.pull(Do::From, 99.0);
        assert!(p.cut.from < p.cut.to);
        p.pull(Do::At, 99.0);
        assert_eq!(p.at, 10.0);
    }
    #[test]
    fn the_grips_are_pulled_with_pointer_and_keys() {
        let _drawing = system::prepare_thread().unwrap();
        let gfx = Gfx::new().unwrap();
        let t = Tokens::new(true, rgb(0x8b7cff));
        let mut page = Page::new(Path::new("none.mp4"), (1920, 1080), 60.0, Box::new(|_, _, _| {}), Box::new(|| {}));
        let mut st = State::default();
        let area = rect(0.0, 0.0, 860.0, 600.0);
        let pass = |page: &mut Page, st: &mut State| -> Record<Do> { offscreen::record(&gfx, &t, st, 0, &mut |ui| page.draw(ui, area)).unwrap() };
        let mut rec = pass(&mut page, &mut st);
        assert!(rec.spot("save".into()).unwrap().disabled, "nothing is cut away yet");
        let way = rec.spot("at".into()).unwrap().reach;
        let pull = |page: &mut Page, st: &mut State, rec: &mut Record<Do>, id: &str, to: f32| {
            let g = rec.spot(id.into()).unwrap().reach;
            let mut acts = vec![st.pointer_down(rec, g.cx(), g.cy(), Mods::default()).act];
            acts.push(st.pointer_move(rec, to, g.cy()).act);
            acts.push(st.pointer_up(rec, to, g.cy()).act);
            for a in acts.into_iter().flatten() {
                let Some(Value::At(v)) = a.value else { panic!("{a:?}") };
                page.seek(a.action, v as f64);
            }
            *rec = pass(page, st);
        };
        pull(&mut page, &mut st, &mut rec, "from", way.x + way.w * 0.25);
        pull(&mut page, &mut st, &mut rec, "to", way.x + way.w * 0.5);
        let (from, to) = page.part.cut.seconds();
        assert!((from - 15.0).abs() < 0.12 && (to - 30.0).abs() < 0.12, "{from} {to}");
        assert!(!rec.spot("save".into()).unwrap().disabled);
        // The ring is around the grip, not around all of the strip.
        st.focus_at(&rec, "at".into());
        st.key(&rec, Key::Tab, Mods::default());
        let ring = st.marks(&rec, &t).ring.unwrap().0;
        assert!(ring.w < 60.0, "{ring:?}");
        let step = st.key(&rec, Key::Left, Mods::default());
        assert!(matches!(step.act.and_then(|a| a.value), Some(Value::At(_))));
    }
}
