//! What Start offers of the modules for plain words: their commands, their settings, and what has to be done first. Everything is known
//! here already, so nobody is asked.
use crate::ext::item::{Mark, MenuLine};
use crate::ext::{Ask, Installed, Modules};
use crate::search::fold;
use mantel_protocol::item::Action;
use mantel_protocol::manifest::{Setting, Shortcut};
use mantel_protocol::names::ModuleState;

/// At once. Whoever typed "window" does not want a list.
const MOST: usize = 3;
/// Shorter words begin too many others.
const SHORT: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub enum Leads {
    /// Asks the module. `window`: it may be about the window that was in front.
    Do { ask: Ask, window: bool },
    /// To this setting, or to the switch of the module.
    Setting(Option<String>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub module: String,
    pub title: String,
    pub sub: String,
    pub icon: Option<Mark>,
    pub leads: Leads,
    /// It is off: this switches it on.
    pub on: Option<Ask>,
    /// It or its module is called so. Otherwise it only goes by that word too, and somebody may well have meant something else.
    pub named: bool,
}

/// In small letters without accents.
fn split(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().map(fold).collect()).collect()
}
/// "pointers" also finds a pointer.
fn begins(word: &str, typed: &str) -> bool {
    word.starts_with(typed) || typed.len() > 4 && typed.strip_suffix('s') == Some(word)
}

/// These say nothing about what is wanted.
const EMPTY: &[&str] = &["the", "for", "how", "new", "and", "with", "this", "that", "from", "can", "you", "want", "where", "what"];

/// What something is called. Each word of a title counts alone, and so does a word that stands alone in the manifest. Those that belong
/// together, as in "picture in picture", count once there are at least two of them.
#[derive(Clone, Default)]
struct Called {
    single: Vec<String>,
    whole: Vec<Vec<String>>,
}
impl Called {
    fn of(title: &str, words: &[String]) -> Called {
        let mut c = Called { single: split(title), whole: vec![split(title)] };
        for w in words.iter().map(|w| split(w)) {
            if let [one] = &w[..] {
                c.single.push(one.clone());
            }
            c.whole.push(w);
        }
        c
    }
    fn and(&self, other: &Called) -> Called {
        Called { single: [&self.single[..], &other.single].concat(), whole: [&self.whole[..], &other.whole].concat() }
    }
}

/// What somebody has typed.
struct Words {
    /// Those that say something.
    all: Vec<String>,
    typed: Vec<String>,
}
impl Words {
    fn of(query: &str) -> Option<Words> {
        let typed = split(query);
        // "a", "in" and "to" say nothing either, and somebody may be in the middle of a word.
        let all: Vec<String> = typed.iter().filter(|w| w.chars().count() >= SHORT && !EMPTY.contains(&w.as_str())).cloned().collect();
        (!all.is_empty()).then_some(Words { all, typed })
    }
    /// All its words are there, or two or more from its start.
    fn covers(&self, words: &[String]) -> bool {
        let t = &self.typed;
        let start = (0..t.len()).any(|i| t.len() - i > 1 && t.len() - i <= words.len() && t[i..].iter().zip(words).all(|(t, w)| begins(w, t)));
        start || t.len() > 1 && words.len() > 1 && words.iter().filter(|w| w.chars().count() >= SHORT).all(|w| t.iter().any(|t| begins(w, t)))
    }
    fn fits(&self, t: &str, c: &Called) -> bool {
        // "miniplayer" is "mini player".
        let joined = |w: &[String]| (0..w.len().saturating_sub(1)).any(|i| t.len() > w[i].len() && w[i..].concat().starts_with(t));
        c.single.iter().any(|w| begins(w, t)) || c.whole.iter().any(|w| joined(w) || self.covers(w) && w.iter().any(|w| begins(w, t)))
    }
    /// And "screen shot" is "screenshot".
    fn split_up(&self, c: &Called) -> bool {
        self.typed.len() > 1 && c.whole.iter().any(|w| w.concat().starts_with(&self.typed.concat()))
    }
    fn all_in(&self, c: &Called) -> bool {
        self.all.iter().all(|t| self.fits(t, c)) || self.split_up(c)
    }
    fn some_in(&self, c: &Called) -> bool {
        self.all.iter().any(|t| self.fits(t, c)) || self.split_up(c)
    }
    fn exactly(&self, c: &Called) -> bool {
        c.whole.iter().any(|w| w.concat() == self.typed.concat())
    }
    /// Two or more words, and it goes on like this: "picture in".
    fn starts(&self, c: &Called) -> bool {
        self.typed.len() > 1 && c.whole.iter().any(|w| w.len() >= self.typed.len() && self.typed.iter().zip(w).all(|(t, w)| begins(w, t)))
    }
    /// Also by one word of several that belong together.
    fn loosely(&self, own: &Called, wide: &Called) -> bool {
        let one = |t: &String, c: &Called| self.fits(t, c) || c.whole.iter().flatten().any(|w| begins(w, t));
        self.all.iter().any(|t| one(t, own)) && self.all.iter().all(|t| one(t, wide))
    }
    /// How well something fits that has a title, other words, and a sentence about it, in this module. More is better.
    fn fit(&self, title: &str, words: &[String], about: &str, module: &Called) -> Option<u32> {
        let (title, own) = (Called::of(title, &[]), Called::of(title, words));
        let whole = u32::from(self.all.iter().any(|t| title.single.contains(t)));
        if self.exactly(&own) {
            return Some(50);
        }
        if self.starts(&own) {
            return Some(45);
        }
        if self.all_in(&title) {
            return Some(40 + whole);
        }
        let wide = own.and(module);
        if self.some_in(&own) && self.all_in(&wide) {
            return Some(30 + whole);
        }
        // A sentence has so many words that a beginning says little.
        let mut told = own.clone();
        told.single.extend(split(about).into_iter().filter(|w| w.len() > SHORT));
        let long = self.all.iter().all(|t| t.chars().count() > SHORT);
        (self.loosely(&own, &wide) || long && self.all_in(&told)).then_some(20)
    }
}

fn turn_on(module: &str, s: &Setting) -> Ask {
    crate::ext::set(module, &s.title, &s.key, true.into())
}

impl Modules {
    /// For what was typed in Start, the best first.
    pub fn offers(&self, query: &str) -> Vec<Offer> {
        let Some(q) = Words::of(query) else { return vec![] };
        let mut all: Vec<(u32, Offer)> = vec![];
        for (id, m) in self.installed() {
            // A window is found among the apps, and here only while the module is off.
            let window = m.listed.window.iter().filter(|_| !m.wanted()).flat_map(|w| w.words.clone());
            let words: Vec<String> = m.listed.words.iter().cloned().chain(window).collect();
            let mine = Module { all: self, id, m, name: &Called::of(&m.name, &words), typed: &q };
            if m.wanted() {
                mine.parts(&q, &mut all);
            } else if q.all_in(mine.name) || mine.has(&q) {
                all.push((
                    30,
                    Offer {
                        sub: m.state().into(),
                        on: Some(crate::ext::core(&m.name, mantel_protocol::names::MODULE_ON, mantel_protocol::json!({ "module": id }))),
                        ..mine.offer(&m.name, Leads::Setting(None))
                    },
                ));
            }
        }
        // Those that fit equally well stay in the order of the manifest.
        all.sort_by_key(|o| std::cmp::Reverse(o.0));
        let best = all.first().map_or(0, |o| o.0 / 10);
        let mut out: Vec<Offer> = vec![];
        // With something that is called so, nobody needs what only mentions it.
        for (_, o) in all.into_iter().filter(|o| o.0 / 10 == best || o.0 >= 30) {
            let same = |x: &Offer| match (&x.leads, &o.leads) {
                (Leads::Do { ask: a, .. }, Leads::Do { ask: b, .. }) => a.module == b.module && a.command == b.command && a.input == b.input,
                (a, b) => x.module == o.module && a == b,
            };
            if !out.iter().any(same) {
                out.push(o);
            }
        }
        out.truncate(MOST);
        out
    }
}

struct Module<'a> {
    all: &'a Modules,
    id: &'a str,
    m: &'a Installed,
    /// Its name and its words.
    name: &'a Called,
    typed: &'a Words,
}
impl Module<'_> {
    fn offer(&self, title: &str, leads: Leads) -> Offer {
        let sub = if title == self.m.name { String::new() } else { self.m.name.clone() };
        let named = self.typed.some_in(&Called::of(title, &[])) || self.typed.some_in(&Called::of(&self.m.name, &[]));
        Offer { module: self.id.into(), title: title.into(), sub, icon: None, leads, on: None, named }
    }
    fn line(&self, l: &MenuLine) -> Offer {
        Offer { icon: l.icon.clone(), ..self.offer(&l.title, Leads::Do { ask: Ask::new(self.id, &l.title, &l.action), window: false }) }
    }
    fn shortcut(&self, s: &Shortcut) -> Offer {
        let action = Action { input: s.input.clone(), ..Action::new(&s.command) };
        let mut o = self.offer(&s.title, Leads::Do { ask: Ask::new(self.id, &s.title, &action), window: true });
        if let Some(keys) = self.m.shortcuts.get(&s.id).and_then(|s| s.keys.as_ref()) {
            o.sub = if o.sub.is_empty() { keys.clone() } else { format!("{} · {keys}", o.sub) };
        }
        o
    }
    fn setting(&self, s: &Setting) -> Offer {
        let off = self.m.main().filter(|(m, on)| m.key == s.key && !on);
        Offer { on: off.map(|(s, _)| turn_on(self.id, s)), ..self.offer(&s.title, Leads::Setting(Some(s.key.clone()))) }
    }
    /// Whether anything of it fits.
    fn has(&self, q: &Words) -> bool {
        let shortcut = |s: &Shortcut| q.fit(&s.title, &s.words, "", self.name).is_some();
        self.m.listed.shortcuts.iter().any(shortcut) || self.m.settings().any(|(s, ..)| q.fit(&s.title, &s.words, "", self.name).is_some())
    }
    fn parts(&self, q: &Words, out: &mut Vec<(u32, Offer)>) {
        let listed = &self.m.listed;
        let on = self.m.state == ModuleState::On;
        let setup = self.all.setup(self.id);
        // While it is switched off, its switch has the name of the module. A line of that name would look like the same thing twice.
        let off = matches!(self.m.main(), Some((_, false)));
        let lines = || self.all.lines().filter(|(at, l)| at.module == self.id && !(off && l.title == self.m.name)).map(|(_, l)| l);
        let meant = match () {
            () if q.exactly(self.name) => Some(48),
            () if q.starts(self.name) => Some(45),
            () if q.all_in(self.name) => Some(35),
            () => q.loosely(self.name, self.name).then_some(22),
        };
        if let Some(fit) = meant.filter(|_| listed.window.is_none()) {
            // The module itself is meant. What leads there depends on what can be done with it now.
            let mut now: Vec<Offer> = vec![];
            if let Some((s, false)) = self.m.main() {
                now.push(Offer { title: self.m.name.clone(), sub: s.title.clone(), ..self.setting(s) });
            }
            now.extend(lines().map(|l| self.line(l)));
            if now.is_empty() && on {
                now.extend(listed.commands.iter().map(|c| self.offer(&self.m.name, Leads::Do { ask: Ask::new(self.id, &self.m.name, &Action::new(&c.name)), window: false })));
                now.extend(listed.shortcuts.first().filter(|_| now.is_empty()).map(|s| self.shortcut(s)));
            }
            if now.is_empty() {
                now.push(self.offer(&self.m.name, Leads::Setting(self.m.main().map(|(s, _)| s.key.clone()))));
            }
            out.extend(now.into_iter().map(|o| (fit, o)));
        }
        for l in lines() {
            out.extend(q.fit(&l.title, &[], "", self.name).map(|f| (f + 3, self.line(l))));
        }
        if on {
            for s in &listed.shortcuts {
                let about = listed.about.get(&s.command).map_or("", |a| a.as_str());
                let Some(f) = q.fit(&s.title, &s.words, about, self.name) else { continue };
                // Before it is set up, none of its commands leads anywhere else.
                out.push((f + 2, setup.map_or_else(|| self.shortcut(s), |l| self.line(l))));
            }
            for c in &listed.commands {
                let f = q.fit("", &c.words, &c.about, self.name);
                out.extend(f.map(|f| (f + 1, self.offer(&self.m.name, Leads::Do { ask: Ask::new(self.id, &self.m.name, &Action::new(&c.name)), window: false }))));
            }
        }
        for (s, ..) in self.m.settings() {
            out.extend(q.fit(&s.title, &s.words, s.about.as_deref().unwrap_or(""), self.name).map(|f| {
                // Before the switch is on, the others change nothing.
                let o = self.setting(s);
                (f + 2 * u32::from(o.on.is_some()), o)
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::{installed, read, Listed, News};
    use mantel_protocol::{json, Manifest, Value};

    /// Modules as they are here, without settings that somebody has changed.
    fn all(manifests: &[(&str, Value)]) -> Modules {
        let mut m = Modules::default();
        let read_one = |text: &str| Manifest::read(text).unwrap().0;
        let list: Vec<(Manifest, Value)> = manifests.iter().map(|(t, items)| (read_one(t), items.clone())).collect();
        let on = list.iter().map(|(x, _)| (x.id.clone(), x.name.clone())).collect();
        m.hear(News::On(on));
        let state: serde_json::Map<String, Value> = list.iter().map(|(x, _)| (x.id.clone(), json!({ "state": "on", "name": x.name, "version": x.version }))).collect();
        m.hear(News::Installed(installed(&state.into())));
        for (x, items) in list {
            m.hear(News::Listed(x.id.clone(), Listed::of(&x)));
            m.hear(News::Settings(x.id.clone(), x.settings));
            m.hear(News::Values(x.id.clone(), json!({})));
            m.hear(News::Items(x.id, read(&items)));
        }
        m
    }
    fn line(title: &str, command: &str, setup: bool) -> Value {
        json!({ "it": { "item": "menu_line", "title": title, "action": { "command": command }, "setup": setup } })
    }
    const MINI: &str = include_str!("../../miniplayer/module.json");
    const MENU: &str = include_str!("../../menu/module.json");
    const POINTERS: &str = include_str!("../../pointers/module.json");
    const TILING: &str = include_str!("../../tiling/module.json");
    const RECORDING: &str = include_str!("../../recording/module.json");
    const LIBRARY: &str = include_str!("../../library/module.json");
    const CAPTURE: &str = include_str!("../../capture/module.json");
    const DISCORD: &str = include_str!("../../discord/module.json");
    const PHONE: &str = include_str!("../../phone/module.json");

    /// Many at once, as on a PC.
    fn many() -> Modules {
        let none = || json!({});
        all(&[
            (MINI, line("Set up the mini player", "open", true)),
            (DISCORD, line("Set up Discord", "set_up", true)),
            (POINTERS, line("Mouse pointers", "open", false)),
            (TILING, none()),
            (RECORDING, none()),
            (MENU, none()),
            (LIBRARY, none()),
            (CAPTURE, none()),
            (PHONE, none()),
        ])
    }
    #[test]
    fn whole_phrases_lead_there_too() {
        let m = many();
        for (first, all) in [
            (
                "Set up the mini player",
                &["miniplayer", "mini player for youtube", "the youtube mini player", "floating video", "floating youtube", "pop out video", "picture in picture", "picture in"][..],
            ),
            ("Right-click menu", &["rightclick", "right-click", "new right click menu", "contextmenu", "context menu", "context"]),
            ("Start or stop recording", &["record", "how to record", "record the screen", "record my screen", "screen recorder"]),
            ("Library", &["pictures", "screen shots"]),
            ("New windows", &["new windows"]),
            ("Float or arrange the window", &["arrange again", "stop arranging", "floating window"]),
        ] {
            for q in all {
                let o = m.offers(q);
                let title = o.first().map(|o| if o.leads == Leads::Setting(Some("on".into())) { "Right-click menu" } else { o.title.as_str() });
                assert_eq!(title, Some(first), "{q}: {:?}", o.iter().map(|o| &o.title).collect::<Vec<_>>());
            }
        }
        for q in ["the", "how to", "new", "for this"] {
            assert!(m.offers(q).is_empty(), "{q}");
        }
        let titles = |q: &str| m.offers(q).into_iter().map(|o| o.title).collect::<Vec<_>>();
        assert!(!titles("pictures").contains(&"Set up the mini player".to_string()), "only one word of several");
        for q in ["mouse", "cursor", "pointers"] {
            let o = m.offers(q);
            assert!(o[0].leads == Leads::Setting(Some("on".into())) && titles(q)[1..].iter().all(|t| *t != titles(q)[0]), "{q}: {:?}", titles(q));
        }
    }
    #[test]
    fn what_is_only_called_so_as_well_is_told_apart() {
        let m = many();
        for (q, named) in [("youtube", false), ("android", false), ("context menu", true), ("mini", true), ("miniplayer", true), ("mini player for youtube", true), ("arrange", true)] {
            assert_eq!(m.offers(q)[0].named, named, "{q}");
        }
    }

    #[test]
    fn the_mini_player_is_found_by_what_people_call_it() {
        let command = |m: &Modules, q: &str| match m.offers(q).first().map(|o| o.leads.clone()) {
            Some(Leads::Do { ask, .. }) => ask.command,
            other => panic!("{q}: {other:?}"),
        };
        let new = all(&[(MINI, line("Set up the mini player", "open", true))]);
        let plays = all(&[(MINI, line("Mini player", "toggle", false))]);
        let quiet = all(&[(MINI, json!({}))]);
        for q in ["mini", "youtube", "video", "pip", "YouTube mini player", "picture in picture"] {
            assert_eq!([command(&new, q), command(&plays, q), command(&quiet, q)], ["open", "toggle", "toggle"], "{q}");
            assert_eq!(new.offers(q).len(), 1, "one thing, once: {q}");
        }
    }
    #[test]
    fn plain_words_lead_to_settings_and_commands() {
        let m = all(&[(TILING, json!({})), (RECORDING, json!({})), (MENU, json!({})), (POINTERS, line("Mouse pointers", "open", false))]);
        let titles = |q: &str| m.offers(q).into_iter().map(|o| o.title).collect::<Vec<_>>();
        assert_eq!(titles("arrange")[0], "Arrange the windows of this screen");
        assert_eq!(titles("float")[..2], ["Float or arrange the window", "Programs that always float"]);
        assert_eq!(titles("record")[0], "Start or stop recording");
        assert_eq!(titles("gap"), ["Gap between windows"]);
        assert_eq!(m.offers("gap")[0].leads, Leads::Setting(Some("gap".into())));
        for q in ["right click", "right-click", "context menu", "Right click menu"] {
            let o = m.offers(q);
            assert_eq!((o[0].title.as_str(), &o[0].leads), ("Right-click menu", &Leads::Setting(Some("on".into()))), "{q}");
            assert_eq!(o[0].on.as_ref().map(|a| a.input["key"].clone()), Some(json!("on")), "{q}");
        }
        for q in ["pointer", "pointers", "cursor"] {
            assert!(m.offers(q).iter().any(|o| o.leads == Leads::Setting(Some("on".into()))), "{q}");
        }
        assert_eq!(titles("window").len(), MOST);
        assert!(m.offers("no").is_empty() && m.offers("harbour").is_empty() && m.offers("  ").is_empty());
    }
    #[test]
    fn a_module_that_is_off_is_found_with_its_switch() {
        let mut m = all(&[(TILING, json!({}))]);
        let off = json!({ "tiling": { "state": "off", "name": "Window arranging", "version": "0.1.0" } });
        m.hear(News::On(Default::default()));
        m.hear(News::Installed(installed(&off)));
        let o = m.offers("arrange");
        assert_eq!((o.len(), o[0].title.as_str(), &o[0].leads), (1, "Window arranging", &Leads::Setting(None)));
        assert_eq!(o[0].on.as_ref().unwrap().command, mantel_protocol::names::MODULE_ON);
    }
    #[test]
    fn a_main_switch_is_known_once_its_value_is() {
        let mut m = all(&[(MENU, json!({}))]);
        assert_eq!(m.idle().map(|i| i.0).collect::<Vec<_>>(), ["menu"]);
        m.hear(News::Values("menu".into(), json!({ "on": true })));
        assert_eq!(m.idle().count(), 0);
        m.hear(News::Values("menu".into(), Value::Null));
        assert_eq!(m.idle().count(), 0, "nothing is said about what is not known");
    }
    #[test]
    fn words_of_a_command_are_enough() {
        let files = json!({ "id": "files", "name": "Files", "version": "1.0.0", "protocol": { "major": 1, "minor": 1 }, "program": "f.exe", "data_version": 1,
            "commands": [{ "name": "open", "about": "Opens a window.", "words": ["file explorer", "folder"] }] });
        let m = all(&[(&files.to_string(), json!({}))]);
        for q in ["explorer", "file explorer", "files", "folder", "folders"] {
            assert_eq!(m.offers(q).iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["Files"], "{q}");
        }
    }
    #[test]
    fn a_module_with_a_window_is_an_app_and_no_offer() {
        let files = json!({ "id": "files", "name": "Files", "version": "1.0.0", "protocol": { "major": 1, "minor": 1 }, "program": "f.exe", "data_version": 1,
            "commands": [{ "name": "open", "about": "Opens a window." }], "window": { "command": "open", "words": ["explorer", "folder"] } });
        let mut m = all(&[(&files.to_string(), json!({}))]);
        assert!(["files", "explorer", "folder"].iter().all(|q| m.offers(q).is_empty()));
        assert_eq!(m.opens("files").unwrap().command, "open");
        m.hear(News::Installed(installed(&json!({ "files": { "state": "off", "name": "Files", "version": "1.0.0" } }))));
        for q in ["files", "explorer", "folder"] {
            assert_eq!(m.offers(q)[0].on.as_ref().unwrap().command, mantel_protocol::names::MODULE_ON, "{q}");
        }
        assert_eq!(m.opens("files"), None);
    }
}
