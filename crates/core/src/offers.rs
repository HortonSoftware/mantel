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
}

/// In small letters without accents.
fn split(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| w.chars().map(fold).collect()).collect()
}
/// "pointers" also finds a pointer.
fn begins(word: &str, typed: &str) -> bool {
    word.starts_with(typed) || typed.len() > 4 && typed.strip_suffix('s') == Some(word)
}

/// What somebody has typed.
struct Words(Vec<String>);
impl Words {
    fn of(query: &str) -> Option<Words> {
        // "a", "in" and "to" say nothing, and somebody may be in the middle of a word.
        let all: Vec<String> = split(query).into_iter().filter(|w| w.chars().count() >= SHORT).collect();
        (!all.is_empty()).then_some(Words(all))
    }
    fn all_in(&self, there: &[String]) -> bool {
        self.0.iter().all(|t| there.iter().any(|w| begins(w, t)))
    }
    fn some_in(&self, there: &[String]) -> bool {
        self.0.iter().any(|t| there.iter().any(|w| begins(w, t)))
    }
    /// How well something fits that has a title, other words, and a sentence about it, in this module. More is better.
    fn fit(&self, title: &str, words: &[String], about: &str, module: &[String]) -> Option<u32> {
        let title = split(title);
        let whole = u32::from(self.0.iter().any(|t| title.contains(t)));
        if self.all_in(&title) {
            return Some(40 + whole);
        }
        let mut own = title;
        own.extend(words.iter().flat_map(|w| split(w)));
        let wide = [&own[..], module].concat();
        if self.some_in(&own) && self.all_in(&wide) {
            return Some(30 + whole);
        }
        // A sentence has so many words that a beginning says little.
        own.extend(split(about).into_iter().filter(|w| w.len() > SHORT));
        (self.0.iter().all(|t| t.chars().count() > SHORT) && self.all_in(&own)).then_some(20)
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
            let mut name = split(&m.name);
            name.extend(m.listed.words.iter().flat_map(|w| split(w)));
            let mine = Module { all: self, id, m, name: &name };
            if m.wanted() {
                mine.parts(&q, &mut all);
            } else if q.all_in(&name) || mine.has(&q) {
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
    name: &'a [String],
}
impl Module<'_> {
    fn offer(&self, title: &str, leads: Leads) -> Offer {
        let sub = if title == self.m.name { String::new() } else { self.m.name.clone() };
        Offer { module: self.id.into(), title: title.into(), sub, icon: None, leads, on: None }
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
        let lines = || self.all.lines().filter(|(at, _)| at.module == self.id).map(|(_, l)| l);
        if q.all_in(self.name) {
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
            out.extend(now.into_iter().map(|o| (35, o)));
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
        assert_eq!(titles("float")[..2], ["Let the window float", "Programs that always float"]);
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
}
