//! Topics. A topic is an object that changes: whoever subscribes gets all of it once, and then only what
//! is different, with a number on it. It says how things are, not what happened, so nothing is lost by
//! somebody who was slow or came late.

use crate::connection::Connection;
use crate::line::MAX_LINE;
use crate::lock;
use crate::message::Message;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What has to be merged into `old` to get `new` (RFC 7396). Nothing if they are the same.
/// A null means "gone" there, so in an object a null and a missing field are the same thing.
pub fn diff(old: &Value, new: &Value) -> Option<Value> {
    let (Value::Object(a), Value::Object(b)) = (old, new) else { return (old != new).then(|| new.clone()) };
    let mut patch = Map::new();
    for key in a.keys().filter(|k| !b.contains_key(*k)) {
        patch.insert(key.clone(), Value::Null);
    }
    for (key, v) in b {
        match a.get(key) {
            None => {
                patch.insert(key.clone(), v.clone());
            }
            Some(before) => {
                if let Some(p) = diff(before, v) {
                    patch.insert(key.clone(), p);
                }
            }
        }
    }
    (!patch.is_empty()).then_some(Value::Object(patch))
}

/// Merges a patch.
pub fn apply(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(map) = target else { return };
    for (key, v) in patch {
        if v.is_null() {
            // Keeps the order of the others.
            map.shift_remove(key);
        } else {
            apply(map.entry(key.clone()).or_insert(Value::Null), v);
        }
    }
}

/// Takes out what cannot be told from a missing field.
fn without_nulls(v: &mut Value) {
    if let Value::Object(map) = v {
        map.retain(|_, v| !v.is_null());
        map.values_mut().for_each(without_nulls);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubError {
    NoObject,
    /// It would not fit on a line. What was there before stays.
    TooLarge,
}

impl std::fmt::Display for HubError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoObject => "a topic has to be an object",
            Self::TooLarge => "a topic has to fit on a line; larger data goes as the path of a file",
        })
    }
}

impl std::error::Error for HubError {}

/// Whether [`Hub::set`] would take it, for whoever has to know before. There is room for the words around it.
pub fn fits(data: &Value) -> bool {
    serde_json::to_vec(data).is_ok_and(|v| v.len() <= MAX_LINE - 4096)
}

/// The topics somebody offers, and who listens. Never waits for a listener: one that is behind loses the
/// changes it has not got yet, and gets a snapshot when it is ready again.
#[derive(Clone, Default)]
pub struct Hub(Arc<Mutex<HashMap<String, Topic>>>);

struct Topic {
    revision: u64,
    data: Arc<Value>,
    listeners: Vec<Connection>,
}

// Locks are always taken in this order: hub, then the queue of a connection.
impl Hub {
    pub fn new() -> Self {
        Self::default()
    }

    /// How the topic is now. Makes it if there is none. The same again sends nothing. Returns the revision.
    pub fn set(&self, topic: &str, mut data: Value) -> Result<u64, HubError> {
        if !data.is_object() {
            return Err(HubError::NoObject);
        }
        without_nulls(&mut data);
        if !fits(&data) {
            return Err(HubError::TooLarge);
        }
        let mut topics = lock(&self.0);
        let Some(t) = topics.get_mut(topic) else {
            topics.insert(topic.into(), Topic { revision: 1, data: Arc::new(data), listeners: Vec::new() });
            return Ok(1);
        };
        let Some(patch) = diff(&t.data, &data) else { return Ok(t.revision) };
        t.revision += 1;
        t.data = Arc::new(data);
        if !t.listeners.is_empty() {
            // One that does not fit because so much went away becomes a snapshot.
            let line = Message::Change { topic: topic.into(), revision: t.revision, data: patch }.encode().map(Arc::from);
            t.listeners.retain(|c| c.push_change(topic, line.clone(), self));
        }
        Ok(t.revision)
    }

    pub fn get(&self, topic: &str) -> Option<(u64, Arc<Value>)> {
        lock(&self.0).get(topic).map(|t| (t.revision, t.data.clone()))
    }

    /// Answers a `subscribe`, also a second one. Returns how many listen now, or nothing if there is no such topic; then the caller says `closed`.
    pub fn subscribe(&self, topic: &str, conn: &Connection) -> Option<usize> {
        let mut topics = lock(&self.0);
        let t = topics.get_mut(topic)?;
        t.listeners.retain(|c| c.id() != conn.id());
        if conn.push_snapshot(topic, self) {
            t.listeners.push(conn.clone());
        }
        Some(t.listeners.len())
    }

    /// Returns how many still listen. With nobody left, there is no need to go on measuring.
    pub fn unsubscribe(&self, topic: &str, conn: &Connection) -> usize {
        let mut topics = lock(&self.0);
        let Some(t) = topics.get_mut(topic) else { return 0 };
        t.listeners.retain(|c| c.id() != conn.id());
        conn.forget_topic(topic);
        t.listeners.len()
    }

    /// For [`crate::Handler::ended`]. Returns the topics that nobody listens to any more.
    pub fn leave(&self, conn: &Connection) -> Vec<String> {
        let mut left = Vec::new();
        for (name, t) in lock(&self.0).iter_mut() {
            let before = t.listeners.len();
            t.listeners.retain(|c| c.id() != conn.id());
            if before > 0 && t.listeners.is_empty() {
                left.push(name.clone());
            }
        }
        left
    }

    pub fn listeners(&self, topic: &str) -> usize {
        lock(&self.0).get(topic).map_or(0, |t| t.listeners.len())
    }

    /// Takes the topic away and tells everybody why.
    pub fn remove(&self, topic: &str, code: &str, message: &str) {
        let Some(t) = lock(&self.0).remove(topic) else { return };
        for c in t.listeners {
            c.forget_topic(topic);
            c.closed_topic(topic, code, message);
        }
    }

    /// For the thread that writes, when the turn of a snapshot comes. What is set from here on is sent as changes again.
    pub(crate) fn snapshot_for(&self, topic: &str, conn: &Connection) -> Option<(u64, Arc<Value>)> {
        let topics = lock(&self.0);
        let t = topics.get(topic).filter(|t| t.listeners.iter().any(|c| c.id() == conn.id()));
        conn.snapshot_taken(topic);
        t.map(|t| (t.revision, t.data.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patches_lead_from_one_to_the_other() {
        let states = [
            json!({}),
            json!({ "a": 1, "b": { "c": [1, 2], "d": "x" } }),
            json!({ "a": 1, "b": { "c": [1, 3] } }),
            json!({ "b": 7, "e": { "f": { "g": true } } }),
            json!({ "b": { "since": 1 }, "e": { "f": {} } }),
            json!({ "b": { "until": 2 }, "e": [] }),
        ];
        for a in &states {
            for b in &states {
                let mut got = a.clone();
                match diff(a, b) {
                    Some(p) => apply(&mut got, &p),
                    None => assert_eq!(a, b),
                }
                assert_eq!(&got, b, "from {a}");
            }
        }
        assert_eq!(diff(&states[1], &states[2]), Some(json!({ "b": { "d": null, "c": [1, 3] } })));
    }

    #[test]
    fn hub_numbers_what_changes_and_nothing_else() {
        let hub = Hub::new();
        assert_eq!(hub.set("t/x", json!({ "a": 1 })), Ok(1));
        assert_eq!(hub.set("t/x", json!({ "a": 1, "b": null })), Ok(1));
        assert_eq!(hub.set("t/x", json!({ "a": 2 })), Ok(2));
        assert_eq!(hub.set("t/x", json!([])), Err(HubError::NoObject));
        assert_eq!(hub.set("t/x", json!({ "a": "x".repeat(MAX_LINE) })), Err(HubError::TooLarge));
        assert_eq!(hub.get("t/x"), Some((2, Arc::new(json!({ "a": 2 })))));
    }
}
