//! What a module shows in the bar. It says what there is; the bar says how it looks. So there is no
//! colour, size, font or position here, and one that is sent anyway is ignored like any unknown field.

use crate::glyph;
use crate::manifest::{Finding, Manifest};
use crate::names::ITEMS;
use crate::page::PageAsk;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The data of the topic `<module>/items`: every item by its id. The id is what the bar names in `visible`.
pub type Items = BTreeMap<String, Item>;

/// All items of a module together, in bytes of JSON.
pub const MAX_ITEMS_BYTES: usize = 256 * 1024;
pub const MAX_PARTS: usize = 500;
pub const MAX_POINTS: usize = 240;
pub const MAX_TEXT: usize = 4000;
/// Of one `prose`, and its links.
pub const MAX_PROSE: usize = 20_000;
pub const MAX_PROSE_LINKS: usize = 200;
/// Side by side in one panel.
pub const MAX_SECTIONS: usize = 3;
/// Notices of one module. The bar keeps the newest.
pub const MAX_NOTICES: usize = 100;
pub const MAX_NOTICE_BUTTONS: usize = 3;
pub const MAX_FIELD_LINES: usize = 10;
/// Of the address of a website.
pub const MAX_LINK: usize = 2000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum Item {
    /// Always in the bar while it exists.
    Island(Island),
    /// Something going on right now, in the pill.
    Activity(Activity),
    /// What opens from an island, an activity or a button, and is not shown otherwise.
    Panel(Panel),
    /// A page beside the others in the home panel.
    Tab(Tab),
    /// A line in the menu of the bar.
    MenuLine(MenuLine),
    /// Something that has happened. It stays until the module takes it away.
    Notice(Notice),
    /// From a newer version. The bar passes over it.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Island {
    /// Its name for screen readers and the settings.
    pub label: String,
    pub parts: Vec<Part>,
    /// The id of the panel that a click opens. Goes before `action`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub label: String,
    /// The pill as it lies in the bar.
    pub parts: Vec<Part>,
    /// The pill when it is grown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<Part>,
    #[serde(default)]
    pub urgency: Urgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

/// Which of several activities the pill shows first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    Low,
    /// Wants an answer now. The bar may come out for it.
    High,
    #[default]
    #[serde(other)]
    Normal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub title: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub title: String,
    #[serde(flatten)]
    pub mark: Mark,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuLine {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Mark>,
    pub action: Action,
    /// The module still has to be set up, and this does it. The bar offers it in more places than the menu until it is gone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub setup: bool,
}

/// Its id is that of the item, and stays the same for as long as it is about the same thing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    /// Who has something to say, for people: "Mail", or an app on the phone.
    pub source: String,
    pub title: String,
    /// May have line breaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Mark>,
    /// When it happened, in milliseconds since 1970, UTC.
    pub time: u64,
    /// Those of a module with the same one belong together, such as the messages of a conversation. Not shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub show: Show,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<NoticeButton>,
    /// A click on it. Does not dismiss it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// Where a click leads outside of the module, instead of `action`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads: Option<Leads>,
    /// What the bar calls when the person dismisses it. There always is one, or it could never be got rid of.
    pub dismiss: Action,
}

/// Where a click on a notice leads. The bar opens it, because it knows which programs there are and which have a window already.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Leads {
    /// The best first. The bar takes the first that is there; with none of them the click opens nothing.
    pub to: Vec<Place>,
    /// Once it is open, the notice is dismissed as if the person had done that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settles: bool,
}
/// One of the two. One that has neither is from a newer version, and is passed over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// A program, if it is installed: its id under `shell:AppsFolder`, its package, or exactly its name in the Start menu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// A website, see [`host`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// Whose website this is, if it is one that may be opened: `http` or `https`, and a plain name on the internet. No name or password
/// before it, no other port, no number for a name, nothing in the home network, no letters that look like others.
pub fn host(link: &str) -> Option<&str> {
    let after = |s: &str| link.get(..s.len()).filter(|l| l.eq_ignore_ascii_case(s)).map(|_| &link[s.len()..]);
    let rest = after("https://").or_else(|| after("http://"))?;
    if link.len() > MAX_LINK || !link.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}')) {
        return None;
    }
    let name = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let last = name.rsplit_once('.')?.1;
    let near = ["local", "localhost", "internal", "lan", "home", "arpa"].iter().any(|n| last.eq_ignore_ascii_case(n));
    (name.len() <= 253 && name.split('.').all(label) && last.as_bytes()[0].is_ascii_alphabetic() && !near).then_some(name)
}

/// Whether a notice comes out by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// It has just happened. Comes out once for this id and time.
    Card,
    /// Only in the history. What is not said or not known counts as this, because too quiet is the smaller mistake.
    #[default]
    #[serde(other)]
    History,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoticeButton {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Mark>,
    #[serde(default)]
    pub role: ButtonRole,
    pub action: Action,
    /// The button asks for a line of text first, which then is the `value` in the input of its action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<NoticeField>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoticeField {
    /// What the text is for, such as a conversation. Text that was begun belongs to this id: when the button gets
    /// another one, it is not sent there.
    pub id: String,
    pub label: String,
    /// What was said before, oldest first. The bar shows it while somebody types.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

/// Search results are not in the topic: they are the answer to the command that the manifest marks with `search`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Results {
    /// Best first.
    pub results: Vec<Row>,
}

/// A command of the same module. For a switch or a choice the bar adds the new state to the input as `value`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub command: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
}

impl Action {
    pub fn new(command: &str) -> Self {
        Self { command: command.into(), input: Value::Null }
    }
    pub fn with(command: &str, input: Value) -> Self {
        Self { command: command.into(), input }
    }
    /// The input with the new state of a switch or a choice in it.
    pub fn input_with(&self, value: Value) -> Value {
        let mut map = self.input.as_object().cloned().unwrap_or_default();
        map.insert("value".into(), value);
        Value::Object(map)
    }
}

/// A picture in a line of text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// A name such as "camera", from [`glyph::GLYPHS`]. The bar shows a plain dot for one it does not know.
    Glyph(String),
    /// The full path of a file.
    Picture(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "part", rename_all = "snake_case")]
pub enum Part {
    Text {
        text: String,
        #[serde(default)]
        role: TextRole,
    },
    /// Time that runs. The bar counts by itself, so nothing is sent while it does.
    Time {
        #[serde(flatten)]
        running: Running,
        #[serde(default)]
        role: TextRole,
    },
    Icon {
        #[serde(flatten)]
        mark: Mark,
        /// For screen readers. Without it the icon is decoration.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Ring {
        #[serde(default, skip_serializing_if = "Level::is_unknown")]
        level: Level,
        label: String,
    },
    Progress {
        #[serde(default, skip_serializing_if = "Level::is_unknown")]
        level: Level,
        label: String,
    },
    /// Oldest first, evenly spaced.
    Chart {
        points: Vec<f64>,
        /// The value at the upper edge; without it the highest point.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top: Option<f64>,
        label: String,
    },
    Dot {
        #[serde(default)]
        role: Tone,
        label: String,
    },
    Row(Row),
    Button {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Mark>,
        #[serde(default)]
        role: ButtonRole,
        #[serde(flatten)]
        press: Press,
    },
    Switch {
        label: String,
        on: bool,
        action: Action,
    },
    Choice {
        label: String,
        options: Vec<ChoiceOption>,
        /// The id of one of them.
        chosen: String,
        action: Action,
    },
    /// Something the person should know, in words.
    Note {
        text: String,
        #[serde(default)]
        role: Tone,
    },
    /// A part of a panel or a tab with a list of its own. Sections stand side by side where there is room, and scroll apart.
    Section(Section),
    /// A line to write in. Enter sends it as `value` and empties the field once the call has ended with `ok`.
    Field {
        /// What the text is for, as in [`NoticeField`].
        id: String,
        label: String,
        action: Action,
    },
    /// A day that can be chosen or taken away. The bar adds it as `value`: `2026-12-27`, or nothing for none.
    Day {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        day: Option<String>,
        action: Action,
    },
    /// Text to read, with line breaks and links in it.
    Prose {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        links: Vec<ProseLink>,
        /// The same as a page, see [`crate::page`]. Whoever cannot show it shows the text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<Action>,
    },
    /// From a newer version. The bar passes over it.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Section {
    /// How far it was scrolled belongs to this id. Has to be unique in its panel.
    pub id: String,
    pub title: String,
    /// The one that the panel is for. It gets the most room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main: bool,
    /// The way back to what was here before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Action>,
    /// Anything but sections.
    pub parts: Vec<Part>,
}

/// From and to in characters (not bytes) of the text, `to` not included. Only what [`host`] lets through is opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProseLink {
    pub from: usize,
    pub to: usize,
    pub link: String,
}

/// A box before the title that is ticked or not. The bar adds the new state as `value`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub on: bool,
    pub action: Action,
}

/// The title of a row can be written anew in its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    /// What the text is for, as in [`NoticeField`].
    pub id: String,
    pub label: String,
    /// What is in the field at first.
    pub text: String,
    /// Gets the text as `value`.
    pub action: Action,
    /// Below the field while it is open: buttons, days, switches and choices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// A line of a list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    /// Tells rows apart when the list changes. Has to be unique in its list.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Mark>,
    /// Below the detail, in one line, such as the first words of a mail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Short, at the end of the line of the title, such as a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<String>,
    /// Stands out from the others, such as something unread.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strong: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<Edit>,
    /// At its end: anything but rows and notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

/// What a button does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    Action(Action),
    /// Opens the panel with this id.
    Open(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub id: String,
    pub label: String,
}

/// In milliseconds since 1970, UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Running {
    Since(u64),
    Until(u64),
}

/// How full a ring or a bar is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Level {
    /// From 0 to 1.
    Share(f64),
    /// Fills by itself between two times, in milliseconds since 1970.
    Span { from: u64, until: u64 },
    /// Busy, and nobody knows for how long. Not sent at all.
    #[default]
    Unknown,
}

impl Level {
    fn is_unknown(&self) -> bool {
        matches!(self, Level::Unknown)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextRole {
    Title,
    Heading,
    /// Less important than what it stands beside.
    Caption,
    /// Digits that change and should not make the rest jump.
    Number,
    #[default]
    #[serde(other)]
    Body,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// Going on right now, such as a recording.
    Active,
    Good,
    Warning,
    Bad,
    #[default]
    #[serde(other)]
    Neutral,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonRole {
    /// The one that is most likely wanted.
    Primary,
    /// Takes something away.
    Danger,
    #[default]
    #[serde(other)]
    Normal,
}

/// Checks the items of a module against the limits and its manifest: every command exists and takes the input, every panel is there.
pub fn check(items: &Items, manifest: &Manifest) -> Vec<Finding> {
    let mut c = Checker { manifest, items, found: Vec::new() };
    if !manifest.events.iter().any(|e| e.name == ITEMS) {
        c.error("", format!("the manifest has no event \"{ITEMS}\""));
    }
    if serde_json::to_vec(items).map_or(0, |v| v.len()) > MAX_ITEMS_BYTES {
        c.error("", format!("all items together are larger than {MAX_ITEMS_BYTES} bytes"));
    }
    if items.values().filter(|i| matches!(i, Item::Notice(_))).count() > MAX_NOTICES {
        c.error("", format!("more than {MAX_NOTICES} notices"));
    }
    for (id, item) in items {
        if id.is_empty() {
            c.error(id, "an item has no id");
        }
        match item {
            Item::Island(i) => {
                c.label(id, &i.label);
                c.parts(id, &i.parts, false);
                c.leads(id, &i.open, &i.action);
            }
            Item::Activity(a) => {
                c.label(id, &a.label);
                c.parts(id, &a.parts, false);
                c.parts(&format!("{id}.more"), &a.more, true);
                c.leads(id, &a.open, &a.action);
            }
            Item::Panel(p) => {
                c.label(id, &p.title);
                c.parts(id, &p.parts, true);
            }
            Item::Tab(t) => {
                c.label(id, &t.title);
                c.mark(id, &t.mark);
                c.parts(id, &t.parts, true);
            }
            Item::MenuLine(m) => {
                c.label(id, &m.title);
                m.icon.iter().for_each(|i| c.mark(id, i));
                c.action(id, &m.action, None);
            }
            Item::Notice(n) => c.notice(id, n),
            Item::Unknown => c.found.push(Finding::warning(id, "not an item this version knows")),
        }
    }
    c.found
}

/// The same for the answer to a search.
pub fn check_results(results: &Results, manifest: &Manifest) -> Vec<Finding> {
    let none = Items::new();
    let mut c = Checker { manifest, items: &none, found: Vec::new() };
    c.rows("results", results.results.iter());
    c.found
}

/// Where parts stand, and so which of them fit.
#[derive(Clone, Copy, PartialEq)]
enum Room {
    Line,
    /// Below what is being written.
    Edit,
    Section,
    Whole,
}

struct Checker<'a> {
    manifest: &'a Manifest,
    items: &'a Items,
    found: Vec<Finding>,
}

impl Checker<'_> {
    fn error(&mut self, at: &str, text: impl Into<String>) {
        self.found.push(Finding::error(at, text));
    }

    fn text(&mut self, at: &str, text: &str) {
        if text.chars().count() > MAX_TEXT {
            self.error(at, format!("a text has more than {MAX_TEXT} characters"));
        }
    }

    fn label(&mut self, at: &str, label: &str) {
        self.text(at, label);
        if label.trim().is_empty() {
            self.error(at, "has no name for screen readers");
        }
    }

    fn mark(&mut self, at: &str, mark: &Mark) {
        match mark {
            Mark::Glyph(name) if name.is_empty() => self.error(at, "a glyph has no name"),
            Mark::Glyph(name) if glyph::find(name).is_none() => self.found.push(Finding::warning(at, format!("this version knows no glyph \"{name}\" and shows a dot"))),
            Mark::Picture(path) if !std::path::Path::new(path).is_absolute() => self.error(at, "a picture needs the full path"),
            _ => {}
        }
    }

    fn leads(&mut self, at: &str, open: &Option<String>, action: &Option<Action>) {
        open.iter().for_each(|p| self.panel(at, p));
        action.iter().for_each(|a| self.action(at, a, None));
    }

    fn notice(&mut self, at: &str, n: &Notice) {
        self.label(at, &n.title);
        if n.source.trim().is_empty() {
            self.error(at, "a notice says who it is from");
        }
        self.text(at, &n.source);
        n.text.iter().for_each(|t| self.text(at, t));
        n.icon.iter().for_each(|i| self.mark(at, i));
        // As seconds, every date until the year 5138 is below this.
        if n.time < 100_000_000_000 {
            self.error(at, "the time is in milliseconds since 1970");
        }
        if n.buttons.len() > MAX_NOTICE_BUTTONS {
            self.error(at, format!("a notice has at most {MAX_NOTICE_BUTTONS} buttons"));
        }
        for (i, b) in n.buttons.iter().enumerate() {
            let at = format!("{at}.buttons[{i}]");
            self.label(&at, &b.label);
            b.icon.iter().for_each(|i| self.mark(&at, i));
            let Some(f) = &b.field else {
                self.action(&at, &b.action, None);
                continue;
            };
            self.label(&at, &f.label);
            if f.id.trim().is_empty() {
                self.error(&at, "a field needs an id that says what its text is for");
            }
            f.lines.iter().for_each(|l| self.text(&at, l));
            if f.lines.len() > MAX_FIELD_LINES {
                self.error(&at, format!("a field has at most {MAX_FIELD_LINES} lines above it"));
            }
            self.action(&at, &b.action, Some(json!("Some text")));
        }
        n.action.iter().for_each(|a| self.action(at, a, None));
        for l in n.leads.iter().flat_map(|l| &l.to).filter_map(|p| p.link.as_ref()).filter(|l| host(l).is_none()) {
            self.error(at, format!("{} is no website that may be opened", l.chars().take(40).collect::<String>()));
        }
        self.action(&format!("{at}.dismiss"), &n.dismiss, None);
        // Dismissing many at once cannot ask about each.
        if self.manifest.command(&n.dismiss.command).is_some_and(|c| c.destructive) {
            self.error(at, "dismissing only hides, so its command cannot be destructive");
        }
    }

    fn panel(&mut self, at: &str, id: &str) {
        if !matches!(self.items.get(id), Some(Item::Panel(_))) {
            self.error(at, format!("opens \"{id}\", which is no panel"));
        }
    }

    /// `value`: what the bar would add for a switch or a choice.
    fn action(&mut self, at: &str, action: &Action, value: Option<Value>) {
        let Some(command) = self.manifest.commands.iter().find(|c| c.name == action.command) else {
            return self.error(at, format!("the manifest has no command \"{}\"", action.command));
        };
        let input = match value {
            Some(v) => action.input_with(v),
            None => action.input.clone(),
        };
        if let Err(why) = command.check_input(&input) {
            self.error(at, format!("the input for \"{}\" does not fit: {why}", action.command));
        }
    }

    /// As the bar will call it: for the page, and for a picture in it.
    fn page(&mut self, at: &str, page: &Action) {
        let before = self.found.len();
        for ask in [PageAsk::default(), PageAsk { part: Some("cid:a".into()), from: 1 }] {
            match ask.input(page) {
                Some(input) => self.action(at, &Action::with(&page.command, input), None),
                None => self.error(at, "the input of a page is an object without \"part\" and \"from\", which the bar adds"),
            }
            // The second one would say the same again.
            if self.found.len() > before {
                return;
            }
        }
    }

    fn rows<'r>(&mut self, at: &str, rows: impl Iterator<Item = &'r Row>) {
        let mut ids = std::collections::HashSet::new();
        for r in rows {
            let at = format!("{at}.{}", r.id);
            if r.id.is_empty() || !ids.insert(&r.id) {
                self.error(&at, "a row needs an id that no other row of the list has");
            }
            self.label(&at, &r.title);
            r.detail.iter().for_each(|t| self.text(&at, t));
            r.icon.iter().for_each(|i| self.mark(&at, i));
            r.text.iter().chain(&r.aside).for_each(|t| self.text(&at, t));
            if let Some(c) = &r.check {
                self.action(&at, &c.action, Some(Value::Bool(!c.on)));
            }
            if let Some(e) = &r.edit {
                self.field(&at, &e.id, &e.label, &e.action);
                self.text(&at, &e.text);
                self.parts_in(&format!("{at}.edit"), &e.parts, Room::Edit);
            }
            self.parts(&at, &r.parts, false);
            r.action.iter().for_each(|a| self.action(&at, a, None));
        }
    }

    fn parts(&mut self, at: &str, parts: &[Part], tall: bool) {
        self.parts_in(at, parts, if tall { Room::Whole } else { Room::Line });
    }
    fn field(&mut self, at: &str, id: &str, label: &str, action: &Action) {
        self.label(at, label);
        if id.trim().is_empty() {
            self.error(at, "a field needs an id that says what its text is for");
        }
        self.action(at, action, Some(json!("Some text")));
    }
    fn parts_in(&mut self, at: &str, parts: &[Part], room: Room) {
        let tall = matches!(room, Room::Whole | Room::Section);
        let sections: Vec<&str> = parts.iter().filter_map(|p| if let Part::Section(s) = p { Some(s.id.as_str()) } else { None }).collect();
        if sections.len() > MAX_SECTIONS {
            self.error(at, format!("more than {MAX_SECTIONS} sections"));
        }
        if sections.iter().enumerate().any(|(i, id)| id.is_empty() || sections[..i].contains(id)) {
            self.error(at, "a section needs an id that no other section has");
        }
        if parts.len() > MAX_PARTS {
            self.error(at, format!("more than {MAX_PARTS} parts"));
        }
        self.rows(at, parts.iter().filter_map(|p| if let Part::Row(r) = p { Some(r) } else { None }));
        for (i, part) in parts.iter().enumerate() {
            let at = &format!("{at}[{i}]");
            match part {
                Part::Text { text, .. } => self.text(at, text),
                Part::Time { .. } => {}
                Part::Icon { mark, .. } => self.mark(at, mark),
                Part::Ring { level, label } | Part::Progress { level, label } => {
                    self.label(at, label);
                    match level {
                        Level::Share(s) if !(0.0..=1.0).contains(s) => self.error(at, "a level goes from 0 to 1"),
                        Level::Span { from, until } if from >= until => self.error(at, "a level ends before it begins"),
                        _ => {}
                    }
                }
                Part::Chart { points, label, .. } => {
                    self.label(at, label);
                    if points.len() > MAX_POINTS {
                        self.error(at, format!("a chart has at most {MAX_POINTS} points"));
                    }
                }
                Part::Dot { label, .. } => self.label(at, label),
                Part::Row(_) | Part::Note { .. } if !tall => self.error(at, "rows and notes only fit in panels, tabs and grown activities"),
                Part::Row(_) => {}
                Part::Note { text, .. } => self.text(at, text),
                Part::Button { label, icon, press, .. } => {
                    self.label(at, label);
                    icon.iter().for_each(|i| self.mark(at, i));
                    match press {
                        Press::Action(a) => self.action(at, a, None),
                        Press::Open(p) => self.panel(at, p),
                    }
                }
                Part::Switch { label, action, on } => {
                    self.label(at, label);
                    self.action(at, action, Some(Value::Bool(!on)));
                }
                Part::Choice { label, options, chosen, action } => {
                    self.label(at, label);
                    if !options.iter().any(|o| o.id == *chosen) {
                        self.error(at, "what is chosen is none of the options");
                    }
                    for o in options {
                        self.action(at, action, Some(Value::String(o.id.clone())));
                    }
                }
                Part::Section(_) if room != Room::Whole => self.error(at, "sections only fit in panels and tabs, and not in each other"),
                Part::Section(s) => {
                    self.label(at, &s.title);
                    s.back.iter().for_each(|a| self.action(at, a, None));
                    self.parts_in(&format!("{at}.{}", s.id), &s.parts, Room::Section);
                }
                Part::Field { .. } | Part::Prose { .. } if !tall => self.error(at, "fields and prose only fit in panels and tabs"),
                Part::Field { id, label, action } => self.field(at, id, label, action),
                Part::Day { .. } if room == Room::Line => self.error(at, "a day only fits in panels, tabs and below what is being written"),
                Part::Day { label, day, action } => {
                    self.label(at, label);
                    if day.as_ref().is_some_and(|d| !crate::days::is_day(d)) {
                        self.error(at, "a day is written like 2026-12-27");
                    }
                    self.action(at, action, Some(json!("2026-12-27")));
                    self.action(at, action, Some(json!("")));
                }
                Part::Prose { text, links, page } => {
                    let long = text.chars().count();
                    if long > MAX_PROSE || links.len() > MAX_PROSE_LINKS {
                        self.error(at, format!("prose has at most {MAX_PROSE} characters and {MAX_PROSE_LINKS} links"));
                    }
                    if links.iter().any(|l| l.from >= l.to || l.to > long || host(&l.link).is_none()) || links.windows(2).any(|l| l[0].to > l[1].from) {
                        self.error(at, "a link has a place in the text, does not overlap the one before, and is a website that may be opened");
                    }
                    page.iter().for_each(|p| self.page(at, p));
                }
                Part::Unknown => self.found.push(Finding::warning(at, "not a part this version knows")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 0 }, "program": "demo.exe", "data_version": 1,
            "commands": [
                { "name": "stop", "about": "Stops." },
                { "name": "mic", "about": "Microphone.", "input": { "type": "object", "required": ["value"], "properties": { "value": { "type": "boolean" } } } },
                { "name": "source", "about": "What is recorded.", "input": { "type": "object", "required": ["value"], "properties": { "value": { "enum": ["screen", "window"] } } } }
            ],
            "events": [{ "name": "items", "about": "What it shows." }]
        }))
        .unwrap()
    }

    /// One of each, as it stands on the line.
    fn one_of_each() -> Value {
        json!({
            "island": { "item": "island", "label": "Demo", "open": "panel", "parts": [
                { "part": "icon", "glyph": "camera" }, { "part": "text", "text": "Demo", "role": "caption" }
            ] },
            "pill": { "item": "activity", "label": "Recording", "urgency": "high", "action": { "command": "stop" }, "parts": [
                { "part": "dot", "role": "active", "label": "Recording" }, { "part": "time", "since": 1790000000000u64, "role": "number" }
            ], "more": [{ "part": "note", "text": "The disk is nearly full.", "role": "warning" }] },
            "panel": { "item": "panel", "title": "Demo", "parts": [
                { "part": "ring", "level": 0.4, "label": "Used" },
                { "part": "progress", "level": { "from": 1, "until": 2 }, "label": "Sending" },
                { "part": "progress", "label": "Looking" },
                { "part": "chart", "points": [1.0, 2.5], "label": "Speed" },
                { "part": "row", "id": "a", "title": "One", "icon": { "picture": "C:\\a.png" }, "parts": [{ "part": "button", "label": "Stop", "role": "danger", "action": { "command": "stop" } }] },
                { "part": "button", "label": "More", "role": "normal", "open": "panel" },
                { "part": "switch", "label": "Microphone", "on": true, "action": { "command": "mic" } },
                { "part": "choice", "label": "Source", "chosen": "screen", "options": [{ "id": "screen", "label": "Screen" }, { "id": "window", "label": "Window" }], "action": { "command": "source" } }
            ] },
            "tab": { "item": "tab", "title": "Demo", "glyph": "camera", "parts": [] },
            "menu": { "item": "menu_line", "title": "Stop", "action": { "command": "stop" } }
        })
    }

    #[test]
    fn items_keep_their_shape_on_the_line() {
        let items: Items = serde_json::from_value(one_of_each()).unwrap();
        assert_eq!(serde_json::to_value(&items).unwrap(), one_of_each());
        assert_eq!(check(&items, &manifest()), []);
    }

    #[test]
    fn items_of_a_newer_version_do_not_break_the_rest() {
        let items: Items = serde_json::from_value(json!({
            "a": { "item": "hologram", "depth": 3 },
            "b": { "item": "island", "label": "B", "colour": "red", "parts": [{ "part": "smell", "of": "rain" }, { "part": "text", "text": "x", "role": "whisper" }] }
        }))
        .unwrap();
        assert_eq!(items["a"], Item::Unknown);
        let Item::Island(b) = &items["b"] else { panic!() };
        assert_eq!(b.parts, [Part::Unknown, Part::Text { text: "x".into(), role: TextRole::Body }]);
    }

    #[test]
    fn items_are_checked_against_the_manifest() {
        let mut bad = one_of_each();
        bad["island"]["open"] = json!("nowhere");
        bad["pill"]["action"]["command"] = json!("fly");
        bad["panel"]["parts"][0]["level"] = json!(4);
        bad["panel"]["parts"][4]["icon"]["picture"] = json!("a.png");
        bad["panel"]["parts"][7]["chosen"] = json!("moon");
        bad["tab"]["title"] = json!(" ");
        bad["island"]["parts"][1] = json!({ "part": "note", "text": "too tall" });
        let found = check(&serde_json::from_value(bad).unwrap(), &manifest());
        for part in ["no panel", "\"fly\"", "0 to 1", "full path", "none of the options", "screen readers", "only fit"] {
            assert!(found.iter().any(|f| f.text.contains(part)), "{part}: {found:?}");
        }
        assert_eq!(found.len(), 7, "{found:?}");
    }

    fn notices() -> Value {
        json!({
            "m7": {
                "item": "notice", "source": "Mail", "title": "Harbour plan", "text": "First line\nSecond line", "icon": { "glyph": "mail" }, "time": 1790000000000u64,
                "group": "harbour", "show": "card", "buttons": [{ "label": "Stop", "icon": { "glyph": "stop" }, "role": "primary", "action": { "command": "stop" } }],
                "action": { "command": "stop" }, "dismiss": { "command": "stop" }
            },
            "m8": { "item": "notice", "source": "Mail", "title": "Garden plan", "time": 1790000000000u64, "show": "history", "dismiss": { "command": "stop" } }
        })
    }

    #[test]
    fn notices_keep_their_shape_on_the_line() {
        let items: Items = serde_json::from_value(notices()).unwrap();
        assert_eq!(serde_json::to_value(&items).unwrap(), notices());
        assert_eq!(check(&items, &manifest()), []);
    }

    #[test]
    fn a_button_of_a_notice_can_ask_for_text() {
        let mut m = manifest();
        m.commands.push(serde_json::from_value(json!({ "name": "answer", "about": "Answers.", "input": { "type": "object", "required": ["to", "value"], "properties": { "to": { "type": "integer" }, "value": { "type": "string" } } } })).unwrap());
        let mut n = notices();
        n["m7"]["buttons"] = json!([{ "label": "Reply", "role": "normal", "action": { "command": "answer", "input": { "to": 7 } }, "field": { "id": "harbour", "label": "Reply to Ola", "lines": ["Where are you?"] } }]);
        let items: Items = serde_json::from_value(n.clone()).unwrap();
        assert_eq!(serde_json::to_value(&items).unwrap(), n);
        assert_eq!(check(&items, &m), []);
        // The text takes the place of nothing else, and there has to be one.
        let mut bare = n.clone();
        bare["m7"]["buttons"][0].as_object_mut().unwrap().remove("field");
        assert!(check(&serde_json::from_value(bare).unwrap(), &m)[0].text.contains("does not fit"));
        n["m7"]["buttons"][0]["field"] = json!({ "id": "", "label": " ", "lines": vec!["x"; 11] });
        let found = check(&serde_json::from_value(n).unwrap(), &m);
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[test]
    fn a_notice_stays_quiet_unless_it_says_card() {
        for show in [json!("hologram"), json!("history"), Value::Null] {
            let mut n = notices()["m8"].clone();
            n["show"] = show;
            // A field with null does not arrive: the line has no such field then.
            n.as_object_mut().unwrap().retain(|_, v| !v.is_null());
            let Item::Notice(n) = serde_json::from_value(n).unwrap() else { panic!() };
            assert_eq!(n.show, Show::History);
        }
        let mut stuck = notices()["m8"].clone();
        stuck.as_object_mut().unwrap().remove("dismiss");
        assert!(serde_json::from_value::<Item>(stuck).is_err(), "nobody could get rid of it");
    }

    #[test]
    fn only_a_plain_website_may_be_opened() {
        for (good, name) in [("https://harbour.example/a?b=c#d", "harbour.example"), ("HTTP://www.Harbour.example", "www.Harbour.example"), ("https://a-b.example?x=y@z:1", "a-b.example")] {
            assert_eq!(host(good), Some(name), "{good}");
        }
        let long = format!("https://harbour.example/{}", "a".repeat(MAX_LINK));
        for bad in [
            "",
            "https://",
            "https:harbour.example",
            "harbour.example",
            "ftp://harbour.example/",
            "file:///C:/a",
            "ms-settings:x",
            "javascript:alert(1)",
            "https://harbour",
            "https://.example",
            "https://a..example",
            "https://bank.example@harbour.example/",
            "https://bank.example\\@harbour.example/",
            "https://harbour.example:81/",
            "https://192.0.2.7/",
            "https://0x7f.1/",
            "https://[::1]/",
            "https://localhost/",
            "https://printer.local/",
            "https://router.LAN/",
            "https://harb\u{f6}ur.example/",
            "https://harbour.example/a b",
            "https://harbour.example/\n",
            "https://harbour.example/\"x",
            "\u{e9}https://harbour.example",
            &long,
        ] {
            assert_eq!(host(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_place_of_a_newer_version_does_not_take_the_notice_along() {
        let n = json!({ "item": "notice", "source": "Phone", "title": "Ola", "time": 1790000000000u64, "dismiss": { "command": "stop" }, "leads": { "to": [{ "star": "Vega" }, { "app": "Chat" }, { "link": "https://chat.example/" }], "settles": true } });
        let Item::Notice(n) = serde_json::from_value(n).unwrap() else { panic!() };
        let l = n.leads.unwrap();
        assert!(l.settles && l.to[0] == Place::default() && l.to[1].app.as_deref() == Some("Chat") && l.to[2].link.is_some());
    }

    #[test]
    fn notices_are_checked_against_the_manifest() {
        let mut m = manifest();
        let mut bad = notices();
        bad["m7"]["source"] = json!("");
        bad["m7"]["title"] = json!(" ");
        bad["m7"]["time"] = json!(1790000000u64);
        bad["m7"]["icon"] = json!({ "glyph": "hologram" });
        bad["m7"]["action"]["command"] = json!("fly");
        bad["m7"]["buttons"] = json!(vec![notices()["m7"]["buttons"][0].clone(); 4]);
        bad["m7"]["leads"] = json!({ "to": [{ "link": "file:///C:/a" }, { "link": "https://chat.example/" }] });
        bad["m8"]["dismiss"]["command"] = json!("swim");
        let found = check(&serde_json::from_value(bad).unwrap(), &m);
        for part in ["who it is from", "screen readers", "milliseconds", "\"hologram\"", "\"fly\"", "at most 3", "\"swim\"", "no website"] {
            assert!(found.iter().any(|f| f.text.contains(part)), "{part}: {found:?}");
        }
        assert_eq!((found.len(), found.iter().filter(|f| f.error).count()), (8, 7), "{found:?}");

        m.commands[0].destructive = true;
        let found = check(&serde_json::from_value(notices()).unwrap(), &m);
        assert!(found.len() == 2 && found.iter().all(|f| f.text.contains("destructive")), "{found:?}");
        let many: Items = (0..=MAX_NOTICES).map(|i| (format!("n{i}"), serde_json::from_value(notices()["m8"].clone()).unwrap())).collect();
        assert!(check(&many, &manifest()).iter().any(|f| f.text.contains("more than 100")));
    }

    #[test]
    fn a_panel_with_sections_keeps_its_shape_and_is_checked() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 2 }, "program": "demo.exe", "data_version": 1,
            "commands": [
                { "name": "back", "about": "Goes back." },
                { "name": "tick", "about": "Ticks.", "input": { "type": "object", "required": ["value"], "properties": { "value": { "type": "boolean" } } } },
                { "name": "write", "about": "Writes.", "input": { "type": "object", "required": ["value"], "properties": { "value": { "type": "string" } } } }
            ],
            "events": [{ "name": "items", "about": "What it shows." }]
        }))
        .unwrap();
        let good = json!({ "panel": { "item": "panel", "title": "Demo", "parts": [
            { "part": "section", "id": "letter", "title": "Harbour plan", "main": true, "back": { "command": "back" }, "parts": [
                { "part": "prose", "text": "S\u{e9}e the plan", "links": [{ "from": 8, "to": 12, "link": "https://harbour.example/" }] }
            ] },
            { "part": "section", "id": "tasks", "title": "Tasks", "parts": [
                { "part": "field", "id": "new", "label": "Add a task", "action": { "command": "write" } },
                { "part": "row", "id": "a", "title": "Water the garden", "text": "More", "aside": "Mon", "strong": true, "check": { "on": false, "action": { "command": "tick" } },
                  "edit": { "id": "a", "label": "Task", "text": "Water the garden", "action": { "command": "write" }, "parts": [{ "part": "day", "label": "Day", "day": "2026-12-27", "action": { "command": "write" } }] } }
            ] }
        ] } });
        let items: Items = serde_json::from_value(good.clone()).unwrap();
        assert_eq!(serde_json::to_value(&items).unwrap(), good);
        assert_eq!(check(&items, &m), []);
        let mut bad = good.clone();
        let parts = &mut bad["panel"]["parts"];
        parts[0]["parts"][0]["links"][0]["to"] = json!(14);
        parts[1]["id"] = json!("letter");
        parts[1]["parts"][1]["edit"]["parts"][0]["day"] = json!("27.12.");
        parts[1]["parts"][0] = good["panel"]["parts"][0].clone();
        let found = check(&serde_json::from_value(bad).unwrap(), &m);
        for part in ["a place in the text", "no other section", "2026-12-27", "not in each other"] {
            assert!(found.iter().any(|f| f.text.contains(part)), "{part}: {found:?}");
        }
        assert_eq!(found.len(), 4, "{found:?}");
    }

    #[test]
    fn a_switch_puts_its_new_state_into_the_input() {
        assert_eq!(Action::with("mic", json!({ "device": 2 })).input_with(json!(true)), json!({ "device": 2, "value": true }));
        assert_eq!(Action::new("mic").input_with(json!(false)), json!({ "value": false }));
    }
}
