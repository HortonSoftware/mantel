//! What modules show in the bar, without any drawing. Everything here comes from other programs, so it is read piece by piece:
//! what is wrong or too much is left out, and the rest is shown.
use crate::date::{countdown, Date};
use crate::days::{Event, Known as Days, Plan};
use crate::i18n::{percent, tr};
use mantel_protocol::item::*;
use mantel_protocol::manifest::{Command, Manifest, Setting, Shortcut, Window};
use mantel_protocol::message::{ItemRef, Outcome};
use mantel_protocol::names::{self, ModuleState, ModuleStatus, ShortcutStatus};
use mantel_protocol::page::PageAsk;
use mantel_protocol::schema::{Schema, Type};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

pub use mantel_protocol::item;

/// Items of one module without its notices, and modules at once.
const MAX_ITEMS: usize = 64;
const MAX_MODULES: usize = 32;
/// Characters of anything that is one line.
const LINE: usize = 200;
/// Parts of an island or the pill, and those at the end of a row.
const FEW: usize = 12;
const OPTIONS: usize = 50;
/// Rows of one module among the results in Start.
const FOUND: usize = 5;
/// What the bar has room for, all modules together.
const TABS: usize = 3;
const LINES: usize = 8;

/// A module is looked at this often at most, however much it sends.
pub const PACE: Duration = Duration::from_millis(100);

/// The wait before the next try, after so many in a row that led to nothing. For a Core that is there but cannot be talked to;
/// one that is not there is waited for without any tries.
pub fn again(failed: u32) -> Duration {
    Duration::from_secs(1 << failed.min(9)).min(Duration::from_secs(300))
}

/// The modules that are on, with their names, from the data of `core/modules`.
pub fn on(data: &Value) -> BTreeMap<String, ModuleStatus> {
    let all = data.as_object().into_iter().flatten();
    let read = all.filter_map(|(id, v)| Some((id.clone(), ModuleStatus::deserialize(v).ok()?)));
    read.filter(|(id, m)| m.state == ModuleState::On && !id.is_empty()).take(MAX_MODULES).collect()
}

/// All that are installed, from the same data. One that cannot be read is left out alone.
pub fn installed(data: &Value) -> BTreeMap<String, ModuleStatus> {
    data.as_object().into_iter().flatten().filter_map(|(id, v)| Some((id.clone(), ModuleStatus::deserialize(v).ok()?))).collect()
}

/// The items of a module. One that cannot be read is left out alone.
pub fn read(data: &Value) -> Items {
    if serde_json::to_vec(data).map_or(usize::MAX, |v| v.len()) > MAX_ITEMS_BYTES {
        return Items::new();
    }
    let all = data.as_object().into_iter().flatten().filter(|(id, _)| !id.is_empty());
    let good = all.filter_map(|(id, v)| {
        let mut i = Item::deserialize(shallow(v)?).ok()?;
        tidy(&mut i).then(|| (id.clone(), i))
    });
    // Counted apart, or a long history would push out the island.
    let (mut notices, others): (Vec<_>, Vec<_>) = good.partition(|(_, i)| matches!(i, Item::Notice(_)));
    notices.sort_by_key(|(_, i)| std::cmp::Reverse(if let Item::Notice(n) = i { n.time } else { 0 }));
    others.into_iter().take(MAX_ITEMS).chain(notices.into_iter().take(MAX_NOTICES)).collect()
}

/// The answer to a search. Rows that lead nowhere are of no use there.
pub fn found(answer: &Value) -> Vec<Row> {
    let rows = answer.get("results").and_then(Value::as_array).into_iter().flatten();
    let good = rows.filter_map(|v| {
        let mut r = Row::deserialize(shallow(v)?).ok()?;
        row(&mut r).then_some(r)
    });
    good.filter(|r| r.action.is_some()).take(FOUND).collect()
}

/// Rows in rows in rows would use up the stack of the thread that reads them. Nothing real goes this deep.
pub(crate) fn shallow(v: &Value) -> Option<&Value> {
    fn within(v: &Value, left: usize) -> bool {
        match v {
            Value::Array(a) => left > 0 && a.iter().all(|v| within(v, left - 1)),
            Value::Object(o) => left > 0 && o.values().all(|v| within(v, left - 1)),
            _ => true,
        }
    }
    within(v, 16).then_some(v)
}

/// Whether there is anything to show, after it was brought within the limits.
fn tidy(i: &mut Item) -> bool {
    match i {
        Item::Island(i) => {
            parts(&mut i.parts, false);
            line(&mut i.label) && !i.parts.is_empty()
        }
        Item::Activity(a) => {
            parts(&mut a.parts, false);
            parts(&mut a.more, true);
            line(&mut a.label) && !a.parts.is_empty()
        }
        Item::Panel(p) => {
            parts(&mut p.parts, true);
            line(&mut p.title)
        }
        Item::Tab(t) => {
            parts(&mut t.parts, true);
            line(&mut t.title) && mark(&t.mark)
        }
        Item::MenuLine(m) => {
            m.icon.take_if(|i| !mark(i));
            line(&mut m.title)
        }
        Item::Notice(n) => {
            n.icon.take_if(|i| !mark(i));
            n.text.take_if(|t| !words_only(t, MAX_TEXT, true));
            n.buttons.retain_mut(|b| {
                b.icon.take_if(|i| !mark(i));
                if let Some(f) = &mut b.field {
                    f.lines.retain_mut(|l| words_only(l, MAX_TEXT, true));
                    f.lines.drain(..f.lines.len().saturating_sub(MAX_FIELD_LINES));
                    line(&mut f.label);
                }
                line(&mut b.label)
            });
            n.buttons.truncate(MAX_NOTICE_BUTTONS);
            // The bar opens these, so it looks at them itself.
            if let Some(l) = &mut n.leads {
                l.to.retain(|p| p.link.as_ref().map_or(p.app.is_some(), |l| host(l).is_some()));
            }
            n.leads.take_if(|l| l.to.is_empty());
            line(&mut n.source) && line(&mut n.title)
        }
        Item::Unknown => false,
    }
}

/// The bar opens the links, so it looks at them itself. Whatever has no place in the text goes, and a page that cannot be asked for.
fn prose(text: &mut String, links: &mut Vec<ProseLink>, page: &mut Option<Action>) -> bool {
    page.take_if(|p| p.command.trim().is_empty() || PageAsk::default().input(p).is_none());
    // Nothing may be taken out before a link, or its place would be wrong.
    *text = text.chars().take(MAX_PROSE).map(|c| if c != '\n' && c.is_control() { ' ' } else { c }).collect();
    let (long, mut end) = (text.chars().count(), 0);
    links.retain(|l| {
        let good = l.from >= end && l.from < l.to && l.to <= long && host(&l.link).is_some();
        end = if good { l.to } else { end };
        good
    });
    links.truncate(MAX_PROSE_LINKS);
    !text.trim().is_empty()
}

/// `tall`: there is room for rows and notes.
fn parts(all: &mut Vec<Part>, tall: bool) {
    parts_in(all, tall, tall);
}
/// `whole`: this is not in a section already.
fn parts_in(all: &mut Vec<Part>, tall: bool, whole: bool) {
    let mut sections = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    all.retain_mut(|p| match p {
        Part::Text { text, .. } => words_only(text, if tall { MAX_TEXT } else { LINE }, tall),
        Part::Time { .. } => true,
        Part::Icon { mark: m, label } => {
            label.iter_mut().for_each(|l| {
                line(l);
            });
            mark(m)
        }
        Part::Ring { level, label } | Part::Progress { level, label } => {
            *level = match *level {
                Level::Share(s) => Level::Share(s.clamp(0.0, 1.0)),
                Level::Span { from, until } if from >= until => Level::Share(1.0),
                l => l,
            };
            line(label)
        }
        Part::Chart { points, label, .. } => {
            points.drain(..points.len().saturating_sub(MAX_POINTS));
            line(label) && points.len() > 1
        }
        Part::Dot { label, .. } => line(label),
        Part::Row(r) => tall && row(r) && ids.insert(r.id.clone()),
        Part::Note { text, .. } => tall && words_only(text, MAX_TEXT, true),
        Part::Button { label, icon, .. } => {
            icon.take_if(|i| !mark(i));
            line(label)
        }
        Part::Switch { label, .. } => line(label),
        Part::Choice { label, options, .. } => {
            options.retain_mut(|o| line(&mut o.label));
            options.truncate(OPTIONS);
            line(label) && !options.is_empty()
        }
        Part::Section(s) => {
            parts_in(&mut s.parts, true, false);
            whole && line(&mut s.title) && !s.id.is_empty() && sections.len() < MAX_SECTIONS && sections.insert(s.id.clone())
        }
        Part::Field { id, label, .. } => tall && !id.is_empty() && line(label),
        Part::Day { label, day, .. } => {
            day.take_if(|d| !mantel_protocol::days::is_day(d));
            line(label)
        }
        Part::Prose { text, links, page } => tall && prose(text, links, page),
        Part::Unknown => false,
    });
    all.truncate(if tall { MAX_PARTS } else { FEW });
}

fn row(r: &mut Row) -> bool {
    parts(&mut r.parts, false);
    r.icon.take_if(|i| !mark(i));
    r.detail.take_if(|d| !line(d));
    r.text.take_if(|t| !words_only(t, 2 * LINE, false));
    r.aside.take_if(|t| !line(t));
    if let Some(e) = &mut r.edit {
        parts(&mut e.parts, false);
        e.text = e.text.chars().take(MAX_TEXT).map(|c| if c.is_control() { ' ' } else { c }).collect();
    }
    r.edit.take_if(|e| e.id.is_empty() || !line(&mut e.label));
    line(&mut r.title) && !r.id.is_empty()
}

/// One line for people. False if nothing is left to read.
pub(crate) fn line(s: &mut String) -> bool {
    words_only(s, LINE, false)
}
fn words_only(s: &mut String, most: usize, breaks: bool) -> bool {
    if s.chars().any(|c| c.is_control() && !(breaks && c == '\n')) {
        *s = s.chars().map(|c| if c.is_control() && !(breaks && c == '\n') { ' ' } else { c }).collect();
    }
    if let Some((end, _)) = s.char_indices().nth(most) {
        s.truncate(end);
        s.push('…');
    }
    !s.trim().is_empty()
}

/// Pictures come from a drive of this computer. A path into the network would make Windows sign in there.
fn mark(m: &Mark) -> bool {
    match m {
        Mark::Glyph(_) => true,
        Mark::Picture(p) => {
            let b = p.as_bytes();
            b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/') && !p.contains('\0')
        }
    }
}

/// The parts of the bar in which something is different now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub islands: bool,
    pub pill: bool,
    pub panels: bool,
    pub tabs: bool,
    pub menu: bool,
    pub notices: bool,
    /// What is in the calendar.
    pub days: bool,
    /// What the settings say about modules.
    pub settings: bool,
}
impl Changed {
    pub fn any(self) -> bool {
        self != Changed::default()
    }
    fn mark(&mut self, i: &Item) {
        match i {
            Item::Island(_) => self.islands = true,
            Item::Activity(_) => self.pill = true,
            Item::Panel(_) => self.panels = true,
            Item::Tab(_) => self.tabs = true,
            Item::MenuLine(_) => self.menu = true,
            Item::Notice(_) => self.notices = true,
            Item::Unknown => {}
        }
    }
    fn between(old: &Items, new: &Items) -> Changed {
        let mut c = Changed::default();
        for (id, i) in old {
            if new.get(id) != Some(i) {
                c.mark(i);
            }
        }
        for (id, i) in new {
            if old.get(id) != Some(i) {
                c.mark(i);
            }
        }
        c
    }
}

/// What Core itself is asked for. `label` stands before the reason if it does not work.
pub fn core(label: &str, command: &str, input: Value) -> Ask {
    Ask { module: names::CORE.into(), label: label.into(), command: command.into(), input }
}
pub fn set(module: &str, title: &str, key: &str, value: Value) -> Ask {
    core(title, names::SETTINGS_SET, mantel_protocol::json!({ "module": module, "key": key, "value": value }))
}

/// What the connection has to tell the bar.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// These modules are on: id and name. All others are not, and what they showed is gone.
    On(BTreeMap<String, String>),
    Items(String, Items),
    Commands(String, Vec<Command>),
    /// What it knows of the calendar. `None`: nothing any more.
    Days(String, Option<Days>),
    /// All that are installed, on or not.
    Installed(BTreeMap<String, ModuleStatus>),
    /// What can be set in this module, and what it is set to.
    Settings(String, Vec<Setting>),
    Values(String, Value),
    Shortcuts(names::Shortcuts),
    /// By what it can be found in Start.
    Listed(String, Listed),
    /// Core has gone, and everything with it.
    Gone,
}

/// What a manifest says that is of use for finding things: see [`crate::offers`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub words: Vec<String>,
    /// Only those that have words of their own.
    pub commands: Vec<Command>,
    pub shortcuts: Vec<Shortcut>,
    /// What the manifest says about the commands of these.
    pub about: BTreeMap<String, String>,
    pub window: Option<Window>,
    /// The full path of its program, if Core has said where that is.
    pub program: Option<String>,
}
/// Before the id of a module that stands among the apps. No app of Windows is called so.
pub const APP: &str = "mantel:";
impl Listed {
    pub fn of(m: &Manifest) -> Listed {
        let commands = m.commands.iter().filter(|c| !c.words.is_empty()).cloned().collect();
        let about = m.shortcuts.iter().filter_map(|s| Some((s.command.clone(), m.command(&s.command)?.about.clone()))).collect();
        Listed { words: m.words.clone(), commands, shortcuts: m.shortcuts.clone(), about, window: m.window.clone(), program: None }
    }
}

/// A module as the settings show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub name: String,
    pub state: ModuleState,
    pub why: Option<String>,
    settings: Vec<Setting>,
    values: Value,
    pub shortcuts: BTreeMap<String, ShortcutStatus>,
    pub listed: Listed,
}
impl Installed {
    /// What the switch says: whether the person wants it. A held one waits to be switched on again.
    pub fn wanted(&self) -> bool {
        !matches!(self.state, ModuleState::Off | ModuleState::Held | ModuleState::Stopping)
    }
    pub fn state(&self) -> &'static str {
        match self.state {
            ModuleState::Off => tr("Off"),
            ModuleState::Starting => tr("Starting…"),
            ModuleState::On => tr("On"),
            ModuleState::Updating => tr("Updating…"),
            ModuleState::Stopping => tr("Stopping…"),
            ModuleState::Failed => tr("It failed and starts again…"),
            ModuleState::Held => tr("It could not go on"),
        }
    }
    /// With the value each has now. Kinds that there is no control for are left out.
    pub fn settings(&self) -> impl Iterator<Item = (&Setting, &Value, Control)> {
        self.settings.iter().filter_map(|s| Some((s, self.values.get(&s.key).unwrap_or(&s.default), control(&s.value)?)))
    }
    pub fn setting(&self, key: &str) -> Option<(&Setting, &Value, Control)> {
        self.settings().find(|s| s.0.key == key)
    }
    /// The switch without which it does nothing, and whether that is on. `None` also while that is not known yet.
    pub fn main(&self) -> Option<(&Setting, bool)> {
        let s = self.settings.iter().find(|s| s.main)?;
        let now = self.values.as_object()?.get(&s.key).unwrap_or(&s.default);
        Some((s, now.as_bool()?))
    }
}

/// What a setting is changed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Switch,
    /// One of the options of the schema.
    Choice,
    Number,
    Text,
}
fn control(s: &Schema) -> Option<Control> {
    if s.options.as_ref().is_some_and(|o| !o.is_empty()) {
        return Some(Control::Choice);
    }
    match s.kind? {
        Type::Boolean => Some(Control::Switch),
        Type::Integer | Type::Number => Some(Control::Number),
        Type::String => Some(Control::Text),
        Type::Array | Type::Object => None,
    }
}
/// What somebody has typed for a setting. A number that is none stays a text, and Core says what is wrong with it.
pub fn typed(c: Control, text: &str) -> Value {
    let number = || text.parse::<i64>().map(Value::from).or_else(|_| text.replace(',', ".").parse::<f64>().map(Value::from));
    match c {
        Control::Number => number().unwrap_or_else(|_| text.into()),
        _ => text.into(),
    }
}
/// A value of a setting as it is shown.
pub fn value(v: &Value) -> String {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            line(&mut s);
            s
        }
        Value::Null => String::new(),
        v => v.to_string(),
    }
}

#[derive(Clone, Debug, Default)]
struct Module {
    name: String,
    items: Items,
    commands: Vec<Command>,
    days: Plan,
}

/// Everything there is to show, by module.
#[derive(Clone, Debug, Default)]
pub struct Modules(BTreeMap<String, Module>, Known);

/// For the settings, which also show what is off.
#[derive(Clone, Debug, Default)]
struct Known {
    core: bool,
    installed: BTreeMap<String, Installed>,
    /// Kept apart, because it can come before the module it belongs to.
    shortcuts: names::Shortcuts,
}

impl Known {
    fn set<T: PartialEq>(&mut self, id: &str, part: impl Fn(&mut Installed) -> &mut T, new: T) -> Changed {
        let old = self.installed.get_mut(id).map(part).filter(|old| **old != new);
        Changed { settings: old.map(|old| *old = new).is_some(), ..Changed::default() }
    }
}

impl Modules {
    pub fn hear(&mut self, n: News) -> Changed {
        let none = Items::new();
        match n {
            News::On(names) => {
                let mut c = Changed::default();
                self.0.retain(|id, m| {
                    let stays = names.contains_key(id);
                    if !stays {
                        m.items.values().for_each(|i| c.mark(i));
                        c.days |= !m.days.is_empty();
                    }
                    stays
                });
                for (id, name) in names {
                    self.0.entry(id).or_default().name = name;
                }
                c
            }
            News::Items(id, items) => {
                let Some(m) = self.0.get_mut(&id) else { return Changed::default() };
                let c = Changed::between(&m.items, &items);
                m.items = items;
                c
            }
            News::Commands(id, commands) => {
                if let Some(m) = self.0.get_mut(&id) {
                    m.commands = commands;
                }
                Changed::default()
            }
            News::Days(id, days) => {
                let different = self.0.get_mut(&id).is_some_and(|m| m.days.hear(days));
                Changed { days: different, ..Changed::default() }
            }
            News::Installed(all) => {
                let known = &mut self.1;
                let mut old = std::mem::take(&mut known.installed);
                for (id, m) in all.into_iter().filter(|(id, _)| !id.is_empty()).take(MAX_MODULES) {
                    let mut name = m.name;
                    if !line(&mut name) {
                        name = id.clone();
                    }
                    let why = m.why.and_then(|mut w| line(&mut w).then_some(w));
                    let (settings, values, listed) = old.remove(&id).map_or_else(|| (vec![], Value::Null, Listed::default()), |o| (o.settings, o.values, o.listed));
                    let shortcuts = known.shortcuts.get(&id).cloned().unwrap_or_default();
                    known.installed.insert(id, Installed { name, state: m.state, why, settings, values, shortcuts, listed });
                }
                known.core = true;
                Changed { settings: true, ..Changed::default() }
            }
            News::Listed(id, mut listed) => {
                listed.shortcuts.retain_mut(|s| line(&mut s.title));
                listed.shortcuts.truncate(MAX_ITEMS);
                listed.commands.truncate(MAX_ITEMS);
                // Nothing on the screen depends on it.
                if let Some(m) = self.1.installed.get_mut(&id) {
                    m.listed = listed;
                }
                Changed::default()
            }
            News::Settings(id, mut settings) => {
                settings.truncate(MAX_ITEMS);
                settings.retain_mut(|s| {
                    s.about.take_if(|a| !line(a));
                    line(&mut s.title)
                });
                self.1.set(&id, |m| &mut m.settings, settings)
            }
            News::Values(id, values) => self.1.set(&id, |m| &mut m.values, values),
            News::Shortcuts(mut all) => {
                for s in all.values_mut().flat_map(|m| m.values_mut()) {
                    line(&mut s.title);
                }
                let known = &mut self.1;
                for (id, m) in &mut known.installed {
                    m.shortcuts = all.get(id).cloned().unwrap_or_default();
                }
                known.shortcuts = all;
                Changed { settings: true, ..Changed::default() }
            }
            News::Gone => {
                let mut c = Changed { settings: std::mem::take(&mut self.1).core, ..Changed::default() };
                for m in std::mem::take(&mut self.0).values() {
                    let one = Changed::between(&m.items, &none);
                    c = Changed {
                        islands: c.islands | one.islands,
                        pill: c.pill | one.pill,
                        panels: c.panels | one.panels,
                        tabs: c.tabs | one.tabs,
                        menu: c.menu | one.menu,
                        notices: c.notices | one.notices,
                        days: c.days | !m.days.is_empty(),
                        settings: c.settings,
                    };
                }
                c
            }
        }
    }

    pub fn name<'a>(&'a self, module: &'a str) -> &'a str {
        self.0.get(module).map_or(module, |m| if m.name.trim().is_empty() { module } else { &m.name })
    }
    /// Whether Core is there.
    pub fn core(&self) -> bool {
        self.1.core
    }
    pub fn installed(&self) -> &BTreeMap<String, Installed> {
        &self.1.installed
    }
    /// The module, the id and the state of the shortcut that answers these keys now.
    pub fn with_keys(&self, keys: &str) -> Option<(&str, &str, &ShortcutStatus)> {
        let all = self.1.installed.iter().flat_map(|(m, i)| i.shortcuts.iter().map(move |(id, s)| (m.as_str(), id.as_str(), s)));
        all.into_iter().find(|(_, _, s)| s.state == names::ShortcutState::On && s.keys.as_deref() == Some(keys))
    }
    fn all(&self) -> impl Iterator<Item = (ItemRef, &Item)> {
        self.0.iter().flat_map(|(module, m)| m.items.iter().map(move |(id, i)| (at(module, id), i)))
    }
    pub fn islands(&self) -> impl Iterator<Item = (ItemRef, &Island)> {
        self.all().filter_map(|(r, i)| if let Item::Island(i) = i { Some((r, i)) } else { None })
    }
    /// The most urgent one is for the pill; the others wait behind it.
    pub fn activity(&self) -> Option<(ItemRef, &Activity)> {
        let all = self.all().filter_map(|(r, i)| if let Item::Activity(a) = i { Some((r, a)) } else { None });
        all.min_by_key(|(_, a)| match a.urgency {
            Urgency::High => 0,
            Urgency::Normal => 1,
            Urgency::Low => 2,
        })
    }
    pub fn tabs(&self) -> impl Iterator<Item = (ItemRef, &Tab)> {
        self.all().filter_map(|(r, i)| if let Item::Tab(t) = i { Some((r, t)) } else { None }).take(TABS)
    }
    pub fn lines(&self) -> impl Iterator<Item = (ItemRef, &MenuLine)> {
        self.all().filter_map(|(r, i)| if let Item::MenuLine(m) = i { Some((r, m)) } else { None }).take(LINES)
    }
    /// What has to be done once before this module can do its thing.
    pub fn setup(&self, module: &str) -> Option<&MenuLine> {
        self.0.get(module)?.items.values().find_map(|i| if let Item::MenuLine(l) = i { l.setup.then_some(l) } else { None })
    }
    /// Modules that are on and still do nothing, because their main switch is off.
    pub fn idle(&self) -> impl Iterator<Item = (&str, &Installed, &Setting)> {
        let all = self.1.installed.iter().filter(|(_, m)| m.state == ModuleState::On);
        all.filter_map(|(id, m)| m.main().filter(|(_, on)| !on).map(|(s, _)| (id.as_str(), m, s)))
    }
    /// Whatever has parts below each other: the panels, the tabs and what the grown pill shows.
    pub fn pages(&self) -> impl Iterator<Item = (ItemRef, &[Part])> {
        self.all().filter_map(|(r, i)| match i {
            Item::Panel(p) => Some((r, &p.parts[..])),
            Item::Tab(t) => Some((r, &t.parts[..])),
            Item::Activity(a) => Some((r, &a.more[..])),
            _ => None,
        })
    }
    /// All of them, dismissed or not; see [`crate::notices`].
    pub fn notices(&self) -> impl Iterator<Item = (ItemRef, &Notice)> {
        self.all().filter_map(|(r, i)| if let Item::Notice(n) = i { Some((r, n)) } else { None })
    }
    pub fn notice(&self, r: &ItemRef) -> Option<&Notice> {
        self.item(r).and_then(|i| if let Item::Notice(n) = i { Some(n) } else { None })
    }
    fn item(&self, r: &ItemRef) -> Option<&Item> {
        self.0.get(&r.module)?.items.get(&r.item)
    }
    pub fn panel(&self, r: &ItemRef) -> Option<&Panel> {
        self.item(r).and_then(|i| if let Item::Panel(p) = i { Some(p) } else { None })
    }
    pub fn tab(&self, r: &ItemRef) -> Option<&Tab> {
        self.item(r).and_then(|i| if let Item::Tab(t) = i { Some(t) } else { None })
    }
    /// Does this take something away that cannot be had back? Then the person is asked before.
    pub fn destroys(&self, a: &Ask) -> bool {
        self.0.get(&a.module).is_some_and(|m| m.commands.iter().any(|c| c.name == a.command && c.destructive))
    }
    // --- the calendar ---

    /// What modules have on this day, with the module.
    pub fn on_day(&self, day: Date) -> impl Iterator<Item = (&str, &Event)> {
        self.0.iter().flat_map(move |(id, m)| m.days.on(day).map(move |e| (id.as_str(), e)))
    }
    /// The first module that takes new events, and how.
    pub fn takes_events(&self) -> Option<(&str, &Action)> {
        self.0.iter().find_map(|(id, m)| Some((id.as_str(), m.days.add()?)))
    }
    /// These days are on show. Returns the modules that have to be asked for them now.
    pub fn show_days(&mut self, from: Date, until: Date) -> Vec<String> {
        let able = |m: &Module| m.commands.iter().any(|c| c.name == mantel_protocol::days::LOOK_DAYS);
        self.0.iter_mut().filter(|(_, m)| able(m)).filter_map(|(id, m)| m.days.show(from, until).then(|| id.clone())).collect()
    }
    /// What such a module has answered.
    pub fn looked(&mut self, module: &str, from: Date, until: Date, answer: Option<Days>) -> Changed {
        Changed { days: self.0.get_mut(module).is_some_and(|m| m.days.looked(from, until, answer)), ..Changed::default() }
    }
    /// The other days of this module, or of all, may be different by now.
    pub fn days_age(&mut self, module: Option<&str>) {
        self.0.iter_mut().filter(|(id, _)| module.is_none_or(|m| m == *id)).for_each(|(_, m)| m.days.age());
    }

    /// Modules with a window of their own.
    pub fn programs(&self) -> impl Iterator<Item = (&str, &Installed, &Window)> {
        self.installed().iter().filter_map(|(id, m)| Some((id.as_str(), m, m.listed.window.as_ref()?)))
    }
    /// What opens the window of this module, while it is switched on.
    pub fn opens(&self, module: &str) -> Option<Ask> {
        let (_, m, w) = self.programs().find(|p| p.0 == module).filter(|p| p.1.wanted())?;
        Some(Ask::new(module, &m.name, &Action::new(&w.command)))
    }
    /// Commands to ask while somebody types in Start: module and name.
    pub fn searches(&self) -> Vec<(String, String)> {
        self.0.iter().flat_map(|(id, m)| m.commands.iter().filter(|c| c.search).map(move |c| (id.clone(), c.name.clone()))).collect()
    }
    /// Paths of all pictures that are in use, so that the others can be forgotten.
    pub fn pictures(&self) -> std::collections::HashSet<&str> {
        let mut out = std::collections::HashSet::new();
        for (_, i) in self.all() {
            match i {
                Item::Island(i) => pictures(&i.parts, &mut out),
                Item::Activity(a) => {
                    pictures(&a.parts, &mut out);
                    pictures(&a.more, &mut out);
                }
                Item::Panel(p) => pictures(&p.parts, &mut out),
                Item::Tab(t) => {
                    out.extend(path(&t.mark));
                    pictures(&t.parts, &mut out);
                }
                Item::MenuLine(m) => out.extend(m.icon.as_ref().and_then(path)),
                Item::Notice(n) => {
                    out.extend(n.icon.as_ref().and_then(path));
                    out.extend(n.buttons.iter().filter_map(|b| b.icon.as_ref().and_then(path)));
                }
                Item::Unknown => {}
            }
        }
        out
    }
    /// How long, from `now` on, until something in one of these items looks different by itself. `grown`: the pill shows all it has.
    pub fn runs(&self, shown: &[ItemRef], grown: bool, now: u64) -> Option<u64> {
        shown.iter().filter_map(|r| self.runs_in(r, grown, now)).min()
    }
    /// The parts of the bar where that is so.
    pub fn running(&self, shown: &[ItemRef], grown: bool, now: u64) -> Changed {
        let mut c = Changed::default();
        // At its end it still has to be painted once more, so this looks from just before.
        shown.iter().filter(|r| self.runs_in(r, grown, now.saturating_sub(100)).is_some()).filter_map(|r| self.item(r)).for_each(|i| c.mark(i));
        c
    }
    fn runs_in(&self, r: &ItemRef, grown: bool, now: u64) -> Option<u64> {
        match self.item(r)? {
            Item::Island(i) => runs(&i.parts, now),
            Item::Activity(a) => runs(&a.parts, now).into_iter().chain(runs(&a.more, now).filter(|_| grown)).min(),
            Item::Panel(p) => runs(&p.parts, now),
            Item::Tab(t) => runs(&t.parts, now),
            Item::MenuLine(_) | Item::Notice(_) | Item::Unknown => None,
        }
    }
}

/// These parts and those within them: of sections, at the end of rows, and below what is written anew.
pub fn flat(parts: &[Part]) -> Vec<&Part> {
    fn add<'p>(parts: &'p [Part], out: &mut Vec<&'p Part>) {
        for p in parts {
            out.push(p);
            match p {
                Part::Section(s) => add(&s.parts, out),
                Part::Row(r) => {
                    add(&r.parts, out);
                    r.edit.iter().for_each(|e| add(&e.parts, out));
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    add(parts, &mut out);
    out
}

pub fn at(module: &str, item: &str) -> ItemRef {
    ItemRef { module: module.into(), item: item.into() }
}
fn path(m: &Mark) -> Option<&str> {
    match m {
        Mark::Picture(p) => Some(p),
        Mark::Glyph(_) => None,
    }
}
fn pictures<'a>(parts: &'a [Part], out: &mut std::collections::HashSet<&'a str>) {
    for p in parts {
        match p {
            Part::Icon { mark, .. } => out.extend(path(mark)),
            Part::Button { icon, .. } => out.extend(icon.as_ref().and_then(path)),
            Part::Row(r) => {
                out.extend(r.icon.as_ref().and_then(path));
                pictures(&r.parts, out);
                r.edit.iter().for_each(|e| pictures(&e.parts, out));
            }
            Part::Section(s) => pictures(&s.parts, out),
            _ => {}
        }
    }
}

fn runs(parts: &[Part], now: u64) -> Option<u64> {
    let of = |p: &Part| match p {
        Part::Time { running: Running::Since(t), .. } => Some(if now < *t { t - now + 1000 } else { 1000 - (now - t) % 1000 }),
        Part::Time { running: Running::Until(t), .. } => t.checked_sub(now).filter(|left| *left > 0).map(|left| (left - 1) % 1000 + 1),
        Part::Ring { level: Level::Span { from, until }, .. } | Part::Progress { level: Level::Span { from, until }, .. } => {
            if now < *from {
                Some(from - now)
            } else {
                (now < *until).then(|| 1000.min(until - now))
            }
        }
        Part::Row(r) => runs(&r.parts, now),
        Part::Section(s) => runs(&s.parts, now),
        _ => None,
    };
    parts.iter().filter_map(of).min()
}

/// Running time as it reads at `now`.
pub fn time(r: Running, now: u64) -> String {
    countdown(match r {
        Running::Since(t) => now.saturating_sub(t) / 1000,
        Running::Until(t) => t.saturating_sub(now).div_ceil(1000),
    } as i64)
}
/// How full at `now`. Nothing if nobody knows.
pub fn share(l: Level, now: u64) -> Option<f32> {
    match l {
        Level::Share(s) => Some(s as f32),
        Level::Span { from, until } => Some((now.saturating_sub(from) as f64 / (until - from).max(1) as f64).min(1.0) as f32),
        Level::Unknown => None,
    }
}
/// From 0 at the bottom to 1 at the top.
pub fn heights(points: &[f64], top: Option<f64>) -> Vec<f32> {
    let top = top.unwrap_or_else(|| points.iter().copied().fold(0.0, f64::max));
    points.iter().map(|p| if top > 0.0 { (p / top).clamp(0.0, 1.0) as f32 } else { 0.0 }).collect()
}

/// What parts say, for somebody who cannot see them.
pub fn words(parts: &[Part], now: u64) -> String {
    let level = |l: Level, label: &str| match share(l, now) {
        Some(s) => format!("{label}: {}", percent((s * 100.0).round() as u32)),
        None => label.into(),
    };
    let all = parts.iter().filter_map(|p| match p {
        Part::Text { text, .. } | Part::Note { text, .. } => Some(text.clone()),
        Part::Time { running, .. } => Some(time(*running, now)),
        Part::Icon { label, .. } => label.clone(),
        Part::Ring { level: l, label } | Part::Progress { level: l, label } => Some(level(*l, label)),
        Part::Chart { label, .. } | Part::Dot { label, .. } => Some(label.clone()),
        Part::Choice { label, options, chosen, .. } => Some(options.iter().find(|o| o.id == *chosen).map_or(label.clone(), |o| format!("{label}: {}", o.label))),
        // These have places of their own.
        Part::Prose { text, .. } => Some(text.clone()),
        Part::Row(_) | Part::Button { .. } | Part::Switch { .. } | Part::Section(_) | Part::Field { .. } | Part::Day { .. } | Part::Unknown => None,
    });
    let mut out: Vec<String> = vec![];
    for w in all {
        // A dot is often called what the text beside it says.
        if out.last() != Some(&w) {
            out.push(w);
        }
    }
    out.join(", ")
}

/// A command that somebody has clicked.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub module: String,
    /// What the button is called.
    pub label: String,
    pub command: String,
    pub input: Value,
}
impl Ask {
    pub fn new(module: &str, label: &str, a: &Action) -> Ask {
        Ask { module: module.into(), label: label.into(), command: a.command.clone(), input: a.input.clone() }
    }
    /// With the new state of a switch or a choice.
    pub fn with(module: &str, label: &str, a: &Action, value: Value) -> Ask {
        Ask { input: a.input_with(value), ..Ask::new(module, label, a) }
    }
}

/// What the person has to know about how a command ended, if anything.
pub fn said(o: &Outcome) -> Option<String> {
    let mut m = match o {
        Outcome::Ok { .. } | Outcome::Cancelled => return None,
        // Asking again could do it twice.
        Outcome::Uncertain { .. } => return Some(tr("It may have worked. Look before you try again.").into()),
        Outcome::Denied { message } | Outcome::Failed { message, .. } | Outcome::Unavailable { message } => message.clone(),
    };
    Some(if line(&mut m) { m } else { tr("That did not work").into() })
}

/// The items that can be seen, as they were last told: hidden modules stop measuring.
#[derive(Clone, Debug, Default)]
pub struct Seen(Vec<ItemRef>);
impl Seen {
    /// The list for Core, if it is not the one it has.
    pub fn now(&mut self, mut shown: Vec<ItemRef>) -> Option<Vec<ItemRef>> {
        shown.sort();
        shown.dedup();
        (shown != self.0).then(|| {
            self.0 = shown.clone();
            shown
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn island(text: &str) -> Value {
        json!({ "item": "island", "label": "Demo", "parts": [{ "part": "text", "text": text }] })
    }
    fn names(ids: &[&str]) -> News {
        News::On(ids.iter().map(|i| (i.to_string(), i.to_uppercase())).collect())
    }
    fn with(module: &str, items: Value) -> Modules {
        let mut m = Modules::default();
        m.hear(names(&[module]));
        m.hear(News::Items(module.into(), read(&items)));
        m
    }

    #[test]
    fn a_bad_item_goes_alone() {
        let items = read(&json!({
            "good": island("x"),
            "no parts": { "item": "island", "label": "Demo" },
            "wrong type": { "item": "panel", "title": 7, "parts": [] },
            "newer": { "item": "hologram" },
            "nameless": { "item": "panel", "title": " ", "parts": [] },
            "newer part": { "item": "panel", "title": "Demo", "parts": [{ "part": "smell" }, { "part": "note", "text": "x" }] },
            "": island("x"),
            "null": null
        }));
        assert_eq!(items.keys().collect::<Vec<_>>(), ["good", "newer part"]);
        let Item::Panel(p) = &items["newer part"] else { panic!() };
        assert_eq!(p.parts.len(), 1);
        let mut deep = json!({ "part": "row", "id": "x", "title": "x" });
        for _ in 0..50 {
            deep = json!({ "part": "row", "id": "x", "title": "x", "parts": [deep] });
        }
        assert!(read(&json!({ "deep": { "item": "panel", "title": "Deep", "parts": [deep] } })).is_empty());
        for nothing in [json!(null), json!([]), json!("x"), json!({})] {
            assert!(read(&nothing).is_empty());
        }
    }

    #[test]
    fn a_long_history_keeps_its_newest_and_pushes_nothing_out() {
        let notice = |time: u64| json!({ "item": "notice", "source": "Mail", "title": "Harbour\nplan", "time": time, "dismiss": { "command": "hide" } });
        let mut all: serde_json::Map<String, Value> = (0..150).map(|i| (format!("a{i:03}"), notice(i))).collect();
        all.insert("island".into(), island("x"));
        let mut odd = notice(1000);
        odd["text"] = json!(" ");
        odd["icon"] = json!({ "picture": "\\\\elsewhere\\a.png" });
        odd["buttons"] = json!([{ "label": " ", "action": { "command": "x" } }, { "label": "Mark read", "action": { "command": "x" } }]);
        all.insert("odd".into(), odd);
        let items = read(&all.into());
        assert_eq!(items.len(), 1 + MAX_NOTICES);
        assert!(items.contains_key("island") && !items.contains_key("a050") && items.contains_key("a051"));
        let Item::Notice(n) = &items["odd"] else { panic!() };
        assert_eq!((n.title.as_str(), &n.text, &n.icon, n.buttons.len()), ("Harbour plan", &None, &None, 1));

        let mut m = with("mail", json!({ "island": island("x") }));
        assert_eq!(m.hear(News::Items("mail".into(), items)), Changed { notices: true, ..Changed::default() });
    }

    #[test]
    fn only_modules_that_are_on_show_something() {
        let status = |s: &str| json!({ "state": s, "name": "Demo", "version": "1.0.0" });
        let all = json!({ "a": status("on"), "b": status("off"), "c": status("held"), "d": "nonsense", "e": status("starting") });
        assert_eq!(on(&all).keys().collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn too_much_is_cut_down() {
        let long = "x".repeat(100_000);
        let rows: Vec<Value> = (0..900).map(|i| json!({ "part": "row", "id": i.to_string(), "title": "Row" })).collect();
        let points: Vec<f64> = (0..1000).map(|i| i as f64).collect();
        let items = read(&json!({
            "text": island(&long),
            "rows": { "item": "panel", "title": "Rows", "parts": rows },
            "chart": { "item": "panel", "title": "Chart\nwith a break", "parts": [
                { "part": "chart", "label": "Load", "points": points }, { "part": "ring", "label": "Full", "level": 7 }, { "part": "progress", "label": "Odd", "level": { "from": 5, "until": 5 } }
            ] }
        }));
        let Item::Island(i) = &items["text"] else { panic!() };
        let Part::Text { text, .. } = &i.parts[0] else { panic!() };
        assert_eq!(text.chars().count(), LINE + 1);
        let Item::Panel(p) = &items["rows"] else { panic!() };
        assert_eq!(p.parts.len(), MAX_PARTS);
        let Item::Panel(p) = &items["chart"] else { panic!() };
        assert_eq!(p.title, "Chart with a break");
        let [Part::Chart { points, .. }, Part::Ring { level: a, .. }, Part::Progress { level: b, .. }] = &p.parts[..] else { panic!() };
        assert_eq!((points.len(), points.last(), *a, *b), (MAX_POINTS, Some(&999.0), Level::Share(1.0), Level::Share(1.0)));

        let many: serde_json::Map<String, Value> = (0..200).map(|i| (i.to_string(), island("x"))).collect();
        assert_eq!(read(&Value::Object(many)).len(), MAX_ITEMS);
        let huge: serde_json::Map<String, Value> = (0..60).map(|i| (i.to_string(), island(&"y".repeat(5000)))).collect();
        assert!(read(&Value::Object(huge)).is_empty(), "more than a module may send");
    }

    #[test]
    fn rows_stand_only_where_there_is_room_and_once() {
        let row = json!({ "part": "row", "id": "1", "title": "Row" });
        let items = read(&json!({
            "a": { "item": "activity", "label": "A", "parts": [row, { "part": "text", "text": "x" }], "more": [row, row] },
        }));
        let Item::Activity(a) = &items["a"] else { panic!() };
        assert_eq!((a.parts.len(), a.more.len()), (1, 1));
    }

    #[test]
    fn pictures_come_from_this_computer() {
        for (path, good) in [
            (r"C:\a.png", true),
            ("d:/a.png", true),
            (r"\\server\share\a.png", false),
            ("//server/a.png", false),
            (r"\\?\UNC\server\a.png", false),
            ("a.png", false),
            ("https://x/a.png", false),
            ("", false),
        ] {
            assert_eq!(mark(&Mark::Picture(path.into())), good, "{path}");
        }
    }

    #[test]
    fn what_is_in_a_section_counts_like_the_rest() {
        let row = json!({ "part": "row", "id": "a", "title": "Ola", "icon": { "picture": "C:\\ola.png" }, "parts": [{ "part": "time", "since": 1000 }],
            "edit": { "id": "a", "label": "Title", "text": "Ola", "action": { "command": "x" }, "parts": [{ "part": "day", "label": "Day", "action": { "command": "y" } }] } });
        let m = with("demo", json!({ "p": { "item": "panel", "title": "P", "parts": [{ "part": "section", "id": "s", "title": "S", "parts": [row] }] } }));
        assert!(m.pictures().contains(r"C:\ola.png"));
        assert_eq!(m.runs(&[at("demo", "p")], false, 1500), Some(500));
        let (_, parts) = m.pages().next().unwrap();
        assert!(matches!(flat(parts)[..], [Part::Section(_), Part::Row(_), Part::Time { .. }, Part::Day { .. }]));
    }

    #[test]
    fn the_same_again_changes_nothing() {
        let all = json!({ "i": island("x"), "p": { "item": "panel", "title": "P", "parts": [] } });
        let mut m = with("demo", all.clone());
        assert!(!m.hear(News::Items("demo".into(), read(&all))).any());
        // A field nobody knows is no change either.
        let mut odd = all.clone();
        odd["i"]["colour"] = json!("red");
        assert!(!m.hear(News::Items("demo".into(), read(&odd))).any());
        // Only what is different is painted again.
        let mut other = all.clone();
        other["i"] = island("y");
        assert_eq!(m.hear(News::Items("demo".into(), read(&other))), Changed { islands: true, ..Default::default() });
        assert_eq!(m.hear(News::Items("demo".into(), read(&json!({ "i": other["i"] })))), Changed { panels: true, ..Default::default() });
        assert!(!m.hear(names(&["demo"])).any());
    }

    #[test]
    fn a_module_that_goes_takes_its_items_along() {
        let mut m = with("a", json!({ "i": island("x") }));
        m.hear(names(&["a", "b"]));
        m.hear(News::Items("b".into(), read(&json!({ "l": { "item": "menu_line", "title": "Line", "action": { "command": "go" } } }))));
        assert_eq!((m.islands().count(), m.lines().count()), (1, 1));
        assert_eq!(m.hear(names(&["b"])), Changed { islands: true, ..Default::default() });
        // Too late: it is off already.
        assert!(!m.hear(News::Items("a".into(), read(&json!({ "i": island("x") })))).any());
        assert_eq!((m.islands().count(), m.lines().count()), (0, 1));
        assert_eq!(m.hear(News::Gone), Changed { menu: true, ..Default::default() });
        assert_eq!(m.lines().count(), 0);
        assert!(!m.hear(News::Gone).any());
    }

    #[test]
    fn a_module_that_goes_takes_its_days_along() {
        let day = Date::new(2026, 12, 27);
        let days = |title: &str| {
            let e = json!({ "id": "1", "title": title, "start": "2026-12-27", "end": "2026-12-28" });
            News::Days("demo".into(), crate::days::read(&json!({ "from": "2026-12-01", "until": "2027-01-01", "events": [e], "add": { "command": "add" } })))
        };
        let titles = |m: &Modules| m.on_day(day).map(|(id, e)| format!("{id} {}", e.title)).collect::<Vec<_>>();
        let only = Changed { days: true, ..Changed::default() };
        let mut m = Modules::default();
        assert_eq!(m.hear(days("Tea")), Changed::default(), "it is not on");
        for gone in [News::On(BTreeMap::new()), News::Gone, News::Days("demo".into(), None)] {
            m.hear(names(&["demo"]));
            assert_eq!((m.hear(days("Tea")), m.hear(days("Tea")), m.hear(days("Lunch"))), (only, Changed::default(), only));
            assert_eq!((titles(&m), m.takes_events().map(|a| a.0)), (vec!["demo Lunch".to_string()], Some("demo")));
            // Without the command for it nobody asks for other days.
            let (from, until) = (Date::new(2027, 3, 1), Date::new(2027, 4, 5));
            assert!(m.show_days(from, until).is_empty());
            m.hear(News::Commands("demo".into(), vec![serde_json::from_value(json!({ "name": "look_days", "about": "Looks." })).unwrap()]));
            assert_eq!((m.show_days(from, until), m.show_days(from, until)), (vec!["demo".to_string()], vec![]));
            assert_eq!(m.hear(gone), only);
            assert!(titles(&m).is_empty() && m.takes_events().is_none());
            m.hear(News::Gone);
        }
    }
    #[test]
    fn the_most_urgent_activity_is_in_the_pill() {
        let a = |u: &str| json!({ "item": "activity", "label": u, "urgency": u, "parts": [{ "part": "text", "text": "x" }] });
        let m = with("demo", json!({ "1": a("low"), "2": a("normal"), "3": a("high"), "4": a("high") }));
        assert_eq!(m.activity().unwrap().0, at("demo", "3"));
        assert_eq!(with("demo", json!({ "1": a("low"), "2": a("unheard of") })).activity().unwrap().0.item, "2");
    }

    #[test]
    fn time_runs_only_while_it_is_seen() {
        let part = |v: Value| json!({ "item": "island", "label": "Demo", "parts": [v] });
        let m = with(
            "demo",
            json!({
                "since": part(json!({ "part": "time", "since": 10_000 })),
                "until": part(json!({ "part": "time", "until": 20_000 })),
                "span": part(json!({ "part": "progress", "label": "P", "level": { "from": 10_000, "until": 15_000 } })),
                "still": island("x")
            }),
        );
        let runs = |ids: &[&str], now| m.runs(&ids.iter().map(|i| at("demo", i)).collect::<Vec<_>>(), false, now);
        assert_eq!(runs(&[], 12_300), None);
        assert_eq!(runs(&["still", "gone"], 12_300), None);
        assert_eq!(runs(&["since"], 12_300), Some(700));
        assert_eq!(runs(&["until", "since"], 12_800), Some(200));
        assert_eq!((runs(&["until"], 19_999), runs(&["until"], 20_000)), (Some(1), None));
        assert_eq!((runs(&["span"], 4_000), runs(&["span"], 14_900), runs(&["span"], 15_000)), (Some(6_000), Some(100), None));
        let a = with("demo", json!({ "a": { "item": "activity", "label": "A", "parts": [{ "part": "text", "text": "x" }], "more": [{ "part": "time", "since": 0 }] } }));
        assert_eq!((a.runs(&[at("demo", "a")], false, 100), a.runs(&[at("demo", "a")], true, 100)), (None, Some(900)));
        let until = [at("demo", "until"), at("demo", "still")];
        assert!(m.running(&until, false, 20_002).islands && !m.running(&until, false, 21_000).any());
        assert_eq!((time(Running::Since(10_000), 72_300), time(Running::Until(20_000), 18_999)), ("1:02".into(), "0:02".into()));
        assert_eq!((time(Running::Since(10_000), 0), time(Running::Until(20_000), 99_000)), ("0:00".into(), "0:00".into()));
        assert_eq!(share(Level::Span { from: 10_000, until: 20_000 }, 15_000), Some(0.5));
    }

    #[test]
    fn core_hears_about_visible_items_once() {
        let mut s = Seen::default();
        assert_eq!(s.now(vec![]), None);
        assert_eq!(s.now(vec![at("b", "1"), at("a", "2"), at("b", "1")]), Some(vec![at("a", "2"), at("b", "1")]));
        // The same on another screen, or in another order.
        assert_eq!(s.now(vec![at("b", "1"), at("a", "2")]), None);
        assert_eq!(s.now(vec![]), Some(vec![]));
    }

    #[test]
    fn what_a_search_finds_leads_somewhere() {
        let row = |i: usize| json!({ "id": i.to_string(), "title": "Shot", "action": { "command": "open" } });
        let rows: Vec<Value> = [json!({ "id": "x", "title": "Nothing to do" }), json!(3)].into_iter().chain((0..20).map(row)).collect();
        assert_eq!(found(&json!({ "results": rows })).len(), FOUND);
        assert!(found(&json!({ "rows": [] })).is_empty() && found(&json!(null)).is_empty());
    }

    #[test]
    fn a_panel_with_sections_is_brought_within_the_limits() {
        let row = json!({ "part": "row", "id": "a", "title": "Water the garden", "aside": " ", "edit": { "id": "", "label": "Task", "text": "x", "action": { "command": "c" } } });
        let links = json!([{ "from": 0, "to": 3, "link": "https://harbour.example/" }, { "from": 2, "to": 5, "link": "https://harbour.example/" }, { "from": 4, "to": 7, "link": "file:///C:/a" }, { "from": 4, "to": 70, "link": "https://harbour.example/" }]);
        let section = |id: &str, parts: Value| json!({ "part": "section", "id": id, "title": "S", "parts": parts });
        let inner = json!([section("deep", json!([])), row, { "part": "prose", "text": "The\tplan", "links": links }, { "part": "day", "label": "Day", "day": "soon", "action": { "command": "c" } }]);
        let all = json!([section("a", inner), section("a", json!([])), section("b", json!([])), section("c", json!([])), section("d", json!([]))]);
        let items =
            read(&json!({ "p": { "item": "panel", "title": "P", "parts": all }, "i": { "item": "island", "label": "I", "parts": [section("a", json!([])), { "part": "text", "text": "x" }] } }));
        let (Item::Panel(p), Item::Island(i)) = (&items["p"], &items["i"]) else { panic!() };
        assert_eq!((p.parts.len(), i.parts.len()), (3, 1));
        let Part::Section(s) = &p.parts[0] else { panic!() };
        let [Part::Row(r), Part::Prose { text, links, page: None }, Part::Day { day: None, .. }] = &s.parts[..] else { panic!("{s:?}") };
        assert!(r.edit.is_none() && r.aside.is_none());
        assert_eq!((text.as_str(), links.len(), links[0].to), ("The plan", 1, 3));
    }

    #[test]
    fn a_page_is_kept_only_with_a_good_action() {
        let kept = |page: Value| {
            let items = read(&json!({ "p": { "item": "panel", "title": "P", "parts": [{ "part": "prose", "text": "Harbour plan", "page": page }] } }));
            let Item::Panel(p) = &items["p"] else { panic!() };
            let [Part::Prose { text, page, .. }] = &p.parts[..] else { panic!("{p:?}") };
            assert_eq!(text, "Harbour plan", "the text is there in any case");
            page.clone()
        };
        assert_eq!(kept(json!({ "command": "read_page", "input": { "id": "m1" } })), Some(Action::with("read_page", json!({ "id": "m1" }))));
        for bad in [
            json!({ "command": " ", "input": { "id": "m1" } }),
            json!({ "command": "read_page" }),
            json!({ "command": "read_page", "input": ["m1"] }),
            json!({ "command": "read_page", "input": { "id": "m1", "from": 0 } }),
            json!({ "command": "read_page", "input": { "id": "m1", "part": null } }),
        ] {
            assert_eq!(kept(bad.clone()), None, "{bad}");
        }
    }

    #[test]
    fn outcomes_are_said_only_when_they_matter() {
        assert_eq!((said(&Outcome::ok(json!(1))), said(&Outcome::Cancelled)), (None, None));
        assert_eq!(said(&Outcome::failed("x", "The disk\nis full.")).unwrap(), "The disk is full.");
        assert_eq!(said(&Outcome::denied("")).unwrap(), tr("That did not work"));
        let unsure = said(&Outcome::uncertain("The reply was lost.")).unwrap();
        assert!(unsure.contains("before you try again") && crate::i18n::known(&unsure));
    }

    #[test]
    fn tries_grow_further_apart() {
        let waits: Vec<u64> = (0..12).map(|n| again(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        assert_eq!(again(u32::MAX).as_secs(), 300);
    }

    #[test]
    fn a_destructive_command_is_known_as_one() {
        let mut m = with("demo", json!({}));
        let commands = json!([{ "name": "delete", "about": "Deletes.", "destructive": true }, { "name": "find", "about": "Finds.", "search": true }]);
        m.hear(News::Commands("demo".into(), serde_json::from_value(commands).unwrap()));
        let ask = |c: &str| Ask::new("demo", "x", &Action::new(c));
        assert!(m.destroys(&ask("delete")) && !m.destroys(&ask("find")) && !m.destroys(&Ask { module: "other".into(), ..ask("delete") }));
        assert_eq!(m.searches(), [("demo".to_string(), "find".to_string())]);
    }

    #[test]
    fn parts_can_be_read_out() {
        let parts: Vec<Part> = serde_json::from_value(json!([
            { "part": "dot", "label": "Recording", "role": "active" }, { "part": "text", "text": "Recording" }, { "part": "time", "since": 0 },
            { "part": "progress", "label": "Saving", "level": 0.4 }, { "part": "icon", "glyph": "camera" }
        ]))
        .unwrap();
        assert_eq!(words(&parts, 5_000), "Recording, 0:05, Saving: 40%");
    }

    #[test]
    fn modules_in_the_settings_are_there_also_when_they_are_off() {
        use mantel_protocol::json;
        let mut m = Modules::default();
        assert!(!m.core());
        let shortcuts = json!({ "capture": { "shoot": { "title": "Take a picture", "keys": "Win+Shift+S", "state": "taken" } } });
        assert!(m.hear(News::Shortcuts(serde_json::from_value(shortcuts).unwrap())).settings);
        let all = json!({
            "capture": { "state": "off", "name": "Capture", "version": "1.0.0" }, "odd": { "state": "a word from later" },
            "sync": { "state": "held", "name": " ", "version": "1.0.0", "why": "it ended by itself with 1" }
        });
        let c = m.hear(News::Installed(installed(&all)));
        assert_eq!(c, Changed { settings: true, ..Changed::default() });
        assert!(m.core() && m.islands().next().is_none());
        assert!(m.with_keys("Win+Shift+S").is_none(), "somebody else has them");
        let on = json!({ "capture": { "shoot": { "title": "Take a picture", "keys": "Win+Shift+S", "state": "on" } } });
        m.hear(News::Shortcuts(serde_json::from_value(on).unwrap()));
        assert_eq!(m.with_keys("Win+Shift+S").map(|s| (s.0, s.1)), Some(("capture", "shoot")));
        assert!(m.with_keys("Ctrl+Shift+S").is_none());
        let [a, b] = [&m.installed()["capture"], &m.installed()["sync"]];
        assert_eq!((a.state(), a.wanted(), a.shortcuts.len()), ("Off", false, 1));
        assert_eq!((b.name.as_str(), b.wanted(), b.why.as_deref()), ("sync", false, Some("it ended by itself with 1")));

        let settings: Vec<Setting> = serde_json::from_value(json!([
            { "key": "format", "title": "Format", "value": { "type": "string", "enum": ["png", "jpg"] }, "default": "png" },
            { "key": "wait", "title": "Wait", "value": { "type": "integer", "minimum": 0 }, "default": 3 },
            { "key": "sizes", "title": "Sizes", "value": { "type": "array" }, "default": [] }
        ]))
        .unwrap();
        assert!(m.hear(News::Settings("capture".into(), settings.clone())).settings);
        assert!(!m.hear(News::Settings("capture".into(), settings)).any(), "the same again");
        assert!(!m.hear(News::Values("nobody".into(), json!({}))).any());
        m.hear(News::Values("capture".into(), json!({ "format": "jpg" })));
        // What is known stays when the state is another.
        m.hear(News::Installed(installed(&all)));
        let shown: Vec<_> = m.installed()["capture"].settings().map(|(s, v, c)| (s.key.as_str(), value(v), c)).collect();
        assert_eq!(shown, [("format", "jpg".to_string(), Control::Choice), ("wait", "3".to_string(), Control::Number)]);
        assert_eq!([typed(Control::Number, "12"), typed(Control::Number, "1,5"), typed(Control::Number, "many"), typed(Control::Text, "12")], [json!(12), json!(1.5), json!("many"), json!("12")]);

        assert!(m.hear(News::Gone).settings && m.installed().is_empty() && !m.core());
        assert!(!m.hear(News::Gone).any());
    }
}
