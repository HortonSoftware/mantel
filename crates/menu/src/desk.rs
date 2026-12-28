//! Shows the menus and carries out what is chosen. This is the part that another program can use: tell a [`Door`] what the menu is for
//! and where it goes, and bring a [`Place`] for what only your own window can do, such as writing a name. Everything here is on one
//! thread, the one that called [`Desk::run`]; what may take long is done elsewhere.
use crate::entry::{Ask, Say};
use crate::explorer::{away, Nowhere, Place};
use crate::gate::In;
use crate::hook::{Found, Hands, Hears, Hook, Word};
use crate::keeper::Keeper;
use crate::order::{arrange, own_under, under, Act, At, Own, OwnLine, Sheet, Spot, Step, Wish};
use crate::ours::{self, Looks, Things};
use crate::pidl::{Pidl, What};
use crate::place::{at_point, beside, on_the_way, Area};
use crate::popup::{self, measure, screen, Event, Popup};
use mantel_kit::compose::Gfx;
use mantel_kit::system::{prepare_thread, System};
use mantel_kit::Key;
use mantel_protocol::look::Look;
use mantel_protocol::phone::MOST;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_NOTE: u32 = WM_APP + 1;
const TIMER: usize = 1;
/// Until the menu of a line comes out under a pointer that rests.
const HOVER: Duration = Duration::from_millis(200);
/// So long a pointer may be on its way to the next menu.
const WAY: Duration = Duration::from_millis(350);
/// So long a helper stays after a menu that did not come from the hook. The next one is often for the same folder.
const LINGER: Duration = Duration::from_secs(60);
/// Menus that did not come from the hook are counted from here.
const ASKED: u64 = 1 << 40;
const NAME: &str = "Menu";

/// What the menu needs from the program around it.
pub trait Around {
    /// Give the keyboard to a window.
    fn front(&self, w: HWND);
    fn copy(&self, text: &str);
    fn terminal(&self, folder: PathBuf);
    /// Open an address of Windows, such as that of a page of the settings.
    fn open(&self, address: &'static str);
    /// To the module Send Files.
    fn send(&self, paths: Vec<PathBuf>);
    /// To the phone, with the module Phone.
    fn to_phone(&self, paths: Vec<PathBuf>);
    /// The entries that are hidden from now on.
    fn hidden(&self, all: Vec<String>);
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// Listen to the right button in Explorer.
    pub on: bool,
    pub hidden: Vec<String>,
}
/// A menu for somebody else. `done` hears whether it could be shown.
pub struct Wanted {
    pub what: What,
    pub at: (i32, i32),
    pub extended: bool,
    pub place: Arc<dyn Place>,
    pub done: Box<dyn FnOnce(bool) + Send>,
}
/// All that has to be asked of Explorer and the disk, asked already.
struct Asked {
    menu: u64,
    place: Arc<dyn Place>,
    what: What,
    at: (i32, i32),
    extended: bool,
    keys: bool,
    by: By,
    view: Option<Looks>,
    site: Option<String>,
    things: Things,
}
impl Asked {
    /// On a thread that may wait.
    fn new(menu: u64, place: Arc<dyn Place>, what: What, at: (i32, i32), extended: bool, keys: bool, by: By, phone: bool) -> Asked {
        // With many things the first one speaks for all.
        let path = what.items.first().map_or(what.folder.clone(), |i| what.folder.join(i)).path();
        let folder = what.items.len() == 1 && path.as_ref().is_some_and(|p| p.is_dir());
        let things = Things { items: what.items.len(), real: path.is_some(), folder, send: false, phone: phone && what.items.len() <= MOST && what.only_files() };
        Asked { menu, view: place.looks(), site: place.site(), place, what, at, extended, keys, by, things }
    }
}
enum Note {
    /// The tests play the mouse.
    Play(Word),
    Begin(Box<Asked>),
    Show(u64),
    Drop(u64),
    Catch,
    Pressed((i32, i32)),
    Said(u64, Option<Say>),
    /// Explorer could not do it, so it is done in the helper.
    Instead {
        menu: u64,
        node: u32,
    },
    /// Explorer has done it.
    Finished(u64),
    Look(Option<Look>),
    Settings(Settings),
    /// The module Send Files came or went.
    CanSend(bool),
    Looks,
    Quit,
}
/// Reaches the desk from any thread.
#[derive(Clone)]
pub struct Door {
    to: Sender<Note>,
    window: isize,
    /// A phone is there that takes files. Known here already, so that no menu waits for Core.
    phone: Arc<AtomicBool>,
}
impl Door {
    fn put(&self, n: Note) {
        let _ = self.to.send(n);
        // SAFETY: a message without anything in it.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.window as _)), WM_NOTE, WPARAM(0), LPARAM(0));
        }
    }
    pub fn show(&self, w: Wanted) {
        // Counted apart from those of the hook.
        static LAST: AtomicU64 = AtomicU64::new(ASKED);
        let (door, menu) = (self.clone(), LAST.fetch_add(1, Relaxed) + 1);
        away(move || door.put(Note::Begin(Box::new(Asked::new(menu, w.place, w.what, w.at, w.extended, false, By::Asked(Some(w.done)), door.phone.load(Relaxed))))));
    }
    pub fn look(&self, l: Option<Look>) {
        self.put(Note::Look(l));
    }
    pub fn settings(&self, s: Settings) {
        self.put(Note::Settings(s));
    }
    pub fn can_send(&self, yes: bool) {
        self.put(Note::CanSend(yes));
    }
    pub fn can_phone(&self, yes: bool) {
        self.phone.store(yes, Relaxed);
    }
    /// As if the mouse had done it. For tests, which may not touch the real one.
    pub fn play(&self, w: Word) {
        self.put(Note::Play(w));
    }
    pub fn quit(&self) {
        self.put(Note::Quit);
    }
}
impl Hears for Door {
    fn found(&self, f: Found) {
        self.put(Note::Begin(Box::new(Asked::new(f.menu, f.place, f.what, f.at, f.extended, f.keys, By::Hook, self.phone.load(Relaxed)))));
    }
    fn show(&self, menu: u64) {
        self.put(Note::Show(menu));
    }
    fn given(&self, menu: u64) {
        self.put(Note::Drop(menu));
    }
    fn catch(&self) {
        self.put(Note::Catch);
    }
    fn pressed(&self, at: (i32, i32)) {
        self.put(Note::Pressed(at));
    }
}

/// How the desk is set up.
pub struct Setup {
    /// The program that is also the helper, and what goes into its environment.
    pub program: PathBuf,
    pub env: Vec<(String, String)>,
    /// An empty folder of ours, for things to warm the helper up with.
    pub folder: PathBuf,
    pub around: Box<dyn Around>,
    /// `None`: nothing is listened to, whatever the settings say.
    pub hands: Option<fn() -> Box<dyn Hands>>,
    /// With the mouse and the keys of the person. The tests play them.
    pub real: bool,
    /// Have a helper ready from the start and always, for a program that shows its menus with [`Door::show`]. Otherwise there is one
    /// while the hook listens, and for a minute after a menu.
    pub warm: bool,
}

enum By {
    Hook,
    /// Somebody who wants to know.
    Asked(Option<Box<dyn FnOnce(bool) + Send>>),
}
struct Now {
    menu: u64,
    place: Arc<dyn Place>,
    what: What,
    at: (i32, i32),
    extended: bool,
    keys: bool,
    by: By,
    own: Vec<OwnLine>,
    shown: bool,
    /// Something was chosen and is being done.
    left: bool,
}
/// Not here: what reaches into Explorer is let go of where it was made.
impl Drop for Now {
    fn drop(&mut self) {
        let place = std::mem::replace(&mut self.place, Arc::new(Nowhere));
        away(move || drop(place));
    }
}
/// A menu that is to come out of a line, or the one that has to go.
struct Turn {
    level: usize,
    at: Option<At>,
    when: Instant,
    /// Where the pointer was when it left the line whose menu is open.
    from: (i32, i32),
}
struct Desk {
    setup: Setup,
    door: Door,
    notes: Receiver<Note>,
    window: HWND,
    gfx: Rc<Gfx>,
    system: System,
    look: Option<Look>,
    settings: Settings,
    can_send: bool,
    /// The menus on the screen, each out of a line of the one before, with that line.
    levels: Vec<(Popup, Option<At>)>,
    /// Which of them the keys go to.
    active: usize,
    now: Option<Now>,
    /// A question for what is in this line of this level, and whether by a key.
    under: Option<(usize, At, u32, bool)>,
    turn: Option<Turn>,
    /// The little menu that hides an entry.
    aside: bool,
    keeper: Keeper,
    hook: Option<Hook>,
    /// Helpers that are carrying something out, and where.
    doing: HashMap<u64, (Arc<dyn Place>, (i32, i32))>,
    /// When the helper goes if nobody has asked for another menu.
    linger: Option<Instant>,
    /// Where the pointer was last, on the screen. Windows also tells of a move when a window comes or goes under one that rests.
    pointer: Option<(i32, i32)>,
    over: bool,
}

/// Something of each kind, for a new helper to ask about.
fn things(folder: &std::path::Path) -> Vec<What> {
    let _ = std::fs::create_dir_all(folder.join("Folder"));
    let text = folder.join("Text.txt");
    if !text.exists() {
        let _ = std::fs::write(&text, "");
    }
    let at = |p: PathBuf| Pidl::parse(&p.to_string_lossy());
    let items = [text, folder.join("Folder")].into_iter().filter_map(at).filter_map(|p| What::items(&[p]));
    items.chain(at(folder.into()).map(What::background)).collect()
}

impl Desk {
    fn new(setup: Setup) -> Result<Desk> {
        // SAFETY: a window of this thread.
        let window = unsafe {
            let c = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: GetModuleHandleW(None)?.into(), lpszClassName: w!("Mantel.Menu.Desk"), ..Default::default() };
            RegisterClassW(&c);
            // It has to be able to take the keyboard for a moment, but there is nothing to see of it.
            CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_LAYERED, c.lpszClassName, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(c.hInstance), None)?
        };
        let (to, notes) = channel();
        let door = Door { to, window: window.0 as isize, phone: Arc::default() };
        let d = door.clone();
        let keeper = Keeper::new(setup.program.clone(), setup.env.clone(), things(&setup.folder), Arc::new(move |id, say| d.put(Note::Said(id, say))));
        let system = System::new()?;
        let d = door.clone();
        system.on_change(move || d.put(Note::Looks))?;
        popup::on_event(Rc::new(move || {
            // SAFETY: a message without anything in it.
            unsafe {
                let _ = PostMessageW(Some(window), WM_NOTE, WPARAM(0), LPARAM(0));
            }
        }));
        Ok(Desk {
            setup,
            door,
            notes,
            window,
            gfx: Gfx::new()?,
            system,
            look: None,
            settings: Settings::default(),
            can_send: false,
            levels: vec![],
            active: 0,
            now: None,
            under: None,
            turn: None,
            aside: false,
            keeper,
            hook: None,
            doing: HashMap::new(),
            linger: None,
            pointer: None,
            over: false,
        })
    }
    fn tell(&self, i: In) {
        if let Some(h) = &self.hook {
            h.line.say(Word::Gate(i));
        }
    }
    fn note(&mut self, n: Note) {
        match n {
            Note::Play(w) => {
                if let Some(h) = &self.hook {
                    h.line.say(w);
                }
            }
            Note::Begin(a) => self.begin(*a),
            Note::Show(m) => {
                let there = self.now.as_ref().is_some_and(|n| n.menu == m) && !self.levels.is_empty();
                if !there || !self.hook.as_ref().is_some_and(|h| h.ticket.take(m)) {
                    return self.tell(In::No(m));
                }
                self.show_first();
                self.tell(In::Shown(m));
            }
            Note::Drop(m) => {
                if self.now.as_ref().is_some_and(|n| n.menu == m && !n.shown) {
                    self.close(false);
                }
            }
            Note::Catch => {
                self.close(false);
                self.setup.around.front(self.window);
            }
            Note::Pressed(at) => {
                if self.now.as_ref().is_some_and(|n| n.shown) && !self.levels.iter().any(|l| l.0.area.contains(at)) {
                    self.close(false);
                }
            }
            Note::Said(kid, say) => self.said(kid, say),
            Note::Instead { menu, node } => self.in_helper(menu, node),
            Note::Finished(m) => {
                if self.now.as_ref().is_some_and(|n| n.menu == m) {
                    self.close(false);
                }
            }
            Note::Look(l) => self.look = l,
            Note::Settings(s) => {
                self.settings = s;
                self.listen();
            }
            Note::CanSend(yes) => self.can_send = yes,
            // The next menu is made anew anyway.
            Note::Looks => {}
            Note::Quit => self.over = true,
        }
    }
    fn listen(&mut self) {
        let Some(hands) = self.setup.hands.filter(|_| self.settings.on) else {
            self.hook = None;
            if self.now.is_none() && !self.setup.warm {
                self.keeper.stop();
            }
            return;
        };
        if self.hook.is_none() {
            self.hook = Hook::start(Arc::new(self.door.clone()), hands(), self.setup.real).ok();
            self.keeper.need();
            self.linger = None;
        }
    }
    /// Nobody may need the helper soon.
    fn idle(&mut self) {
        self.linger = (self.hook.is_none() && !self.setup.warm).then(|| Instant::now() + LINGER);
    }
    /// Remember where the pointer rests, so that only a hand counts as a move.
    fn rest(&mut self) {
        let mut p = POINT::default();
        // SAFETY: the point lives through the call.
        if self.setup.real && unsafe { GetCursorPos(&mut p) }.is_ok() {
            self.pointer = Some((p.x, p.y));
        }
    }

    fn begin(&mut self, a: Asked) {
        // Windows was given the click while Explorer was still being asked. Nobody waits for this one, and nobody would close it.
        if matches!(a.by, By::Hook) && self.hook.as_ref().is_none_or(|h| h.ticket.settled(a.menu)) {
            return away(move || drop(a));
        }
        self.close(false);
        self.linger = None;
        let Asked { menu, place, what, at, extended, keys, by, view, site, things } = a;
        let own = ours::lines(Things { send: self.can_send, ..things }, view);
        let load = Ask::Load { menu, what: what.clone(), extended, view: site };
        self.now = Some(Now { menu, place, what, at, extended, keys, by, own, shown: false, left: false });
        if !self.keeper.ask(load) {
            self.fail(menu);
        }
    }
    /// There will be no menu of ours. That of Windows has to come.
    fn fail(&mut self, menu: u64) {
        let Some(mut n) = self.now.take_if(|n| n.menu == menu && !n.shown) else { return };
        self.levels.clear();
        if n.left {
            return;
        }
        match &mut n.by {
            By::Hook => self.tell(In::No(menu)),
            By::Asked(done) => {
                let there = n.place.has_windows_menu();
                if let Some(d) = done.take() {
                    d(there);
                }
                if there {
                    self.windows_menu(n.place.clone(), n.at);
                }
            }
        }
    }
    fn windows_menu(&self, place: Arc<dyn Place>, at: (i32, i32)) {
        self.setup.around.front(place.window());
        away(move || {
            place.windows_menu(Some(at));
        });
    }
    fn said(&mut self, kid: u64, say: Option<Say>) {
        let owes = self.keeper.owes(kid);
        let ours = self.keeper.heard(kid, &say);
        if let Some((place, at)) = self.doing.get(&kid).cloned() {
            if owes {
                // What it says is not about what was chosen. If it has ended, that was not done, and the person can do it from there.
                if say.is_none() {
                    self.doing.remove(&kid);
                    if place.has_windows_menu() {
                        self.windows_menu(place, at);
                    }
                }
                return;
            }
            match say {
                Some(Say::Done { made, .. }) => {
                    if let Some(new) = made {
                        away(move || {
                            place.rename(&[new]);
                        });
                    }
                    self.doing.remove(&kid);
                }
                Some(Say::Failed { .. }) | None => {
                    self.doing.remove(&kid);
                }
                _ => {}
            }
            return;
        }
        if !ours {
            return;
        }
        let current = self.now.as_ref().map(|n| (n.menu, n.shown));
        match say {
            // It is gone. What is on the screen could not do anything any more.
            None => match current {
                Some((m, false)) => self.fail(m),
                Some(_) => self.close(true),
                None => {}
            },
            Some(Say::Menu { menu, node: None, entries }) if current == Some((menu, false)) => {
                if self.first(&entries).is_err() {
                    return self.fail(menu);
                }
                if matches!(self.now.as_ref().map(|n| &n.by), Some(By::Hook)) {
                    self.tell(In::Ready(menu));
                } else {
                    self.show_first();
                }
            }
            Some(Say::Failed { menu, node: None }) if current == Some((menu, false)) => self.fail(menu),
            Some(Say::Menu { menu, node: Some(n), entries }) if current == Some((menu, true)) => {
                if let Some((level, at, _, keys)) = self.under.take_if(|u| u.2 == n) {
                    self.come_out(level, at, under(&entries), keys);
                }
            }
            _ => {}
        }
    }
    fn popup(&self, sheet: Sheet, k: f32, place: impl FnOnce((i32, i32)) -> Area, first: bool) -> Result<Popup> {
        let looks = self.system.looks_with(self.look.as_ref());
        let t = looks.tokens();
        let area = place(measure(&self.gfx, &t, &sheet, k)?);
        Popup::new(&self.gfx, t, looks.glass, sheet, NAME, area, k, first)
    }
    fn first(&mut self, entries: &[crate::entry::Entry]) -> Result<()> {
        let n = self.now.as_ref().expect("somebody asked for it");
        let mut entries = entries.to_vec();
        if !n.place.renames() {
            entries.retain(|e| !e.verb.eq_ignore_ascii_case("rename"));
        }
        let sheet = arrange(&entries, &n.own, Wish { hidden: &self.settings.hidden, all: n.extended, more: n.place.has_windows_menu(), back: n.what.items.is_empty() });
        let (work, k) = screen(n.at);
        self.gfx.recover();
        let p = self.popup(sheet, k, |size| at_point(size, n.at, work), true)?;
        self.levels = vec![(p, None)];
        self.active = 0;
        Ok(())
    }
    fn show_first(&mut self) {
        self.rest();
        let (Some(n), Some((p, _))) = (&mut self.now, self.levels.first_mut()) else { return };
        n.shown = p.show(n.at).is_ok();
        let window = p.window;
        if n.keys {
            if let Step::Go(at) = p.sheet.key(None, Key::Down, false) {
                p.go(at);
            }
        }
        if let By::Asked(done) = &mut n.by {
            if let Some(d) = done.take() {
                d(n.shown);
            }
        }
        if !n.shown {
            // It was taken already, so nobody else would open one now.
            let (place, at) = (n.place.clone(), n.at);
            self.close(false);
            return self.windows_menu(place, at);
        }
        self.setup.around.front(window);
        if let Some(h) = &self.hook {
            h.line.say(Word::Open(true));
        }
    }
    /// `back`: the keyboard goes back to where it was. Not if the person has gone elsewhere already.
    fn close(&mut self, back: bool) {
        (self.under, self.turn, self.aside) = (None, None, false);
        self.levels.clear();
        let Some(mut n) = self.now.take() else { return };
        if let By::Asked(Some(done)) = std::mem::replace(&mut n.by, By::Hook) {
            done(false);
        }
        self.keeper.ask(Ask::Drop { menu: n.menu });
        self.end(&n, back);
    }
    fn end(&mut self, n: &Now, back: bool) {
        if n.shown {
            if let Some(h) = &self.hook {
                h.line.say(Word::Open(false));
            }
            if back {
                self.setup.around.front(n.place.window());
            }
        }
        self.keeper.renew();
        self.idle();
        self.gfx.trim();
    }

    fn cut_to(&mut self, level: usize) {
        if self.levels.len() > level + 1 {
            self.levels.truncate(level + 1);
            self.active = self.active.min(level);
            self.levels[level].0.opened(None);
        }
        self.under = None;
        self.aside = false;
    }
    fn come_out(&mut self, level: usize, at: At, sheet: Sheet, keys: bool) {
        self.cut_to(level);
        let Some((parent, _)) = self.levels.get(level).filter(|_| !sheet.lines.is_empty()) else { return };
        let (line, area, k) = (parent.line(at), parent.area, parent.scale());
        let (work, _) = screen((line.x + line.w / 2, line.y + line.h / 2));
        let over = (4.0 * k) as i32;
        let Ok(mut p) = self.popup(sheet, k, |size| beside(size, line, area, work, over), false) else { return };
        let side = if p.area.x > area.x { p.area.x } else { p.area.right() };
        if p.show((side, line.y + line.h / 2)).is_err() {
            return;
        }
        if keys {
            if let Step::Go(first) = p.sheet.key(None, Key::Down, true) {
                p.go(first);
            }
            self.active = level + 1;
        }
        self.levels[level].0.light(at);
        self.levels[level].0.opened(Some(at));
        self.levels.push((p, Some(at)));
    }
    fn open(&mut self, level: usize, at: At, keys: bool) {
        self.turn = None;
        if self.levels.get(level + 1).is_some_and(|l| l.1 == Some(at)) {
            if keys {
                let p = &mut self.levels[level + 1].0;
                if let Step::Go(first) = p.sheet.key(None, Key::Down, true) {
                    p.go(first);
                }
                self.active = level + 1;
            }
            return;
        }
        let Some(line) = self.levels[level].0.sheet.get(at).filter(|l| l.opens && !l.off) else { return };
        if !line.kids.is_empty() {
            let sheet = own_under(&line.kids);
            return self.come_out(level, at, sheet, keys);
        }
        let Act::Theirs(node) = line.act else { return };
        self.cut_to(level);
        let menu = self.now.as_ref().map_or(0, |n| n.menu);
        self.under = Some((level, at, node, keys));
        self.keeper.ask(Ask::Under { menu, node });
    }
    fn press(&mut self, level: usize, at: At, keys: bool) {
        let Some(line) = self.levels.get(level).and_then(|l| l.0.sheet.get(at)).filter(|l| !l.off) else { return };
        if line.opens {
            return self.open(level, at, keys);
        }
        // Without its verb it is done by the program that has brought it.
        let (act, verb) = (line.act.clone(), if line.sure { line.verb.clone() } else { String::new() });
        self.act(act, verb);
    }
    fn act(&mut self, act: Act, verb: String) {
        let Some(n) = &self.now else { return };
        let (menu, place, what, at) = (n.menu, n.place.clone(), n.what.clone(), n.at);
        let door = self.door.clone();
        match act {
            Act::More => {
                self.close(false);
                self.windows_menu(place, at);
            }
            Act::Theirs(node) => {
                self.leave();
                away(move || {
                    let done = if verb == "rename" { place.rename(&what.items) } else { place.verb(&verb, &what) };
                    door.put(if done { Note::Finished(menu) } else { Note::Instead { menu, node } });
                });
            }
            Act::Own(own) => match own {
                Own::Group => {}
                Own::NewFolder => {
                    self.leave();
                    self.start(Ask::NewFolder { menu, at }, place, at);
                }
                Own::Look(_) | Own::Sort(_) | Own::Descending(_) | Own::Flag(_) | Own::Refresh => {
                    self.close(true);
                    away(move || {
                        place.own(&own);
                    });
                }
                Own::Display | Own::Personalise => {
                    self.close(false);
                    self.setup.around.open(if own == Own::Display { "ms-settings:display" } else { "ms-settings:personalization" });
                }
                Own::Send => {
                    self.close(true);
                    self.setup.around.send(what.paths());
                }
                Own::ToPhone => {
                    self.close(true);
                    self.setup.around.to_phone(what.paths());
                }
                Own::CopyPath => {
                    self.close(true);
                    self.setup.around.copy(&paths_as_text(&what));
                }
                Own::Terminal => {
                    self.close(false);
                    if let Some(p) = what.paths().into_iter().next() {
                        self.setup.around.terminal(p);
                    }
                }
                Own::Hide(key) => {
                    let mut all: Vec<String> = self.settings.hidden.iter().filter(|h| **h != key).cloned().collect();
                    all.push(key);
                    self.hide(all);
                }
                Own::ShowAgain(key) => self.hide(self.settings.hidden.iter().filter(|h| **h != key).cloned().collect()),
            },
        }
    }
    fn hide(&mut self, all: Vec<String>) {
        self.settings.hidden = all.clone();
        self.setup.around.hidden(all);
        self.close(true);
    }
    /// The menu goes from the screen, but the helper keeps it until something was done with it.
    fn leave(&mut self) {
        (self.under, self.turn, self.aside) = (None, None, false);
        self.levels.clear();
        if let Some(n) = &mut self.now {
            n.left = true;
            if std::mem::take(&mut n.shown) {
                self.setup.around.front(n.place.window());
            }
        }
        if let Some(h) = &self.hook {
            h.line.say(Word::Open(false));
        }
    }
    fn in_helper(&mut self, menu: u64, node: u32) {
        // SAFETY: no pointers.
        let [shift, ctrl] = [VK_SHIFT, VK_CONTROL].map(|k| self.setup.real && unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        let Some((place, at)) = self.now.as_ref().filter(|n| n.menu == menu).map(|n| (n.place.clone(), n.at)) else { return };
        self.start(Ask::Do { menu, node, at, shift, ctrl }, place, at);
    }
    fn start(&mut self, a: Ask, place: Arc<dyn Place>, at: (i32, i32)) {
        self.now = None;
        if let Some(kid) = self.keeper.act(a) {
            // What opens a window has to be allowed to bring it to the front.
            // SAFETY: no pointers.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            self.doing.insert(kid, (place, at));
        }
        self.idle();
    }

    fn event(&mut self, w: isize, e: Event) {
        let Some(level) = self.levels.iter().position(|l| l.0.window.0 as isize == w) else { return };
        // Before it is on the screen nothing that happens to it counts.
        if !self.now.as_ref().is_some_and(|n| n.shown) {
            return;
        }
        match e {
            Event::Move(x, y) => {
                let p = &mut self.levels[level].0;
                let was = p.at;
                let here = (p.area.x + x, p.area.y + y);
                if self.pointer.replace(here) == Some(here) {
                    return;
                }
                if !p.moved((x, y)) {
                    return;
                }
                let at = p.at;
                self.active = level;
                let now = Instant::now();
                let next = self.levels.get(level + 1).map(|l| (l.0.area, l.1));
                match next {
                    Some((_, from)) if from == at => {
                        // Back on the line that it belongs to.
                        self.turn = None;
                    }
                    Some((area, from)) => {
                        let start = self.turn.as_ref().filter(|t| t.level == level).map(|t| t.from).unwrap_or(if was == from { self.center(level, from) } else { here });
                        let wait = if on_the_way(start, here, area) { WAY } else { HOVER };
                        self.turn = Some(Turn { level, at, when: now + wait, from: start });
                    }
                    None => {
                        let opens = at.and_then(|a| self.levels[level].0.sheet.get(a)).is_some_and(|l| l.opens && !l.off);
                        self.under = None;
                        self.turn = opens.then_some(Turn { level, at, when: now + HOVER, from: here });
                    }
                }
            }
            Event::Leave => {
                // The line stays lit while its menu is there.
                match self.levels.get(level + 1).and_then(|l| l.1) {
                    Some(at) => {
                        self.turn = self.turn.take().filter(|t| t.level != level);
                        self.levels[level].0.light(at);
                    }
                    None => {
                        self.turn = None;
                        self.levels[level].0.left();
                    }
                }
            }
            Event::Down(x, y) => self.levels[level].0.down((x, y)),
            Event::Up(x, y) => {
                if let Some(at) = self.levels[level].0.up((x, y)) {
                    self.press(level, at, false);
                }
            }
            Event::Right(x, y) => self.aside(level, (x, y)),
            Event::Wheel(x, y, by) => {
                self.cut_to(level);
                self.levels[level].0.wheel((x, y), by);
            }
            Event::Key(key, _) => self.key(key),
            Event::Asked => {
                for (at, press) in self.levels[level].0.asked() {
                    if press {
                        self.press(level, at, true);
                    } else {
                        (self.active, self.turn) = (level, None);
                        self.cut_to(level);
                    }
                }
            }
            Event::Away => self.close(false),
            Event::Close => self.close(true),
        }
    }
    fn center(&self, level: usize, at: Option<At>) -> (i32, i32) {
        let r = at.map(|a| self.levels[level].0.line(a)).unwrap_or(self.levels[level].0.area);
        (r.x + r.w / 2, r.y + r.h / 2)
    }
    fn key(&mut self, key: Key) {
        // What comes or goes because of a key moves no hand.
        self.rest();
        let level = self.active.min(self.levels.len() - 1);
        let p = &mut self.levels[level].0;
        match p.sheet.key(p.at, key, level > 0) {
            Step::Go(at) => {
                p.go(at);
                self.turn = None;
                self.cut_to(level);
            }
            Step::Press(at) => self.press(level, at, true),
            Step::Back => {
                let from = self.levels[level].1;
                self.cut_to(level - 1);
                self.active = level - 1;
                if let Some(at) = from {
                    self.levels[level - 1].0.go(at);
                }
            }
            Step::Close => self.close(true),
            Step::Nothing => {}
        }
    }
    /// A right click on an entry: whether it should be there at all.
    fn aside(&mut self, level: usize, p: (i32, i32)) {
        if self.aside || level > 0 {
            return;
        }
        let area = self.levels[level].0.area;
        let Some(at) = self.levels[level].0.hit(p) else { return };
        let Some((key, hidden)) = self.levels[level].0.sheet.get(at).and_then(|l| Some((l.key()?, l.hidden))) else { return };
        // The icons are always the same few.
        if matches!(at, At::Quick(_)) {
            return;
        }
        let line = if hidden { OwnLine::new(Own::ShowAgain(key), "Show again", "show", Spot::Middle) } else { OwnLine::new(Own::Hide(key), "Hide", "hide", Spot::Middle) };
        self.cut_to(level);
        self.turn = None;
        let point = (area.x + p.0, area.y + p.1);
        let (work, k) = screen(point);
        if let Ok(mut q) = self.popup(own_under(&[line]), k, |size| at_point(size, point, work), false) {
            if q.show(point).is_ok() {
                self.levels[level].0.light(at);
                self.levels.push((q, Some(at)));
                self.aside = true;
            }
        }
    }

    /// Once everything that came was looked at: what is due, and when the next thing is.
    fn settle(&mut self) {
        let now = Instant::now();
        if let Some(t) = self.turn.take_if(|t| t.when <= now) {
            if t.level < self.levels.len() {
                self.cut_to(t.level);
                if let Some(at) = t.at {
                    self.open(t.level, at, false);
                }
            }
        }
        if self.linger.is_some_and(|l| l <= now) {
            self.linger = None;
            if self.now.is_none() {
                self.keeper.stop();
            }
        }
        // The menu that waits for it must not be forgotten when the helper is replaced.
        let before = self.keeper.process();
        let kept = self.keeper.tick(now);
        if before != self.keeper.process() {
            match self.now.as_ref().map(|n| (n.menu, n.shown)) {
                Some((m, false)) => self.fail(m),
                Some(_) => self.close(true),
                None => {}
            }
        }
        let next = self.turn.iter().map(|t| t.when).chain(kept).chain(self.linger).min();
        // SAFETY: a timer of our own window.
        unsafe {
            match next {
                Some(t) => {
                    SetTimer(Some(self.window), TIMER, t.saturating_duration_since(now).as_millis() as u32 + 1, None);
                }
                None => {
                    let _ = KillTimer(Some(self.window), TIMER);
                }
            }
        }
    }
    fn pump(&mut self) {
        loop {
            let events = popup::events();
            let mut any = !events.is_empty();
            events.into_iter().for_each(|(w, e)| self.event(w, e));
            while let Ok(n) = self.notes.try_recv() {
                any = true;
                self.note(n);
            }
            if !any || self.over {
                break;
            }
        }
        self.settle();
    }
}
fn paths_as_text(w: &What) -> String {
    let mut seen = HashSet::new();
    let all: Vec<String> = w.paths().into_iter().map(|p| p.to_string_lossy().into_owned()).filter(|p| seen.insert(p.clone())).collect();
    all.join("\r\n")
}

unsafe extern "system" fn procedure(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // Looked at in the loop below, where nothing else is going on.
        WM_NOTE | WM_TIMER => LRESULT(0),
        // SAFETY: as Windows calls it.
        _ => unsafe { DefWindowProcW(w, m, a, l) },
    }
}

/// Runs until [`Door::quit`]. `ready` gets the door before that, on the same thread.
pub fn run(setup: Setup, ready: impl FnOnce(Door)) -> Result<()> {
    let _drawing = prepare_thread()?;
    let mut desk = Desk::new(setup)?;
    if desk.setup.warm {
        desk.keeper.need();
    }
    ready(desk.door.clone());
    let mut m = MSG::default();
    // SAFETY: the messages of this thread.
    unsafe {
        while !desk.over && GetMessageW(&mut m, None, 0, 0).as_bool() {
            let ours = m.hwnd == desk.window && matches!(m.message, WM_NOTE | WM_TIMER);
            DispatchMessageW(&m);
            if ours {
                desk.pump();
            }
        }
        desk.close(false);
        desk.hook = None;
        desk.keeper.stop();
        let _ = DestroyWindow(desk.window);
    }
    Ok(())
}

/// Give the keyboard to a window, although another program has it now. Windows allows that to the program that had the last input, and
/// an empty one from us counts as that.
pub fn front(w: HWND) {
    // SAFETY: one input that moves nothing.
    unsafe {
        if GetForegroundWindow() == w {
            return;
        }
        let nothing = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        let _ = ShowWindow(w, if IsWindowVisible(w).as_bool() { SW_SHOWNA } else { SW_SHOWNOACTIVATE });
        let _ = SetForegroundWindow(w);
    }
}
