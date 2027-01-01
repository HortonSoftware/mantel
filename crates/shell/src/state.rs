//! Everything the interface can show, and everything it can ask for.
use crate::ui::Badge;
use mantel_protocol::message::ItemRef;
use smooth_compose::Bitmap;
use smooth_core::agents::{Agent, Maker, Phase};
use smooth_core::calendars::{self, Day};
use smooth_core::color::{Color, Contrast, Palette};
use smooth_core::config::{Agents, Animations, AppsOn, AtRest, Border, Calendar, Config, DateShows, Hide, Island, Previews, Profile, Saving, Several, Tool, TrayDrop};
use smooth_core::date::{countdown, Date};
use smooth_core::edit::TextBox;
use smooth_core::ext::item::{Action, Item, Items, Notice, NoticeButton, NoticeField, Part, Row, Urgency};
use smooth_core::ext::{flat, Ask, Modules};
use smooth_core::feeds::{Town, Weather};
use smooth_core::habits::Habits;
use smooth_core::i18n::{self, tr};
use smooth_core::ics::Event;
use smooth_core::jumps::Group;
use smooth_core::lyrics::{self, Line};
use smooth_core::notices::{Entry, Notices, Other};
use smooth_core::start::{Folder, StartPins, Tile};
use smooth_core::stash::{Sort, Stash};
use smooth_core::store::{OwnEvent, ScreenTime, Todo};
use smooth_core::tasks::{Aside, Task};
use smooth_core::toast::Click;
use smooth_core::usage::Plan;
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Something that can be shown in a piece of glass.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Island(Island),
    Home,
    /// The music card of Home on its own.
    Player,
    /// The whole month, which the clock can open.
    Calendar,
    Start,
    StartFolder(u32),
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
    Vpn,
    Sound,
    Power,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    App(String),
    /// An app with an icon for each window, and this one.
    One(String, isize),
    StartApp(String),
    StartFolder(u32),
    /// The letters all apps begin with.
    Letters,
    /// Asks first: many uninstallers do not.
    Uninstall(String),
    File(String),
    Bar,
    /// The tools of Windows, as under Win+X.
    System,
    Power,
    /// The languages to choose from.
    Language,
    /// The calendars to choose from, for the months and as the second one.
    Calendar,
    SecondCalendar,
    /// The typefaces to choose from.
    Fonts,
    /// The screens to change the settings for.
    Screens,
    /// The ways to show the date.
    Date,
    /// The layouts of the keyboard to choose from.
    Keyboard,
    /// What the pill can show at rest.
    AtRest,
    /// What the web is searched with.
    Engine,
    /// The drives the disk island can be about.
    Drive,
    /// The network adapters to measure.
    Adapter,
    /// The graphics cards.
    Card,
    RecycleBin,
    /// The question before a page of the settings starts over, or with About all of them.
    Reset(Page),
    /// How much of the limits is on the bar.
    Limits,
    Stash(u64),
    /// Whoever sent a notification, or only flashed.
    Sender(String, bool),
    /// A program that may have nothing but its icon in the notification area.
    Tray(Option<u32>, String),
    /// Asks before a module does something that cannot be undone.
    Sure(Ask),
    /// The choices of a setting: module and key.
    Setting(String, String),
    /// What can be done with a shortcut: module and id.
    Shortcut(String, String),
    /// The virtual desktops.
    Desktops,
    /// One from the list of those that take the most, and the question before it is ended. The list may look different by then.
    Program(os::stats::Process),
    End(os::stats::Process),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Look,
    Bar,
    /// What the islands are and show.
    Islands,
    /// Their icons on the bar, their windows and the switching between them.
    Apps,
    Home,
    Quick,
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
    pub const ALL: [Page; 15] = [
        Page::General,
        Page::Look,
        Page::Bar,
        Page::Islands,
        Page::Apps,
        Page::Home,
        Page::Quick,
        Page::Search,
        Page::Alerts,
        Page::Keys,
        Page::Ai,
        Page::Feeds,
        Page::Modules,
        Page::Privacy,
        Page::About,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Stash,
    Todo,
    Notes,
    /// The words of the song.
    Lyrics,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Search,
    FolderName,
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
    /// What the pill says at rest.
    Words,
    /// The address of a search engine of one's own.
    Engine,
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
/// The module that knows what the browser fetches.
const DOWNLOADS: &str = "downloads";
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
    /// The address of its video call.
    pub link: Option<String>,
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
    Shadows,
    Corners,
    IconSize,
    Growth,
    Recent,
    Distance,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    Lock,
    Sleep,
    Hibernate,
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

impl Act {
    /// The app that an icon stands for.
    pub fn app(&self) -> Option<&String> {
        match self {
            Act::App(id) | Act::One(id, _) => Some(id),
            _ => None,
        }
    }
}

/// What happens when something is clicked.
#[derive(Clone)]
pub enum Act {
    None,
    Open(What),
    Toggle(What),
    Close,
    App(String),
    /// Go to that second of the song.
    Seek(f64),
    /// The window of that app with the song that plays.
    Playing(String),
    /// One window of an app that has an icon for each.
    One(String, isize),
    Windows(String),
    Launch(String),
    Admin(String),
    /// Something the app itself offers in its menu: a program and what it is given.
    Jump(String, String),
    /// A file, to be opened by the app whose menu it was in.
    Document(String, String),
    NewWindow(String),
    Pin(String),
    Unpin(String),
    StartPin(String, bool),
    StartTile(Tile),
    EditFolder(u32),
    Ungroup(u32),
    /// Put an app into a folder, or into a new one together with another.
    Group(String, Tile),
    /// Take over what is pinned in the Start menu of Windows.
    TakePins,
    /// Open or close a folder in the list of all apps.
    AppFolder(String),
    /// Go to a letter in all apps.
    Letter(char),
    MoveOut(u32, String),
    Uninstall(String),
    HideApp(String),
    ChooseIcon(String),
    ResetIcon(String),
    CloseApp(String),
    /// All programs of an app, or only that of one window.
    EndTask(String, Option<isize>),
    EndProcess(u32),
    EndProgram(os::stats::Process),
    Window(isize),
    ShowDesktop,
    /// Go to that virtual desktop, or look at the windows of all of them when it is on show already.
    Desktop(usize),
    NewDesktop,
    CloseDesktop,
    TaskView,
    EmptyRecycleBin,
    /// Say nothing more about that app, or only not when it flashes; or do it again.
    Hush(String, bool),
    /// Let go of the drive with that number, so that it can be pulled out.
    Eject(u32),
    CloseWindow(isize),
    Media(os::media::Cmd),
    Timer(i64),
    Focus,
    TimerPause,
    TimerStop,
    Stopwatch,
    /// Go on for five more minutes with what is over; whether that was to focus.
    Snooze(bool),
    /// Go to a video call.
    Join(String),
    Tab(Tab),
    /// Change the settings for this screen, or for all.
    Only(Option<String>),
    /// Copy it and put it where the user was writing.
    Paste(u64),
    StashCopy(u64),
    StashPin(u64),
    StashDelete(u64),
    StashClear,
    /// Only what the list shows.
    ClipsClear,
    /// Copy the words in a picture.
    Words(String),
    /// Look at what is selected in the list with all the room there is, or go back to the list.
    Peek,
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
    NotesDismiss(Vec<Entry>),
    /// Show all notifications of a sender, or only the newest again.
    NoteGroup(String),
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
    Forecast(usize),
    Month,
    EventDelete(usize),
    Field(Field),
    Submit(Field),
    Slide(Slide),
    Result(usize),
    Session(Session),
    Wifi(bool),
    RefreshWifi,
    Bluetooth(bool),
    Airplane(bool),
    Hotspot(bool),
    /// Connect a VPN, or let it go.
    Vpn(String, bool),
    Night(bool),
    /// Windows and the apps, not our own theme.
    AllDark(bool),
    /// Connect a paired device, or let it go.
    Device(u128, bool),
    Connect(String, bool),
    /// Shows what can be done with the network in use, or hides it.
    Network(String),
    Disconnect,
    /// Shows the password that is being typed, or hides it again.
    ShowPassword,
    /// Asks whether to forget this network, or stops asking.
    AskForget(Option<String>),
    Forget(String),
    Output(String),
    Mixer,
    Mute,
    MuteApp(String, bool),
    /// Mute all microphones, or none.
    Quiet(bool),
    /// Type with this layout.
    Keyboard(isize),
    Mode(os::power::Mode),
    Plan(u128),
    Tray(usize),
    TrayMenu(usize),
    Wallpaper(String),
    ScreenDay(i64),
    RunDialog,
    /// As administrator?
    Terminal(bool),
    Url(String),
    Reveal(String),
    /// Take a file off the list of those opened last. The file itself stays.
    Unlist(String),
    Copy(String),
    Town(Town),
    /// The weather is to be that of where the computer is.
    Here,
    Set(Change),
    Autostart(bool),
    ChooseTool(Tool),
    /// Write the settings into a file of the user's choice, or take them from one.
    KeepSettings,
    LoadSettings,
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
    /// In seconds; 0 for a stopwatch.
    pub total: i64,
    /// When it ends, or for a stopwatch when it began.
    pub ends: Instant,
    pub paused: Option<Duration>,
    pub focus: bool,
}
impl Timer {
    pub fn new(secs: i64, focus: bool) -> Timer {
        Timer { total: secs, ends: Instant::now() + Duration::from_secs(secs.max(1) as u64), paused: None, focus }
    }
    /// A stopwatch that has been going for so long.
    pub fn up(gone: Duration) -> Timer {
        let now = Instant::now();
        Timer { total: 0, ends: now.checked_sub(gone).unwrap_or(now), paused: None, focus: false }
    }
    pub fn counts_up(&self) -> bool {
        self.total == 0
    }
    /// What is left, or what has passed on a stopwatch.
    pub fn left(&self) -> Duration {
        self.paused.unwrap_or_else(|| if self.counts_up() { self.ends.elapsed() } else { self.ends.saturating_duration_since(Instant::now()) })
    }
    pub fn over(&self) -> bool {
        !self.counts_up() && self.paused.is_none() && self.left().is_zero()
    }
    /// The time to show, and how much of the ring is full.
    pub fn shown(&self) -> (String, f32) {
        let left = self.left().as_secs_f32();
        if self.counts_up() {
            (countdown(left as i64), left % 60.0 / 60.0)
        } else {
            (countdown(left.ceil() as i64), left / self.total as f32)
        }
    }
    pub fn go_on(&mut self) {
        if let Some(t) = self.paused.take() {
            self.ends = if self.counts_up() { Timer::up(t).ends } else { Instant::now() + t };
        }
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
    /// The only button of one that is not from a module: the words on it, what they mean, and what it does.
    pub fn extra(&self) -> Option<(String, &'static str, Act)> {
        Some(match &self.to {
            To::Timer(focus) => (format!("+5 {}", tr("min")), tr("Five more minutes"), Act::Snooze(*focus)),
            To::Event(Some(link)) => (tr("Join").into(), tr("Join"), Act::Join(link.clone())),
            To::File(p) => (tr("Show in folder").into(), tr("Show in folder"), Act::Reveal(p.clone())),
            _ => return None,
        })
    }
    /// The words on all its buttons.
    pub fn labels(&self) -> Vec<String> {
        self.buttons().iter().map(|b| b.label.clone()).chain(self.extra().map(|x| x.0)).collect()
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
    /// The same, but it only flashed.
    Flash,
    /// A thread of T3 Code.
    Thread(String),
    /// A file that was downloaded.
    File(String),
    /// A timer that is over; whether it was one to focus.
    Timer(bool),
    /// Something in the calendar, with the address if it is a video call.
    Event(Option<String>),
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

/// The pill of one screen is pointed at while it shows music, and has keys for it. On an upright bar it lies down for the
/// pointer whatever it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub monitor: isize,
    /// How wide it was. It stays that way, or the keys would run away from the pointer with the next song.
    pub width: f32,
    /// Paused with them: the music stays, whatever else there is to show, so that it can go on.
    pub hold: bool,
}

/// Something small that has just changed: a sign, what it is, and how it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub glyph: char,
    pub what: String,
    pub how: &'static str,
    pub until: Instant,
}

/// How long paused music stays in the pill, where one can go on with it.
const SILENCE: Duration = Duration::from_secs(300);

/// What the pill is showing while closed; the first that applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    /// Agents that wait or work, when there is nothing else to tell.
    Agents,
    Volume,
    /// The language the keyboard has changed to.
    Keyboard,
    Light,
    /// Something small that has just changed.
    Hint,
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

/// A tray icon on the pointer. The settings change when it is let go.
pub struct TrayDrag {
    pub key: String,
    /// Taken from the bar, not from a panel.
    pub pinned: bool,
    pub to: TrayDrop,
}
impl TrayDrag {
    /// The pins after letting go. From the bar into a panel is off the bar as well.
    pub fn pins(&self, bar: &mut smooth_core::config::Bar) {
        let off = self.pinned && matches!(self.to, TrayDrop::Among(_));
        bar.drop_tray(&self.key, if off { &TrayDrop::Out } else { &self.to });
    }
}

pub struct State {
    pub cfg: Config,
    pub ext: Modules,
    /// The urgent activity that brought the pill out, and until when.
    pub called: Option<(ItemRef, Instant)>,
    pub look: os::util::SystemLook,
    /// The language is read from right to left, and so everything is laid out.
    pub rtl: bool,
    /// The day a week begins with in the region of Windows: 0 = Monday … 6 = Sunday.
    pub week: usize,
    /// While a contrast theme is on in Windows, its colours are the ones to use.
    pub contrast: Option<Contrast>,
    pub pal: Palette,
    /// Taken from the wallpaper.
    pub accent: Color,
    /// Local time in seconds.
    pub now: i64,
    pub user: String,
    /// The typefaces there are, as of when the list was opened.
    pub fonts: Vec<String>,
    /// The file of the picture of the account.
    pub user_picture: Option<String>,

    pub apps: Vec<os::apps::App>,
    pub wins: Vec<os::wins::Win>,
    /// Those of them on other virtual desktops, if Windows is set to show them in Alt+Tab only and not on the bar.
    pub away: Vec<isize>,
    /// Window → app id.
    pub owner: HashMap<isize, String>,
    /// Apps with windows that ask to be left out, and why. Those that are shown all the same are among them.
    pub left_out: Vec<(String, Aside)>,
    pub names: HashMap<String, String>,
    /// The profiles of browsers that have had a window, by the id of their button.
    pub profiles: HashMap<String, Profile>,
    pub active: isize,
    pub attention: HashSet<isize>,
    /// Apps whose icon in the notification area blinks, with that icon.
    pub blinking: HashMap<String, os::tray::Icon>,
    /// Apps that were closed, the last one first.
    pub closed: Vec<String>,
    /// The windows in the order they came.
    pub opened: Vec<isize>,
    /// What programs put on their taskbar buttons, by window.
    pub badges: HashMap<isize, Rc<Bitmap>>,
    /// How far programs are with something, by window.
    pub progress: HashMap<isize, os::tray::Progress>,
    /// The numbers of apps from the Store.
    pub numbers: os::badges::Numbers,
    pub tasks: Vec<Task>,
    /// What the app whose menu is open offers in it.
    pub jumps: Vec<Group>,
    /// It runs without a window, but with an icon in the notification area.
    pub in_tray: bool,
    pub order: Vec<String>,
    pub taskbar_pins: Vec<String>,
    /// The same pins as Windows keeps them.
    pub shortcuts: Vec<smooth_core::tasks::Shortcut>,
    pub icons: RefCell<HashMap<String, Option<Rc<Bitmap>>>>,
    pub wanted: RefCell<HashSet<String>>,

    pub track: Option<os::media::Track>,
    /// Since when it has been silent.
    pub silent: Option<Instant>,
    pub players: Vec<os::media::Player>,
    pub cover: Option<(Arc<Pixels>, Rc<Bitmap>, Option<Color>)>,
    pub levels: [f32; os::audio::BANDS],
    pub sound: os::audio::Sound,
    pub mixer: bool,
    pub net: os::net::Net,
    pub battery: Option<os::power::Battery>,
    /// Not 0 while Windows saves energy, see `Ev::Saver`.
    pub saver: u8,
    pub can_hibernate: bool,
    pub screens: Vec<os::power::Screen>,
    pub mode: Option<os::power::Mode>,
    /// Whether Windows and the apps are dark.
    pub all_dark: bool,
    /// Whether night light is on, if we can tell.
    pub night: Option<bool>,
    pub plans: Vec<os::power::Plan>,
    pub in_use: os::privacy::InUse,
    /// The drives that can be pulled out, and the numbers of those that somebody wants to.
    pub drives: Vec<os::drives::Drive>,
    pub ejecting: Vec<u32>,
    /// What the keyboard types; without any layouts while nobody wants to know.
    pub keyboard: os::keyboard::Now,
    pub keyboard_until: Option<Instant>,

    pub stats: os::stats::Stats,
    pub cpu: VecDeque<f32>,
    /// The load of the graphics card that is shown.
    pub gpu: smooth_core::gpu::Past,
    pub traffic: VecDeque<(f32, f32)>,
    /// Those to choose from, as they were when somebody last wanted to.
    pub adapters: Vec<os::stats::Adapter>,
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
    /// The sender whose notifications are all listed, see [`State::note_rows`].
    pub unfolded: Option<String>,
    /// The threads of T3 Code, once they are known.
    pub agents: Option<Vec<Agent>>,
    pub code: Option<Code>,
    pub shot: Option<Shot>,
    pub volume_until: Option<Instant>,
    /// The app that the wheel has just made louder or quieter, and until when its icon says so.
    pub app_level: Option<(String, f32, Instant)>,
    /// A new song, or one that was stopped or went on, is shown until then.
    pub song_until: Option<Instant>,
    /// Until then the pill of an upright bar lies down for what has begun, see `pill_news`.
    pub told_until: Option<Instant>,
    /// The screen where a panel is open in the place an upright pill would lie down in.
    pub no_place: Cell<Option<isize>>,
    /// The words of the song that plays. None of them can be known, too; `None` means nobody has said yet.
    pub lyrics: Option<Arc<[Line]>>,
    /// The brightness, 0–1, after its keys were pressed, and until when the pill shows it.
    pub light: Option<(f32, Instant)>,
    pub hint: Option<Hint>,
    pub keys: Option<Keys>,
    /// How bright the panel is in percent, if Windows tells.
    pub bright: Option<u8>,
    pub tray: Vec<os::tray::Icon>,
    pub tray_drag: Option<TrayDrag>,

    pub weather: Option<Weather>,
    /// The day whose hours the weather shows.
    pub forecast: usize,
    pub towns: Vec<Town>,
    pub events: Vec<Event>,
    pub own: Vec<OwnEvent>,
    pub todos: Vec<Todo>,
    pub stash: Stash,
    pub screen: ScreenTime,
    pub habits: Habits,
    pub accounts: Vec<Plan>,
    pub found: crate::jobs::Found,
    pub github: Vec<(Date, u8, u32)>,
    /// A small picture of the desktop of each screen.
    pub desktops: std::collections::HashMap<isize, Rc<Bitmap>>,
    /// The virtual desktops, known while the bar has something to do with them.
    pub desks: os::desks::Desks,
    pub wallpapers: Vec<String>,
    pub recent: Vec<(String, String)>,
    pub timer: Option<Timer>,

    // The interface itself.
    pub tab: Tab,
    pub day: Date,
    pub adding: Adding,
    pub drafts: BTreeMap<Field, TextBox>,
    pub field: Option<Field>,
    pub sent: BTreeMap<Field, Sent>,
    pub picking: Option<Picking>,
    /// The rows of modules where the pointer and the keyboard are, or 0.
    pub over: [u64; 2],
    pub paper: Option<crate::paper::Paper>,
    pub results: Vec<Hit>,
    pub start_folder: Option<u32>,
    /// The folders that are open in the list of all apps.
    pub open_folders: std::collections::BTreeSet<String>,
    pub pin_drag: Option<smooth_core::start::Drag>,
    pub looking: smooth_core::looking::Looking,
    /// The last files that came: with words that begin so, and with those letters somewhere else. The next letter chooses among them.
    pub near: Vec<os::files::Hit>,
    pub within: Vec<os::files::Hit>,
    /// What the list of copied things shows, and which part of them.
    pub clips: Vec<u64>,
    pub sort: Sort,
    /// Which of them, in search, in that list and in the switcher.
    pub selected: usize,
    /// What is selected in that list has all the room.
    pub peek: bool,
    /// Whether Windows can read words in pictures; asked when it first matters.
    pub reads: Option<bool>,
    pub screen_day: i64,
    /// The network whose password is asked for.
    pub wifi_ask: Option<String>,
    /// Whether that password can be read while it is typed.
    pub wifi_show: bool,
    /// The network in use, when it was clicked.
    pub wifi_open: Option<String>,
    /// The network that is forgotten if somebody says yes.
    pub wifi_forget: Option<String>,
    pub switch: Vec<isize>,
    /// The window under the pointer in the switcher.
    pub pointed: Option<isize>,
    pub monitor: isize,
    /// The main one of the screens with a bar.
    pub main: isize,
    /// All that are connected, the main one first, with a bar or without.
    pub displays: Vec<Display>,
    /// The one the settings are changed for, if not for all of them.
    pub only: Option<String>,
    /// Where the slider for the size is, until everything is that large.
    pub size: Option<f32>,
    /// The only screen that tells about the newest notification or code; none if all of them do.
    pub told_on: Option<isize>,
    pub claude_ready: bool,
    pub autostart: bool,
    /// How far the settings were moved from the middle of the screen.
    pub settings_at: (f32, f32),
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

/// A screen, as the settings list it.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub monitor: isize,
    /// Stays the same when the computer or the screen starts again.
    pub key: String,
    pub name: String,
    pub main: bool,
    pub bar: bool,
    pub at: smooth_core::Rect,
}
impl Display {
    /// Two of the same make get a number, from left to right. Which of them have a bar is up to the settings, see `Bar::stands_on`.
    pub fn list(all: &[os::util::Monitor], names: &HashMap<String, os::util::MonitorName>) -> Vec<Display> {
        let name = |m: &os::util::Monitor| match names.get(&m.name) {
            Some(n) if !n.label.is_empty() => n.label.clone(),
            _ => tr("Screen {}").replace("{}", m.name.trim_start_matches(|c: char| !c.is_ascii_digit())),
        };
        let path = |m: &os::util::Monitor| names.get(&m.name).map(|n| &n.path);
        let display = |m: &os::util::Monitor| {
            let label = name(m);
            let same = || all.iter().filter(|o| name(o) == label);
            let before = same().filter(|o| (o.x, o.y) < (m.x, m.y)).count();
            Display {
                monitor: m.id,
                // Some virtual screens share one path. Their names in Windows are different.
                key: path(m).filter(|p| all.iter().filter(|o| path(o) == Some(*p)).count() == 1).unwrap_or(&m.name).clone(),
                name: if same().count() > 1 { format!("{label} ({})", before + 1) } else { label },
                main: m.primary,
                bar: false,
                at: smooth_core::rect(m.x as f32, m.y as f32, m.w as f32, m.h as f32),
            }
        };
        all.iter().map(display).collect()
    }
}

/// A row in the list of notifications.
pub struct NoteRow {
    /// Which one of `history` it is.
    pub i: usize,
    /// The older ones of the same sender.
    pub behind: Vec<Entry>,
    /// What unfolds them, on the newest one.
    pub group: Option<String>,
    /// All of that sender are listed.
    pub open: bool,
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
            rtl: false,
            week: 0,
            contrast: None,
            accent,
            now,
            user: String::new(),
            fonts: vec![],
            user_picture: None,
            apps: vec![],
            wins: vec![],
            away: vec![],
            owner: Default::default(),
            left_out: vec![],
            names: Default::default(),
            profiles: Default::default(),
            active: 0,
            attention: Default::default(),
            blinking: Default::default(),
            closed: vec![],
            opened: vec![],
            badges: Default::default(),
            progress: Default::default(),
            numbers: Default::default(),
            agents: None,
            tasks: vec![],
            jumps: vec![],
            in_tray: false,
            order: vec![],
            taskbar_pins: vec![],
            shortcuts: vec![],
            icons: Default::default(),
            wanted: Default::default(),
            track: None,
            silent: None,
            players: vec![],
            cover: None,
            levels: Default::default(),
            sound: Default::default(),
            mixer: false,
            net: Default::default(),
            battery: None,
            saver: 0,
            can_hibernate: false,
            screens: vec![],
            mode: None,
            all_dark: false,
            night: None,
            plans: vec![],
            drives: vec![],
            ejecting: vec![],
            in_use: Default::default(),
            keyboard: Default::default(),
            keyboard_until: None,
            stats: Default::default(),
            cpu: Default::default(),
            gpu: Default::default(),
            traffic: Default::default(),
            adapters: vec![],
            top: vec![],
            notes: vec![],
            notes_denied: false,
            notices: Notices::default(),
            history: vec![],
            whole: None,
            cards: vec![],
            past: vec![],
            last_card: 0,
            unfolded: None,
            code: None,
            shot: None,
            volume_until: None,
            app_level: None,
            song_until: None,
            told_until: None,
            no_place: Cell::new(None),
            lyrics: None,
            light: None,
            hint: None,
            keys: None,
            bright: None,
            tray: vec![],
            tray_drag: None,
            weather: None,
            forecast: 0,
            towns: vec![],
            events: vec![],
            own: vec![],
            todos: vec![],
            stash: Default::default(),
            screen: Default::default(),
            habits: Default::default(),
            accounts: vec![],
            found: Default::default(),
            github: vec![],
            desktops: Default::default(),
            desks: Default::default(),
            wallpapers: vec![],
            recent: vec![],
            timer: None,
            tab: Tab::Stash,
            day: Date::of(now),
            adding: Default::default(),
            drafts: Default::default(),
            field: None,
            sent: Default::default(),
            picking: None,
            over: [0; 2],
            paper: None,
            results: vec![],
            start_folder: None,
            open_folders: Default::default(),
            pin_drag: None,
            looking: Default::default(),
            near: vec![],
            within: vec![],
            clips: vec![],
            sort: Sort::All,
            selected: 0,
            peek: false,
            reads: None,
            screen_day: 0,
            wifi_ask: None,
            wifi_show: false,
            wifi_open: None,
            wifi_forget: None,
            switch: vec![],
            pointed: None,
            monitor: 0,
            main: 0,
            displays: vec![],
            only: None,
            size: None,
            told_on: None,
            claude_ready: false,
            autostart: false,
            settings_at: (0.0, 0.0),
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
    /// Whether things move, or are where they belong at once.
    pub fn moves(&self) -> bool {
        match self.cfg.look.animations {
            Animations::Windows => self.look.animations,
            Animations::On => true,
            Animations::Off => false,
        }
    }
    /// Whether to go easy on the battery: calm, with the wallpaper as glass, and nothing that keeps moving.
    pub fn saving(&self) -> bool {
        match self.cfg.look.saving {
            Saving::Windows => self.saver != 0,
            Saving::Always => true,
            Saving::Never => false,
        }
    }
    /// The colours for everything.
    pub fn colour(&mut self, dark: bool, accent: Color) {
        if let Some(c) = self.contrast {
            self.pal = Palette::contrast(c);
            return;
        }
        let look = &self.cfg.look;
        self.pal = Palette::new(dark, accent, look.tint);
        let line = match look.border {
            Border::Normal => return,
            Border::Clear if dark => Color::WHITE.alpha(0.45),
            Border::Clear => Color::BLACK.alpha(0.30),
            Border::Off => Color::WHITE.alpha(0.0),
        };
        self.pal.rim = (line, line.alpha(line.a * 0.6));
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
    /// The day weeks begin with: 0 = Monday … 6 = Sunday.
    pub fn first_day(&self) -> usize {
        use smooth_core::config::Week;
        match self.cfg.general.week {
            Week::Auto => self.week,
            Week::Monday => 0,
            Week::Saturday => 5,
            Week::Sunday => 6,
        }
    }
    pub fn clock(&self, minutes: i64) -> String {
        smooth_core::date::clock(minutes, self.h24())
    }
    /// Whether dots stand for what is typed here.
    pub fn masked(&self, f: Field) -> bool {
        f == Field::WifiPassword && !self.wifi_show
    }
    /// The time at `secs` as the bar shows it.
    pub fn bar_clock(&self, secs: i64) -> String {
        if self.cfg.status.seconds {
            smooth_core::date::clock_seconds(secs, self.h24())
        } else {
            self.clock(smooth_core::date::minutes(secs))
        }
    }
    /// A day in the calendar that months go by. `None` for the Gregorian one, about which nobody needs to be asked.
    fn dated(&self, day: Date) -> Option<Rc<Day>> {
        let of = self.cfg.general.calendar;
        (of != Calendar::Gregorian).then(|| os::calendars::day(of, day))?
    }
    /// And in the second one, if there is one.
    pub fn second(&self, day: Date) -> Option<Rc<Day>> {
        let of = self.cfg.general.second_calendar;
        (of != self.cfg.general.calendar).then(|| os::calendars::day(of, day))?
    }
    /// `24`, `Thursday, December 24` and `December 2026`, in the calendar in use.
    pub fn day_number(&self, day: Date) -> String {
        self.dated(day).map_or_else(|| day.d.to_string(), |d| d.number.clone())
    }
    pub fn long_date(&self, day: Date) -> String {
        self.dated(day).map_or_else(|| i18n::long_date(day), |d| i18n::weekday_and_day(day.weekday(), &d.number, &d.month))
    }
    pub fn month_year(&self, day: Date) -> String {
        self.dated(day).map_or_else(|| i18n::month_year(day), |d| i18n::month_and_year(&d.title, &d.year))
    }
    /// The first day of the month a day is in, and how many days that has.
    pub fn month_of(&self, day: Date) -> (Date, i64) {
        calendars::month(day, |d| self.dated(d)?.number.parse().ok()).unwrap_or((Date::new(day.y, day.m, 1), day.month_len() as i64))
    }
    /// Today as the bar would show it.
    pub fn bar_date(&self, how: DateShows) -> String {
        let (day, d) = (self.today(), smooth_core::i18n::weekday_alone(self.today().weekday()));
        // Windows writes a date in the calendar of the region, which may be another one.
        let short = || self.dated(day).map_or_else(|| os::util::short_date(day), |d| d.digits.clone());
        match how {
            DateShows::Day => format!("{d} {}", self.day_number(day)),
            DateShows::Windows => short(),
            DateShows::Full => format!("{d} {}", short()),
            DateShows::Off => String::new(),
        }
    }
    pub fn draft(&self, f: Field) -> &str {
        self.drafts.get(&f).map_or("", |t| t.text.as_str())
    }
    /// What is currently in a field including any active IME composition (preedit), for live search and filtering.
    pub fn query(&self, f: Field) -> std::borrow::Cow<'_, str> {
        match self.drafts.get(&f) {
            Some(t) if t.composing() => std::borrow::Cow::Owned(t.display_text()),
            Some(t) => std::borrow::Cow::Borrowed(t.text.as_str()),
            None => std::borrow::Cow::Borrowed(""),
        }
    }
    /// Which of the listed clips to begin with: the one copied last. Those kept for good stand above
    /// it. In a search the best is always the first.
    pub fn newest(&self) -> usize {
        let kept = |id: &u64| self.stash.get(*id).is_some_and(|i| i.pinned);
        self.clips.iter().position(|id| !kept(id)).filter(|_| self.query(Field::Clips).trim().is_empty()).unwrap_or(0)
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
        let key = self.profile(key).map_or(key, |p| if p.icon.is_empty() { &p.app } else { &p.icon });
        let icons = self.icons.borrow();
        match icons.get(key) {
            Some(i) => i.clone(),
            None => {
                self.wanted.borrow_mut().insert(key.to_string());
                None
            }
        }
    }
    /// The picture for an app: the one chosen for it, or its own as long as that one is not there.
    pub fn app_icon(&self, id: &str) -> Option<Rc<Bitmap>> {
        self.cfg.bar.icons.get(id).and_then(|p| self.icon(p)).or_else(|| self.icon(id))
    }
    /// The app behind a notification. Some programs send theirs under a name of their own.
    pub fn sender(&self, n: &os::notify::Note) -> String {
        self.sender_of(&n.aumid, &n.app)
    }
    /// Is nothing to be said about it?
    pub fn mutes(&self, n: &os::notify::Note) -> bool {
        let muted = &self.cfg.alerts.muted;
        muted.contains(&n.aumid) || !muted.is_empty() && muted.contains(&self.sender(n))
    }
    pub fn sender_of(&self, id: &str, name: &str) -> String {
        let apps: Vec<(&str, &str)> = self.apps.iter().map(|a| (a.id.as_str(), a.name.as_str())).collect();
        smooth_core::toast::sender(id, name, &apps).to_string()
    }
    /// The list of notifications: the newest of each sender with the others behind it. With one sender there is nothing
    /// to keep apart.
    pub fn note_rows(&self) -> Vec<NoteRow> {
        let from: Vec<_> = self.history.iter().map(|e| self.group_of(e)).collect();
        let groups = smooth_core::toast::groups(&from);
        let row = |i| NoteRow { i, behind: vec![], group: None, open: false };
        if groups.len() < 2 {
            return (0..from.len()).map(row).collect();
        }
        let mut out = vec![];
        for g in groups {
            let key = &from[g[0]];
            // What somebody reads or answers there does not go out of sight.
            let open = self.unfolded.as_ref() == Some(key) || g[1..].iter().any(|i| self.in_use(&self.history[*i]));
            let behind = g[1..].iter().map(|i| self.history[*i].clone()).collect();
            out.push(NoteRow { behind, group: (g.len() > 1).then(|| key.clone()), open, ..row(g[0]) });
            if open {
                out.extend(g[1..].iter().map(|i| NoteRow { open, ..row(*i) }));
            }
        }
        out
    }
    /// What all of one sender have in common. Of a module that is an app on the phone, or one conversation there.
    fn group_of(&self, e: &Entry) -> String {
        match e {
            Entry::Windows(id) => {
                let n = self.notes.iter().find(|n| n.id == *id);
                n.map_or(String::new(), |n| format!("{}\n{}\n{}", self.sender(n), n.app, n.source.as_deref().unwrap_or("")))
            }
            Entry::Module { at, .. } => {
                let n = self.notice(at);
                n.map_or(String::new(), |n| format!("{}{}\n{}\n{}", smooth_core::ext::APP, at.module, n.source, n.group.as_deref().unwrap_or("")))
            }
        }
    }
    fn in_use(&self, e: &Entry) -> bool {
        let answered = |at: &ItemRef| self.notice(at).is_some_and(|n| self.answering(at, n).is_some());
        self.is_whole(e) || matches!(e, Entry::Module { at, .. } if answered(at))
    }
    /// Is `filed` what Windows made of `balloon`, a message that came with a tray icon? Another app with the same words
    /// is not meant; a sender that is no app has no name to borrow.
    pub fn same_message(&self, balloon: &os::notify::Note, filed: &os::notify::Note) -> bool {
        let from = self.sender(filed);
        (&balloon.title, &balloon.body) == (&filed.title, &filed.body) && (balloon.at - filed.at).abs() <= 5 && (from == self.sender(balloon) || self.app(&from).is_none())
    }
    /// The app a program is part of, or else the program itself.
    pub fn app_of(&self, exe: String) -> String {
        let apps: Vec<(&str, &str)> = self.apps.iter().map(|a| (a.id.as_str(), a.target.as_str())).collect();
        smooth_core::tasks::match_app("", &exe, &apps).map_or(exe, |i| self.apps[i].id.clone())
    }
    pub fn app_name(&self, id: &str) -> String {
        if let Some(a) = self.app(id) {
            return a.name.clone();
        }
        if let Some(module) = id.strip_prefix(smooth_core::ext::APP) {
            return self.ext.name(module).into();
        }
        if let Some(p) = self.profile(id) {
            return p.name.clone();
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
            if m.wanted() || self.pins().contains(&a.id) || self.start_pins().contains(&a.id) {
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
    /// The profile of a browser that a button stands for, if it is one without a shortcut on the taskbar.
    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.get(id).or_else(|| self.cfg.bar.profiles.get(id))
    }
    pub fn pins(&self) -> &[String] {
        self.cfg.bar.pins.as_deref().unwrap_or(&self.taskbar_pins)
    }
    pub fn start_pins(&self) -> StartPins {
        self.cfg.bar.start_pins.clone().unwrap_or_else(|| StartPins::from_bar(self.pins()))
    }
    pub fn start_folder(&self) -> Option<&Folder> {
        self.cfg.bar.start_pins.as_ref()?.folder(self.start_folder?)
    }
    /// Whether the bar of a screen leaves out what is on the others.
    fn own_only(&self, monitor: isize) -> bool {
        let on = self.cfg.bar.apps_on;
        self.displays.iter().filter(|d| d.bar).count() > 1 && (on == AppsOn::Own || on == AppsOn::MainAndOwn && monitor != self.main)
    }
    /// Whether the bar of a screen is where to look for this window. One on a screen without a bar is on the main one.
    fn belongs(&self, w: &os::wins::Win, monitor: isize) -> bool {
        w.monitor == monitor || monitor == self.main && !self.displays.iter().any(|d| d.bar && d.monitor == w.monitor)
    }
    /// The screens that can differ from each other. One alone follows the settings for all of them.
    pub fn choice(&self) -> &[Display] {
        if self.displays.len() > 1 {
            &self.displays
        } else {
            &[]
        }
    }
    pub fn only(&self) -> Option<&Display> {
        self.choice().iter().find(|d| Some(&d.key) == self.only.as_ref())
    }
    /// What the settings call a screen.
    fn key(&self, monitor: isize) -> &str {
        self.choice().iter().find(|d| d.monitor == monitor).map_or("", |d| &d.key)
    }
    pub fn hide_on(&self, monitor: isize) -> Hide {
        self.cfg.bar.hide_on(self.key(monitor))
    }
    /// The islands of a screen, from left to right.
    pub fn islands_on(&self, monitor: isize) -> impl Iterator<Item = Island> + '_ {
        let key = self.key(monitor);
        self.cfg.bar.islands().filter(move |i| self.cfg.bar.is_on(*i, key))
    }
    /// The app buttons of one screen.
    pub fn tasks_on(&self, monitor: isize) -> Vec<Task> {
        let all = self.apps_on(monitor);
        if self.cfg.bar.several == Several::Apart {
            smooth_core::tasks::apart(all, &self.opened)
        } else {
            all
        }
    }
    /// The programs behind the windows of an app, or behind one of them: each window can have its own.
    pub fn programs(&self, id: &str, window: Option<isize>) -> Vec<u32> {
        let own = |w: &&os::wins::Win| self.owner.get(&w.hwnd).is_some_and(|o| o == id) && window.is_none_or(|h| h == w.hwnd);
        let mut pids: Vec<u32> = self.wins.iter().filter(own).map(|w| w.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        pids
    }
    /// The window that a button stands for, if each has its own.
    pub fn one(&self, t: &Task) -> Option<&os::wins::Win> {
        let w = t.windows.first().filter(|_| self.cfg.bar.several == Several::Apart)?;
        self.wins.iter().find(|x| x.hwnd == *w)
    }
    /// The picture on the bar that a window of an app has: that of the app, or one of its own.
    pub fn icon_of(&self, id: &str, window: isize) -> String {
        if self.cfg.bar.several == Several::Apart {
            format!("{id}#{window}")
        } else {
            id.to_string()
        }
    }
    /// The pinned tray icons, as they would be if the one on the pointer were let go now.
    pub fn tray_pins(&self) -> Vec<usize> {
        let mut bar = std::borrow::Cow::Borrowed(&self.cfg.bar);
        if let Some(d) = self.tray_drag.as_ref().filter(|d| d.to != TrayDrop::Keep) {
            d.pins(bar.to_mut());
        }
        let of = |key: &String| (0..self.tray.len()).filter(|i| self.tray[*i].available() && self.tray[*i].pin_key == *key).collect::<Vec<_>>();
        bar.tray_pins.iter().flat_map(of).collect()
    }
    /// The names of the graphics cards. Two of the same model cannot be told apart.
    pub fn cards(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.stats.gpus.iter().map(|g| g.name.as_str()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }
    /// All tray icons somebody wants to see, in their order for the panels.
    pub fn tray_icons(&self) -> Vec<usize> {
        let bar = &self.cfg.bar;
        let mut all: Vec<usize> = (0..self.tray.len()).filter(|i| self.tray[*i].available() && !bar.tray_hidden.contains(&self.tray[*i].pin_key)).collect();
        all.sort_by_key(|i| bar.tray_order.iter().position(|k| *k == self.tray[*i].pin_key).unwrap_or(usize::MAX));
        if let Some(TrayDrag { key, to: TrayDrop::Among(there), .. }) = &self.tray_drag {
            let at = |k: &String| all.iter().position(|i| self.tray[*i].pin_key == *k);
            if let (Some(from), Some(to)) = (at(key), at(there)) {
                smooth_core::layout::move_item(&mut all, from, to);
            }
        }
        all
    }
    /// The apps of one screen.
    pub fn apps_on(&self, monitor: isize) -> Vec<Task> {
        if !self.own_only(monitor) {
            return self.tasks.clone();
        }
        smooth_core::tasks::only(&self.tasks, monitor == self.main, |h| self.wins.iter().any(|w| w.hwnd == h && self.belongs(w, monitor)))
    }
    /// Whether somebody who points at this app gets to see its windows.
    pub fn previewed(&self, id: &str, monitor: isize) -> bool {
        let n = self.windows_on(id, monitor).len();
        match self.cfg.bar.previews {
            Previews::Always => n > 0,
            Previews::Several => n > 1,
            Previews::Never => false,
        }
    }
    /// The windows an app button of that screen stands for, front to back. If they are all elsewhere, those.
    pub fn windows_on(&self, id: &str, monitor: isize) -> Vec<&os::wins::Win> {
        let all: Vec<_> = self.wins.iter().filter(|w| self.owner.get(&w.hwnd).is_some_and(|o| o == id) && !self.away.contains(&w.hwnd)).collect();
        let own: Vec<_> = all.iter().copied().filter(|w| self.belongs(w, monitor)).collect();
        if own.is_empty() || !self.own_only(monitor) {
            all
        } else {
            own
        }
    }
    /// Of the small things that change the pill says only the last one.
    pub fn hush(&mut self) {
        (self.volume_until, self.light, self.hint, self.keyboard_until) = (None, None, None, None);
    }
    /// The music, if the pill is to show it.
    pub fn music(&self) -> Option<&os::media::Track> {
        self.track.as_ref().filter(|t| self.heard(t))
    }
    fn heard(&self, t: &os::media::Track) -> bool {
        self.cfg.pill.music && !self.cfg.pill.quiet.contains(&t.app)
    }
    /// The number of the line that is being sung.
    pub fn line(&self) -> Option<usize> {
        lyrics::line_at(self.lyrics.as_ref()?, self.music()?.now())
    }
    /// Is this a screen that tells about what is new?
    pub fn tells(&self, monitor: isize) -> bool {
        self.told_on.is_none_or(|m| m == monitor)
    }
    /// What the pill of that screen shows.
    pub fn pill(&self, monitor: isize) -> Pill {
        let now = Instant::now();
        if self.volume_until.is_some_and(|t| t > now) {
            Pill::Volume
        } else if self.light.is_some_and(|l| l.1 > now) {
            Pill::Light
        } else if self.keyboard_until.is_some_and(|t| t > now) && self.keyboard.layout().is_some() {
            Pill::Keyboard
        } else if self.hint.as_ref().is_some_and(|h| h.until > now) {
            Pill::Hint
        } else {
            self.pill_below(monitor)
        }
    }
    /// What it shows when that moment is over.
    pub fn pill_below(&self, monitor: isize) -> Pill {
        let now = Instant::now();
        if self.shot.is_some_and(|s| s.until > now) {
            Pill::Shot
        } else if self.tells(monitor) && self.code.as_ref().is_some_and(|c| c.until > now) {
            Pill::Code
        } else if self.music().is_some() && self.song_until.is_some_and(|t| t > now) && self.going_on(Urgency::High).is_none() {
            Pill::Media
        } else {
            self.pill_rest()
        }
    }
    /// What goes on in the modules, if it is that urgent.
    fn going_on(&self, u: Urgency) -> Option<ItemRef> {
        self.ext.activity().filter(|a| a.1.urgency == u).map(|a| a.0)
    }
    /// What it shows when nothing has just happened. That can last for hours.
    pub fn pill_rest(&self) -> Pill {
        if let Some(at) = self.going_on(Urgency::High) {
            Pill::Module(at)
        } else if self.timer.is_some() {
            Pill::Timer
        } else if let Some(at) = self.going_on(Urgency::Normal) {
            Pill::Module(at)
        } else if self.music().is_some_and(|t| t.playing || self.keys.is_some_and(|k| k.hold)) {
            Pill::Media
        } else if let Some((start, title)) = self.next_event() {
            Pill::Next(start, title.into())
        } else if !self.busy_agents().is_empty() {
            Pill::Agents
        } else if let Some(at) = self.going_on(Urgency::Low) {
            Pill::Module(at)
        } else if self.music().is_some() && self.gives_way().is_none_or(|t| t > Instant::now()) {
            Pill::Media
        } else {
            Pill::Idle
        }
    }
    /// Between two songs Windows reports a pause, or nothing at all, for a moment. Whether that is worth waiting for: the
    /// pill would show something else in between. `open`: somebody is looking at the button, which must answer at once.
    pub fn between_songs(&self, next: Option<&os::media::Track>, open: bool) -> bool {
        let Some(now) = &self.track else { return false };
        let Some(next) = next else { return true };
        !open && now.playing && !next.playing && now.app == next.app && (self.next_event().is_some() || !self.busy_agents().is_empty())
    }
    /// How long the pill shows what has become of the music, if that is news.
    pub fn song_news(&self, next: Option<&os::media::Track>) -> Option<Duration> {
        let (was, is) = (self.track.as_ref()?, next.filter(|t| self.cfg.home.new_songs && self.heard(t))?);
        if (&was.title, &was.artist, &was.app) != (&is.title, &is.artist, &is.app) {
            is.playing.then_some(Duration::from_millis(2500))
        } else {
            (was.playing != is.playing).then_some(Duration::from_millis(1500))
        }
    }
    /// When silent music leaves the pill to what the user has chosen to see there. The greeting has always waited for its end.
    pub fn gives_way(&self) -> Option<Instant> {
        self.silent.filter(|_| self.cfg.pill.at_rest != AtRest::Greeting).map(|t| t + SILENCE)
    }
    /// What the pill of an upright bar tells in full once, and then in short. `None`: nothing, or something that says so itself.
    pub fn pill_news(&self) -> Option<String> {
        match self.pill_rest() {
            Pill::Timer => self.timer.as_ref().map(|t| format!("timer{}{}", t.focus, t.total)),
            Pill::Agents => self.busy_agents().first().map(|a| format!("{}{}", a.id, a.phase.waits())),
            Pill::Next(start, title) => Some(format!("{start}{title}")),
            Pill::Media => Some("music".into()),
            Pill::Module(at) => Some(format!("{}/{}", at.module, at.item)),
            _ => None,
        }
    }
    /// Whether the pill of an upright bar lies down over the windows to say all it has to say. What goes on for longer has
    /// done so when it was new, and does it again while it is pointed at.
    pub fn pill_lies(&self, monitor: isize) -> bool {
        let (what, now) = (self.pill(monitor), Instant::now());
        let news = [self.told_until, self.song_until.filter(|_| what == Pill::Media)].into_iter().flatten().any(|t| t > now);
        let more = what != self.pill_rest() || news || self.keys.is_some_and(|k| k.monitor == monitor);
        self.cfg.bar.edge.upright() && what != Pill::Idle && more && self.no_place.get() != Some(monitor)
    }
    /// Whether the pill stays off the bar, as it has nothing to say.
    pub fn pill_away(&self, monitor: isize) -> bool {
        self.cfg.pill.at_rest == AtRest::Nothing && self.pill(monitor) == Pill::Idle
    }
    /// T3 Code, if it is installed.
    pub fn t3(&self) -> Option<&os::apps::App> {
        self.app_by(Maker::T3)
    }
    /// The app agents of this kind belong to. One that is a command in a terminal has none.
    pub fn app_by(&self, by: Maker) -> Option<&os::apps::App> {
        by.apps().iter().find_map(|n| self.apps.iter().find(|a| a.name.starts_with(n)))
    }
    /// The window an agent works in, if it is known which processes run it: an app of its own, or the terminal.
    pub fn window(&self, a: &Agent) -> Option<&os::wins::Win> {
        a.within.iter().find_map(|p| self.wins.iter().find(|w| w.pid == *p))
    }
    /// The app that stands for an agent.
    pub fn agent_app(&self, a: &Agent) -> Option<&os::apps::App> {
        self.app_by(a.by).or_else(|| self.app(self.owner.get(&self.window(a)?.hwnd)?))
    }
    /// The agents that wait for the user, or else those at work, if that is of interest.
    pub fn busy_agents(&self) -> Vec<&Agent> {
        let all = || self.agents.iter().flatten();
        let waiting: Vec<_> = all().filter(|a| a.phase.waits()).collect();
        if waiting.is_empty() {
            all().filter(|a| a.phase == Phase::Working && self.cfg.alerts.of(a.by) == Agents::All).collect()
        } else {
            waiting
        }
    }
    /// What an app wears on its icon: the picture of its first window that has one, or else its number.
    pub fn badge(&self, t: &Task) -> Option<Badge> {
        if !self.cfg.bar.badges {
            return None;
        }
        let number = |id: &str| self.numbers.get(&id.to_lowercase()).cloned();
        let of_window = || self.wins.iter().filter(|w| t.windows.contains(&w.hwnd)).find_map(|w| number(&w.aumid));
        let picture = t.windows.iter().find_map(|w| self.badges.get(w)).cloned();
        picture.map(Badge::Picture).or_else(|| number(&t.id).or_else(of_window).map(Badge::Number))
    }
    /// How far an app is with something; of several windows the one that will take longest. Less than one per
    /// cent is nothing to show: a program can say that it is at work and never get anywhere.
    pub fn progress(&self, t: &Task) -> Option<os::tray::Progress> {
        let seen = |p: &&os::tray::Progress| self.cfg.bar.badges && (p.percent > 0 || p.pace != os::tray::Pace::Going);
        t.windows.iter().filter_map(|w| self.progress.get(w)).filter(seen).min_by_key(|p| p.percent).copied()
    }
    /// Does a program want the user?
    pub fn alert(&self, t: &Task) -> bool {
        let here = |a: &Agent| match a.within[..] {
            [] => !t.windows.is_empty() && self.app_by(a.by).is_some_and(|p| p.id == t.id),
            _ => self.window(a).is_some_and(|w| t.windows.contains(&w.hwnd)),
        };
        self.blinking.contains_key(&t.id) || t.windows.iter().any(|w| self.attention.contains(w)) || self.agents.iter().flatten().any(|a| a.phase.waits() && here(a))
    }
    /// Does any of those on the bar there, or one that only has an icon in the notification area?
    pub fn alerts(&self, monitor: isize) -> bool {
        !self.blinking.is_empty() || self.tasks_on(monitor).iter().any(|t| self.alert(t))
    }
    /// The first event starting within the hour, own ones included.
    fn next_event(&self) -> Option<(i64, &str)> {
        let events = self.events.iter().filter(|e| !e.all_day).map(|e| (e.start, e.title.as_str()));
        let own = self.own.iter().filter(|e| !e.is_all_day()).map(|e| (e.start, e.title.as_str()));
        let soon = self.now - 300..=self.now + 3600;
        let (first, last) = (Date::of(*soon.start()), Date::of(*soon.end()));
        let days = [Some(first), Some(last).filter(|d| *d != first)];
        let theirs = days.into_iter().flatten().flat_map(|d| self.ext.on_day(d)).filter(|(_, e)| !e.all_day).map(|(_, e)| (e.start, e.title.as_str()));
        events.chain(own).chain(theirs).filter(|e| soon.contains(&e.0)).min_by_key(|e| e.0)
    }

    /// What begins so many seconds from now, and was not told yet: `told` is the time up to which that was asked. While others see the screen
    /// it waits, and is told afterwards if it has not begun by then, or only just.
    pub fn reminders(&self, told: &mut i64, before: i64, shared: impl Fn() -> bool) -> Vec<Planned> {
        let mut due: Vec<Planned> = vec![];
        if before > 0 {
            // The other days have nothing that could count.
            let (first, last) = (Date::of((*told + before + 1).max(self.now - 300)), Date::of(self.now + before));
            for day in (first.days()..=last.days()).map(|d| first.add(d - first.days())) {
                // One that began the day before is there as well.
                let new = |e: &Planned| !e.all_day && e.start >= day.at(0) && smooth_core::date::soon(e.start, before, *told, self.now);
                for e in self.agenda(day).into_iter().filter(new) {
                    if !due.iter().any(|d| (d.start, &d.title) == (e.start, &e.title)) {
                        due.push(e);
                    }
                }
            }
            if !due.is_empty() && shared() {
                return vec![];
            }
        }
        *told = self.now;
        due
    }

    // --- the calendar ---

    /// The weeks with the month on show: their first day, and how many there are.
    pub fn weeks(&self) -> (Date, i64) {
        let (first, len) = self.month_of(self.day);
        let start = first.week_start(self.first_day());
        (start, (first.days() - start.days() + len + 6) / 7)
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
                None => v.push(Planned { place: e.place.clone(), link: e.link.clone(), ..of(e.start, e.end, e.all_day, &e.title) }),
                Some(i) => {
                    if !e.place.is_empty() {
                        v[i].place = e.place.clone();
                    }
                    if v[i].link.is_none() {
                        v[i].link = e.link.clone();
                    }
                }
            }
        }
        let own = self.own.iter().enumerate().filter(|(_, e)| e.start >= a && e.start < b);
        v.extend(own.map(|(i, e)| Planned { own: Some(i), ..of(e.start, e.start, e.is_all_day(), &e.title) }));
        v.sort_by(|a, b| b.all_day.cmp(&a.all_day).then(a.start.cmp(&b.start)).then_with(|| a.title.cmp(&b.title)));
        v
    }
    /// Whether new events go to a module, and not into the list that is kept here.
    pub fn adds_to_module(&self) -> bool {
        self.ext.takes_events().is_some()
    }
    /// The address of the video call that starts then, once it is time to go there.
    pub fn call(&self, start: i64) -> Option<&String> {
        self.events.iter().filter(|e| e.start == start && start - self.now <= 600).find_map(|e| e.link.as_ref())
    }
    /// The day so many leaves of the calendar further: months when a `whole` one is open, otherwise weeks.
    pub fn leaf(&self, n: i64, whole: bool) -> Date {
        if whole {
            calendars::further(self.day, n, |d| self.dated(d)?.number.parse().ok()).unwrap_or_else(|| self.day.add_months(n as i32))
        } else {
            self.day.add(n * 7)
        }
    }
    /// One that is on a card first: it may know about a tray icon.
    pub fn note(&self, id: u32) -> Option<&os::notify::Note> {
        self.cards.iter().rev().map(|c| &c.note).chain(&self.notes).find(|n| n.id == id)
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
            To::Thread(_) => true,
            To::Meet(m) => self.ext.idle().any(|i| i.0 == m),
            _ => c.note.id == 0 || self.notes.iter().any(|n| n.id == c.note.id),
        });
        self.cards = cards;
    }
    /// Let a card come out. Returns its number.
    pub fn show_card(&mut self, note: os::notify::Note, to: To) -> u64 {
        // The same one again takes the place of the one before. A program has one balloon at a time, and the bar
        // says a thing once.
        let same = |n: &os::notify::Note| n.id == note.id && (n.id != 0 || n.aumid == note.aumid && (!n.aumid.is_empty() || n.app == note.app && n.title == note.title));
        let by_sender = matches!(to, To::Sender | To::Flash);
        self.cards.retain(|c| c.to != to || by_sender && !same(&c.note));
        if self.cards.len() >= CARDS_OUT {
            self.cards.remove(0);
        }
        let notice = if let To::Notice(at) = &to { self.notice(at).cloned() } else { None };
        self.last_card = self.last_card % MOST_CARDS + 1;
        self.cards.push(Card { no: self.last_card, note, to, notice });
        self.last_card
    }
    /// Whether the module for downloads has just told that this file is there.
    pub fn told_of_file(&self, name: &str, now: u64) -> bool {
        self.ext.notices().any(|(at, n)| at.module == DOWNLOADS && n.title == name && n.action.is_some() && n.time + 15_000 > now)
    }
    /// The same the other way round: the card of the module can do more, so ours goes.
    pub fn takes_over_file(&mut self, at: &ItemRef) {
        let Some(name) = self.notice(at).filter(|_| at.module == DOWNLOADS).map(|n| n.title.clone()) else { return };
        self.cards.retain(|c| !matches!(&c.to, To::File(p) if p.rsplit(['\\', '/']).next() == Some(&name)));
    }
    /// Whether the person has the recorder of ours record now. Not for what it does by itself in the background.
    pub fn recorded(&self) -> bool {
        self.ext.pages().any(|(at, _)| at.module == "recording" && at.item == "recording")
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
            (_, Tap::Button(0)) if c.extra().is_some() => c.extra()?.2,
            (To::File(p), Tap::Open) if smooth_core::downloads::starts_something(p) => Act::Reveal(p.clone()),
            (To::File(p), Tap::Open) => Act::Url(p.clone()),
            // After a while of focus: to the break that has begun, and to what came in the meantime.
            (To::Timer(true), Tap::Open) => Act::Open(What::Home),
            (To::Sender | To::Flash | To::File(_) | To::Timer(_) | To::Event(_), _) if c.note.id == 0 => return None,
            (To::Sender | To::Flash | To::Timer(_) | To::Event(_), Tap::Open) => Act::NoteOpen(c.note.id),
            (To::Sender | To::Flash | To::File(_) | To::Timer(_) | To::Event(_), _) => Act::NoteDismiss(c.note.id),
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
        let told = n.tray.is_some()
            || match &n.click {
                Some(Click::Open(_)) => true,
                Some(Click::Tell(_)) => !n.aumid.is_empty(),
                _ => false,
            };
        told || !n.aumid.is_empty() && self.there(&self.sender(n))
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
            (To::Sender | To::Flash, _) => self.note_leads(&c.note),
            (To::File(_), _) => true,
            (To::Timer(focus), _) => *focus,
            (To::Event(_), _) => false,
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
            To::Thread(_) | To::Meet(_) => true,
            _ => c.note.id == 0 || twin != Some(c.note.id),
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
    let at = (n.time / 1000) as i64;
    os::notify::Note { id: 0, app: n.source.clone(), aumid: String::new(), title: n.title.clone(), body, at, face: None, click: None, source: None, tray: None, asks: false }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    /// A screen for the settings.
    pub fn display(monitor: isize, key: &str, bar: bool) -> Display {
        Display { monitor, key: key.into(), name: key.into(), main: monitor == 1, bar, at: Default::default() }
    }
    fn with(apps: Vec<os::apps::App>) -> State {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.apps = apps;
        st
    }
    #[test]
    fn movement_and_saving_follow_windows_unless_told_otherwise() {
        let mut st = with(vec![]);
        for windows in [true, false] {
            (st.look.animations, st.saver) = (windows, if windows { 2 } else { 0 });
            let mut now = |a, s| {
                (st.cfg.look.animations, st.cfg.look.saving) = (a, s);
                (st.moves(), st.saving())
            };
            assert_eq!(now(Animations::Windows, Saving::Windows), (windows, windows));
            assert_eq!(now(Animations::On, Saving::Always), (true, true));
            assert_eq!(now(Animations::Off, Saving::Never), (false, false));
        }
    }
    #[test]
    fn an_app_keeps_its_own_icon_until_the_chosen_one_is_there() {
        let mut st = with(vec![]);
        st.cfg.bar.icons.insert("app".into(), "chosen.png".into());
        let (own, chosen) = (Bitmap::new(1, 1, vec![0; 4]), Bitmap::new(1, 1, vec![255; 4]));
        st.icons.borrow_mut().insert("app".into(), Some(own.clone()));
        assert!(Rc::ptr_eq(&st.app_icon("app").unwrap(), &own));
        assert!(st.wanted.borrow().contains("chosen.png"));
        for (file, seen) in [(None, &own), (Some(chosen.clone()), &chosen)] {
            st.icons.borrow_mut().insert("chosen.png".into(), file);
            assert!(Rc::ptr_eq(&st.app_icon("app").unwrap(), seen));
        }
    }
    #[test]
    fn a_program_is_not_taken_for_an_app_without_one() {
        let app = |id: &str, target: &str| os::apps::App { id: id.into(), target: target.into(), ..Default::default() };
        let st = with(vec![app("Store!App", ""), app("Maker.Game", r"C:\Game\GameLauncher.exe")]);
        for (exe, id) in [("", ""), (r"C:\Game\Bin\Game.exe", "Maker.Game"), (r"C:\Other\o.exe", r"C:\Other\o.exe")] {
            assert_eq!(st.app_of(exe.into()), id);
        }
    }
    #[test]
    fn a_message_is_known_again_by_its_words_and_its_sender() {
        let mut st = with(["Mail", "Chat"].map(|id| os::apps::App { id: id.into(), name: id.into(), ..Default::default() }).into());
        let note = |id, aumid: &str, body: &str, at| os::notify::Note {
            id,
            app: String::new(),
            aumid: aumid.into(),
            title: "Hi".into(),
            body: body.into(),
            at,
            face: None,
            click: None,
            source: None,
            asks: false,
            tray: None,
        };
        let balloon = note(0, "Mail", "there", 100);
        let filed = [note(1, "Mail", "there", 101), note(2, "Some.Program", "there", 100), note(3, "Chat", "there", 100), note(4, "Mail", "you", 100), note(5, "Mail", "there", 90)];
        assert_eq!(filed.map(|n| st.same_message(&balloon, &n)), [true, true, false, false, false]);
        // An app is quiet with all of its senders, and one that is in no list goes by its own name.
        st.cfg.alerts.muted = vec!["Mail".into(), "Some.Program".into()];
        assert_eq!(["Mail", "Mail.Work", "Some.Program", "Chat"].map(|a| st.mutes(&note(1, a, "", 0))), [true, true, true, false]);
    }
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
        assert_eq!((st.pill(0), st.unread(), no), (Pill::Idle, 1, 1), "the pill stays as it is");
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
        let note = |id, title: &str| os::notify::Note {
            id,
            app: "Mail".into(),
            aumid: "mail".into(),
            title: title.into(),
            body: String::new(),
            at: 5,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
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
            st.show_card(
                os::notify::Note { id, app: app.into(), aumid: aumid.into(), title: title.into(), body: body.into(), at: 5, face: None, click: None, source: None, tray: None, asks: false },
                To::Sender,
            );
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
        let note =
            os::notify::Note { id: 4, app: "Mail".into(), aumid: "mail".into(), title: "Harbour".into(), body: String::new(), at: 5, face: None, click: None, source: None, tray: None, asks: false };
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
            click: link.map(|l| Click::Open(l.into())),
            source: None,
            tray: None,
            asks: false,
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
        st.displays = [(1, true), (2, true), (3, false)].map(|(monitor, bar)| display(monitor, "", bar)).into();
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
        st.displays[1].bar = false;
        assert_eq!(shown(&st, 1), "pin0 a2 b1 c1");
        st.cfg.bar.several = Several::Apart;
        st.opened = vec![11, 10];
        assert_eq!(shown(&st, 1), "pin0 a1 a1 b1 c1");
        assert_eq!(st.tasks_on(1).iter().filter_map(|t| st.one(t)).map(|w| w.hwnd).collect::<Vec<_>>(), [11, 10, 12, 13]);
    }
    #[test]
    fn screens_are_told_apart() {
        let m = |id, n: u8, x| os::util::Monitor { id, name: format!(r"\\.\DISPLAY{n}"), x, y: 0, w: 1920, h: 1080, scale: 1.0, primary: id == 1 };
        let all = [m(1, 1, 0), m(2, 2, -1920), m(3, 3, 1920), m(4, 4, 3840), m(5, 5, 5760)];
        let name = |n: u8, path: &str, label: &str| (format!(r"\\.\DISPLAY{n}"), os::util::MonitorName { path: path.into(), label: label.into() });
        let names = HashMap::from([name(1, "p1", "Desk"), name(2, "p2", "Desk"), name(3, "p3", ""), name(4, "twin", "Glasses"), name(5, "twin", "Remote")]);
        let v = Display::list(&all, &names);
        assert_eq!(v.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["Desk (2)", "Desk (1)", "Screen 3", "Glasses", "Remote"]);
        assert!(v[0].main && !v[1].main && v[1].at == smooth_core::rect(-1920.0, 0.0, 1920.0, 1080.0));
        assert_eq!(v.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["p1", "p2", "p3", r"\\.\DISPLAY4", r"\\.\DISPLAY5"]);
    }
    #[test]
    fn what_is_said_of_one_screen_counts_beside_others() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.displays = vec![display(1, "desk", true), display(2, "tv", true)];
        st.cfg.bar.on_screen("tv", |s| (s.hide, s.without) = (Some(Hide::Always), vec![Island::Status]));
        st.only = Some("tv".into());
        assert_eq!((st.hide_on(1), st.hide_on(2), st.only().map(|d| d.monitor)), (Hide::Never, Hide::Always, Some(2)));
        assert_eq!((st.islands_on(1).count(), st.islands_on(2).count()), (7, 6));
        // Alone, a screen without a clock would be the only one there is.
        st.displays.remove(0);
        assert_eq!((st.hide_on(2), st.islands_on(2).count(), st.only()), (Hide::Never, 7, None));
    }
    #[test]
    fn the_calendar_turns_by_what_it_shows() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.day = Date::new(2026, 1, 31);
        assert_eq!(st.leaf(-1, false), Date::new(2026, 1, 24));
        assert_eq!([st.leaf(1, true), st.leaf(-2, true)], [Date::new(2026, 2, 28), Date::new(2025, 11, 30)]);
        assert_eq!(st.month_of(st.day), (Date::new(2026, 1, 1), 31));
        // The months of Iran begin between ours: this is 31 Ordibehesht, and Mehr has only 30 days.
        st.cfg.general.calendar = Calendar::Persian;
        st.day = Date::new(2026, 5, 21);
        assert_eq!((st.month_of(st.day), st.day_number(st.day).as_str()), ((Date::new(2026, 4, 21), 31), "31"));
        assert_eq!([st.leaf(1, true), st.leaf(5, true), st.leaf(1, false)], [Date::new(2026, 6, 21), Date::new(2026, 10, 22), Date::new(2026, 5, 28)]);
        // The same one twice says nothing.
        st.cfg.general.second_calendar = Calendar::Persian;
        assert_eq!(st.second(st.day), None);
    }
    #[test]
    fn a_stale_notification_click_cannot_open_a_different_toast() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let note =
            |id| os::notify::Note { id, app: String::new(), aumid: String::new(), title: String::new(), body: String::new(), at: 0, face: None, click: None, source: None, tray: None, asks: false };
        st.notes.push(note(1));
        let no = st.show_card(note(2), To::Sender);
        assert_eq!(st.note(1), Some(&note(1)));
        assert_eq!(st.note(2), Some(&note(2)));
        st.notes.clear();
        assert_eq!(st.note(1), None);
        st.take_card(no);
        assert_eq!(st.note(2), None);
    }
    #[test]
    fn news_is_told_on_one_screen_or_on_all() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let until = Instant::now() + Duration::from_secs(60);
        st.code = Some(Code { digits: "482913".into(), from: "Bank".into(), copied: false, until });
        assert_eq!([st.pill(1), st.pill(2)], [Pill::Code, Pill::Code]);
        st.told_on = Some(2);
        assert_eq!([st.pill(1), st.pill(2)], [Pill::Idle, Pill::Code]);
        // The volume belongs to whoever turns it, wherever they look.
        st.volume_until = Some(until);
        assert_eq!([st.pill(1), st.pill(2)], [Pill::Volume, Pill::Volume]);
    }
    #[test]
    fn a_stopwatch_counts_up_and_never_ends() {
        let mut t = Timer::up(Duration::from_secs(75));
        assert_eq!((t.shown().0.as_str(), t.over()), ("1:15", false));
        t.paused = Some(Duration::from_secs(90));
        t.go_on();
        assert_eq!((t.shown().0.as_str(), t.paused), ("1:30", None));
        assert!(Timer { ends: Instant::now(), ..Timer::new(60, false) }.over());
    }
    #[test]
    fn a_card_of_the_bar_itself_has_a_button_for_what_comes_next() {
        let mut st = plain();
        let note = |title: &str| os::notify::Note {
            id: 0,
            app: smooth_core::APP.into(),
            aumid: String::new(),
            title: title.into(),
            body: String::new(),
            at: 5,
            face: None,
            click: None,
            source: None,
            tray: None,
            asks: false,
        };
        let all = [To::Timer(true), To::Timer(false), To::Event(Some("https://meet.example/a".into())), To::Event(None), To::File(r"C:\Pier\plan.pdf".into()), To::File(r"C:\Pier\setup.exe".into())];
        let nos = all.map(|to| st.show_card(note("Harbour"), to));
        let of = |i: usize, p| st.pressed(st.card(nos[i]).unwrap(), p);
        assert!(matches!(of(0, Tap::Button(0)), Some(Act::Snooze(true))) && matches!(of(1, Tap::Button(0)), Some(Act::Snooze(false))));
        assert!(matches!(of(0, Tap::Open), Some(Act::Open(What::Home))) && of(1, Tap::Open).is_none());
        assert!(matches!(of(2, Tap::Button(0)), Some(Act::Join(_))) && of(3, Tap::Button(0)).is_none());
        // What starts something is only shown.
        assert!(matches!(of(4, Tap::Open), Some(Act::Url(_))) && matches!(of(5, Tap::Open), Some(Act::Reveal(_))));
        assert!((0..6).all(|i| of(i, Tap::Dismiss).is_none()));
    }
    pub fn track(app: &str, playing: bool) -> os::media::Track {
        let (title, artist) = ("Northern Lights".into(), "The Quiet Hours".into());
        os::media::Track {
            app: app.into(),
            title,
            artist,
            cover: None,
            playing,
            position: 0.0,
            duration: 200.0,
            at: Instant::now(),
            can_next: true,
            can_prev: true,
            can_seek: true,
            source: Some(0),
            sources: 1,
        }
    }
    #[test]
    fn the_pill_of_an_upright_bar_lies_down_only_to_tell() {
        use smooth_core::config::Edge;
        let look = os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.track = Some(track("player", true));
        let soon = Some(Instant::now() + Duration::from_secs(60));
        st.volume_until = soon;
        assert!(!st.pill_lies(1), "it always does on the others");
        for edge in [Edge::Left, Edge::Right] {
            (st.cfg.bar.edge, st.volume_until) = (edge, soon);
            assert!(st.pill_lies(1) && st.pill_lies(2));
            // A panel is open there, on one of the screens.
            st.no_place.set(Some(1));
            assert!(!st.pill_lies(1) && st.pill_lies(2));
            (st.volume_until, st.no_place) = (None, Cell::new(None));
            assert!(!st.pill_lies(1), "music can go on for hours");
            st.told_until = soon;
            assert!(st.pill_lies(1));
            (st.told_until, st.keys) = (None, Some(Keys { monitor: 2, width: 200.0, hold: false }));
            assert!(!st.pill_lies(1) && st.pill_lies(2), "where it is pointed at");
            st.keys = None;
        }
        let playing = st.pill_news();
        assert!(playing.is_some());
        st.track = None;
        assert_eq!((st.pill_news(), st.pill_lies(1)), (None, false));
        assert_ne!(playing, st.pill_news());
    }
    #[test]
    fn the_pill_keeps_the_song_until_the_next_one() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        assert!(!st.between_songs(None, false));
        st.track = Some(track("a", true));
        let (paused, other) = (track("a", false), track("b", false));
        assert!(st.between_songs(None, false) && !st.between_songs(Some(&track("a", true)), false));
        assert!(!st.between_songs(Some(&paused), false), "the song stays in the pill anyway");
        st.now = Date::new(2026, 12, 24).at(14 * 60 + 30);
        st.own = vec![OwnEvent { title: "Dentist".into(), start: st.now + 600, all_day: None }];
        assert!(st.between_songs(Some(&paused), false));
        assert!(!st.between_songs(Some(&paused), true) && !st.between_songs(Some(&other), false));
    }
    #[test]
    fn a_new_song_is_shown_for_a_moment_if_that_is_wanted() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let song = |title: &str, playing| os::media::Track { title: title.into(), ..track("a", playing) };
        let (a, b) = (song("One", true), song("Two", true));
        assert!(st.song_news(Some(&a)).is_none(), "it was already playing when Mantel began");
        st.track = Some(a.clone());
        assert!(st.song_news(Some(&b)).is_none(), "nobody asked for it");
        st.cfg.home.new_songs = true;
        assert!(st.song_news(Some(&b)).is_some() && st.song_news(Some(&song("One", false))).is_some());
        assert!(st.song_news(Some(&a)).is_none() && st.song_news(None).is_none());
        st.cfg.pill.quiet = vec!["a".into()];
        assert!(st.song_news(Some(&b)).is_none(), "the pill leaves this player out");
        st.cfg.pill.quiet.clear();
        st.timer = Some(Timer { ends: Instant::now(), total: 60, paused: None, focus: false });
        assert!(st.pill(0) == Pill::Timer);
        st.song_until = Some(Instant::now() + Duration::from_secs(9));
        assert!(st.pill(0) == Pill::Media);
    }
    #[test]
    fn music_that_is_left_out_is_not_in_the_pill() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.track = Some(track("video", true));
        assert_eq!(st.pill(0), Pill::Media);
        st.cfg.pill.quiet = vec!["video".into()];
        assert_eq!(st.pill(0), Pill::Idle);
        st.track = Some(track("songs", false));
        assert_eq!(st.pill(0), Pill::Media);
        st.cfg.pill.music = false;
        assert_eq!(st.pill(0), Pill::Idle);
    }
    #[test]
    fn music_paused_in_the_pill_stays_there() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.track = Some(track("player", false));
        st.events = vec![Event { title: "Dentist".into(), place: String::new(), start: st.now + 600, end: st.now + 1200, all_day: false, link: None }];
        assert!(matches!(st.pill(0), Pill::Next(..)));
        st.keys = Some(Keys { monitor: 1, width: 200.0, hold: true });
        assert_eq!(st.pill(0), Pill::Media);
        st.track = None;
        assert!(matches!(st.pill(0), Pill::Next(..)));
    }
    #[test]
    fn silent_music_gives_way_to_what_was_chosen() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.track = Some(track("player", false));
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
        st.silent = ago(400);
        assert_eq!(st.pill(0), Pill::Media);
        st.cfg.pill.at_rest = AtRest::Nothing;
        assert!(st.pill_away(0));
        st.silent = ago(20);
        assert_eq!((st.pill(0), st.pill_away(0)), (Pill::Media, false));
        st.track = None;
        assert!(st.pill_away(0));
        st.volume_until = Some(Instant::now() + Duration::from_secs(60));
        assert!(!st.pill_away(0));
    }
    #[test]
    fn previews_can_be_kept_for_apps_with_several_windows() {
        let mut st = with(vec![]);
        for (hwnd, app) in [(1, "one"), (2, "two"), (3, "two")] {
            st.owner.insert(hwnd, app.into());
            st.wins.push(os::wins::Win { hwnd, title: String::new(), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: 1 });
        }
        let mut shown = |p| {
            st.cfg.bar.previews = p;
            ["none", "one", "two"].map(|id| st.previewed(id, 1))
        };
        assert_eq!(shown(Previews::Always), [false, true, true]);
        assert_eq!(shown(Previews::Several), [false, false, true]);
        assert_eq!(shown(Previews::Never), [false; 3]);
    }
    #[test]
    fn an_app_wears_the_badge_of_one_of_its_windows() {
        let mut st = with(vec![]);
        let task = |id: &str, windows: &[isize]| Task { id: id.into(), windows: windows.to_vec(), pinned: true };
        let b = Bitmap::new(1, 1, vec![255; 4]);
        st.badges.insert(11, b.clone());
        assert!(st.badge(&task("a", &[10, 11])) == Some(Badge::Picture(b)));
        assert!(st.badge(&task("a", &[10])).is_none() && st.badge(&task("a", &[])).is_none());
        // An app from the Store has a number instead, also without a window.
        st.numbers.insert("shop.chat_x!app".into(), "3".into());
        assert!(st.badge(&task("Shop.Chat_x!App", &[])) == Some(Badge::Number("3".into())));
        st.cfg.bar.badges = false;
        assert!(st.badge(&task("Shop.Chat_x!App", &[])).is_none() && st.badge(&task("a", &[11])).is_none(), "switched off");
    }
    #[test]
    fn an_app_shows_the_work_that_will_take_longest() {
        let mut st = with(vec![]);
        let at = |percent| os::tray::Progress { percent, pace: os::tray::Pace::Going };
        st.progress = [(2, at(98)), (3, at(12)), (9, at(5))].into();
        let mut of = |windows: &[isize], on| {
            st.cfg.bar.badges = on;
            st.progress(&Task { id: "a".into(), windows: windows.to_vec(), pinned: false }).map(|p| p.percent)
        };
        assert_eq!((of(&[1, 2, 3], true), of(&[1, 2], true), of(&[1], true), of(&[2], false)), (Some(12), Some(98), None, None));
        // At work, but nothing to show for it yet.
        st.cfg.bar.badges = true;
        st.progress = [(4, at(0)), (5, os::tray::Progress { percent: 0, pace: os::tray::Pace::Paused }), (6, at(1))].into();
        let of = |windows: &[isize]| st.progress(&Task { id: "a".into(), windows: windows.to_vec(), pinned: false }).map(|p| p.percent);
        assert_eq!((of(&[4]), of(&[5]), of(&[4, 6])), (None, Some(0), Some(1)));
    }
    #[test]
    fn a_pinned_profile_is_known_without_a_window() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let p = |name: &str, icon: &str| Profile { app: "B".into(), name: name.into(), icon: icon.into(), command: "b.exe".into() };
        st.cfg.bar.profiles.insert("B.2".into(), p("Work", r"C:\2.ico"));
        assert_eq!(st.app_name("B.2"), "Work");
        assert!(st.icon("B.2").is_none() && st.wanted.borrow().contains(r"C:\2.ico"), "its own picture is asked for");
        // An open window knows better.
        st.profiles.insert("B.2".into(), p("Renamed", ""));
        assert_eq!(st.app_name("B.2"), "Renamed");
        assert!(st.icon("B.2").is_none() && st.wanted.borrow().contains("B"));
    }
    #[test]
    fn a_holiday_lasts_all_day() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        let d = Date::new(2026, 12, 24);
        assert!(st.agenda(d).is_empty());
        st.events = vec![Event { title: "Holiday".into(), place: String::new(), start: d.at(0), end: d.add(2).at(0), all_day: true, link: None }];
        for day in [d, d.add(1)] {
            let v = st.agenda(day);
            assert_eq!((v.len(), v[0].start, v[0].end, v[0].all_day), (1, day.at(0), day.add(1).at(0), true));
        }
        assert!(st.agenda(d.add(2)).is_empty());
        st.own = (0..5).map(|h| OwnEvent { title: "x".into(), start: d.at(h * 60), all_day: None }).collect();
        assert_eq!([d, d.add(1), d.add(2)].map(|d| st.agenda(d).len()), [6, 1, 0]);
        // At midnight is a time as well, if it was said so.
        st.events.clear();
        st.own = [None, Some(true), Some(false)].map(|all_day| OwnEvent { title: "x".into(), start: d.at(0), all_day }).into();
        assert_eq!(st.agenda(d).iter().map(|p| (p.own, p.all_day)).collect::<Vec<_>>(), [(Some(0), true), (Some(1), true), (Some(2), false)]);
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
    fn what_begins_is_told_once_wherever_it_comes_from() {
        use mantel_protocol::json;
        let mut st = plain();
        let d = Date::new(2026, 12, 24);
        st.day = d;
        let ev = |title: &str, start, end| Event { title: title.into(), place: "Pier 4".into(), start, end, all_day: false, link: Some("https://meet.example/a".into()) };
        st.events = vec![ev("Both", d.at(840), d.at(900)), ev("Address", d.at(900), d.at(960))];
        st.own = vec![OwnEvent { title: "Own".into(), start: d.at(960), all_day: None }, OwnEvent { title: "No time".into(), start: d.at(0), all_day: None }];
        let both = json!({ "id": "1", "title": "Both", "start": "2026-12-24T14:00", "end": "2026-12-24T15:00" });
        let module = json!({ "id": "2", "title": "Module", "start": "2026-12-24T17:00", "end": "2026-12-25T02:00" });
        let night = json!({ "id": "3", "title": "Night", "start": "2026-12-25T00:05", "end": "2026-12-25T01:00" });
        let whole = json!({ "id": "4", "title": "Whole", "start": "2026-12-24", "end": "2026-12-25" });
        told(&mut st, "demo", d, d.add(2), json!([both, module, night, whole]));
        // All of the day, minute by minute.
        let mut last = d.at(0);
        let mut all = vec![];
        for m in 1..1440 {
            st.now = d.at(m);
            all.extend(st.reminders(&mut last, 600, || false).into_iter().map(|e| (m, e.title, e.link.is_some())));
        }
        let want = [(830, "Both", true), (890, "Address", true), (950, "Own", false), (1010, "Module", false), (1435, "Night", false)];
        assert_eq!(all, want.map(|(m, t, l)| (m, t.to_string(), l)));
        // Switched off, time goes on all the same.
        assert!(st.reminders(&mut last, 0, || panic!()).is_empty() && last == st.now);
    }
    #[test]
    fn what_begins_while_others_see_the_screen_is_told_afterwards() {
        let mut st = plain();
        let d = Date::new(2026, 12, 24);
        st.own = vec![OwnEvent { title: "Meeting".into(), start: d.at(840), all_day: None }];
        // Shared from 1:45 PM on, until then.
        let told = |st: &mut State, until: i64| {
            let mut last = d.at(820);
            (821..860).find(|m| {
                st.now = d.at(*m);
                !st.reminders(&mut last, 600, || *m >= 825 && *m < until).is_empty()
            })
        };
        assert_eq!([0, 835, 843, 850].map(|until| told(&mut st, until)), [Some(830), Some(835), Some(843), None]);
    }
    #[test]
    fn a_download_comes_out_once_and_a_recording_of_ours_counts() {
        use mantel_protocol::json;
        use smooth_core::ext::{at, read, News};
        let mut st = plain();
        st.ext.hear(News::On(["downloads", "recording", "mail"].map(|m| (m.to_string(), m.to_string())).into()));
        let notice = |title: &str| json!({ "item": "notice", "source": "Downloads", "title": title, "time": 50_000, "action": { "command": "open" }, "dismiss": { "command": "hide" } });
        for m in ["downloads", "mail"] {
            st.ext.hear(News::Items(m.into(), read(&json!({ "n": notice("plan.pdf") }))));
        }
        assert!(st.told_of_file("plan.pdf", 51_000) && !st.told_of_file("plan.pdf", 90_000) && !st.told_of_file("other.pdf", 51_000));
        let note = || os::notify::Note { id: 0, ..as_note(st.notice(&at("downloads", "n")).unwrap()) };
        let (a, b) = (note(), note());
        st.show_card(a, To::File(r"C:\Pier\plan.pdf".into()));
        st.show_card(b, To::File(r"C:\Pier\my plan.pdf".into()));
        st.takes_over_file(&at("mail", "n"));
        assert_eq!(st.cards.len(), 2);
        st.takes_over_file(&at("downloads", "n"));
        assert_eq!(st.cards.iter().map(|c| c.to.clone()).collect::<Vec<_>>(), [To::File(r"C:\Pier\my plan.pdf".into())]);
        // In the background it shows an island and a panel, and no more.
        st.ext.hear(News::Items("recording".into(), read(&json!({ "panel": { "item": "panel", "title": "Recording", "parts": [] } }))));
        assert!(!st.recorded());
        st.ext.hear(News::Items("recording".into(), read(&json!({ "recording": { "item": "activity", "label": "Recording", "parts": [{ "part": "text", "text": "0:01" }] } }))));
        assert!(st.recorded());
    }
    #[test]
    fn a_day_has_what_modules_know_and_nothing_twice() {
        use mantel_protocol::json;
        let mut st = plain();
        let d = Date::new(2026, 12, 24);
        st.day = d;
        let ev = |title: &str, place: &str, start, end, all_day| Event { title: title.into(), place: place.into(), start, end, all_day, link: None };
        // The same calendar, by its address and through the module.
        st.events = vec![ev("Harbour tour", "Pier 4", d.at(960), d.at(1020), false), ev("Holiday", "", d.at(0), d.add(2).at(0), true), ev("Harbour tour", "", d.at(1080), d.at(1140), false)];
        st.own = vec![OwnEvent { title: "Holiday".into(), start: d.at(0), all_day: None }, OwnEvent { title: "Call Per".into(), start: d.at(600), all_day: None }];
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
        use smooth_core::config::Week;
        let mut st = plain();
        for (day, week, first, weeks) in [
            ((2026, 12, 27), Week::Monday, (2026, 11, 30), 5),
            ((2026, 12, 27), Week::Sunday, (2026, 11, 29), 5),
            ((2027, 2, 9), Week::Monday, (2027, 2, 1), 4),
            ((2026, 8, 31), Week::Monday, (2026, 7, 27), 6),
        ] {
            st.day = Date::new(day.0, day.1, day.2);
            st.cfg.general.week = week;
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
        let own = |title: &str, start| OwnEvent { title: title.into(), start, all_day: None };
        st.now = d.at(14 * 60 + 30);
        st.own = vec![own("Later", d.at(16 * 60)), own("Dentist", d.at(15 * 60))];
        assert_eq!(st.pill(0), Pill::Next(d.at(15 * 60), "Dentist".into()));
        st.events = vec![Event { title: "Call".into(), place: String::new(), start: d.at(14 * 60 + 45), end: d.at(15 * 60), all_day: false, link: None }];
        assert_eq!(st.pill(0), Pill::Next(d.at(14 * 60 + 45), "Call".into()));
        // One without a time is kept at midnight, and does not start then.
        st.now = d.at(23 * 60 + 30);
        st.own = vec![own("Birthday", d.add(1).at(0))];
        assert_eq!(st.next_event(), None);
        st.own = vec![OwnEvent { title: "Birthday".into(), start: d.add(1).at(0), all_day: Some(true) }];
        assert_eq!(st.next_event(), None);
        // One explicitly timed at midnight does start then.
        st.own = vec![OwnEvent { title: "Midnight deploy".into(), start: d.add(1).at(0), all_day: Some(false) }];
        assert_eq!(st.next_event(), Some((d.add(1).at(0), "Midnight deploy")));
        // Those of modules count too, also across midnight. All day is no time to come to.
        st.own.clear();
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
        assert_eq!(st.pill(0), Pill::Next(d.add(1).at(15), "Night watch".into()));
    }
    #[test]
    fn query_includes_active_ime_preedit() {
        let mut st = State::new(Config::default(), os::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        assert_eq!(st.query(Field::Search), "");
        st.drafts.entry(Field::Search).or_default().set_preedit("zalo", 4);
        assert_eq!(st.query(Field::Search), "zalo");
        assert_eq!(st.draft(Field::Search), "");
        let t = st.drafts.entry(Field::Search).or_default();
        t.commit_preedit("zalo");
        t.insert(" ");
        t.set_preedit("pc", 2);
        assert_eq!(st.query(Field::Search), "zalo pc");
        st.drafts.get_mut(&Field::Search).unwrap().preedit = None;
        assert_eq!(st.query(Field::Search), "zalo ");
    }
}
