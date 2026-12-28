//! What can be pressed on the PC, as the modules show it in the bar. Nobody is asked for it: what is here comes with their topics, and
//! only while the phone looks. Without a line and a clock, so it can be tried with what the modules say.

use crate::talk::{Pc, Why, Workspace};
use mantel_protocol::files::{self, Files};
use mantel_protocol::names::{self, ModuleState, Modules};
use mantel_protocol::{json, Value};
use std::collections::HashSet;

pub const CAPTURE: &str = "capture";
pub const RECORDING: &str = "recording";
const WORKSPACES: &str = "workspaces";
/// The modules that have pictures and recordings.
pub const MAKERS: [&str; 2] = [CAPTURE, RECORDING];
/// What to listen to while the phone looks.
pub const TOPICS: [&str; 5] = [names::MODULES, "recording/items", "workspaces/items", "capture/files", "recording/files"];
/// More than anybody has.
const MOST: usize = 50;

/// What is known of the files of a module.
#[derive(Clone, Debug, Default, PartialEq)]
enum Seen {
    #[default]
    Never,
    /// It was there and has been switched off.
    Gone,
    /// The numbers of the newest, and how many there are.
    Is(Vec<u64>, u64),
}

#[derive(Default)]
pub struct House {
    on: Option<HashSet<String>>,
    /// Since when, if something is being recorded. 0 while it stands still.
    recording: Option<u64>,
    clip: bool,
    workspaces: Vec<Workspace>,
    files: [Seen; MAKERS.len()],
}

impl House {
    /// True: there is another picture or recording, or one less.
    pub fn hear(&mut self, topic: &str, data: &Value) -> bool {
        let parts = |of: &Value| of["parts"].as_array().cloned().unwrap_or_default();
        match topic {
            names::MODULES => {
                let all: Modules = serde_json::from_value(data.clone()).unwrap_or_default();
                self.on = Some(all.into_iter().filter(|(_, s)| s.state == ModuleState::On).map(|(m, _)| m).collect());
            }
            "recording/items" => {
                let pill = &data["recording"];
                self.recording = pill.is_object().then(|| parts(pill).iter().find_map(|p| p["since"].as_u64()).unwrap_or(0));
                // The bar has this button exactly while there is something to save.
                self.clip = parts(&data["island"]).iter().any(|p| p["action"]["command"] == "replay.save");
            }
            "workspaces/items" => {
                let one = |p: &Value| {
                    let id = p["action"]["input"]["id"].as_u64().filter(|_| p["action"]["command"] == "open")?;
                    Some(Workspace { id: id.to_string(), name: p["title"].as_str()?.chars().take(80).collect() })
                };
                self.workspaces = parts(&data["panel"]).iter().filter_map(one).take(MOST).collect();
            }
            _ => {
                let Some(i) = names::split_topic(topic).filter(|(_, e)| *e == files::FILES).and_then(|(m, _)| MAKERS.iter().position(|k| *k == m)) else { return false };
                let now = Files::read(data);
                let now = match (now.count, &self.files[i]) {
                    (Some(n), _) => Seen::Is(now.files.iter().map(|f| f.id).collect(), n),
                    // Core has an empty topic until the module has said something.
                    (None, Seen::Never) => Seen::Never,
                    (None, _) => Seen::Gone,
                };
                let was = std::mem::replace(&mut self.files[i], now);
                return was != Seen::Never && was != self.files[i];
            }
        }
        false
    }

    /// None: nobody has said yet which modules there are.
    pub fn state(&self, sleeps: bool) -> Option<Pc> {
        let on = |m: &str| self.on.as_ref().is_some_and(|all| all.contains(m));
        self.on.as_ref()?;
        let recording = self.recording.filter(|_| on(RECORDING));
        let clip = self.clip && on(RECORDING);
        // `clip` stays while there is nothing to save, so that the phone can say that and not that it is switched off.
        let can = [("clip", on(RECORDING)), ("record", on(RECORDING) && recording.is_none()), ("stop_record", recording.is_some()), ("lock", true), ("sleep", sleeps)];
        Some(Pc {
            clip,
            recording: recording.is_some(),
            since: recording.unwrap_or(0),
            workspaces: if on(WORKSPACES) { self.workspaces.clone() } else { Vec::new() },
            can: can.iter().filter(|c| c.1).map(|c| c.0.into()).collect(),
        })
    }
}

/// What a press on the phone does here. There is nothing else that it can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// A command of a module.
    Call(&'static str, &'static str, Value),
    Lock,
    Sleep,
}
pub fn order(what: &str, id: Option<&str>) -> Result<Order, Why> {
    Ok(match what {
        "clip" => Order::Call(RECORDING, "replay.save", json!({})),
        // An area or a window would have to be chosen on the PC.
        "record" => Order::Call(RECORDING, "start", json!({ "source": "screen" })),
        "stop_record" => Order::Call(RECORDING, "stop", json!({})),
        "workspace" => Order::Call(WORKSPACES, "open", json!({ "id": id.and_then(|i| i.parse::<u64>().ok()).ok_or(Why::Gone)? })),
        "lock" => Order::Lock,
        "sleep" => Order::Sleep,
        _ => return Err(Why::Failed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::Manifest;

    const T: u64 = 1_790_000_000_000;

    fn on(all: &[&str]) -> Value {
        all.iter().map(|m| (m.to_string(), json!({ "state": "on", "name": m, "version": "1" }))).collect::<serde_json::Map<_, _>>().into()
    }
    fn can(h: &House) -> String {
        h.state(false).unwrap().can.join(" ")
    }

    #[test]
    fn the_buttons_follow_what_the_modules_show() {
        let mut h = House::default();
        let replay = json!({ "part": "button", "label": "Save replay", "action": { "command": "replay.save" } });
        h.hear("recording/items", &json!({ "island": { "item": "island", "parts": [{ "part": "icon", "glyph": "record" }, replay] } }));
        assert_eq!(h.state(true), None, "nobody has said what there is");
        h.hear(names::MODULES, &on(&["recording", "workspaces"]));
        assert_eq!((can(&h).as_str(), h.state(true).unwrap().can.last().unwrap().as_str()), ("clip record lock", "sleep"));

        let pill = |time: Value| json!({ "island": { "parts": [] }, "recording": { "item": "activity", "parts": [{ "part": "dot" }, time] } });
        h.hear("recording/items", &pill(json!({ "part": "time", "since": 1_790_000_000_000u64 })));
        let s = h.state(false).unwrap();
        assert_eq!((s.clip, s.recording, s.since, can(&h).as_str()), (false, true, 1_790_000_000_000, "clip stop_record lock"));
        h.hear("recording/items", &pill(json!({ "part": "text", "text": "1:05" })));
        assert_eq!(h.state(false).map(|s| (s.recording, s.since)), Some((true, 0)), "it is paused");

        let row = |title: &str, action: Value| json!({ "part": "row", "id": "x", "title": title, "action": action });
        let open = json!({ "command": "open", "input": { "id": 7 } });
        h.hear("workspaces/items", &json!({ "panel": { "parts": [row("Work", open), row("Yesterday", json!({ "command": "before.open" })), { "part": "button" }] } }));
        assert_eq!(h.state(false).unwrap().workspaces, [Workspace { id: "7".into(), name: "Work".into() }]);

        // Switched off: Core empties the topic, but perhaps later.
        h.hear(names::MODULES, &on(&["capture"]));
        let s = h.state(false).unwrap();
        assert_eq!((s.recording, s.workspaces.len(), can(&h).as_str()), (false, 0, "lock"));
    }

    /// What the modules really show. Their own tests see to it that the file is right.
    #[test]
    fn the_buttons_are_found_in_what_the_modules_show() {
        let shown: Value = serde_json::from_str(include_str!("../samples/shown.json")).unwrap();
        let mut h = House::default();
        h.hear(names::MODULES, &on(&["recording", "workspaces"]));
        let mut state = |name: &str| {
            h.hear("recording/items", &shown["recording"][name]);
            h.state(false).map(|s| (s.clip, s.recording, s.since)).unwrap()
        };
        assert_eq!(state("idle"), (false, false, 0));
        assert_eq!(state("replay"), (true, false, 0));
        assert_eq!(state("runs"), (false, true, T));
        assert_eq!(state("paused"), (true, true, 0));
        h.hear("workspaces/items", &shown["workspaces"]);
        let all: Vec<_> = h.state(false).unwrap().workspaces.into_iter().map(|w| (w.id, w.name)).collect();
        assert_eq!(all, [("1".to_string(), "Work".to_string()), ("2".into(), "Code".into())]);
    }

    /// The modules have these topics, and the commands take what a press sends.
    #[test]
    fn the_modules_know_what_is_asked_of_them() {
        let read = |text: &str| Manifest::read(text).unwrap().0;
        let all = [read(include_str!("../../capture/module.json")), read(include_str!("../../recording/module.json")), read(include_str!("../../workspaces/module.json"))];
        let of = |m: &str| all.iter().find(|a| a.id == m).unwrap();
        for (module, event) in TOPICS[1..].iter().map(|t| names::split_topic(t).unwrap()) {
            assert!(of(module).events.iter().any(|e| e.name == event), "{module}/{event}");
        }
        for what in ["clip", "record", "stop_record", "workspace"] {
            let Ok(Order::Call(module, command, input)) = order(what, Some("7")) else { panic!("{what}") };
            assert_eq!(of(module).command(command).unwrap().check_input(&input), Ok(()), "{what}");
        }
        for (module, command, input) in MAKERS.iter().flat_map(|m| [(m, files::LIST, json!({ "limit": 60, "before": 7 })), (m, files::DELETE, json!({ "id": 7 }))]) {
            assert_eq!(of(module).command(command).unwrap().check_input(&input), Ok(()), "{module} {command}");
        }
    }

    #[test]
    fn another_file_is_noticed_and_the_first_look_is_not() {
        let mut h = House::default();
        let file = |id: u64| json!({ "id": id, "kind": "picture", "path": "C:\\a.png", "name": "a", "time": 1, "width": 1, "height": 1, "bytes": 1 });
        let mut hear = |v: Value| h.hear("capture/files", &v);
        assert!(!hear(json!({})) && !hear(json!({ "files": [file(1)], "count": 1 })));
        assert!(!hear(json!({ "files": [file(1)], "count": 1 })));
        assert!(hear(json!({ "files": [file(2), file(1)], "count": 2 })));
        assert!(hear(json!({ "files": [file(2)], "count": 1 })));
        assert!(hear(json!({})) && hear(json!({ "files": [file(2)], "count": 1 })), "switched off and on");
        assert!(!h.hear("other/files", &json!({ "files": [], "count": 0 })));
    }

    #[test]
    fn nothing_but_these_can_be_done() {
        assert_eq!(order("record", None), Ok(Order::Call("recording", "start", json!({ "source": "screen" }))));
        assert_eq!(order("workspace", Some("7")), Ok(Order::Call("workspaces", "open", json!({ "id": 7 }))));
        assert_eq!((order("workspace", Some("w")), order("workspace", None), order("run", Some("x"))), (Err(Why::Gone), Err(Why::Gone), Err(Why::Failed)));
    }
}
