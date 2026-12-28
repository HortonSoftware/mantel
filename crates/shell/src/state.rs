//! Everything the interface can show, and everything it can ask for.
use mantel_protocol::message::ItemRef;
use smooth_compose::Bitmap;
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Agents, AppsOn, Config, Island};
use smooth_core::date::{minutes, Date};
use smooth_core::edit::TextBox;
use smooth_core::ext::item::{Action, Item, Items, Notice, NoticeButton, NoticeField, Part, Row, Urgency};
use smooth_core::ext::{flat, Ask, Modules};
use smooth_core::feeds::{Town, Weather};
use smooth_core::i18n::tr;
use smooth_core::ics::Event;
use smooth_core::notices::{Entry, Notices, Other};
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::Plan;
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    Start,
    Code,
    /// What was copied, to choose from.
    Clips,
    /// The screenshot that was just taken.
    Shot,
    Switcher,
    Quick(Quick),
    Widget(Island),
    Weather,
    /// The windows of one app.
    Windows(String),
    /// One of them, taken from there by the pointer.
    Carried(isize),
    Menu(Menu),
    Tip(String),
    Settings(Page),
    Welcome(u8),
    /// A panel of a module.
    Module(ItemRef),
    /// The pill with everything its activity has to say.
    Grown,
    /// A notification that came out, and the button that takes all of them down.
    Card(u64),
    ClearCards,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Main,
    Tray,
    Wifi,
    Bluetooth,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    StartApp(String),
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    Power,
    /// The languages to choose from.
    Language,
    Stash(u64),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
    /// Asks before a module does something that cannot be undone.
    Sure(Ask),
    /// The choices of a setting: module and key.
    Setting(String, String),
    /// What can be done with a shortcut: module and id.
    Shortcut(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    Home,
    Search,
    Alerts,
    Keys,
    Ai,
    Feeds,
    Modules,
    Privacy,
    About,
}
impl Page {
    pub const ALL: [Page; 12] = [Page::General, Page::Look, Page::Bar, Page::Home, Page::Search, Page::Alerts, Page::Keys, Page::Ai, Page::Feeds, Page::Modules, Page::Privacy, Page::About];
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
    Module(ItemRef),
}

/// Each test has a thread of its own. When the last one that uses Windows Runtime ends, Windows unloads its libraries, but the
/// next test still has the way into them that was kept. In the bar the main thread is there for as long as the program.
#[cfg(test)]
fn stay_loaded() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: no pointers. It is never given back, so it lasts until the tests end.
    ONCE.call_once(|| drop(unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }));
}

/// A screen that is plugged in, for the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    pub id: isize,
    /// What it is remembered by.
    pub key: String,
    pub model: String,
    pub main: bool,
    pub bar: bool,
    pub at: smooth_core::Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Search,
    Todo,
    Agenda,
    Timer,
    WifiPassword,
    Town,
    Github,
    Calendar,
    /// A file or address with limits.
    Limits,
    Name,
    Font,
    Filter,
    /// The search in what was copied.
    Clips,
    /// The search in the settings.
    Settings,
    /// The setting of a module that `State::editing` names.
    Module,
    /// What a button of a notice asks for; see [`typed`].
    Typed(u64),
    /// A line to write in, or the title of a row, in what a module shows; see [`part_field`].
    Part(u64),
}

/// The field of a button. Text that was begun belongs to what the module says it is for, and to nothing else.
pub fn typed(at: &ItemRef, f: &NoticeField) -> Field {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    (&at.module, &at.item, &f.id).hash(&mut h);
    Field::Typed(h.finish())
}
/// The same for a field in a panel, and with `edit` for a title that is written anew.
pub fn part_field(at: &ItemRef, edit: bool, id: &str) -> Field {
    Field::Part(number(&(&at.module, &at.item, edit, id)))
}
fn number(of: &impl std::hash::Hash) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}
/// Which day of a module this is. It has no id, but what it changes is said by its action.
pub fn day_key(module: &str, a: &Action) -> u64 {
    number(&(module, &a.command, a.input.to_string()))
}
/// A row in what a module shows, by the list it is in.
pub fn row_key(at: &ItemRef, list: &str, id: &str) -> u64 {
    number(&(&at.module, &at.item, list, id)).max(1)
}
/// A field in what a module shows.
pub struct Written<'a> {
    pub at: ItemRef,
    pub label: &'a str,
    pub action: &'a Action,
    /// What was in it at first, if it is the title of a row.
    pub was: Option<&'a str>,
}
/// The month that is open to choose a day of a module from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picking {
    pub day: u64,
    /// Any day of it.
    pub month: Date,
}
/// What became of the text of such a field.
#[derive(Clone, Debug, Default)]
pub struct Sent {
    /// It is on its way.
    pub ask: Option<Ask>,
    /// Why it is still there.
    pub why: Option<String>,
}
/// An event that goes to a module.
#[derive(Clone, Debug, Default)]
pub struct Adding {
    /// As it was typed.
    text: String,
    /// It is on its way.
    ask: Option<Ask>,
    why: Option<String>,
}
/// One line of a day in the calendar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Planned {
    /// Local seconds. All day: that day.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    /// Where it is, or which calendar it is in.
    pub place: String,
    /// Its place among those that are kept here.
    pub own: Option<usize>,
    pub open: Option<Ask>,
    pub delete: Option<Ask>,
}
/// Fields that keep their text while they are closed.
const BEGUN: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Slide {
    Volume,
    Brightness(isize),
    App(String),
    Seek,
    Tint,
    IconSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    SignOut,
    Restart,
    ShutDown,
}

/// A change to the settings.
pub type Change = Rc<dyn Fn(&mut Config)>;

/// Which programs of Claude tell its limits. Claude Code has to be connected; the app is read as well then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Claude {
    Off,
    App,
    Code,
}

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    Windows(String),
    Launch(String),
    Admin(String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    EndTask(String),
    EndProcess(u32),
    Window(isize),
    ShowDesktop,
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Tab(Tab),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    Sort(Sort),
    /// Draw on a picture.
    Edit(String),
    TodoDone(usize),
    TodoDelete(usize),
    NoteOpen(u32),
    /// Show a thread of T3 Code.
    Agent(String),
    NoteDismiss(u32),
    /// Something was clicked on the card with this number.
    Card(u64, Tap),
    NotesClear,
    /// A click on a notice of a module, or on one of its buttons.
    Notice(ItemRef, Option<Ask>),
    NoticeDismiss(ItemRef),
    /// Out of the bar to where a notice leads. With a version, that one of it is settled then.
    Lead(ItemRef, Lead, Option<Version>),
    /// All of the text of one line in the list, or as little as before.
    Unfold(Entry),
    CopyCode,
    Day(Date),
    Month,
    /// The events of the day from this one on.
    Further(usize),
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    Bluetooth(bool),
    Connect(String, bool),
    Disconnect,
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    Url(String),
    Reveal(String),
    Copy(String),
    Town(Town),
    Set(Change),
    Autostart(bool),
    Claude(Claude),
    ColorPicker,
    /// Look for a newer version now.
    CheckNow,
    /// Install the newer version.
    Update,
    Quit,
    RestartExplorer,
    /// Something a module can do.
    Ask(Ask),
    /// The same, after the question.
    Sure(Ask),
    /// The same once the window that was in front is there again, because it may be about that.
    Press(Ask),
    /// Show where this is set: module and key, or without a key the switch of the module.
    Find(String, Option<String>),
    /// Start Core, which is not there.
    StartCore,
    /// Type a new value for a setting of a module.
    EditSetting(String, String),
    /// Write the title of a row anew.
    Write(Field),
    /// Open the month for a day, turn its pages, or close it.
    Pick(Option<Picking>),
    /// The next keys are for this shortcut.
    Hear(String, String),
}

/// A shortcut that waits for its new keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Hearing {
    pub module: String,
    pub id: String,
    /// The last ones cannot be had.
    pub unfit: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum IconRef {
    Glyph(char),
    App(String),
    File(String),
}

#[derive(Clone)]
pub struct Hit {
    pub title: String,
    pub sub: String,
    pub icon: IconRef,
    pub act: Act,
    pub kind: std::borrow::Cow<'static, str>,
    /// Further things to do: glyph, name, action.
    pub more: Vec<(char, &'static str, Act)>,
    pub score: i32,
    /// A command or a setting of a module. These stand below what programs and files offer.
    pub offer: bool,
}

#[derive(Clone, Debug)]
pub struct Timer {
    pub total: i64,
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| self.ends.saturating_duration_since(Instant::now()))
    }
}

/// A notification that is out for a few seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// From 1 to `MOST_CARDS`, then from 1 again.
    pub no: u64,
    pub note: os::notify::Note,
    /// Where a click leads.
    pub to: To,
    /// What a module has to say, as it is now.
    pub notice: Option<Notice>,
}
/// Screen readers have only so many numbers for what is on a screen.
pub const MOST_CARDS: u64 = 1000;
/// Out at the same time. The stack itself shows fewer.
const CARDS_OUT: usize = 12;
impl Card {
    pub fn buttons(&self) -> &[smooth_core::ext::item::NoticeButton] {
        self.notice.as_ref().map_or(&[], |n| &n.buttons)
    }
}
/// The first place of a notice that is there.
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    App(String),
    Link(String),
}
/// A notice as it was clicked. Its time alone does not say enough: an app may put new words into a notification without being noticed.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    time: u64,
    title: String,
    text: String,
}
impl Version {
    pub fn of(n: &Notice) -> Version {
        Version { time: n.time, title: n.title.clone(), text: n.text.clone().unwrap_or_default() }
    }
    /// A module may shorten a long text when it has more to say elsewhere.
    fn same(&self, o: &Version) -> bool {
        let starts = |a: &str, b: &str| a.strip_suffix('\u{2026}').is_some_and(|a| b.starts_with(a));
        (self.time, &self.title) == (o.time, &o.title) && (self.text == o.text || starts(&self.text, &o.text) || starts(&o.text, &self.text))
    }
}
/// The parts of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    Open,
    Dismiss,
    Button(usize),
}
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    /// Whoever sent it.
    Sender,
    /// A thread of T3 Code.
    Thread(String),
    /// A notice of a module.
    Notice(ItemRef),
    /// This module is new here and still has to be switched on.
    Meet(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub digits: String,
    pub from: String,
    pub copied: bool,
    pub until: Instant,
}

/// A screenshot the pill has on offer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: u64,
    pub until: Instant,
    /// Its picture is still on the way there.
    pub away: bool,
}

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    Shot,
    Code,
    Timer,
    Media,
    /// When it starts, and its title.
    Next(i64, String),
    /// Something going on in a module.
    Module(ItemRef),
    Idle,
}

pub struct State {
    pub cfg: Config,
    pub ext: Modules,
    /// The urgent activity that brought the pill out, and until when.
    pub called: Option<(ItemRef, Instant)>,
    pub look: os::util::SystemLook,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    pub names: HashMap<String, String>,
    pub active: isize,
    pub attention: HashSet<isize>,
    pub tasks: Vec<Task>,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    pub traffic: VecDeque<(f32, f32)>,
    pub top: Vec<os::stats::Process>,

    pub notes: Vec<os::notify::Note>,
    pub notes_denied: bool,
    pub notices: Notices,
    /// Those of Windows and of the modules, as they are shown.
    pub history: Vec<Entry>,
    /// The oldest first.
    pub cards: Vec<Card>,
    /// The line of `history` that shows all of its text.
    pub whole: Option<Entry>,
    /// Those that left the stack last. A click can be heard of after the card has gone because of it.
    past: Vec<Card>,
    last_card: u64,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    /// The app that the wheel has just made louder or quieter, and until when its icon says so.
    pub app_level: Option<(String, f32, Instant)>,
    pub tray: Vec<os::tray::Icon>,

    pub weather: Option<Weather>,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    pub wallpaper: Option<Rc<Bitmap>>,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    /// The first event of that day in the list.
    pub further: usize,
    pub adding: Adding,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub sent: BTreeMap<Field, Sent>,
    pub picking: Option<Picking>,
    /// The rows of modules where the pointer and the keyboard are, or 0.
    pub over: [u64; 2],
    pub paper: Option<crate::paper::Paper>,
    pub results: Vec<Hit>,
    pub looking: smooth_core::looking::Looking,
    /// The last files that came: with words that begin so, and with those letters somewhere else. The next letter chooses among them.
    pub near: Vec<os::files::Hit>,
    pub within: Vec<os::files::Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    pub screen_day: i64,
    pub wifi_ask: Option<String>,
    pub switch: Vec<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    /// All screens, also those without a bar.
    pub desk: Vec<Screen>,
    pub claude_ready: bool,
    pub autostart: bool,
    /// A trial by `scripts/try.ps1`: whatever would still be there after it is not offered.
    pub tried: bool,
    /// Installed by `mantel-setup`, which can also bring a newer version.
    pub installed: bool,
    pub newer: Option<String>,
    pub updating: bool,
    pub looking_for_newer: crate::versions::Looking,
    /// Core stands beside this program and can be started.
    pub core_beside: bool,
    /// Module and key.
    pub editing: Option<(String, String)>,
    pub hearing: Option<Hearing>,
    /// What the settings of the modules were opened for: module and key.
    pub at: Option<(String, Option<String>)>,
}

impl State {
    pub fn new(cfg: Config, look: os::util::SystemLook) -> State {
        #[cfg(test)]
        stay_loaded();
        let accent = smooth_core::color::rgb(0x7aa2f7);
        let now = os::util::local_now();
        State {
            ext: Modules::default(),
            called: None,
            pal: Palette::new(true, accent, cfg.look.tint),
            cfg,
            look,
            accent,
            now,
            user: String::new(),
            apps: vec![],
            wins: vec![],
            owner: Default::default(),
            names: Default::default(),
            active: 0,
            attention: Default::default(),
            agents: None,
            tasks: vec![],
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            battery: None,
            screens: vec![],
            mode: None,
            plans: vec![],
            in_use: Default::default(),
            stats: Default::default(),
            cpu: Default::default(),
            traffic: Default::default(),
            top: vec![],
            notes: vec![],
            notes_denied: false,
            notices: Notices::default(),
            history: vec![],
            whole: None,
            cards: vec![],
            past: vec![],
            last_card: 0,
            code: None,
            shot: None,
            volume_until: None,
            app_level: None,
            tray: vec![],
            weather: None,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            accounts: vec![],
            found: Default::default(),
            github: vec![],
            wallpaper: None,
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            further: 0,
            adding: Default::default(),
            drafts: Default::default(),
            field: None,
            sent: Default::default(),
            picking: None,
            over: [0; 2],
            paper: None,
            results: vec![],
            looking: Default::default(),
            near: vec![],
            within: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            screen_day: 0,
            wifi_ask: None,
            switch: vec![],
            monitor: 0,
            main: 0,
            desk: vec![],
            claude_ready: false,
            autostart: false,
            tried: false,
            installed: false,
            newer: None,
            updating: false,
            looking_for_newer: Default::default(),
            core_beside: false,
            editing: None,
            hearing: None,
            at: None,
        }
    }
    pub fn today(&self) -> Date {
        Date::of(self.now)
    }
    pub fn h24(&self) -> bool {
        use smooth_core::config::Clock;
        match self.cfg.general.clock {
            Clock::Auto => self.look.h24,
            Clock::H24 => true,
            Clock::H12 => false,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.draft(Field::Clips).trim().is_empty()).unwrap_or(0)
    }
    /// The button that asks for this text, as long as there is one.
    pub fn asks(&self, f: Field) -> Option<(ItemRef, &NoticeButton)> {
        self.ext.notices().find_map(|(at, n)| {
            let b = n.buttons.iter().find(|b| b.field.as_ref().is_some_and(|x| typed(&at, x) == f))?;
            Some((at, b))
        })
    }
    /// The field that this press has to open before anything is asked.
    pub fn asks_first(&self, at: &ItemRef, ask: &Ask) -> Option<Field> {
        let b = self.notice(at)?.buttons.iter().find(|b| Ask::new(&at.module, &b.label, &b.action) == *ask)?;
        b.field.as_ref().map(|f| typed(at, f))
    }
    /// The button of a notice whose field is on show: somebody types there, or has left text in it.
    pub fn answering<'n>(&self, at: &ItemRef, n: &'n Notice) -> Option<(Field, &'n NoticeButton)> {
        let mut all = n.buttons.iter().filter_map(|b| Some((typed(at, b.field.as_ref()?), b)));
        all.find(|(f, _)| self.field == Some(*f) || !self.draft(*f).is_empty())
    }
    /// What to ask for the text of this field. Never twice: only what has ended can be asked again.
    pub fn send_typed(&mut self, f: Field) -> Option<Ask> {
        let text = self.draft(f).trim().to_string();
        if text.is_empty() || self.sent.get(&f).is_some_and(|s| s.ask.is_some()) {
            return None;
        }
        let ask = match f {
            Field::Part(_) => {
                let w = self.written(f)?;
                Ask::with(&w.at.module, w.label, w.action, text.into())
            }
            _ => {
                let (at, b) = self.asks(f)?;
                Ask::with(&at.module, &b.label, &b.action, text.into())
            }
        };
        self.sent.insert(f, Sent { ask: Some(ask.clone()), why: None });
        Some(ask)
    }
    /// The field in a panel or a tab, as long as there is one.
    pub fn written(&self, f: Field) -> Option<Written<'_>> {
        self.ext.pages().find_map(|(at, parts)| {
            let (label, action, was) = flat(parts).into_iter().find_map(|p| match p {
                Part::Field { id, label, action } if part_field(&at, false, id) == f => Some((label, action, None)),
                Part::Row(r) => r.edit.as_ref().filter(|e| part_field(&at, true, &e.id) == f).map(|e| (&e.label, &e.action, Some(e.text.as_str()))),
                _ => None,
            })?;
            Some(Written { at, label, action, was })
        })
    }
    /// Whether the title of a row is open: somebody writes there, or it could not be saved.
    pub fn writing(&self, f: Field) -> bool {
        self.field == Some(f) || self.sent.get(&f).is_some_and(|s| s.why.is_some())
    }
    fn opened(&self, at: &ItemRef, r: &Row) -> bool {
        r.edit.as_ref().is_some_and(|e| self.field == Some(part_field(at, true, &e.id)))
    }
    /// Whether this ticks the row whose title is open. A row that is done has no title to write, so what was typed has to go first.
    pub fn ticks_open(&self, a: &Ask) -> bool {
        let ticks = |at: &ItemRef, r: &Row| r.check.as_ref().is_some_and(|k| Ask::with(&at.module, &r.title, &k.action, (!k.on).into()) == *a);
        self.ext.pages().any(|(at, parts)| flat(parts).into_iter().any(|p| matches!(p, Part::Row(r) if self.opened(&at, r) && ticks(&at, r))))
    }
    /// How many titles of its list stand before the one that is open.
    pub fn open_place(&self) -> Option<usize> {
        self.ext.pages().find_map(|(at, parts)| {
            let mut lists = std::iter::once(parts).chain(parts.iter().filter_map(|p| if let Part::Section(s) = p { Some(&s.parts[..]) } else { None }));
            lists.find_map(|l| l.iter().filter_map(|p| if let Part::Row(r) = p { r.edit.as_ref().map(|_| r) } else { None }).position(|r| self.opened(&at, r)))
        })
    }
    /// Opens the title of a row, with what was begun there or else as it is, to be replaced at once.
    pub fn write(&mut self, f: Field) {
        if self.draft(f).is_empty() {
            let mut t = TextBox::new(self.written(f).and_then(|w| w.was).unwrap_or_default());
            t.select_all();
            self.drafts.insert(f, t);
        }
    }
    /// The title goes back to what it was. What is on its way already cannot be taken back.
    pub fn unwrite(&mut self, f: Field) {
        if self.sent.get(&f).is_none_or(|s| s.ask.is_none()) {
            self.sent.remove(&f);
            self.drafts.remove(&f);
        }
    }
    /// The title of a row is left, or Enter was pressed in it: what to ask for. Without anything new it is as it was.
    pub fn written_anew(&mut self, f: Field) -> Option<Ask> {
        let text = self.draft(f).trim().to_string();
        let was = self.written(f)?.was?.trim().to_string();
        if text.is_empty() || text == was {
            self.unwrite(f);
            return None;
        }
        self.send_typed(f)
    }
    /// The way back in what this shows, if a section of it has one.
    pub fn way_back(&self, w: &What) -> Option<Ask> {
        let at = match (w, &self.tab) {
            (What::Module(at), _) | (What::Home, Tab::Module(at)) => at,
            _ => return None,
        };
        let (_, parts) = self.ext.pages().find(|(r, _)| r == at)?;
        parts.iter().find_map(|p| if let Part::Section(s) = p { s.back.as_ref() } else { None }).map(|a| Ask::new(&at.module, tr("Back"), a))
    }
    /// After new items: what was open there may be gone.
    pub fn forget_parts(&mut self) {
        if self.field.is_some_and(|f| matches!(f, Field::Part(_)) && self.written(f).is_none()) {
            self.field = None;
        }
        let there = |k: u64| self.ext.pages().any(|(at, parts)| flat(parts).into_iter().any(|p| matches!(p, Part::Day { action, .. } if day_key(&at.module, action) == k)));
        if self.picking.is_some_and(|p| !there(p.day)) {
            self.picking = None;
        }
    }
    /// A command has ended. Returns the field it came from.
    pub fn typed_ended(&mut self, ask: &Ask, o: &mantel_protocol::Outcome) -> Option<Field> {
        let f = *self.sent.iter().find(|(_, s)| s.ask.as_ref() == Some(ask))?.0;
        match o {
            mantel_protocol::Outcome::Ok { .. } => {
                self.sent.remove(&f);
                // Somebody may have typed on in the meantime.
                if ask.input["value"].as_str() == Some(self.draft(f).trim()) {
                    self.drafts.remove(&f);
                }
            }
            o => {
                let why = smooth_core::ext::said(o).unwrap_or_else(|| tr("That did not work").into());
                self.sent.insert(f, Sent { ask: None, why: Some(why) });
            }
        }
        Some(f)
    }
    /// Before the items of a module are heard: a notice that goes would take what somebody types there out of sight, so it stays
    /// until that is gone or the person dismisses it. What is on its way is up to the module.
    pub fn keep_begun(&self, module: &str, items: &mut Items) {
        for (f, t) in &self.drafts {
            let begun = matches!(f, Field::Typed(_)) && (self.field == Some(*f) || !t.is_empty());
            if !begun || self.sent.get(f).is_some_and(|s| s.ask.is_some()) {
                continue;
            }
            let Some((at, _)) = self.asks(*f).filter(|(at, _)| at.module == module && !items.contains_key(&at.item)) else { continue };
            if let Some(n) = self.notice(&at) {
                items.insert(at.item.clone(), Item::Notice(n.clone()));
            }
        }
    }
    /// Notices go, and what was typed for them would stay for ever.
    pub fn forget_typed(&mut self) {
        let gone: Vec<Field> = self.drafts.iter().filter(|(f, t)| matches!(f, Field::Typed(_) | Field::Part(_)) && self.field != Some(**f) && t.is_empty()).map(|(f, _)| *f).collect();
        let left: Vec<Field> = self
            .drafts
            .keys()
            .filter(|f| matches!(f, Field::Typed(_) | Field::Part(_)) && self.field != Some(**f) && !gone.contains(f) && self.asks(**f).is_none() && self.written(**f).is_none())
            .copied()
            .collect();
        let over = left.len().saturating_sub(BEGUN);
        for f in gone.into_iter().chain(left.into_iter().take(over)) {
            self.drafts.remove(&f);
            if self.sent.get(&f).is_some_and(|s| s.ask.is_none()) {
                self.sent.remove(&f);
            }
        }
    }
    /// The picture for an app or file, or nothing yet; a missing one is asked for.
    pub fn icon(&self, key: &str) -> Option<Rc<Bitmap>> {
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        let (id, name) = (&n.aumid, &n.app);
        let under = |a: &str| id.strip_prefix(a).is_some_and(|r| r.starts_with('.'));
        let app = self.apps.iter().find(|a| a.id == *id).or_else(|| self.apps.iter().filter(|a| under(&a.id)).max_by_key(|a| a.id.len()));
        app.or_else(|| self.apps.iter().find(|a| !name.is_empty() && a.name == *name)).map_or(id, |a| &a.id).clone()
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        if let Some(module) = id.strip_prefix(smooth_core::ext::APP) {
            return self.ext.name(module).into();
        }
        self.names.get(id).cloned().unwrap_or_else(|| os::util::file_stem(id))
    }
    pub fn app(&self, id: &str) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.id == id)
    }
    /// Put the modules that have a window among the apps. Whether anything is different now.
    pub fn join_modules(&mut self) -> bool {
        use smooth_core::ext::APP;
        // While Core starts anew its modules are only away for a moment, and so are their windows.
        if !self.ext.core() {
            return false;
        }
        // Of some it is only known so far that they are there.
        let unread = |id: &str| id.strip_prefix(APP).and_then(|m| self.ext.installed().get(m)).is_some_and(|m| m.listed == Default::default());
        let mut v: Vec<os::apps::App> = self.apps.iter().filter(|a| !a.id.starts_with(APP) || unread(&a.id)).cloned().collect();
        for (id, m, _) in self.ext.programs() {
            let a = os::apps::App { id: format!("{APP}{id}"), name: m.name.clone(), target: m.listed.program.clone().unwrap_or_default(), ..Default::default() };
            // One that is off is nothing to start, but if it is pinned it keeps its name and its icon.
            if m.wanted() || self.pins().contains(&a.id) || crate::views::start::pinned(self).contains(&a.id) {
                let at = v.iter().position(|b| os::apps::by_name(&b.name) > os::apps::by_name(&a.name)).unwrap_or(v.len());
                v.insert(at, a);
            }
        }
        crate::icons::programs(v.iter().filter(|a| a.id.starts_with(APP)).map(|a| (a.id.clone(), a.target.clone())).collect());
        if v == self.apps {
            return false;
        }
        // It may have been looked for before it was known where it is.
        self.icons.borrow_mut().retain(|k, _| !k.starts_with(APP));
        self.apps = v;
        true
    }
    /// What of an app may have a sound.
    pub fn program(&self, id: &str) -> os::audio::Program {
        let windows = self.tasks.iter().find(|t| t.id == id).map_or(&[][..], |t| &t.windows);
        let (own, others): (Vec<_>, Vec<_>) = self.wins.iter().partition(|w| windows.contains(&w.hwnd));
        // One that hides its window may still play.
        let target = self.app(id).map(|a| a.target.to_lowercase()).filter(|t| t.ends_with(".exe"));
        let mut exes: Vec<String> = own.iter().map(|w| w.exe.to_lowercase()).chain(target).filter(|e| !e.is_empty()).collect();
        exes.sort();
        exes.dedup();
        let pids: Vec<u32> = own.iter().map(|w| w.pid).collect();
        // One process can have the windows of two apps, such as a browser with a page as an app.
        let strangers = others.iter().map(|w| w.pid).filter(|p| !pids.contains(p)).collect();
        let others = others.into_iter().map(|w| w.exe.to_lowercase()).filter(|e| !exes.contains(e)).collect();
        os::audio::Program { app: id.into(), exes, pids, others, strangers }
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let b = &self.cfg.bar;
        self.desk.iter().filter(|s| s.bar).count() > 1 && (b.apps_on == AppsOn::Own || b.apps_on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// Whether the bar of a screen is where to look for this window. One on a screen without a bar is on the main one.
    fn belongs(&self, w: &os::wins::Win, monitor: isize) -> bool {
        w.monitor == monitor || monitor == self.main && !self.desk.iter().any(|s| s.bar && s.id == w.monitor)
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && self.belongs(w, monitor)))
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| self.belongs(w, monitor)).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    pub fn pill(&self) -> Pill {
        let now = Instant::now();
        let going_on = |u: Urgency| self.ext.activity().filter(|a| a.1.urgency == u).map(|a| a.0);
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if self.shot.is_some_and(|s| s.until > now) {
            Pill::Shot
        } else if self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if let Some(at) = going_on(Urgency::High) {
            Pill::Module(at)
        } else if self.timer.is_some() {
            Pill::Timer
        } else if let Some(at) = going_on(Urgency::Normal) {
            Pill::Module(at)
        } else if self.track.as_ref().is_some_and(|t| t.playing) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event() {
            Pill::Next(start, title.into())
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if let Some(at) = going_on(Urgency::Low) {
            Pill::Module(at)
        } else if self.track.is_some() {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.apps.iter().find(|a| a.name.starts_with("T3 Code"))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() && self.cfg.alerts.agents == Agents::All {
            all().filter(|a| a.phase == Phase::Working).collect()
        } else {
            waiting
        }
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        t.windows.iter().any(|w| self.attention.contains(w)) || !t.windows.is_empty() && self.t3().is_some_and(|a| a.id == t.id) && self.agents.iter().flatten().any(|a| a.phase.waits())
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        // Without a time they are kept at midnight.
        let own = self.own.iter().filter(|e| minutes(e.start) != 0).map(|e| (e.start, e.title.as_str()));
        let soon = self.now - 300..=self.now + 3600;
        let (first, last) = (Date::of(*soon.start()), Date::of(*soon.end()));
        let days = [Some(first), Some(last).filter(|d| *d != first)];
        let theirs = days.into_iter().flatten().flat_map(|d| self.ext.on_day(d)).filter(|(_, e)| !e.all_day).map(|(_, e)| (e.start, e.title.as_str()));
        events.chain(own).chain(theirs).filter(|e| soon.contains(&e.0)).min_by_key(|e| e.0)
    }

    // --- the calendar ---

    /// The weeks with the month on show: their first day, and how many there are.
    pub fn weeks(&self) -> (Date, i64) {
        let first = Date::new(self.day.y, self.day.m, 1);
        let start = first.week_start(self.cfg.general.week_starts_monday);
        (start, (first.days() - start.days() + first.month_len() as i64 + 6) / 7)
    }
    /// What is on a day, in order: from the addresses of calendars, kept here, and known to modules.
    pub fn agenda(&self, day: Date) -> Vec<Planned> {
        let (a, b) = (day.at(0), day.add(1).at(0));
        let whole = |start, end, all_day| all_day || start <= a && end >= b;
        let of = |start, end, all_day: bool, title: &str| {
            let all_day = whole(start, end, all_day);
            let (start, end) = if all_day { (a, b) } else { (start, end) };
            Planned { start, end, all_day, title: title.into(), ..Planned::default() }
        };
        // Once each: the same calendar may be known in two ways. What a module has can be opened, so that one stays.
        let mut met: Vec<(&str, &str, i64, i64)> = vec![];
        let mut v: Vec<Planned> = vec![];
        for (module, e) in self.ext.on_day(day) {
            if met.iter().any(|m| m.0 != module && smooth_core::days::same((m.1, m.2, m.3), (&e.title, e.start, e.end))) {
                continue;
            }
            met.push((module, &e.title, e.start, e.end));
            v.push(Planned {
                place: e.calendar.clone().unwrap_or_default(),
                open: e.action.as_ref().map(|x| Ask::new(module, &e.title, x)),
                delete: e.delete.as_ref().map(|x| Ask::new(module, &format!("{}: {}", tr("Delete"), e.title), x)),
                ..of(e.start, e.end, e.all_day, &e.title)
            });
        }
        for e in self.events.iter().filter(|e| e.start < b && e.end.max(e.start + 1) > a) {
            let known = met.iter().position(|m| smooth_core::days::same((m.1, m.2, m.3), (&e.title, e.start, e.end)));
            match known {
                None => v.push(Planned { place: e.place.clone(), ..of(e.start, e.end, e.all_day, &e.title) }),
                Some(i) if !e.place.is_empty() => v[i].place = e.place.clone(),
                Some(_) => {}
            }
        }
        let own = self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b);
        v.extend(own.map(|(i, e)| Planned { own: Some(i), ..of(e.start, e.start, minutes(e.start) == 0, &e.title) }));
        v.sort_by(|a, b| b.all_day.cmp(&a.all_day).then(a.start.cmp(&b.start)).then_with(|| a.title.cmp(&b.title)));
        v
    }
    /// Whether new events go to a module, and not into the list that is kept here.
    pub fn adds_to_module(&self) -> bool {
        self.ext.takes_events().is_some()
    }
    /// What to ask for the event that was typed. Nothing while another one is on its way.
    pub fn send_event(&mut self) -> Option<Ask> {
        let text = self.draft(Field::Agenda).trim().to_string();
        let e = smooth_core::quickadd::parse(&text, self.today(), self.day).filter(|_| self.adding.ask.is_none())?;
        let (module, add) = self.ext.takes_events()?;
        let mut ask = Ask::new(module, tr("Calendar"), add);
        let mut input = ask.input.as_object().cloned().unwrap_or_default();
        input.insert("title".into(), e.title.into());
        match e.minutes.map(|m| e.day.at(m)) {
            Some(start) => {
                input.insert("start".into(), smooth_core::days::write(start).into());
                input.insert("end".into(), smooth_core::days::write(start + 3600).into());
            }
            None => _ = input.insert("start".into(), e.day.key().into()),
        }
        ask.input = input.into();
        self.adding = Adding { text, ask: Some(ask.clone()), why: None };
        Some(ask)
    }
    /// A command has ended. Whether it was that one.
    pub fn event_sent(&mut self, ask: &Ask, o: &mantel_protocol::Outcome) -> bool {
        if self.adding.ask.as_ref() != Some(ask) {
            return false;
        }
        self.adding.ask = None;
        if matches!(o, mantel_protocol::Outcome::Ok { .. }) {
            // Somebody may have typed on in the meantime.
            if self.adding.text == self.draft(Field::Agenda).trim() {
                self.drafts.remove(&Field::Agenda);
            }
        } else {
            self.adding.why = Some(smooth_core::ext::said(o).unwrap_or_else(|| tr("That did not work").into()));
        }
        true
    }
    /// Why the text is still in the field, until it is another one.
    pub fn not_added(&self) -> Option<&str> {
        self.adding.why.as_deref().filter(|_| self.adding.text == self.draft(Field::Agenda).trim())
    }

    pub fn unread(&self) -> usize {
        self.history.len()
    }
    /// After a change to `notes` or `notices`, or to what modules show.
    pub fn gather(&mut self) {
        let of = |n: &os::notify::Note| n.at.max(0) as u64 * 1000;
        let others: Vec<_> = self.notes.iter().map(|n| Other { id: n.id, app: &n.app, title: &n.title, body: &n.body, time: of(n) }).collect();
        self.notices.saw(&others, crate::views::module::now());
        self.history = self.notices.list(&self.ext, &others);
        // A card goes with what it is about, and says what that says now.
        let mut cards = std::mem::take(&mut self.cards);
        cards.retain_mut(|c| match &c.to {
            To::Notice(at) => {
                let Some(n) = self.notice(at) else { return false };
                (c.note, c.notice) = (as_note(n), Some(n.clone()));
                true
            }
            To::Sender => c.note.id == 0 || self.notes.iter().any(|n| n.id == c.note.id),
            To::Thread(_) => true,
            To::Meet(m) => self.ext.idle().any(|i| i.0 == m),
        });
        self.cards = cards;
    }
    /// Let a card come out. Returns its number.
    pub fn show_card(&mut self, note: os::notify::Note, to: To) -> u64 {
        // The same one again takes the place of the one before. A program has one balloon at a time, and the bar
        // says a thing once.
        let same = |n: &os::notify::Note| n.id == note.id && (n.id != 0 || n.aumid == note.aumid && (!n.aumid.is_empty() || n.app == note.app && n.title == note.title));
        self.cards.retain(|c| c.to != to || to == To::Sender && !same(&c.note));
        if self.cards.len() >= CARDS_OUT {
            self.cards.remove(0);
        }
        let notice = if let To::Notice(at) = &to { self.notice(at).cloned() } else { None };
        self.last_card = self.last_card % MOST_CARDS + 1;
        self.cards.push(Card { no: self.last_card, note, to, notice });
        self.last_card
    }
    /// Tell that this module is there, with the button that switches it on. `None` if there is nothing to switch.
    pub fn meet(&mut self, module: &str) -> Option<u64> {
        let (_, m, s) = self.ext.idle().find(|i| i.0 == module)?;
        let ask = crate::acts::setting(module, &s.title, &s.key, true.into());
        let n = Notice {
            source: smooth_core::APP.into(),
            title: tr("New: {}").replace("{}", &m.name),
            text: Some(s.about.clone().unwrap_or_else(|| s.title.clone())),
            icon: None,
            time: 0,
            group: None,
            show: Default::default(),
            buttons: vec![NoticeButton {
                label: tr("Turn on").into(),
                icon: None,
                role: smooth_core::ext::item::ButtonRole::Primary,
                action: Action { command: ask.command, input: ask.input },
                field: None,
            }],
            action: None,
            leads: None,
            dismiss: Action::new(""),
        };
        let no = self.show_card(as_note(&n), To::Meet(module.into()));
        self.cards.last_mut()?.notice = Some(n);
        Some(no)
    }
    /// The stack does not have these any more.
    pub fn cards_left(&mut self, live: impl Fn(u64) -> bool) {
        let (stay, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.cards).into_iter().partition(|c| live(c.no));
        self.cards = stay;
        self.past.extend(gone);
        self.past.drain(..self.past.len().saturating_sub(CARDS_OUT));
    }
    /// The card that was clicked. It is out no more, and a second click on it counts for nothing.
    pub fn take_card(&mut self, no: u64) -> Option<Card> {
        let from = |list: &mut Vec<Card>| list.iter().position(|c| c.no == no).map(|i| list.remove(i));
        from(&mut self.cards).or_else(|| from(&mut self.past))
    }
    pub fn card(&self, no: u64) -> Option<&Card> {
        self.cards.iter().find(|c| c.no == no)
    }
    /// What a click on a card is, in terms of the list. `None`: only that the card goes.
    pub fn pressed(&self, c: &Card, p: Tap) -> Option<Act> {
        Some(match (&c.to, p) {
            (To::Sender, _) if c.note.id == 0 => return None,
            (To::Sender, Tap::Open) => Act::NoteOpen(c.note.id),
            (To::Sender, _) => Act::NoteDismiss(c.note.id),
            (To::Thread(id), Tap::Open) => Act::Agent(id.clone()),
            (To::Thread(_), _) => return None,
            (To::Meet(m), Tap::Open) => Act::Find(m.clone(), self.ext.installed().get(m).and_then(|i| i.main()).map(|(s, _)| s.key.clone())),
            (To::Meet(_), Tap::Dismiss) => return None,
            (To::Meet(_), Tap::Button(i)) => {
                let b = c.buttons().get(i)?;
                Act::Ask(Ask::new(mantel_protocol::names::CORE, &b.label, &b.action))
            }
            (To::Notice(at), Tap::Open) => c.notice.as_ref().map_or(Act::Notice(at.clone(), None), |n| self.click(at, n)),
            (To::Notice(at), Tap::Dismiss) => Act::NoticeDismiss(at.clone()),
            (To::Notice(at), Tap::Button(i)) => {
                let b = c.buttons().get(i)?;
                Act::Notice(at.clone(), Some(Ask::new(&at.module, &b.label, &b.action)))
            }
        })
    }
    /// One that was not dismissed.
    pub fn notice(&self, at: &ItemRef) -> Option<&Notice> {
        self.notices.get(&self.ext, at)
    }
    /// The modules have said something; `module`: whose items came. Returns what comes out as a card, the newest last, and whether
    /// what is remembered about cards has to be saved.
    pub fn hear_notices(&mut self, module: Option<&str>, now: u64) -> (Vec<ItemRef>, bool) {
        self.notices.hear(&self.ext, module);
        self.gather();
        module.map_or_else(Default::default, |m| self.notices.cards(&self.ext, m, &self.history, now))
    }
    /// The program behind this id, if it is there: installed, or with a window.
    fn there(&self, id: &str) -> bool {
        // Before the first look at the programs nobody knows.
        !id.is_empty() && (self.apps.is_empty() || self.app(id).is_some() || self.owner.values().any(|o| o == id))
    }
    /// Whether a click on a notification of Windows opens anything.
    pub fn note_leads(&self, n: &os::notify::Note) -> bool {
        n.link.is_some() || !n.aumid.is_empty() && self.there(&self.sender(n))
    }
    /// The first place that is there.
    fn lead(&self, n: &Notice) -> Option<Lead> {
        n.leads.as_ref()?.to.iter().find_map(|p| match (&p.app, &p.link) {
            (Some(a), _) => self.installed(a).map(|a| Lead::App(a.id.clone())),
            (None, Some(l)) => smooth_core::ext::item::host(l).map(|_| Lead::Link(l.clone())),
            (None, None) => None,
        })
    }
    /// By its id, its package, or exactly its name.
    fn installed(&self, key: &str) -> Option<&os::apps::App> {
        let same = |a: &str| a.eq_ignore_ascii_case(key);
        let id = |a: &&os::apps::App| same(&a.id) || a.id.split_once('!').is_some_and(|(p, _)| same(p));
        // A module of ours that is called the same is another thing.
        let all = || self.apps.iter().filter(|a| !a.id.starts_with(smooth_core::ext::APP));
        all().find(id).or_else(|| all().find(|a| same(&a.name)))
    }
    /// What a click on a notice is, wherever it is shown.
    pub fn click(&self, at: &ItemRef, n: &Notice) -> Act {
        let ask = crate::views::module::notice_ask(at, n);
        match self.lead(n).filter(|_| ask.is_none()) {
            Some(l) => Act::Lead(at.clone(), l, n.leads.as_ref().is_some_and(|l| l.settles).then(|| Version::of(n))),
            None => Act::Notice(at.clone(), ask),
        }
    }
    /// Whether that opens anything.
    pub fn leads(&self, at: &ItemRef, n: &Notice) -> bool {
        match self.click(at, n) {
            Act::Notice(_, None) => self.twin(at).and_then(|id| self.notes.iter().find(|n| n.id == id)).is_some_and(|n| self.note_leads(n)),
            _ => true,
        }
    }
    /// Where that is, for somebody who cannot see the sign.
    pub fn opens(&self, at: &ItemRef, n: &Notice) -> String {
        match self.click(at, n) {
            Act::Lead(_, Lead::App(id), _) => format!("{}: {}", tr("Open"), self.app_name(&id)),
            Act::Lead(_, Lead::Link(l), _) => format!("{}: {}", tr("Open"), smooth_core::ext::item::host(&l).unwrap_or_default()),
            _ if self.leads(at, n) => tr("Open").into(),
            _ => String::new(),
        }
    }
    pub fn card_leads(&self, c: &Card) -> bool {
        match (&c.to, &c.notice) {
            (To::Sender, _) => self.note_leads(&c.note),
            (To::Notice(at), Some(n)) => self.leads(at, n),
            (To::Notice(_), None) => false,
            (To::Thread(_) | To::Meet(_), _) => true,
        }
    }
    /// Whether what was opened settles this notice. Not if it is about something else by now, and not while an answer is begun:
    /// that would have nowhere to go.
    pub fn settles(&self, at: &ItemRef, v: &Version) -> bool {
        self.notice(at).is_some_and(|n| v.same(&Version::of(n)) && self.answering(at, n).is_none())
    }
    pub fn is_whole(&self, e: &Entry) -> bool {
        match (&self.whole, e) {
            (Some(Entry::Windows(a)), Entry::Windows(b)) => a == b,
            (Some(Entry::Module { at: a, .. }), Entry::Module { at: b, .. }) => a == b,
            _ => false,
        }
    }
    /// What Windows has and a module as well.
    pub fn twin(&self, at: &ItemRef) -> Option<u32> {
        self.history.iter().find_map(|e| if let Entry::Module { at: a, twin } = e { (a == at).then_some(*twin) } else { None }).flatten()
    }
    /// The notice of a module that shares its line with this notification of Windows.
    fn shares(&self, id: u32) -> Option<(&ItemRef, &Notice)> {
        let at = self.history.iter().find_map(|e| if let Entry::Module { at, twin: Some(t) } = e { (*t == id).then_some(at) } else { None })?;
        Some((at, self.notice(at)?))
    }
    /// Whether a module tells about this notification of Windows, with a card of its own.
    pub fn told_by_module(&self, id: u32) -> bool {
        self.shares(id).is_some_and(|(_, n)| n.show == smooth_core::ext::item::Show::Card)
    }
    /// The card of Windows may be out when a module tells the same. The two are one line then, so what is done with the card is
    /// done with that line, or the half of the module would stay behind.
    pub fn for_both(&self, a: Act) -> Act {
        let shared = if let Act::NoteOpen(id) | Act::NoteDismiss(id) = a { self.shares(id) } else { None };
        match (a, shared) {
            (Act::NoteDismiss(_), Some((at, _))) => Act::NoticeDismiss(at.clone()),
            (Act::NoteOpen(_), Some((at, n))) => self.click(at, n),
            (a, _) => a,
        }
    }
    /// Take down the card about this notice, whoever told it.
    pub fn drop_card(&mut self, at: &ItemRef) {
        let twin = self.twin(at);
        self.cards.retain(|c| match &c.to {
            To::Notice(a) => a != at,
            To::Sender => c.note.id == 0 || twin != Some(c.note.id),
            To::Thread(_) | To::Meet(_) => true,
        });
    }
    /// Take a notice out of sight. Returns what its module has to be asked, and the time of the notice.
    pub fn dismiss_notice(&mut self, at: &ItemRef) -> Option<(Ask, u64)> {
        let n = self.notice(at)?;
        let (ask, time) = (Ask::new(&at.module, &n.title, &n.dismiss), n.time);
        self.notices.dismiss(at, time);
        self.gather();
        Some((ask, time))
    }
}

/// In the shape of what Windows tells, for a card.
pub fn as_note(n: &Notice) -> os::notify::Note {
    let body = n.text.clone().unwrap_or_default();
    os::notify::Note { id: 0, app: n.source.clone(), aumid: String::new(), title: n.title.clone(), body, at: (n.time / 1000) as i64, face: None, link: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_card_goes_with_its_notice() {
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let notice =
            |title: &str| serde_json::json!({ "n": { "item": "notice", "source": "Mail", "title": title, "time": 5000, "show": "card", "dismiss": { "command": "hide", "input": { "id": 7 } } } });
        let hear = |st: &mut State, items: serde_json::Value| {
            st.ext.hear(News::Items("mail".into(), read(&items)));
            st.hear_notices(Some("mail"), 5000).0
        };
        let card = |st: &mut State, at: &ItemRef| {
            let note = as_note(st.notice(at).unwrap());
            st.show_card(note, To::Notice(at.clone()))
        };
        let on = || News::On([("mail".to_string(), "Mail".to_string())].into());
        let n = at("mail", "n");
        st.ext.hear(on());
        assert_eq!(hear(&mut st, notice("Harbour")), std::slice::from_ref(&n));
        let no = card(&mut st, &n);
        assert_eq!((st.pill(), st.unread(), no), (Pill::Idle, 1, 1), "the pill stays as it is");
        // It says what the notice says now.
        assert!(hear(&mut st, notice("Harbour plan")).is_empty());
        assert_eq!(st.card(no).unwrap().note.title, "Harbour plan");
        assert_eq!(st.card(no).unwrap().notice.as_ref().unwrap().title, "Harbour plan");
        // Dismissed: the card, the line and the copy that Windows has go at once.
        let (ask, time) = st.dismiss_notice(&n).unwrap();
        assert_eq!((ask.module.as_str(), ask.command.as_str(), ask.input["id"].as_i64(), time), ("mail", "hide", Some(7), 5000));
        assert!(st.cards.is_empty() && st.unread() == 0 && st.dismiss_notice(&n).is_none());
        // The module could not: the line is back, the card is not.
        assert!(st.notices.answered(&n, time, false));
        assert!(hear(&mut st, notice("Harbour plan")).is_empty());
        assert!(st.cards.is_empty() && st.unread() == 1);
        // The module goes, and everything of it.
        card(&mut st, &n);
        st.ext.hear(News::On(Default::default()));
        st.hear_notices(None, 5000);
        assert!(st.cards.is_empty() && st.unread() == 0);
    }
    #[test]
    fn a_card_of_windows_goes_when_its_notification_does() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let note = |id, title: &str| os::notify::Note { id, app: "Mail".into(), aumid: "mail".into(), title: title.into(), body: String::new(), at: 5, face: None, link: None };
        st.notes = vec![note(4, "Harbour"), note(5, "Tide table")];
        st.gather();
        for n in st.notes.clone() {
            st.show_card(n, To::Sender);
        }
        // A balloon and a message of the bar itself are in no list.
        let own = st.show_card(note(0, "Time is up"), To::Sender);
        let agent = st.show_card(note(0, "Dark theme"), To::Thread("t".into()));
        // Dismissed in Windows, on the phone or in the list.
        st.notes.remove(0);
        st.gather();
        assert_eq!(st.cards.iter().map(|c| c.no).collect::<Vec<_>>(), [2, own, agent]);
        // Told again: in its place, for the whole time.
        let again = st.show_card(note(5, "Tide table for the week"), To::Sender);
        assert_eq!(st.cards.iter().map(|c| c.no).collect::<Vec<_>>(), [own, agent, again]);
        // What a click means.
        let of = |no, p| st.pressed(st.card(no).unwrap(), p);
        assert!(matches!(of(again, Tap::Open), Some(Act::NoteOpen(5))) && matches!(of(again, Tap::Dismiss), Some(Act::NoteDismiss(5))));
        assert!(of(own, Tap::Open).is_none() && of(own, Tap::Dismiss).is_none() && of(agent, Tap::Dismiss).is_none());
        assert!(matches!(of(agent, Tap::Open), Some(Act::Agent(id)) if id == "t"));
        // The stack lets go of a card before the click on it is heard.
        st.cards_left(|no| no != again);
        assert!(st.card(again).is_none() && st.card(own).is_some());
        assert!(st.take_card(again).is_some_and(|c| matches!(st.pressed(&c, Tap::Dismiss), Some(Act::NoteDismiss(5)))));
        assert!(st.take_card(again).is_none() && st.take_card(own).is_some() && st.card(own).is_none());
        // Never more than there is any use for, and the numbers stay small.
        for i in 0..MOST_CARDS + 20 {
            let no = st.show_card(note(6 + i as u32, "More"), To::Sender);
            assert!((1..=MOST_CARDS).contains(&no));
        }
        assert_eq!(st.cards.len(), CARDS_OUT);
        assert!(st.cards.iter().map(|c| c.no).collect::<HashSet<_>>().len() == CARDS_OUT);
    }
    #[test]
    fn a_card_that_says_the_same_takes_the_place_of_the_last() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let mut show = |id, aumid: &str, title: &str, body: &str| {
            let app = if aumid.is_empty() { smooth_core::APP } else { "Program" };
            st.show_card(os::notify::Note { id, app: app.into(), aumid: aumid.into(), title: title.into(), body: body.into(), at: 5, face: None, link: None }, To::Sender);
            st.cards.iter().map(|c| c.note.body.clone()).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(show(0, "", "Copied", "one"), "one");
        assert_eq!(show(0, "", "Copied", "two"), "two");
        assert_eq!(show(0, "", "Time is up", "tea"), "two tea");
        // The balloon of a program, whatever it says now, but not that of another.
        assert_eq!(show(0, "sync", "Uploading", "1/2"), "two tea 1/2");
        assert_eq!(show(0, "sync", "Done", "2/2"), "two tea 2/2");
        assert_eq!(show(0, "backup", "Done", "all"), "two tea 2/2 all");
        // Notifications are told apart by their number.
        assert_eq!(show(7, "sync", "Done", "seven"), "two tea 2/2 all seven");
        assert_eq!(show(8, "sync", "Done", "eight"), "two tea 2/2 all seven eight");
    }
    #[test]
    fn windows_does_not_repeat_what_a_module_tells() {
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.ext.hear(News::On([("mail".to_string(), "Mail".to_string())].into()));
        let items = |show: &str| read(&serde_json::json!({ "n": { "item": "notice", "source": "Mail", "title": "Harbour", "time": 5000, "show": show, "dismiss": { "command": "hide" } } }));
        for (show, told) in [("card", true), ("history", false)] {
            st.ext.hear(News::Items("mail".into(), items(show)));
            st.notes = vec![os::notify::Note { id: 4, ..as_note(st.notice(&at("mail", "n")).unwrap()) }];
            st.gather();
            assert_eq!((st.unread(), st.twin(&at("mail", "n")), st.told_by_module(4)), (1, Some(4), told), "{show}");
        }
    }
    #[test]
    fn what_is_done_with_the_card_of_windows_counts_for_the_module_too() {
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let n = at("mail", "n");
        // Windows was first, and its card is out.
        let note = os::notify::Note { id: 4, app: "Mail".into(), aumid: "mail".into(), title: "Harbour".into(), body: String::new(), at: 5, face: None, link: None };
        st.notes = vec![note.clone(), os::notify::Note { id: 5, title: "Tide table".into(), ..note.clone() }];
        st.gather();
        let no = st.show_card(note, To::Sender);
        assert!(matches!(st.for_both(Act::NoteDismiss(4)), Act::NoteDismiss(4)) && matches!(st.for_both(Act::NoteOpen(4)), Act::NoteOpen(4)));
        // Then the module tells the same.
        st.ext.hear(News::On([("mail".to_string(), "Mail".to_string())].into()));
        let item = serde_json::json!({ "item": "notice", "source": "Mail", "title": "Harbour", "time": 5000, "show": "card", "action": { "command": "open" }, "dismiss": { "command": "hide" } });
        st.ext.hear(News::Items("mail".into(), read(&serde_json::json!({ "n": item }))));
        assert!(st.hear_notices(Some("mail"), 5000).0.is_empty(), "no second card");
        st.drop_card(&at("mail", "other"));
        assert!(st.unread() == 2 && st.card(no).is_some());
        // Closing it is for both. A click is what a click on the line is, which the module may take as settled or not.
        assert!(matches!(st.for_both(Act::NoteDismiss(4)), Act::NoticeDismiss(a) if a == n));
        assert!(matches!(st.for_both(Act::NoteOpen(4)), Act::Notice(a, Some(ask)) if a == n && ask.command == "open"));
        // The others are only Windows' business.
        assert!(matches!(st.for_both(Act::NoteDismiss(5)), Act::NoteDismiss(5)) && matches!(st.for_both(Act::NoteOpen(5)), Act::NoteOpen(5)));
        // A click on the line in the list takes the card along.
        st.drop_card(&n);
        assert!(st.cards.is_empty());
    }
    #[test]
    fn a_click_goes_to_the_first_place_that_is_there() {
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Default::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.ext.hear(News::On([("phone".to_string(), "Phone".to_string())].into()));
        let one = |leads: serde_json::Value, text: &str| {
            let button = json!({ "label": "Reply", "action": { "command": "answer" }, "field": { "id": "ola", "label": "Reply" } });
            json!({ "item": "notice", "source": "Chat", "title": "Ola", "text": text, "time": 5000, "show": "card", "buttons": [button], "leads": leads, "dismiss": { "command": "hide" } })
        };
        let web = json!({ "link": "https://chat.example/" });
        let all = json!({
            "package": one(json!({ "to": [{ "app": "Maker.Chat_1a2b" }, web], "settles": true }), "a"),
            "name": one(json!({ "to": [{ "star": 1 }, { "app": "gone" }, { "app": "chat two" }, web] }), "b"),
            "web": one(json!({ "to": [{ "app": "Chat" }, web], "settles": true }), "c"),
            "bad": one(json!({ "to": [{ "link": "file:///C:/Windows/notepad.exe" }, { "link": "ms-settings:" }, { "app": "Chat" }] }), "d"),
            "none": one(json!(null), "e")
        });
        st.ext.hear(News::Items("phone".into(), read(&all)));
        let app = |id: &str, name: &str| os::apps::App { id: id.into(), name: name.into(), ..Default::default() };
        st.apps = vec![app("maker.chat_1a2b!App", "Chat for you"), app("two", "Chat Two"), app("Maker.Chat_1a2bc!App", "Chats"), app(&format!("{}gone", smooth_core::ext::APP), "Gone")];
        st.gather();
        let click = |st: &State, id: &str| st.click(&at("phone", id), st.notice(&at("phone", id)).unwrap());
        assert!(matches!(click(&st, "package"), Act::Lead(_, Lead::App(a), Some(_)) if a == "maker.chat_1a2b!App"));
        assert!(matches!(click(&st, "name"), Act::Lead(_, Lead::App(a), None) if a == "two"));
        assert!(matches!(click(&st, "web"), Act::Lead(_, Lead::Link(l), Some(_)) if l == "https://chat.example/"));
        // Nowhere: it is not dismissed for that, on the card either.
        for id in ["bad", "none"] {
            let n = at("phone", id);
            assert!(matches!(click(&st, id), Act::Notice(_, None)) && !st.leads(&n, st.notice(&n).unwrap()), "{id}");
            let no = st.show_card(as_note(st.notice(&n).unwrap()), To::Notice(n));
            let c = st.card(no).unwrap();
            assert!(matches!(st.pressed(c, Tap::Open), Some(Act::Notice(_, None))) && !st.card_leads(c));
            assert!(matches!(st.pressed(c, Tap::Dismiss), Some(Act::NoticeDismiss(_))));
        }
        let web = at("phone", "web");
        let no = st.show_card(as_note(st.notice(&web).unwrap()), To::Notice(web.clone()));
        assert!(st.card_leads(st.card(no).unwrap()) && matches!(st.pressed(st.card(no).unwrap(), Tap::Open), Some(Act::Lead(..))));

        // It is settled only as the version that was clicked, and never while an answer is begun.
        let v = Version::of(st.notice(&web).unwrap());
        assert!(st.settles(&web, &v) && !st.settles(&web, &Version { time: 4000, ..v.clone() }));
        // The app has put other words into it without a new time. Nobody has seen those yet.
        assert!(!st.settles(&web, &Version { text: "Before".into(), ..v.clone() }) && !st.settles(&web, &Version { title: "Robin".into(), ..v.clone() }));
        assert!(st.settles(&web, &Version { text: "\u{2026}".into(), ..v.clone() }), "it was only shortened");
        assert_eq!((st.opens(&web, st.notice(&web).unwrap()), st.opens(&at("phone", "none"), st.notice(&at("phone", "none")).unwrap())), ("Open: chat.example".into(), String::new()));
        let f = typed(&web, st.notice(&web).unwrap().buttons[0].field.as_ref().unwrap());
        st.drafts.insert(f, TextBox::new("On my way"));
        assert!(!st.settles(&web, &v));
        st.drafts.remove(&f);
        st.dismiss_notice(&web).unwrap();
        assert!(!st.settles(&web, &v), "it is gone already");
    }
    #[test]
    fn a_click_on_one_of_windows_needs_a_program_that_is_there() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let note = |aumid: &str, link: Option<&str>| os::notify::Note {
            id: 4,
            app: "Tide".into(),
            aumid: aumid.into(),
            title: "Harbour".into(),
            body: String::new(),
            at: 5,
            face: None,
            link: link.map(Into::into),
        };
        assert!(st.note_leads(&note("tide", None)) && !st.note_leads(&note("", None)), "nobody has looked at the programs yet");
        st.apps = vec![os::apps::App { id: "mail".into(), name: "Mail".into(), ..Default::default() }];
        assert!(st.note_leads(&note("mail", None)) && !st.note_leads(&note("tide", None)) && st.note_leads(&note("tide", Some("https://tide.example/"))));
        st.owner.insert(7, "tide".into());
        assert!(st.note_leads(&note("tide", None)), "it has a window");
    }
    #[test]
    fn what_was_typed_goes_once_and_stays_until_it_worked() {
        use mantel_protocol::{json, Outcome};
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Default::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let notice = |to: &str| {
            let button = json!({ "label": "Reply", "action": { "command": "answer", "input": { "to": to } }, "field": { "id": to, "label": "Reply" } });
            read(&json!({ "a": { "item": "notice", "source": "Mail", "title": "Ola", "time": 5000, "buttons": [button], "dismiss": { "command": "hide" } } }))
        };
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        st.ext.hear(News::Items("demo".into(), notice("ola")));
        st.gather();
        let a = at("demo", "a");
        let press = |st: &State, to: &str| st.asks_first(&a, &Ask { module: "demo".into(), label: "Reply".into(), command: "answer".into(), input: json!({ "to": to }) });
        let f = press(&st, "ola").unwrap();
        st.field = Some(f);
        assert!(st.send_typed(f).is_none(), "nothing was typed");
        st.drafts.insert(f, TextBox::new(" I am coming "));
        let ask = st.send_typed(f).unwrap();
        assert_eq!(ask.input, json!({ "to": "ola", "value": "I am coming" }));
        assert!(st.send_typed(f).is_none(), "a second Enter sends nothing");

        for o in [Outcome::unavailable("The phone is not there."), Outcome::Uncertain { message: String::new() }, Outcome::Cancelled] {
            assert_eq!(st.typed_ended(&ask, &o), Some(f));
            assert!(st.draft(f) == " I am coming " && st.sent[&f].why.is_some(), "{o:?}");
            assert_eq!(st.typed_ended(&ask, &o), None);
            assert_eq!(st.send_typed(f).as_ref(), Some(&ask));
        }
        // The same line is about somebody else now. What was begun is not for them, and comes back with its own.
        st.ext.hear(News::Items("demo".into(), notice("olek")));
        let n = st.notice(&a).unwrap();
        assert!(st.answering(&a, n).is_none() && press(&st, "olek").unwrap() != f && st.asks(f).is_none());
        st.ext.hear(News::Items("demo".into(), notice("ola")));
        assert!(st.answering(&a, st.notice(&a).unwrap()).is_some());

        assert_eq!(st.typed_ended(&ask, &Outcome::ok(json!(null))), Some(f));
        assert!(st.sent.is_empty() && !st.drafts.contains_key(&f));
        // What was typed on in the meantime stays.
        st.drafts.insert(f, TextBox::new("One"));
        let ask = st.send_typed(f).unwrap();
        st.drafts.insert(f, TextBox::new("One, and two"));
        st.typed_ended(&ask, &Outcome::ok(json!(null)));
        assert_eq!(st.draft(f), "One, and two");
        // Empty fields go, and of texts whose notice is gone only the last few stay.
        st.field = None;
        (0..60).for_each(|i| drop(st.drafts.insert(Field::Typed(i), TextBox::new(if i < 5 { "" } else { "x" }))));
        st.forget_typed();
        assert!(st.drafts.len() == BEGUN + 1 && st.drafts.contains_key(&f));
    }
    #[test]
    fn a_title_and_a_new_line_are_sent_once_and_kept_when_that_fails() {
        use mantel_protocol::{json, Outcome};
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Default::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let panel = |title: &str, back: bool| {
            let row = json!({ "part": "row", "id": "t1", "title": title, "edit": { "id": "t1", "label": "Title", "text": title, "action": { "command": "rename", "input": { "id": "t1" } },
                "parts": [{ "part": "day", "label": "Due", "action": { "command": "due" } }] } });
            let mut tasks = json!({ "part": "section", "id": "tasks", "title": "Tasks", "parts": [{ "part": "field", "id": "new", "label": "Add a task", "action": { "command": "add" } }, row] });
            if back {
                tasks["back"] = json!({ "command": "back" });
            }
            read(&json!({ "p": { "item": "panel", "title": "Day", "parts": [tasks] } }))
        };
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        st.ext.hear(News::Items("demo".into(), panel("Harbour plan", false)));
        let p = at("demo", "p");
        let (title, new) = (part_field(&p, true, "t1"), part_field(&p, false, "new"));

        // The title: nothing new is nothing to send.
        st.field = Some(title);
        st.write(title);
        assert!(st.draft(title) == "Harbour plan" && st.drafts[&title].selected() == "Harbour plan" && st.writing(title));
        assert!(st.written_anew(title).is_none() && !st.drafts.contains_key(&title));
        st.write(title);
        st.drafts.insert(title, TextBox::new("  "));
        assert!(st.written_anew(title).is_none() && !st.drafts.contains_key(&title), "a title cannot be empty");
        st.drafts.insert(title, TextBox::new("Harbour plan, new"));
        // New items come while somebody writes. It belongs to the id.
        st.ext.hear(News::Items("demo".into(), panel("Harbour plan", true)));
        st.forget_parts();
        assert!(st.field == Some(title) && st.draft(title) == "Harbour plan, new");
        let ask = st.written_anew(title).unwrap();
        assert_eq!((ask.command.as_str(), &ask.input), ("rename", &json!({ "id": "t1", "value": "Harbour plan, new" })));
        assert!(st.written_anew(title).is_none() && st.draft(title) == "Harbour plan, new", "it is on its way");
        st.field = None;
        assert!(!st.writing(title));
        assert_eq!(st.typed_ended(&ask, &Outcome::unavailable("No network.")), Some(title));
        assert!(st.writing(title) && st.sent[&title].why.is_some() && st.draft(title) == "Harbour plan, new", "open again, with the reason");
        let again = st.written_anew(title).unwrap();
        st.typed_ended(&again, &Outcome::ok(json!(null)));
        assert!(!st.writing(title) && st.sent.is_empty() && !st.drafts.contains_key(&title));

        // The line for something new.
        st.field = Some(new);
        assert!(st.send_typed(new).is_none());
        st.drafts.insert(new, TextBox::new("Call Per"));
        let ask = st.send_typed(new).unwrap();
        assert!(ask.command == "add" && ask.label == "Add a task" && st.send_typed(new).is_none());
        st.typed_ended(&ask, &Outcome::unavailable("No network."));
        assert!(st.draft(new) == "Call Per" && st.sent[&new].why.is_some());
        let ask = st.send_typed(new).unwrap();
        st.typed_ended(&ask, &Outcome::ok(json!(null)));
        assert_eq!(st.draft(new), "");

        // The way back, and what goes with its row.
        assert_eq!(st.way_back(&What::Module(p.clone())).unwrap().command, "back");
        assert!(st.way_back(&What::Home).is_none());
        let day = day_key("demo", &Action::new("due"));
        (st.field, st.picking) = (Some(title), Some(Picking { day, month: st.today() }));
        st.forget_parts();
        assert!(st.picking.is_some());
        st.ext.hear(News::Items("demo".into(), read(&json!({ "p": { "item": "panel", "title": "Day", "parts": [] } }))));
        st.forget_parts();
        assert!(st.picking.is_none() && st.field.is_none() && st.way_back(&What::Module(p)).is_none());
    }
    #[test]
    fn a_tick_and_a_new_place_are_noticed_for_the_title_that_is_open() {
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Default::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let task = |id: &str| {
            json!({ "part": "row", "id": id, "title": "Call Per", "check": { "on": false, "action": { "command": "tick", "input": { "id": id } } },
                "edit": { "id": id, "label": "Title", "text": "Call Per", "action": { "command": "rename", "input": { "id": id } } } })
        };
        let mail = |id: &str| json!({ "part": "row", "id": id, "title": "Ola", "action": { "command": "read" } });
        let show = |st: &mut State, mails: &[&str], tasks: &[&str]| {
            let section = |id: &str, parts: Vec<_>| json!({ "part": "section", "id": id, "title": id, "parts": parts });
            let parts = [section("inbox", mails.iter().map(|i| mail(i)).collect()), section("tasks", tasks.iter().map(|i| task(i)).collect())];
            st.ext.hear(News::Items("demo".into(), read(&json!({ "p": { "item": "panel", "title": "Day", "parts": parts } }))));
        };
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        show(&mut st, &["m1"], &["a", "b", "c"]);
        let tick = |id: &str, on: bool| Ask::with("demo", "Call Per", &Action::with("tick", json!({ "id": id })), on.into());
        assert!(!st.ticks_open(&tick("c", true)) && st.open_place().is_none(), "nothing is open");
        st.field = Some(part_field(&at("demo", "p"), true, "c"));
        assert!(st.ticks_open(&tick("c", true)) && !st.ticks_open(&tick("a", true)));
        assert!(!st.ticks_open(&Ask::with("demo", "Title", &Action::with("rename", json!({ "id": "c" })), "x".into())));
        assert_eq!(st.open_place(), Some(2));
        show(&mut st, &["m0", "m1"], &["a", "b", "c"]);
        assert_eq!(st.open_place(), Some(2), "a new mail moves no task");
        show(&mut st, &["m1"], &["c", "a", "b"]);
        assert_eq!(st.open_place(), Some(0));
    }
    #[test]
    fn a_notice_stays_while_somebody_types_there() {
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        let mut st = State::new(Default::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let button = json!({ "label": "Reply", "action": { "command": "answer" }, "field": { "id": "ola", "label": "Reply" } });
        let all = read(&json!({ "a": { "item": "notice", "source": "Mail", "title": "Ola", "time": 5000, "buttons": [button], "dismiss": { "command": "hide" } } }));
        let a = at("demo", "a");
        // The module says that there is nothing any more.
        let gone = |st: &mut State| {
            let mut none = Items::new();
            st.keep_begun("other", &mut none);
            assert!(none.is_empty());
            st.keep_begun("demo", &mut none);
            st.ext.hear(News::Items("demo".into(), none));
            st.hear_notices(Some("demo"), 6000);
            st.history.is_empty()
        };
        st.ext.hear(News::On([("demo".to_string(), "Demo".to_string())].into()));
        st.ext.hear(News::Items("demo".into(), all.clone()));
        st.gather();
        let f = typed(&a, st.notice(&a).unwrap().buttons[0].field.as_ref().unwrap());
        st.field = Some(f);
        st.drafts.insert(f, TextBox::default());
        assert!(!gone(&mut st), "the keyboard is there");
        st.field = None;
        st.drafts.insert(f, TextBox::new("On my"));
        assert!(!gone(&mut st) && st.answering(&a, st.notice(&a).unwrap()).is_some());
        st.drafts.insert(f, TextBox::default());
        assert!(gone(&mut st), "nothing is left of it");

        st.ext.hear(News::Items("demo".into(), all.clone()));
        st.drafts.insert(f, TextBox::new("On my way"));
        st.send_typed(f).unwrap();
        assert!(gone(&mut st), "the module knows what becomes of it");
        st.sent.clear();
        st.ext.hear(News::Items("demo".into(), all));
        st.gather();
        st.dismiss_notice(&a).unwrap();
        assert!(gone(&mut st), "the person did not want it");
    }
    #[test]
    fn a_second_screen_shows_what_is_on_it() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.main = 1;
        st.desk = [(1, true), (2, true), (3, false)].map(|(id, bar)| Screen { id, bar, ..Default::default() }).into();
        for (hwnd, id, monitor) in [(10, "a", 1), (11, "a", 2), (12, "b", 1)] {
            st.wins.push(os::wins::Win { hwnd, title: "x".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: false, monitor });
            st.owner.insert(hwnd, id.into());
        }
        let task = |id: &str, windows: &[isize], pinned| Task { id: id.into(), windows: windows.to_vec(), pinned };
        st.tasks = vec![task("pin", &[], true), task("a", &[10, 11], false), task("b", &[12], false)];
        let shown = |st: &State, m| st.tasks_on(m).iter().map(|t| format!("{}{}", t.id, t.windows.len())).collect::<Vec<_>>().join(" ");
        let windows = |st: &State, id, m| st.windows_on(id, m).iter().map(|w| w.hwnd).collect::<Vec<_>>();
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "pin0 a2 b1".into()));
        st.cfg.bar.apps_on = AppsOn::MainAndOwn;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a2 b1".into(), "a1".into()));
        assert_eq!((windows(&st, "a", 1), windows(&st, "a", 2)), (vec![10, 11], vec![11]));
        assert_eq!(windows(&st, "b", 2), [12], "better the one elsewhere than a second one");
        st.cfg.bar.apps_on = AppsOn::Own;
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1".into(), "a1".into()));
        // A third screen has no bar. What is on it must be somewhere.
        st.wins.push(os::wins::Win { hwnd: 13, title: "x".into(), aumid: "c".into(), exe: String::new(), pid: 1, minimized: false, monitor: 3 });
        st.owner.insert(13, "c".into());
        st.tasks.push(task("c", &[13], false));
        assert_eq!((shown(&st, 1), shown(&st, 2)), ("pin0 a1 b1 c1".into(), "a1".into()));
        assert_eq!(windows(&st, "c", 1), [13]);
        // With a single bar nothing may go missing.
        st.desk[1].bar = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1 c1");
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].start, v[0].end, v[0].all_day), (1, day.at(0), day.add(1).at(0), true));
        }
        assert!(st.agenda(d.add(2)).is_empty());
    }
    /// A module that tells of these days.
    fn told(st: &mut State, module: &str, from: Date, until: Date, events: serde_json::Value) {
        use mantel_protocol::json;
        use smooth_core::ext::News;
        let mut on: BTreeMap<String, String> = st.ext.on_day(st.day).map(|(m, _)| (m.to_string(), m.to_string())).collect();
        on.insert(module.into(), module.into());
        st.ext.hear(News::On(on));
        let days = json!({ "from": from.key(), "until": until.key(), "events": events, "add": { "command": "add", "input": { "list": "main" } } });
        st.ext.hear(News::Days(module.into(), smooth_core::days::read(&days)));
    }
    fn plain() -> State {
        State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None })
    }
    #[test]
    fn a_day_has_what_modules_know_and_nothing_twice() {
        use mantel_protocol::json;
        let mut st = plain();
        let d = Date::new(2026, 12, 24);
        st.day = d;
        let ev = |title: &str, place: &str, start, end, all_day| Event { title: title.into(), place: place.into(), start, end, all_day };
        // The same calendar, by its address and through the module.
        st.events = vec![ev("Harbour tour", "Pier 4", d.at(960), d.at(1020), false), ev("Holiday", "", d.at(0), d.add(2).at(0), true), ev("Harbour tour", "", d.at(1080), d.at(1140), false)];
        st.own = vec![OwnEvent { title: "Holiday".into(), start: d.at(0) }, OwnEvent { title: "Call Per".into(), start: d.at(600) }];
        let tour = json!({ "id": "1", "title": "Harbour tour", "start": "2026-12-24T16:00", "end": "2026-12-24T17:00", "calendar": "Trips", "action": { "command": "open" }, "delete": { "command": "delete" } });
        let holiday = json!({ "id": "2", "title": "Holiday", "start": "2026-12-24", "end": "2026-12-26" });
        let night = json!({ "id": "3", "title": "Night train", "start": "2026-12-23T22:00", "end": "2026-12-24T06:00", "calendar": "Trips" });
        let twice = json!({ "id": "4", "title": "Night train", "start": "2026-12-23T22:00", "end": "2026-12-24T06:00" });
        told(&mut st, "demo", d.add(-30), d.add(30), json!([tour, holiday, night, twice]));
        told(&mut st, "other", d.add(-30), d.add(30), json!([tour, night]));
        let all = |st: &State, d| st.agenda(d).into_iter().map(|p| (p.title, p.place, p.all_day, p.own)).collect::<Vec<_>>();
        let line = |t: &str, p: &str, all_day, own| (t.to_string(), p.to_string(), all_day, own);
        assert_eq!(
            all(&st, d),
            [
                line("Holiday", "", true, None),
                line("Holiday", "", true, Some(0)),
                line("Night train", "Trips", false, None),
                line("Night train", "", false, None),
                line("Call Per", "", false, Some(1)),
                line("Harbour tour", "Pier 4", false, None),
                line("Harbour tour", "", false, None),
            ],
            "what is kept here is never taken for a double, and a module may have two of a kind"
        );
        let v = st.agenda(d);
        assert_eq!((v[5].open.as_ref().unwrap().command.as_str(), v[5].delete.as_ref().unwrap().label.as_str(), v[5].open.as_ref().unwrap().module.as_str()), ("open", "Delete: Harbour tour", "demo"));
        assert_eq!(all(&st, d.add(1)), [line("Holiday", "", true, None)]);
        // What lasts longer than the day is there all day.
        told(&mut st, "demo", d.add(-30), d.add(30), json!([{ "id": "5", "title": "Fair", "start": "2026-12-26T10:00", "end": "2026-12-28T15:00" }]));
        assert_eq!([2, 3, 4, 5].map(|n| all(&st, d.add(n)).first().map(|p| p.2)), [Some(false), Some(true), Some(false), None]);
    }
    #[test]
    fn the_month_on_show_is_in_whole_weeks() {
        let mut st = plain();
        for (day, monday, first, weeks) in
            [((2026, 12, 27), true, (2026, 11, 30), 5), ((2026, 12, 27), false, (2026, 11, 29), 5), ((2027, 2, 9), true, (2027, 2, 1), 4), ((2026, 8, 31), true, (2026, 7, 27), 6)]
        {
            st.day = Date::new(day.0, day.1, day.2);
            st.cfg.general.week_starts_monday = monday;
            assert_eq!(st.weeks(), (Date::new(first.0, first.1, first.2), weeks), "{day:?}");
        }
    }
    #[test]
    fn a_new_event_goes_to_a_module_that_takes_it() {
        use mantel_protocol::{json, Outcome};
        let mut st = plain();
        let d = Date::new(2026, 12, 24);
        (st.now, st.day) = (d.at(600), d);
        st.drafts.insert(Field::Agenda, TextBox::new("lunch 13:00"));
        assert!(!st.adds_to_module() && st.send_event().is_none(), "there is none, so it is kept here");
        told(&mut st, "demo", d.add(-30), d.add(30), json!([{ "id": "1", "title": "Tea", "start": "2026-12-24", "end": "2026-12-25" }]));
        told(&mut st, "other", d.add(-30), d.add(30), json!([]));
        assert!(st.adds_to_module());
        let ask = st.send_event().unwrap();
        assert_eq!((ask.module.as_str(), ask.command.as_str(), &ask.input), ("demo", "add", &json!({ "list": "main", "title": "lunch", "start": "2026-12-24T13:00", "end": "2026-12-24T14:00" })));
        assert!(st.send_event().is_none(), "a second Enter sends nothing");

        assert!(st.event_sent(&ask, &Outcome::unavailable("There is no internet.")) && !st.event_sent(&ask, &Outcome::Cancelled));
        assert_eq!((st.draft(Field::Agenda), st.not_added()), ("lunch 13:00", Some("There is no internet.")));
        st.drafts.insert(Field::Agenda, TextBox::new("Party 23:30"));
        assert_eq!(st.not_added(), None, "that was about something else");
        let ask = st.send_event().unwrap();
        assert_eq!((&ask.input["start"], &ask.input["end"]), (&json!("2026-12-24T23:30"), &json!("2026-12-25T00:30")));
        assert!(st.event_sent(&ask, &Outcome::ok(json!(null))) && st.draft(Field::Agenda).is_empty() && st.not_added().is_none());

        st.day = d.add(2);
        st.drafts.insert(Field::Agenda, TextBox::new("Market"));
        let ask = st.send_event().unwrap();
        assert_eq!(ask.input, json!({ "list": "main", "title": "Market", "start": "2026-12-26" }), "without a time it is all day");
        st.drafts.insert(Field::Agenda, TextBox::new("Market hall"));
        assert!(st.event_sent(&ask, &Outcome::ok(json!(null))) && st.draft(Field::Agenda) == "Market hall", "typed on in the meantime");
    }
    #[test]
    fn an_app_is_heard_with_all_its_windows_and_without_those_of_others() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let win = |hwnd, exe: &str, pid| os::wins::Win { hwnd, title: String::new(), aumid: String::new(), exe: exe.into(), pid, minimized: false, monitor: 1 };
        st.wins = vec![win(1, r"C:\Web\Web.exe", 7), win(2, r"C:\Web\web.exe", 8), win(3, r"C:\Games\boat.exe", 9), win(4, r"C:\Web\web.exe", 8), win(5, r"C:\Web\web.exe", 6)];
        st.tasks = vec![Task { id: "Web".into(), windows: vec![1, 2], pinned: false }];
        let p = st.program("Web");
        assert_eq!((p.exes, p.pids, p.others), (vec![r"c:\web\web.exe".to_string()], vec![7, 8], vec![r"c:\games\boat.exe".to_string()]));
        assert_eq!(p.strangers, [9, 6], "the same program for another app, but not the same process");
        assert_eq!(st.program("gone").exes, [""; 0]);
    }
    #[test]
    fn the_pill_shows_events_of_your_own() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        let own = |title: &str, start| OwnEvent { title: title.into(), start };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false }];
        assert_eq!(st.pill(), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
        // Those of modules count too, also across midnight. All day is no time to come to.
        told(
            &mut st,
            "demo",
            d.add(-30),
            d.add(30),
            mantel_protocol::json!([
                { "id": "1", "title": "Night watch", "start": "2026-12-25T00:15", "end": "2026-12-25T01:00" },
                { "id": "2", "title": "Holiday", "start": "2026-12-25", "end": "2026-12-26" },
                { "id": "3", "title": "Too late", "start": "2026-12-25T00:45", "end": "2026-12-25T01:00" }
            ]),
        );
        assert_eq!(st.pill(), Pill::Next(d.add(1).at(15), "Night watch".into()));
    }
}
