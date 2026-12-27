//! What is known about a call, as Discord tells it. Nothing of it is kept.

use mantel_protocol::Value;

/// Somebody stays "talking" for so long after the last word, or names would flicker between two sentences.
pub const LINGER_MS: u64 = 1200;

/// A channel or a conversation in which the person is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub channel: String,
    pub name: String,
    /// With one person or a few, not in a server.
    pub direct: bool,
    /// When the person came in, if that was seen.
    pub since: Option<u64>,
    /// In the order in which Discord names them.
    pub people: Vec<Person>,
    /// Who talks. With a time: has stopped, and counts until then.
    pub talking: Vec<(String, Option<u64>)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    /// How loud the person at this computer hears them, in percent.
    pub volume: i64,
    /// Not heard here at all.
    pub silenced: bool,
    /// Their microphone is off, by themselves or by the server.
    pub muted: bool,
    pub deaf: bool,
    /// The server does not let them talk.
    pub by_server: bool,
    /// The server does not let them hear.
    pub deaf_by_server: bool,
}

impl Person {
    pub fn read(v: &Value) -> Option<Person> {
        let user = &v["user"];
        let word = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(|t| t.chars().take(100).collect::<String>());
        let s = &v["voice_state"];
        let is = |k: &str| s[k] == true;
        let by_server = is("mute") || is("suppress");
        Some(Person {
            id: word(&user["id"])?,
            name: word(&v["nick"]).or_else(|| word(&user["global_name"])).or_else(|| word(&user["username"])).unwrap_or_else(|| "Somebody".into()),
            volume: v["volume"].as_f64().unwrap_or(100.0).round().clamp(0.0, 200.0) as i64,
            silenced: v["mute"] == true,
            muted: is("self_mute") || by_server,
            deaf: is("self_deaf") || is("deaf"),
            by_server,
            deaf_by_server: is("deaf"),
        })
    }
}

impl Call {
    /// From the answer that describes a channel. None: the person is in no call.
    pub fn read(v: &Value) -> Option<Call> {
        let people = v["voice_states"].as_array().into_iter().flatten().filter_map(Person::read).collect();
        Some(Call {
            channel: v["id"].as_str()?.into(),
            name: v["name"].as_str().unwrap_or("").trim().chars().take(100).collect(),
            direct: matches!(v["type"].as_u64(), Some(1 | 3)),
            people,
            ..Call::default()
        })
    }

    /// A conversation often has no name of its own.
    pub fn title(&self, me: &str) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let others: Vec<_> = self.people.iter().filter(|p| p.id != me).map(|p| p.name.as_str()).collect();
        if others.is_empty() {
            "Call".into()
        } else {
            few(&others, 3)
        }
    }

    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }
    /// Somebody came, or is different.
    pub fn put(&mut self, p: Person) {
        match self.people.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p,
            None => self.people.push(p),
        }
    }
    pub fn gone(&mut self, id: &str) {
        self.people.retain(|p| p.id != id);
        self.talking.retain(|t| t.0 != id);
    }

    pub fn talks(&mut self, id: &str, on: bool, now: u64) {
        let until = (!on).then_some(now + LINGER_MS);
        match self.talking.iter_mut().find(|t| t.0 == id) {
            Some(t) => t.1 = until,
            None if on => self.talking.push((id.into(), None)),
            None => {}
        }
    }
    /// Takes out who has been quiet for long enough. Says whether somebody was, and when the next one will be.
    pub fn settle(&mut self, now: u64) -> (bool, Option<u64>) {
        let before = self.talking.len();
        self.talking.retain(|t| t.1.is_none_or(|until| until > now));
        (self.talking.len() != before, self.talking.iter().filter_map(|t| t.1).min())
    }
    pub fn is_talking(&self, id: &str) -> bool {
        self.talking.iter().any(|t| t.0 == id)
    }
    /// The names of those who talk, who began first in front.
    pub fn talkers(&self) -> Vec<&str> {
        self.talking.iter().filter_map(|t| self.person(&t.0)).map(|p| p.name.as_str()).collect()
    }
}

/// "Robin, Sam", or "Robin, Sam +2".
pub fn few(names: &[&str], most: usize) -> String {
    let shown = names[..names.len().min(most)].join(", ");
    if names.len() > most {
        format!("{shown} +{}", names.len() - most)
    } else {
        shown
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub chosen: String,
    /// Id and name.
    pub all: Vec<(String, String)>,
}

/// The settings of the person themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    pub mute: bool,
    pub deaf: bool,
    pub input: Devices,
    pub output: Devices,
}

impl Voice {
    /// Takes over what is in it: the example of the event in the documentation leaves some out.
    pub fn hear(&mut self, v: &Value) {
        for (key, to) in [("mute", &mut self.mute), ("deaf", &mut self.deaf)] {
            if let Some(is) = v[key].as_bool() {
                *to = is;
            }
        }
        for (key, to) in [("input", &mut self.input), ("output", &mut self.output)] {
            if let Some(id) = v[key]["device_id"].as_str() {
                to.chosen = id.into();
            }
            if let Some(all) = v[key]["available_devices"].as_array() {
                to.all = all.iter().filter_map(|d| Some((d["id"].as_str()?.to_string(), d["name"].as_str()?.to_string()))).filter(|d| !d.1.trim().is_empty()).take(30).collect();
            }
        }
    }
    /// Whoever hears nothing cannot be heard either.
    pub fn is_muted(&self) -> bool {
        self.mute || self.deaf
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mantel_protocol::json;

    #[test]
    fn people_are_read_as_discord_sends_them() {
        let v = json!({
            "voice_state": { "mute": false, "deaf": false, "self_mute": true, "self_deaf": false, "suppress": false },
            "user": { "id": "2", "username": "robin_1", "global_name": "Robin" }, "nick": " ", "volume": 110, "mute": false
        });
        let p = Person::read(&v).unwrap();
        assert_eq!((p.name.as_str(), p.volume, p.muted, p.by_server), ("Robin", 110, true, false));
        assert!(Person::read(&json!({ "nick": "nobody" })).is_none());
        let c = Call::read(&json!({ "id": "9", "type": 1, "name": "", "voice_states": [v] })).unwrap();
        assert_eq!((c.title("1"), c.title("2")), ("Robin".into(), "Call".into()));
        assert!(Call::read(&Value::Null).is_none());
        assert_eq!(few(&["A", "B", "C", "D"], 2), "A, B +2");
    }

    #[test]
    fn who_talks_stays_for_a_moment() {
        let mut c = Call::default();
        for id in ["1", "2"] {
            c.put(Person { id: id.into(), name: format!("P{id}"), ..Person::default() });
        }
        c.talks("2", true, 0);
        c.talks("1", true, 0);
        c.talks("2", false, 100);
        assert_eq!(c.settle(200), (false, Some(100 + LINGER_MS)));
        assert_eq!(c.talkers(), ["P2", "P1"]);
        // Goes on before the moment is over.
        c.talks("2", true, 300);
        assert_eq!(c.settle(10_000), (false, None));
        c.talks("2", false, 10_000);
        assert_eq!(c.settle(10_000 + LINGER_MS), (true, None));
        assert_eq!(c.talkers(), ["P1"]);
        c.gone("1");
        assert!(c.talkers().is_empty());
    }

    #[test]
    fn a_part_of_the_settings_changes_only_that() {
        let mut v = Voice::default();
        v.hear(&json!({ "mute": true, "input": { "device_id": "a", "available_devices": [{ "id": "a", "name": "Desk" }] } }));
        v.hear(&json!({ "input": { "device_id": "b" } }));
        assert!(v.mute && v.input.chosen == "b" && v.input.all.len() == 1);
    }
}
