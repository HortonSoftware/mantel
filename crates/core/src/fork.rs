//! What the updater of this fork (`fork/update.py`) says: the newest build it has ready, and what is in its way.
use crate::release::{Note, Release, Version, LARGEST};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub release: Option<Release>,
    /// Why the fork cannot go on, and whether that is news.
    pub trouble: Option<(String, bool)>,
    /// GitHub has not answered.
    pub offline: bool,
}

pub fn read(json: &str) -> Option<Status> {
    let v: Value = serde_json::from_str(json).ok()?;
    let trouble = v.get("trouble").and_then(Value::as_str).filter(|t| !t.is_empty()).map(|t| (t.to_string(), v.get("fresh").and_then(Value::as_bool).unwrap_or(false)));
    let offline = v.get("offline").and_then(Value::as_bool).unwrap_or(false);
    Some(Status { release: v.get("ready").and_then(build), trouble, offline })
}

fn build(v: &Value) -> Option<Release> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let notes = v.get("notes").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    let r = Release {
        version: Version::parse(&text("version"))?,
        notes: notes.map(|n| n.strip_prefix("# ").map_or_else(|| Note::Item(n.into()), |h| Note::Head(h.into()))).collect(),
        url: String::new(),
        api: String::new(),
        size: v.get("size")?.as_u64()?,
        sum: text("sha256"),
        page: text("page"),
    };
    (r.sum.len() == 64 && (1..=LARGEST).contains(&r.size)).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_build_that_is_ready() {
        let sum = "ab".repeat(32);
        let s = read(&format!(r##"{{"ready": {{"version": "0.6.190", "sha256": "{sum}", "size": 5, "page": "p", "notes": ["# From Smooth", "One"]}}, "trouble": null}}"##)).unwrap();
        let r = s.release.unwrap();
        assert_eq!((r.version, r.sum, r.size, s.trouble), (Version(0, 6, 190), sum, 5, None));
        assert_eq!(r.notes, [Note::Head("From Smooth".into()), Note::Item("One".into())]);
    }
    #[test]
    fn a_fork_that_is_stuck() {
        let s = read(r#"{"ready": null, "trouble": "Conflict", "fresh": true, "offline": true}"#).unwrap();
        assert_eq!(s, Status { release: None, trouble: Some(("Conflict".into(), true)), offline: true });
        assert_eq!(read(r#"{"ready": {"version": "0.6.190", "sha256": "12", "size": 5}}"#), Some(Status::default()));
        assert_eq!(read("no"), None);
    }
}
