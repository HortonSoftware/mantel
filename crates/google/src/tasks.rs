//! The open tasks, as Google has them. After <https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/list>.

use crate::api::{plain, Api, Fail};
use crate::http::escape;
use crate::when::*;
use serde_json::Value;
use std::collections::BTreeMap;

/// Google does not say for how long it knows what was deleted, so now and then everything is looked at.
const RENEW: u64 = 3 * DAY;
/// The clocks of many computers write the times, and what was written late may carry an earlier one.
const OVERLAP: u64 = 5 * MINUTE;

/// So long a name may be at Google. All of it is kept, for what the person writes anew takes its place.
pub const LONGEST: usize = 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub title: String,
    /// Only a day. Google throws the time away, so it is never turned into a moment.
    pub due: Option<i64>,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub name: String,
    /// In the order of Google.
    pub place: usize,
    pub tasks: BTreeMap<String, Task>,
    /// Everything that changed after this has to be asked for, by the clock of Google.
    since: Option<u64>,
    /// When everything was looked at, by ours.
    full: u64,
}

pub type Lists = BTreeMap<String, List>;

pub fn tasks_url(base: &str, list: &str) -> String {
    format!("{base}/lists/{}/tasks", escape(list))
}
pub fn task_url(base: &str, list: &str, id: &str) -> String {
    format!("{}/{}", tasks_url(base, list), escape(id))
}

pub fn due(v: &Value) -> Option<i64> {
    read_day(v["due"].as_str()?.get(..10)?)
}
pub fn write_due(day: i64) -> String {
    format!("{}T00:00:00.000Z", write_day(day))
}

/// None: it is done or gone.
pub fn read(v: &Value) -> Option<Task> {
    if v["deleted"] == true || v["hidden"] == true || v["status"] == "completed" {
        return None;
    }
    let title = plain(v["title"].as_str().unwrap_or(""), LONGEST);
    // Google keeps an empty line for a task that somebody began to write.
    (!title.is_empty()).then(|| Task { title, due: due(v), link: v["webViewLink"].as_str().map(Into::into) })
}

impl Task {
    /// Nothing of the name was cut off, so it can be written anew without losing the end.
    pub fn whole(&self) -> bool {
        self.title.chars().count() < LONGEST || !self.title.ends_with('\u{2026}')
    }
}

impl List {
    pub fn put(&mut self, v: &Value) {
        let Some(id) = v["id"].as_str() else { return };
        match read(v) {
            Some(t) => drop(self.tasks.insert(id.into(), t)),
            None => drop(self.tasks.remove(id)),
        }
    }
}

pub fn sync(api: &Api, all: &mut Lists) -> Result<(), Fail> {
    let mut found = Lists::new();
    api.pages(&format!("{}/users/@me/lists?maxResults=1000", api.places.tasks), |v| {
        for l in v["items"].as_array().into_iter().flatten() {
            let Some(id) = l["id"].as_str() else { continue };
            let known = all.get(id).cloned().unwrap_or_default();
            found.insert(id.into(), List { name: plain(l["title"].as_str().unwrap_or(""), 100), place: found.len(), ..known });
        }
    })?;
    // Those that Google does not have any more are gone, with all that was in them.
    *all = found;
    for (id, l) in all.iter_mut() {
        if api.now.saturating_sub(l.full) > RENEW {
            l.since = None;
        }
        match changes(api, id, l) {
            Err(Fail::Gone) => {
                l.since = None;
                changes(api, id, l)?;
            }
            // It went between the two questions. The next look will not see it.
            Err(Fail::Missing) => l.tasks.clear(),
            r => r?,
        }
    }
    Ok(())
}

fn changes(api: &Api, id: &str, l: &mut List) -> Result<(), Fail> {
    let url = format!("{}?maxResults=100&showAssigned=true", tasks_url(&api.places.tasks, id));
    let url = match l.since {
        // What was ticked in the app of Google counts as hidden, so all three are needed to hear that it is done.
        Some(t) => format!("{url}&showCompleted=true&showHidden=true&showDeleted=true&updatedMin={}", escape(&write_time(t))),
        None => format!("{url}&showCompleted=false"),
    };
    let mut new = if l.since.is_some() { l.clone() } else { List { tasks: BTreeMap::new(), full: api.now, ..l.clone() } };
    let mut last = 0;
    api.pages(&url, |v| {
        for t in v["items"].as_array().into_iter().flatten() {
            last = last.max(t["updated"].as_str().and_then(read_time).unwrap_or(0));
            new.put(t);
        }
    })?;
    // Only times that Google wrote: the clock here may be wrong. An empty list is simply looked at again.
    new.since = new.since.max((last > 0).then(|| last.saturating_sub(OVERLAP)));
    *l = new;
    Ok(())
}

/// Every task with this name, for telling a new one from those that were there. Also those that are done or deleted.
pub fn named(api: &Api, list: &str, title: &str) -> Result<Vec<(String, Value)>, Fail> {
    let mut found = Vec::new();
    api.pages(&format!("{}?maxResults=100&showCompleted=true&showHidden=true&showDeleted=true", tasks_url(&api.places.tasks, list)), |v| {
        for t in v["items"].as_array().into_iter().flatten() {
            if let (Some(id), true) = (t["id"].as_str(), t["title"].as_str() == Some(title)) {
                found.push((id.to_string(), t.clone()));
            }
        }
    })?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_due_date_stays_the_same_day_everywhere() {
        let t = read(&json!({ "id": "a", "title": "Paint the boat", "due": "2026-12-27T00:00:00.000Z", "status": "needsAction" })).unwrap();
        assert_eq!(t.due, read_day("2026-12-27"));
        assert_eq!(write_due(t.due.unwrap()), "2026-12-27T00:00:00.000Z");
        assert!(read(&json!({ "id": "a", "title": " ", "status": "needsAction" })).is_none());
        assert!(read(&json!({ "id": "a", "title": "x", "status": "completed" })).is_none());
    }

    #[test]
    fn a_name_that_was_cut_is_known() {
        let whole = |title: String| read(&json!({ "id": "a", "title": title, "status": "needsAction" })).unwrap().whole();
        assert!(whole("x".repeat(LONGEST)) && whole("Paint\u{2026}".into()));
        assert!(!whole("x".repeat(LONGEST + 1)) && !whole(format!("{} yz", "x".repeat(LONGEST - 1))));
    }
}
