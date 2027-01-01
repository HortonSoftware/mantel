//! The one thread that watches the desktop and changes it. It sleeps until Windows tells it something, somebody knocks on its [`Door`], or
//! a window that was asked to go somewhere has had its time. While nothing is arranged it does not listen to Windows at all.
use crate::bubble::Bubble;
use crate::engine::{Engine, Id, Saved, Step, View};
use crate::geom::Way;
use crate::keys::{self, Keys};
use crate::scene::Scene;
use crate::store::Store;
use crate::world::World;
use mantel_kit::corners::shape;
use mantel_protocol::look::Look;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

type Job = Box<dyn FnOnce(&mut Desk) + Send>;

/// Reaches the thread from any other.
#[derive(Clone)]
pub struct Door {
    to: Arc<Mutex<Sender<Option<Job>>>>,
    window: isize,
}
impl Door {
    fn send(&self, j: Option<Job>) {
        // If it is gone, the program is ending.
        if self.to.lock().unwrap_or_else(|e| e.into_inner()).send(j).is_ok() {
            // SAFETY: no pointers.
            let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
    pub fn ask(&self, f: impl FnOnce(&mut Desk) + Send + 'static) {
        self.send(Some(Box::new(f)));
    }
    pub fn quit(&self) {
        self.send(None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Grab(Id),
    Drop(Id),
    /// Some window came, went, or is another one in front.
    Changed,
    /// One of ours is not where it was, or the one in hand.
    Moved,
    /// Win and an arrow, over this window. With Shift: to another screen.
    Press(Id, Way, bool),
    /// Held or not, while one is in hand.
    Shift(bool),
    /// Screens, or what the bar takes of them. So long it takes until that has settled, in milliseconds.
    Screens(u64),
    Sleep,
}
thread_local! {
    static INBOX: RefCell<Vec<What>> = const { RefCell::new(vec![]) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    /// The windows that we know. Of others only those matter that could take part.
    static KNOWN: RefCell<HashSet<Id>> = RefCell::default();
}
fn tell(w: What) {
    let first = INBOX.with_borrow_mut(|i| {
        let first = i.is_empty();
        if i.last() != Some(&w) {
            i.push(w);
        }
        first
    });
    if first {
        // SAFETY: no pointers.
        let _ = unsafe { PostMessageW(Some(HWND(WINDOW.get() as _)), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

const LOOK: usize = 1;
const AGAIN: usize = 2;
/// Whether a window that is in hand and does not move is still in hand.
const HAND: usize = 3;
/// So long after one that could not draw no new one is tried, unless somebody drags.
const DRAW: u64 = 5_000;
/// Several things happen at once when a window opens.
const SOON: u64 = 60;

struct Hook(HWINEVENTHOOK);
impl Hook {
    fn new(from: u32, to: u32, thread: u32) -> Hook {
        // SAFETY: the function lives as long as the program, and is called on this thread only.
        Hook(unsafe { SetWinEventHook(from, to, None, Some(heard), 0, thread, WINEVENT_OUTOFCONTEXT) })
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: it is ours, and of this thread.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

pub struct Desk {
    pub engine: Engine,
    /// The programs that always float.
    pub floats: Vec<String>,
    pub world: Box<dyn World>,
    store: Store,
    /// Called after everything that may have changed something.
    told: Box<dyn Fn(&mut Desk)>,
    asks: Receiver<Option<Job>>,
    window: HWND,
    hooks: Vec<Hook>,
    /// By thread: that one of its windows has moved. Of everything else, such as each movement of the pointer, we hear nothing.
    moves: HashMap<u32, Hook>,
    look_set: bool,
    /// Before this nothing is looked at.
    quiet: u64,
    /// The settings have come.
    ready: bool,
    /// What is shown for the window in hand.
    pub scene: Option<Scene>,
    /// The window in hand is followed.
    follows: bool,
    /// It was taken with the mouse. Once the button is up, Shift does not matter any more.
    by_mouse: bool,
    bubble: Option<Bubble>,
    bubble_at: u64,
    keys: Option<Keys>,
    /// How the bar looks.
    look: Option<Look>,
    /// The person has the panel of the bar open.
    pub open: bool,
}

pub fn now() -> u64 {
    // SAFETY: no pointers.
    unsafe { GetTickCount64() }
}

impl Desk {
    /// On the thread that will run it.
    pub fn new(world: Box<dyn World>, store: Store, saved: Saved) -> Result<(Desk, Door)> {
        // SAFETY: the window belongs to this thread, and goes with it.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: w!("Mantel.Tiling.Desk"), ..Default::default() };
            RegisterClassW(&class);
            // Never shown. One only for messages would not hear that screens change.
            let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
            WINDOW.set(window.0 as isize);
            let (to, asks) = channel();
            let mut engine = Engine::new(saved);
            engine.see_screens(now(), world.screens());
            let door = Door { to: Arc::new(Mutex::new(to)), window: window.0 as isize };
            let d = Desk {
                engine,
                floats: vec![],
                world,
                store,
                told: Box::new(|_| {}),
                asks,
                window,
                hooks: vec![],
                moves: HashMap::new(),
                look_set: false,
                quiet: 0,
                ready: false,
                scene: None,
                follows: false,
                by_mouse: false,
                bubble: None,
                bubble_at: 0,
                keys: None,
                look: None,
                open: false,
            };
            Ok((d, door))
        }
    }
    pub fn on_change(&mut self, f: impl Fn(&mut Desk) + 'static) {
        self.told = Box::new(f);
        self.tell();
    }
    /// Shows the bar how it is.
    pub fn tell(&mut self) {
        let f = std::mem::replace(&mut self.told, Box::new(|_| {}));
        f(self);
        self.told = f;
    }

    /// Until somebody asks it to quit. The windows stay where they are, with the corners that Windows gives them.
    pub fn run(mut self) {
        // SAFETY: the message lives through every call.
        unsafe {
            let mut m = MSG::default();
            'all: while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_TIMER && m.hwnd == self.window {
                    let _ = KillTimer(Some(self.window), m.wParam.0);
                    self.look_set &= m.wParam.0 != LOOK;
                    if m.wParam.0 == HAND {
                        self.still_in_hand();
                    } else {
                        self.look();
                    }
                } else {
                    DispatchMessageW(&m);
                }
                while let Ok(a) = self.asks.try_recv() {
                    match a {
                        Some(job) => job(&mut self),
                        None => break 'all,
                    }
                }
                for w in INBOX.take() {
                    self.hear(w);
                }
            }
            // Nobody is left to change their corners, so these are as Windows has them again.
            let round: Vec<Step> = self.engine.arranged().into_iter().map(|id| Step::Round(id, false)).collect();
            self.world.run(&round);
            self.deaf();
            WINDOW.set(0);
            let _ = DestroyWindow(self.window);
        }
    }

    fn hear(&mut self, w: What) {
        match w {
            What::Grab(id) => {
                if let Some(r) = self.world.place(id) {
                    let new = self.engine.floats(id).is_none();
                    if new && self.ready && self.watching() && now() >= self.quiet {
                        // Pulled out of another window it is in hand before anybody has looked at it.
                        let v = self.view();
                        self.engine.see(now(), v);
                    }
                    if new {
                        self.engine.grab_new(id, r);
                    } else {
                        self.engine.grab(id, r);
                    }
                    (self.by_mouse, self.follows) = (self.world.pressed(), false);
                    self.follow();
                }
            }
            What::Drop(id) if self.engine.grabbed() == Some(id) => self.dropped(),
            What::Drop(_) | What::Changed => self.soon(SOON),
            What::Moved if self.engine.grabbed().is_none() => self.soon(2 * SOON),
            What::Moved => self.in_hand(None),
            What::Shift(on) => self.shift(on),
            What::Press(id, way, far) => self.press(id, way, far),
            What::Screens(ms) => {
                self.engine.shaken = true;
                self.quiet = if self.quiet == u64::MAX { now() } else { self.quiet }.max(now() + ms);
                self.timer(LOOK, ms);
            }
            What::Sleep => self.quiet = u64::MAX,
        }
    }
    /// Win and an arrow over a window that is arranged.
    pub fn press(&mut self, id: Id, way: Way, far: bool) {
        self.change(|e| e.go(id, way, far));
    }
    /// From now on the movements of the one in hand are heard, also if it floats.
    fn follow(&mut self) {
        if !self.follows && self.world.real() && self.engine.grabbed().is_some_and(|id| self.engine.floats(id).is_some()) {
            self.follows = true;
            self.listen();
            keys::drag(true);
            self.draw(0);
            if let Some(b) = &self.bubble {
                b.look(self.look);
            }
            // It may have moved already, and be held still now.
            self.in_hand(None);
        }
    }
    /// There is a bubble. One that could not draw, such as right after Windows was started, is replaced after so long.
    fn draw(&mut self, after: u64) {
        if self.bubble.as_ref().is_none_or(|b| b.over() && now() >= self.bubble_at + after) {
            (self.bubble, self.bubble_at) = (Some(Bubble::start()), now());
        }
    }
    /// Shift went down or up while a window is in hand.
    pub fn shift(&mut self, on: bool) {
        // People let go of both at once, and we may hear of Shift first.
        if !self.by_mouse || self.world.pressed() {
            self.in_hand(Some(on));
        }
    }
    /// The window in hand has moved, or Shift has. The key itself knows sooner than Windows whether it is held.
    fn in_hand(&mut self, shift: Option<bool>) {
        let Some(id) = self.engine.grabbed() else { return };
        let shift = shift.or(self.engine.shifted().filter(|_| self.by_mouse && !self.world.pressed()));
        let hand = self.world.hand(id).map(|h| crate::engine::Hand { shift: shift.unwrap_or(h.shift), ..h });
        let scene = hand.and_then(|h| self.engine.scene(&h));
        self.show(scene);
        if self.scene.is_some() {
            self.timer(HAND, 1_000);
        }
    }
    fn show(&mut self, scene: Option<Scene>) {
        // Most steps of the pointer change nothing.
        if scene == self.scene {
            return;
        }
        if let Some(b) = &self.bubble {
            b.scene(scene.clone());
        }
        self.scene = scene;
    }
    /// One that hangs does not say that it was let go of. What is shown must not stay on the screen until it does.
    fn still_in_hand(&mut self) {
        let Some(id) = self.engine.grabbed() else { return };
        if self.world.hangs(id) {
            self.show(None);
        } else if !self.world.in_hand(id) {
            return self.dropped();
        }
        self.timer(HAND, 1_000);
    }
    fn timer(&mut self, which: usize, ms: u64) {
        self.look_set |= which == LOOK;
        // SAFETY: the window is ours.
        unsafe { SetTimer(Some(self.window), which, ms.clamp(10, 60_000) as u32, None) };
    }
    fn soon(&mut self, ms: u64) {
        // Not pushed further away by the next event, or a busy desktop would never be looked at.
        if !self.look_set {
            self.timer(LOOK, ms);
        }
    }

    fn watching(&self) -> bool {
        self.engine.any_on() || !self.engine.arranged().is_empty()
    }
    fn view(&mut self) -> View {
        let known: HashSet<Id> = self.engine.known().collect();
        self.world.view(&self.floats, &known)
    }
    fn dropped(&mut self) {
        // Before the look, which takes a while.
        let hand = self.engine.grabbed().and_then(|id| self.world.hand(id));
        keys::drag(false);
        self.show(None);
        let mut v = self.view();
        if let Some(h) = hand {
            (v.pointer, v.shift) = (h.pointer, h.shift);
        }
        self.engine.drop(now(), v);
        self.finish();
    }
    /// Something may be different.
    fn look(&mut self) {
        if now() < self.quiet {
            if self.quiet != u64::MAX {
                self.timer(LOOK, self.quiet - now());
            }
            return;
        }
        if !self.ready || !self.watching() {
            // Only the bar wants to know which screens there are.
            self.engine.shaken &= !self.ready;
            self.engine.see_screens(now(), self.world.screens());
            return self.tell();
        }
        // The end of it was missed, for example because the program is gone.
        if self.engine.grabbed().is_some_and(|id| !self.world.in_hand(id)) {
            return self.dropped();
        }
        let v = self.view();
        self.engine.see(now(), v);
        self.engine.shaken &= self.engine.held() || self.engine.grabbed().is_some();
        self.finish();
        self.follow();
        if self.scene.is_some() {
            // One that was opened meanwhile may be in the picture now.
            self.in_hand(None);
        }
    }
    /// Something the person or another module wants, on the desktop as it is now.
    pub fn change<T>(&mut self, f: impl FnOnce(&mut Engine) -> T) -> T {
        let v = self.view();
        self.engine.see(now(), v);
        let t = f(&mut self.engine);
        self.finish();
        t
    }
    /// The bar looks like this now. The windows that are arranged become as round as it is, without a look at the desktop.
    pub fn dress(&mut self, look: Option<Look>) {
        let of = |l: Option<Look>| l.map_or(100, |l| l.corners);
        let (was, now) = (of(self.look), of(look));
        self.look = look;
        self.world.corners(now);
        // There are only three shapes, and a slider has many more steps.
        if shape(was) != shape(now) {
            let steps: Vec<Step> = self.engine.arranged().into_iter().map(|id| Step::Round(id, true)).collect();
            if !steps.is_empty() {
                self.world.run(&steps);
            }
        }
    }
    /// The settings are there, or have changed.
    pub fn settle(&mut self) {
        self.ready = true;
        self.look();
    }

    fn finish(&mut self) {
        let steps = self.engine.steps();
        if !steps.is_empty() {
            self.world.run(&steps);
        }
        self.listen();
        // The windows have been told already, and nobody waits for the bubble.
        let new = self.engine.arrivals();
        if let Some(b) = self.bubble.as_ref().filter(|_| !new.is_empty()) {
            b.look(self.look);
            new.into_iter().for_each(|a| b.arrive(a));
        }
        if let Some(t) = self.engine.again() {
            self.timer(AGAIN, t.saturating_sub(now()) + 10);
        }
        self.store.save(&self.engine.saved());
        self.tell();
    }
    fn deaf(&mut self) {
        (self.hooks, self.moves, self.bubble, self.keys) = (vec![], HashMap::new(), None, None);
        // It went with the bubble.
        self.scene = None;
        keys::arranged(&[]);
    }
    fn listen(&mut self) {
        if !self.world.real() {
            return;
        }
        if !self.watching() {
            return self.deaf();
        }
        // Not only when there is something to show: until it can draw, the first new window would long be in its place.
        self.draw(DRAW);
        if self.world.keys() {
            let keyed = self.engine.keyed();
            keys::arranged(&keyed);
            // Shift also counts for the first one that is dropped on an empty screen.
            if self.engine.arranged().is_empty() && self.engine.grabbed().is_none() {
                self.keys = None;
            } else if self.keys.is_none() || std::mem::take(&mut self.engine.missed) {
                // Windows drops a hook that was too slow and says nothing.
                self.keys = Keys::start(self.window.0 as isize);
            }
        }
        if self.hooks.is_empty() {
            let of = |from, to| Hook::new(from, to, 0);
            self.hooks = vec![
                of(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
                of(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
                of(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                of(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
                of(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ];
            // What happened between the look and the hooks.
            self.soon(SOON);
        }
        KNOWN.set(self.engine.known().collect());
        let threads: HashSet<u32> = self.engine.arranged().into_iter().chain(self.engine.grabbed()).map(|id| self.world.thread(id)).filter(|t| *t != 0).collect();
        self.moves.retain(|t, _| threads.contains(t));
        for t in threads {
            self.moves.entry(t).or_insert_with(|| Hook::new(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, t));
        }
    }
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
        return;
    }
    let id = h.0 as Id;
    let known = || KNOWN.with_borrow(|k| k.contains(&id));
    // Menus, tooltips and the parts of windows come and go all the time. SAFETY: no pointers.
    let sizable = || unsafe { GetWindowLongPtrW(h, GWL_STYLE) as u32 & (WS_THICKFRAME.0 | WS_CHILD.0) == WS_THICKFRAME.0 };
    tell(match event {
        EVENT_SYSTEM_MOVESIZESTART => What::Grab(id),
        EVENT_SYSTEM_MOVESIZEEND => What::Drop(id),
        EVENT_OBJECT_LOCATIONCHANGE if known() => What::Moved,
        // Also programs over the whole screen, which have no such frame.
        EVENT_SYSTEM_FOREGROUND => What::Changed,
        EVENT_OBJECT_LOCATIONCHANGE => return,
        _ if known() || sizable() => What::Changed,
        _ => return,
    });
}

unsafe extern "system" fn proc(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        keys::PRESSED => tell(What::Press(lp.0, keys::WAYS[wp.0 % 4], wp.0 >= 4)),
        keys::SHIFT => tell(What::Shift(wp.0 != 0)),
        WM_DISPLAYCHANGE => tell(What::Screens(1500)),
        WM_SETTINGCHANGE if [SPI_SETWORKAREA.0, SPI_SETLOGICALDPIOVERRIDE.0].contains(&(wp.0 as u32)) => tell(What::Screens(300)),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMSUSPEND => tell(What::Sleep),
        WM_POWERBROADCAST if wp.0 as u32 == PBT_APMRESUMEAUTOMATIC => tell(What::Screens(2500)),
        _ => {}
    }
    // SAFETY: as it came.
    unsafe { DefWindowProcW(w, m, wp, lp) }
}
