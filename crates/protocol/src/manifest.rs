//! What a module says about itself in `module.json`, read without running it.

use crate::message::Protocol;
use crate::names;
use crate::schema::{Schema, Type};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path};

/// In the folder of the module.
pub const FILE: &str = "module.json";
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Small letters, digits and dashes. Never changes: data, settings and topics hang on it.
    pub id: String,
    /// For people.
    pub name: String,
    pub version: String,
    /// The version it was built for.
    pub protocol: Protocol,
    /// The path of the program, from the folder of the manifest.
    pub program: String,
    /// Goes up when the module writes its data in a way that older versions cannot read. Core does not start an older one on newer data.
    pub data_version: u32,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    /// Shown to the person. Information, not protection: nothing holds a module to it.
    #[serde(default)]
    pub needs: Vec<Need>,
    /// What else people may type in Start to find it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// It has a window that people open like an app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Window>,
}

/// With this the module stands among the apps, under its name and with the icon of its program. It can be pinned, and its windows belong
/// to that icon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// Called without any input. It opens another window if there is one already.
    pub command: String,
    /// What people also call it. In Start it stands just below an app that is really called so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub name: String,
    pub about: String,
    /// Core checks the input against it before the module sees the call.
    #[serde(default)]
    pub input: Schema,
    /// Takes something away that cannot be had back. Needs a call that is `confirmed`.
    #[serde(default)]
    pub destructive: bool,
    /// Its input or answer may be private. Neither is ever logged.
    #[serde(default)]
    pub sensitive: bool,
    /// Asked for results while the person types in Start; see [`names::SearchInput`].
    #[serde(default)]
    pub search: bool,
    /// With these Start offers it under the name of the module, and calls it without any input. For what has no shortcut.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

impl Command {
    /// No input at all counts as an empty object.
    pub fn check_input(&self, input: &Value) -> Result<(), String> {
        if input.is_null() && matches!(self.input.kind, None | Some(Type::Object)) {
            return self.input.check(&Value::Object(Default::default()));
        }
        self.input.check(input)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The topic is `<module id>/<name>`.
    pub name: String,
    pub about: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub key: String,
    /// For people.
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// What it takes: a text, a number, a yes or no, one of several, or a list of those.
    pub value: Schema,
    pub default: Value,
    /// Without it the module does nothing that can be noticed. While it is off, the bar tells the person once that it is there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub main: bool,
    /// What else people may type in Start to find it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shortcut {
    pub id: String,
    pub title: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// Such as "Ctrl+Shift+S". Without it the person has to choose one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// What else people may type in Start to find it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Need {
    /// Such as "screen", "microphone", "network".
    pub what: String,
    pub why: String,
}

/// Something about a manifest or an item that is not as it should be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// With an error the module is not started; a warning is for its author.
    pub error: bool,
    /// Such as "commands[2].input".
    pub at: String,
    pub text: String,
}

impl Finding {
    pub fn error(at: &str, text: impl Into<String>) -> Self {
        Self { error: true, at: at.into(), text: text.into() }
    }
    pub fn warning(at: &str, text: impl Into<String>) -> Self {
        Self { error: false, at: at.into(), text: text.into() }
    }
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let level = if self.error { "error" } else { "warning" };
        if self.at.is_empty() {
            write!(f, "{level}: {}", self.text)
        } else {
            write!(f, "{level}: {}: {}", self.at, self.text)
        }
    }
}

const TOP: &[&str] = &["id", "name", "version", "protocol", "program", "data_version", "commands", "events", "settings", "shortcuts", "needs", "words", "window"];
const LISTS: [(&str, &[&str]); 5] = [
    ("commands", &["name", "about", "input", "destructive", "sensitive", "search", "words"]),
    ("events", &["name", "about"]),
    ("settings", &["key", "title", "about", "value", "default", "main", "words"]),
    ("shortcuts", &["id", "title", "command", "input", "keys", "words"]),
    ("needs", &["what", "why"]),
];

impl Manifest {
    /// Reads and checks. With an error there is no manifest; warnings come along with one.
    pub fn read(text: &str) -> Result<(Manifest, Vec<Finding>), Vec<Finding>> {
        let stop = |text: String| Err(vec![Finding::error("", text)]);
        if text.len() > MAX_BYTES {
            return stop(format!("larger than {MAX_BYTES} bytes"));
        }
        // Some editors put a mark in front that JSON does not know.
        let value: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(v) => v,
            Err(e) => return stop(format!("not JSON: {e}")),
        };
        // First, so that another major version is named as such and not as a missing field.
        if let Some(Ok(p)) = value.get("protocol").map(|p| serde_json::from_value::<Protocol>(p.clone())) {
            if p.major != crate::PROTOCOL.major {
                return Err(vec![Finding::error("protocol", format!("built for protocol {p}, and this is {}", crate::PROTOCOL))]);
            }
        }
        let manifest: Manifest = match serde_json::from_value(value.clone()) {
            Ok(m) => m,
            Err(e) => return stop(e.to_string()),
        };
        let mut found = manifest.check();
        unknown_fields(&value, &mut found);
        if found.iter().any(|f| f.error) {
            Err(found)
        } else {
            Ok((manifest, found))
        }
    }

    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == name)
    }

    pub fn setting(&self, key: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.key == key)
    }

    /// Everything that can be told without looking at the disk.
    pub fn check(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        if !is_id(&self.id) {
            out.push(Finding::error("id", "2 to 32 small letters, digits and dashes, a letter first"));
        } else if names::TAKEN.contains(&self.id.as_str()) {
            out.push(Finding::error("id", "taken by Mantel itself"));
        }
        if self.name.trim().is_empty() {
            out.push(Finding::error("name", "is empty"));
        }
        if !is_version(&self.version) {
            out.push(Finding::error("version", "three numbers such as 1.4.0"));
        }
        if self.protocol.major != crate::PROTOCOL.major {
            out.push(Finding::error("protocol", format!("built for protocol {}, and this is {}", self.protocol, crate::PROTOCOL)));
        }
        if self.data_version == 0 {
            out.push(Finding::error("data_version", "counts from 1"));
        }
        let program = Path::new(&self.program);
        // A colon also stands for a drive or a hidden stream of a file.
        if program.components().any(|c| !matches!(c, Component::Normal(_))) || self.program.contains(':') || !self.program.to_ascii_lowercase().ends_with(".exe") {
            out.push(Finding::error("program", "an .exe in the folder of the manifest or below it"));
        }

        unique(&mut out, "commands", self.commands.iter().map(|c| c.name.as_str()));
        for (i, c) in self.commands.iter().enumerate() {
            let at = format!("commands[{i}].input");
            if !matches!(c.input.kind, None | Some(Type::Object)) {
                out.push(Finding::error(&at, "has to be an object"));
            }
            check_schema(&mut out, &at, &c.input);
            if c.search {
                if let Err(why) = c.check_input(&serde_json::json!({ "query": "x" })) {
                    out.push(Finding::error(&at, format!("a search gets a query: {why}")));
                }
            }
            if !c.words.is_empty() {
                if let Err(why) = c.check_input(&Value::Null) {
                    out.push(Finding::error(&at, format!("Start calls it without any: {why}")));
                }
            }
        }
        if let Some(w) = &self.window {
            match self.command(&w.command) {
                None => out.push(Finding::error("window", format!("there is no command \"{}\"", w.command))),
                Some(c) => {
                    if let Err(why) = c.check_input(&Value::Null) {
                        out.push(Finding::error("window", format!("it is opened without any input: {why}")));
                    }
                    if c.destructive {
                        out.push(Finding::error("window", "a destructive command opens no window, because nobody was asked"));
                    }
                }
            }
        }
        unique(&mut out, "events", self.events.iter().map(|e| e.name.as_str()));

        unique(&mut out, "settings", self.settings.iter().map(|s| s.key.as_str()));
        for (i, s) in self.settings.iter().enumerate() {
            let at = format!("settings[{i}]");
            if sounds_secret(&s.key) {
                out.push(Finding::error(&at, "sounds like a secret, and secrets are never settings"));
            }
            let plain = |s: &Schema| s.options.is_some() || matches!(s.kind, Some(Type::String | Type::Integer | Type::Number | Type::Boolean));
            let list = s.value.kind == Some(Type::Array) && s.value.items.as_ref().is_some_and(|i| plain(i));
            if !plain(&s.value) && !list {
                out.push(Finding::error(&format!("{at}.value"), "a text, a number, a yes or no, one of several, or a list of those"));
            }
            check_schema(&mut out, &format!("{at}.value"), &s.value);
            if let Err(why) = s.value.check(&s.default) {
                out.push(Finding::error(&format!("{at}.default"), why));
            }
            if s.main && s.value.kind != Some(Type::Boolean) {
                out.push(Finding::error(&format!("{at}.main"), "only a yes or no can be the main switch"));
            }
            if s.main && self.settings[..i].iter().any(|o| o.main) {
                out.push(Finding::error(&format!("{at}.main"), "there is one main switch at most"));
            }
        }

        unique(&mut out, "shortcuts", self.shortcuts.iter().map(|s| s.id.as_str()));
        for (i, s) in self.shortcuts.iter().enumerate() {
            let at = format!("shortcuts[{i}]");
            match self.command(&s.command) {
                None => out.push(Finding::error(&at, format!("there is no command \"{}\"", s.command))),
                Some(c) => {
                    if let Err(why) = c.check_input(&s.input) {
                        out.push(Finding::error(&at, format!("the input does not fit: {why}")));
                    }
                    if c.destructive {
                        out.push(Finding::warning(&at, "a destructive command gets no shortcut, because nobody was asked"));
                    }
                }
            }
            match s.keys.as_deref().map(Keys::parse) {
                Some(Err(why)) => out.push(Finding::error(&format!("{at}.keys"), why)),
                Some(Ok(k)) => {
                    if let Err(why) = k.free() {
                        out.push(Finding::warning(&format!("{at}.keys"), format!("not taken: {why}")));
                    }
                }
                None => {}
            }
        }
        out
    }
}

/// A misspelt "destructive" would otherwise be passed over in silence.
fn unknown_fields(value: &Value, out: &mut Vec<Finding>) {
    let mut look = |at: String, v: &Value, known: &[&str]| {
        for key in v.as_object().into_iter().flat_map(|m| m.keys()).filter(|k| !known.contains(&k.as_str())) {
            out.push(Finding::warning(&at, format!("\"{key}\" is not known here and is ignored")));
        }
    };
    look(String::new(), value, TOP);
    if let Some(w) = value.get("window") {
        look("window".into(), w, &["command", "words"]);
    }
    for (list, known) in LISTS {
        for (i, v) in value.get(list).and_then(Value::as_array).into_iter().flatten().enumerate() {
            look(format!("{list}[{i}]"), v, known);
        }
    }
}

fn check_schema(out: &mut Vec<Finding>, at: &str, schema: &Schema) {
    schema.each(at, &mut |at, s| {
        for key in s.other.keys() {
            out.push(Finding::warning(at, format!("\"{key}\" is not checked")));
        }
        for key in s.required.iter().filter(|k| !s.properties.contains_key(*k)) {
            out.push(Finding::error(at, format!("requires \"{key}\" without saying what it is")));
        }
        if let Some(Err(why)) = s.default.as_ref().map(|d| s.check(d)) {
            out.push(Finding::error(at, format!("the default does not fit: {why}")));
        }
    });
}

fn unique<'a>(out: &mut Vec<Finding>, list: &str, names: impl Iterator<Item = &'a str>) {
    let mut seen = std::collections::HashSet::new();
    for (i, name) in names.enumerate() {
        let at = format!("{list}[{i}]");
        if !is_name(name) {
            out.push(Finding::error(&at, "a name has small letters, digits, dots, dashes and underscores, a letter first"));
        } else if !seen.insert(name) {
            out.push(Finding::error(&at, format!("there are two of \"{name}\"")));
        }
    }
}

fn is_id(s: &str) -> bool {
    (2..=32).contains(&s.len()) && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_name(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

fn is_version(s: &str) -> bool {
    s.split('.').count() == 3 && s.split('.').all(|n| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok())
}

fn sounds_secret(key: &str) -> bool {
    key.split(['.', '_', '-']).any(|w| matches!(w, "password" | "passwd" | "secret" | "token" | "apikey" | "credentials")) || key.replace(['.', '-'], "_").contains("api_key")
}

/// A shortcut, taken apart. Its text form is always written the same way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// "A" to "Z", "0" to "9", "F1" to "F24", or one of [`Keys::NAMED`].
    pub key: String,
}

impl Keys {
    pub const NAMED: [&'static str; 16] = ["Space", "Enter", "Tab", "Escape", "Backspace", "Insert", "Delete", "Home", "End", "PageUp", "PageDown", "Up", "Down", "Left", "Right", "PrintScreen"];

    pub fn parse(text: &str) -> Result<Keys, String> {
        let mut k = Keys { ctrl: false, alt: false, shift: false, win: false, key: String::new() };
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default();
        for p in parts {
            let held = match p.to_ascii_lowercase().as_str() {
                "ctrl" => &mut k.ctrl,
                "alt" => &mut k.alt,
                "shift" => &mut k.shift,
                "win" => &mut k.win,
                _ => return Err("before the last key there can be Ctrl, Alt, Shift and Win".into()),
            };
            if std::mem::replace(held, true) {
                return Err("the same key twice".into());
            }
        }
        let upper = key.to_ascii_uppercase();
        let function = upper.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=24).contains(n));
        k.key = if let Some(n) = function {
            format!("F{n}")
        } else if upper.len() == 1 && upper.as_bytes()[0].is_ascii_alphanumeric() {
            upper
        } else if let Some(n) = Self::NAMED.iter().find(|n| n.eq_ignore_ascii_case(key)) {
            n.to_string()
        } else {
            return Err("the last key is not one that is known".into());
        };
        // Otherwise the key could no longer be typed anywhere.
        if !(k.ctrl || k.alt || k.win || function.is_some() || k.key == "PrintScreen") {
            return Err("needs Ctrl, Alt or Win".into());
        }
        Ok(k)
    }

    /// Win+Shift+S, the only keys with Win that a module may have. They mean "take a picture" to everybody, so a module for that
    /// is expected to answer them. Windows has them for its Snipping Tool, and Core takes them in a way of its own.
    pub fn is_snip(&self) -> bool {
        self.win && self.shift && !self.ctrl && !self.alt && self.key == "S"
    }

    /// Whether a module may have them at all. Whether somebody has them already only Windows knows.
    pub fn free(&self) -> Result<(), String> {
        if self.win && !self.is_snip() {
            return Err("keys with Win belong to Windows and the bar".into());
        }
        let windows = match self.key.as_str() {
            "Delete" => self.ctrl && self.alt,
            "Tab" | "Space" => self.alt,
            "Escape" => self.alt || self.ctrl,
            "F4" => self.alt && !self.ctrl,
            // For debuggers, at all times.
            "F12" => true,
            _ => false,
        };
        if windows {
            Err("Windows keeps these for itself".into())
        } else {
            Ok(())
        }
    }
}

impl std::fmt::Display for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (held, name) in [(self.win, "Win+"), (self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn good() -> Value {
        json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 0 }, "program": "bin/demo.exe", "data_version": 1,
            "commands": [
                { "name": "start", "about": "Starts.", "input": { "type": "object", "properties": { "delay": { "type": "integer", "minimum": 0, "default": 3 } } } },
                { "name": "forget", "about": "Deletes everything.", "destructive": true, "sensitive": true },
                { "name": "find", "about": "Finds.", "search": true }
            ],
            "events": [{ "name": "items", "about": "What it shows." }],
            "settings": [{ "key": "format", "title": "Format", "value": { "enum": ["png", "jpg"] }, "default": "png" }],
            "shortcuts": [{ "id": "start", "title": "Start", "command": "start", "input": { "delay": 0 }, "keys": "ctrl+shift+s" }],
            "needs": [{ "what": "screen", "why": "To take pictures of it." }]
        })
    }
    fn errors(v: &Value) -> Vec<Finding> {
        Manifest::read(&v.to_string()).err().unwrap_or_default()
    }

    #[test]
    fn manifest_that_is_right() {
        let (m, found) = Manifest::read(&format!("\u{feff}{}", good())).unwrap();
        assert_eq!(found, []);
        assert!(m.command("forget").unwrap().destructive && !m.command("start").unwrap().destructive);
        assert_eq!(serde_json::from_value::<Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
    }

    #[test]
    fn a_window_is_opened_without_a_question_and_without_input() {
        let with = |w: Value| {
            let mut v = good();
            v["commands"].as_array_mut().unwrap().push(json!({ "name": "look", "about": "Looks.", "input": { "type": "object", "required": ["at"], "properties": { "at": { "type": "string" } } } }));
            v["window"] = w;
            v
        };
        let (m, found) = Manifest::read(&with(json!({ "command": "start", "words": ["demo window"], "size": 3 })).to_string()).unwrap();
        assert_eq!((m.window.unwrap().command.as_str(), found.len()), ("start", 1), "what it does not know is only told: {found:?}");
        for command in ["nothing", "forget", "look"] {
            let e = errors(&with(json!({ "command": command })));
            assert_eq!((e.len(), e[0].at.as_str()), (1, "window"), "{command}");
        }
    }
    #[test]
    fn manifest_mistakes_are_found_where_they_are() {
        for (at, value) in [
            ("id", json!("Demo")),
            ("id", json!("core")),
            ("version", json!("1.0")),
            ("version", json!("1..0")),
            ("protocol", json!({ "major": 2, "minor": 0 })),
            ("program", json!("../demo.exe")),
            ("program", json!("C:/demo.exe")),
            ("program", json!("C:demo.exe")),
            ("program", json!("/demo.exe")),
            ("program", json!("demo.bat")),
            ("data_version", json!(0)),
        ] {
            let mut m = good();
            m[at] = value.clone();
            let found = errors(&m);
            assert!(found.iter().any(|f| f.error && f.at == at), "{at} = {value}: {found:?}");
        }
        for (list, i, field, value, at) in [
            ("commands", 1, "name", json!("start"), "commands[1]"),
            ("commands", 0, "input", json!({ "type": "string" }), "commands[0].input"),
            ("commands", 0, "input", json!({ "required": ["x"] }), "commands[0].input"),
            ("commands", 2, "input", json!({ "properties": { "query": { "type": "integer" } } }), "commands[2].input"),
            ("events", 0, "name", json!("a/b"), "events[0]"),
            ("settings", 0, "default", json!("gif"), "settings[0].default"),
            ("settings", 0, "key", json!("api_key"), "settings[0]"),
            ("settings", 0, "value", json!({ "type": "object" }), "settings[0].value"),
            ("shortcuts", 0, "command", json!("fly"), "shortcuts[0]"),
            ("shortcuts", 0, "input", json!({ "delay": -1 }), "shortcuts[0]"),
            ("shortcuts", 0, "keys", json!("Shift+S"), "shortcuts[0].keys"),
        ] {
            let mut m = good();
            m[list][i][field] = value.clone();
            let found = errors(&m);
            assert!(found.iter().any(|f| f.error && f.at == at), "{list}[{i}].{field} = {value}: {found:?}");
        }
        assert!(Manifest::read("{").is_err() && Manifest::read("{}").is_err());
    }

    #[test]
    fn manifest_with_words_and_a_main_switch() {
        // Those from before have neither, and are written as they were.
        let old = serde_json::to_string(&Manifest::read(&good().to_string()).unwrap().0).unwrap();
        assert!(!old.contains("words") && !old.contains("main"));
        let mut m = good();
        m["words"] = json!(["trial"]);
        m["commands"][0]["words"] = json!(["begin"]);
        m["shortcuts"][0]["words"] = json!(["go"]);
        m["settings"] = json!([{ "key": "on", "title": "On", "value": { "type": "boolean" }, "default": false, "main": true, "words": ["switch"] }]);
        let (read, found) = Manifest::read(&m.to_string()).unwrap();
        assert_eq!(found, []);
        assert!(read.settings[0].main && read.commands[0].words == ["begin"] && read.shortcuts[0].words == ["go"] && read.words == ["trial"]);

        let two = json!({ "key": "too", "title": "Too", "value": { "type": "boolean" }, "default": false, "main": true });
        m["settings"].as_array_mut().unwrap().push(two);
        assert!(errors(&m).iter().any(|f| f.at == "settings[1].main"));
        let mut m = good();
        m["settings"][0]["main"] = json!(true);
        assert!(errors(&m).iter().any(|f| f.at == "settings[0].main"));
        let mut m = good();
        m["commands"][0]["words"] = json!(["begin"]);
        m["commands"][0]["input"]["required"] = json!(["delay"]);
        assert!(errors(&m).iter().any(|f| f.at == "commands[0].input"));
    }

    #[test]
    fn manifest_warns_about_what_it_ignores() {
        let mut m = good();
        m["commands"][0]["destructve"] = json!(true);
        m["commands"][0]["input"]["properties"]["delay"]["multipleOf"] = json!(2);
        let (_, found) = Manifest::read(&m.to_string()).unwrap();
        assert_eq!(found.iter().map(|f| f.at.as_str()).collect::<Vec<_>>(), ["commands[0].input.properties.delay", "commands[0]"]);
        assert!(found.iter().all(|f| !f.error));
    }

    #[test]
    fn keys_are_read_and_written_one_way() {
        assert_eq!(Keys::parse(" shift + CTRL+ s").unwrap().to_string(), "Ctrl+Shift+S");
        for ok in ["F13", "PrintScreen", "Win+Alt+R", "Win+Shift+S", "Alt+1"] {
            assert_eq!(Keys::parse(ok).unwrap().to_string(), ok);
        }
        for bad in ["", "S", "Shift+S", "Ctrl+", "Ctrl+Ctrl+S", "Ctrl+S+D", "F25", "Ctrl+ä", "Hyper+S"] {
            assert!(Keys::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_that_no_module_may_have() {
        for no in ["Win+S", "Win+Shift+A", "Win+Ctrl+Shift+S", "Win+Alt+Shift+S", "Win+Shift+PrintScreen", "Ctrl+Alt+Delete", "Alt+Tab", "Ctrl+Shift+Escape", "Alt+F4", "Alt+Space", "Ctrl+F12"] {
            assert!(Keys::parse(no).unwrap().free().is_err(), "{no}");
        }
        for yes in ["Ctrl+Shift+S", "shift+win+s", "PrintScreen", "Ctrl+Delete", "Ctrl+F4", "Ctrl+Space"] {
            assert_eq!(Keys::parse(yes).unwrap().free(), Ok(()), "{yes}");
        }
        let mut m = good();
        m["shortcuts"][0]["keys"] = json!("Win+S");
        let (_, found) = Manifest::read(&m.to_string()).unwrap();
        assert!(found.iter().any(|f| !f.error && f.at == "shortcuts[0].keys"), "{found:?}");
    }
}
