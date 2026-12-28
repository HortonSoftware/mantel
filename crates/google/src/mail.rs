//! The conversations in the inbox, and the mails in it that are unread. After <https://developers.google.com/workspace/gmail/api/guides/sync>, with one difference: the
//! history says that something is different and what has come, and then the inbox itself is asked. So nothing has to be
//! worked out from single changes, and what was read elsewhere is known at once. Only who, what about and the first words are
//! fetched here; a whole mail only when somebody opens it, see [`crate::letter`]. A list costs 5 of the 6,000 units that a
//! person has in a minute and the headers of one mail 20, so those are fetched once for each mail, and only for the newest one of
//! a conversation. What is read and what is not comes from the lists.

use crate::api::{plain, Api, Fail};
use crate::http::escape;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// So many of the unread mails are known with their headers. Their number is right all the same.
const UNREAD: usize = 25;
/// In one list. More than Gmail does not give at once.
const LISTED: usize = 500;
/// So many such lists are asked for, one after the other, when a few long conversations fill them.
const PAGES: usize = 5;
/// So many conversations are shown, and with every click on "Older" as many more.
pub const SHOWN: usize = 40;
pub const MOST_SHOWN: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mail {
    pub id: String,
    pub thread: String,
    pub from: String,
    pub address: String,
    pub subject: String,
    /// The first words.
    pub text: String,
    pub time: u64,
    pub unread: bool,
    /// Not archived, and not sent from here.
    pub inbox: bool,
}

/// A conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct Talk {
    pub id: String,
    /// Those in the inbox. Of all but the newest, only the ids may be known: then the time is 0.
    pub mails: Vec<Mail>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbox {
    /// How far the history was heard. None: everything has to be looked at.
    pub history: Option<String>,
    /// The time of the newest mail ever seen. After a full look it tells what is new.
    pub newest: u64,
    pub unread: u64,
    /// The unread ones, newest first.
    pub mails: Vec<Mail>,
    pub talks: Vec<Talk>,
    /// So many conversations were asked for.
    pub asked: usize,
    /// Gmail has older ones.
    pub more: bool,
    /// The same, but they are further back than we look.
    pub rest: bool,
    /// There is a list, and it is not just empty because nobody has looked.
    pub looked: bool,
}

impl Inbox {
    /// Takes in a mail that was fetched, instead of what was known of it.
    fn learn(&mut self, m: &Mail) {
        let at = self.talks.iter().position(|t| t.id == m.thread).unwrap_or_else(|| {
            self.talks.push(Talk { id: m.thread.clone(), mails: Vec::new() });
            self.talks.len() - 1
        });
        let talk = &mut self.talks[at];
        talk.mails.retain(|o| o.id != m.id);
        talk.mails.push(m.clone());
    }
    /// Changes something, and keeps the number of unread ones in step.
    fn change(&mut self, make: impl FnOnce(&mut Inbox)) {
        let before = self.known_unread().len() as u64;
        make(self);
        self.unread = (self.unread + self.known_unread().len() as u64).saturating_sub(before);
    }
    /// Each once.
    pub fn known_unread(&self) -> BTreeMap<&str, &Mail> {
        let others = self.talks.iter().flat_map(|t| &t.mails).filter(|m| m.unread && m.inbox);
        self.mails.iter().chain(others).map(|m| (m.id.as_str(), m)).collect()
    }
    /// It is read or unread now.
    pub fn read(&mut self, id: &str, read: bool) {
        self.change(|s| {
            s.mails.retain(|m| m.id != id || !read);
            s.talks.iter_mut().flat_map(|t| &mut t.mails).filter(|m| m.id == id).for_each(|m| m.unread = !read);
        });
    }
    /// The conversation has left the inbox, but for what has come after this time.
    pub fn archive(&mut self, thread: &str, until: u64) {
        self.change(|s| {
            s.mails.retain(|m| m.thread != thread || m.time > until);
            s.talks.iter_mut().filter(|t| t.id == thread).flat_map(|t| &mut t.mails).filter(|m| m.time <= until).for_each(|m| m.inbox = false);
            s.talks.retain(|t| t.mails.iter().any(|m| m.inbox));
        });
    }
}

pub fn message_url(base: &str, id: &str) -> String {
    format!("{base}/users/me/messages/{}", escape(id))
}

pub fn thread_url(base: &str, id: &str) -> String {
    format!("{base}/users/me/threads/{}", escape(id))
}

/// Gmail hands out the first words as they would stand in a web page.
fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let sign = rest[1..].find(';').filter(|n| (1..=8).contains(n)).and_then(|n| {
            let c = match &rest[1..=n] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                s => {
                    let s = s.strip_prefix('#')?;
                    let n = s.strip_prefix(['x', 'X']).map_or_else(|| s.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                    char::from_u32(n)?
                }
            };
            Some((c, n + 2))
        });
        let (c, long) = sign.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[long..];
    }
    out + rest
}

/// "Sam Reed" and "sam@example.com" of `"Sam Reed" <sam@example.com>`. Without a name, the address twice.
fn sender(from: &str) -> (String, String) {
    let (name, address) = match from.rsplit_once('<') {
        Some((n, a)) => (n, a.trim_end().trim_end_matches('>')),
        None => ("", from),
    };
    let name = name.trim().trim_matches('"').replace("\\\"", "\"");
    let (name, address) = (plain(&name, 80), plain(address, 80));
    (if name.is_empty() { address.clone() } else { name }, address)
}

/// Whether it is one that people would count: no draft, and not thrown away.
pub fn counts(v: &Value) -> bool {
    !labels(v).iter().any(|l| ["DRAFT", "TRASH", "SPAM"].contains(l))
}

pub fn read(v: &Value) -> Option<Mail> {
    let header = |name: &str| v["payload"]["headers"].as_array()?.iter().find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))?["value"].as_str();
    let or = |s: String, other: &str| if s.is_empty() { other.to_string() } else { s };
    let (from, address) = sender(header("From").unwrap_or(""));
    Some(Mail {
        id: v["id"].as_str()?.into(),
        thread: v["threadId"].as_str()?.into(),
        from: or(from, "Unknown sender"),
        address,
        subject: or(plain(header("Subject").unwrap_or(""), 200), "No subject"),
        text: plain(&unescape(v["snippet"].as_str().unwrap_or("")), 300),
        time: time(v),
        unread: labels(v).contains(&"UNREAD"),
        inbox: labels(v).contains(&"INBOX"),
    })
}

pub fn labels(v: &Value) -> Vec<&str> {
    v["labelIds"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// How far the history goes at this moment.
pub fn history(api: &Api) -> Result<String, Fail> {
    Ok(api.get(&format!("{}/users/me/profile", api.places.mail))?["historyId"].as_str().ok_or(Fail::Odd)?.to_string())
}

/// Whether one of these mails has got this label since then, or has lost it. `Missing`: that is too long ago for Gmail.
pub fn labelled(api: &Api, since: &str, ids: &[String], label: &str, added: bool) -> Result<bool, Fail> {
    let (kind, field) = if added { ("labelAdded", "labelsAdded") } else { ("labelRemoved", "labelsRemoved") };
    let mut found = false;
    api.pages(&format!("{}/users/me/history?startHistoryId={}&maxResults=500&historyTypes={kind}", api.places.mail, escape(since)), |v| {
        for c in v["history"].as_array().into_iter().flatten().flat_map(|h| h[field].as_array().into_iter().flatten()) {
            found |= labels(c).contains(&label) && ids.iter().any(|id| c["message"]["id"].as_str() == Some(id));
        }
    })?;
    Ok(found)
}

/// The mails of a conversation. None: it is gone.
pub fn thread(api: &Api, id: &str) -> Result<Option<Vec<Value>>, Fail> {
    // Without the first words, which nobody needs here.
    match api.get(&format!("{}?format=minimal&fields=messages(id,labelIds,internalDate)", thread_url(&api.places.mail, id))) {
        Err(Fail::Missing | Fail::Gone) => Ok(None),
        r => Ok(Some(r?["messages"].as_array().cloned().unwrap_or_default())),
    }
}

/// When Gmail got it.
pub fn time(v: &Value) -> u64 {
    v["internalDate"].as_str().and_then(|t| t.parse().ok()).or(v["internalDate"].as_u64()).unwrap_or(0)
}

/// Takes over what is different, and says which of the unread ones have come since the last time. `most`: conversations.
pub fn sync(api: &Api, inbox: &mut Inbox, most: usize) -> Result<Vec<String>, Fail> {
    let base = &api.places.mail;
    let heard = match &inbox.history {
        Some(h) => match heard(api, h) {
            Err(Fail::Missing) => None,
            r => Some(r?),
        },
        None => None,
    };
    let (history, came) = match heard {
        Some((history, None)) if inbox.looked && inbox.asked == most => {
            inbox.history = Some(history);
            return Ok(Vec::new());
        }
        Some((history, came)) => (history, Some(came.unwrap_or_default())),
        None => {
            // Asked for before the list: what comes in between is heard of twice rather than never.
            (self::history(api)?, None)
        }
    };

    let url = |more: &str| format!("{base}/users/me/messages?labelIds=INBOX{more}&maxResults={LISTED}");
    let several = |all: &[(String, String)]| all.iter().map(|m| &m.1).collect::<HashSet<_>>().len() > most;
    let (all, pages, left) = list(api, &url(""), |n, all| n == PAGES || several(all))?;
    // As far back as the others, or an unread one from there would show as read.
    let open = list(api, &url("&labelIds=UNREAD"), |n, _| n == pages)?.0;
    let more = several(&all);
    let marked: HashSet<&str> = open.iter().map(|m| m.0.as_str()).collect();
    // With its headers, and as the lists have it. None: deleted in between.
    let mut fetch = |id: &str| {
        let known = inbox.mails.iter().chain(inbox.talks.iter().flat_map(|t| &t.mails)).find(|m| m.id == id && m.time > 0).cloned();
        let mail = match known {
            Some(m) => Some(m),
            None => match api.get(&format!("{}?format=metadata&metadataHeaders=From&metadataHeaders=Subject", message_url(base, id))) {
                Err(Fail::Missing) => None,
                r => read(&r?),
            },
        };
        let mail = mail.map(|m| Mail { unread: marked.contains(id), inbox: true, ..m });
        // Also there at once, so that it does not have to be asked for again if a later one fails.
        mail.iter().for_each(|m| inbox.learn(m));
        Ok(mail)
    };
    // The newest ones come first in the lists.
    let mut talks: Vec<Talk> = Vec::new();
    let mut places: HashMap<&str, usize> = HashMap::new();
    for (id, thread) in &all {
        match places.get(thread.as_str()) {
            Some(i) => talks[*i].mails.push(Mail { id: id.clone(), thread: thread.clone(), unread: marked.contains(id.as_str()), inbox: true, ..Mail::default() }),
            None if talks.len() == most => {}
            None => {
                if let Some(m) = fetch(id)? {
                    places.insert(thread, talks.len());
                    talks.push(Talk { id: thread.clone(), mails: vec![m] });
                }
            }
        }
    }
    let mut mails = Vec::new();
    for (id, _) in open.iter().take(UNREAD) {
        mails.extend(fetch(id)?);
    }
    let unread = api.get(&format!("{base}/users/me/labels/INBOX"))?["messagesUnread"].as_u64().unwrap_or(mails.len() as u64);
    mails.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));

    let new = match came {
        Some(ids) => mails.iter().filter(|m| ids.contains(&m.id)).map(|m| m.id.clone()).collect(),
        // The first look ever brings nothing that is new.
        None if inbox.newest == 0 => Vec::new(),
        None => mails.iter().filter(|m| m.time > inbox.newest).map(|m| m.id.clone()).collect(),
    };
    // With an empty inbox the first look still has to leave a mark, or what comes next would count as the first.
    let newest = mails.first().map_or(1, |m| m.time).max(inbox.newest);
    *inbox = Inbox { history: Some(history), newest, unread: unread.max(mails.len() as u64), mails, talks, asked: most, more, rest: left && !more, looked: true };
    Ok(new)
}

/// The mails of a list with their conversations, page by page until there are enough. And how many pages that were, and
/// whether Gmail has more.
#[allow(clippy::type_complexity)]
fn list(api: &Api, url: &str, enough: impl Fn(usize, &[(String, String)]) -> bool) -> Result<(Vec<(String, String)>, usize, bool), Fail> {
    let (mut all, mut met, mut page, mut pages) = (Vec::new(), HashSet::new(), String::new(), 0);
    loop {
        let v = api.get(&format!("{url}{page}"))?;
        pages += 1;
        for m in v["messages"].as_array().into_iter().flatten() {
            let (Some(id), Some(thread)) = (m["id"].as_str(), m["threadId"].as_str()) else { continue };
            // A mail that comes in between moves the others on, so one can be on two pages.
            if met.insert(id.to_string()) {
                all.push((id.to_string(), thread.to_string()));
            }
        }
        match v["nextPageToken"].as_str().filter(|p| !p.is_empty()) {
            Some(p) if !enough(pages, &all) => page = format!("&pageToken={}", escape(p)),
            next => return Ok((all, pages, next.is_some())),
        }
    }
}

/// How far the history goes now, and which mails were added. No list at all: nothing has changed.
#[allow(clippy::type_complexity)]
fn heard(api: &Api, from: &str) -> Result<(String, Option<HashSet<String>>), Fail> {
    let (mut to, mut came, mut any) = (from.to_string(), HashSet::new(), false);
    api.pages(&format!("{}/users/me/history?startHistoryId={}&maxResults=500", api.places.mail, escape(from)), |v| {
        if let Some(h) = v["historyId"].as_str() {
            to = h.into();
        }
        for h in v["history"].as_array().into_iter().flatten() {
            any = true;
            came.extend(h["messagesAdded"].as_array().into_iter().flatten().filter_map(|m| m["message"]["id"].as_str()).map(String::from));
        }
    })?;
    Ok((to, any.then_some(came)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_mail_becomes_plain_text() {
        let v = json!({
            "id": "a", "threadId": "t", "labelIds": ["UNREAD"], "internalDate": "1798390800000",
            "snippet": "Tides &amp; boats &lt;b&gt;at&lt;/b&gt; 4 &#39;sharp&#x27; &unknown; & more",
            "payload": { "headers": [{ "name": "from", "value": "\"Reed, Sam\" <sam@example.com>" }, { "name": "Subject", "value": "Harbour\r\n plan" }] }
        });
        let m = read(&v).unwrap();
        assert_eq!(m.text, "Tides & boats <b>at</b> 4 'sharp' &unknown; & more");
        assert_eq!((m.from.as_str(), m.subject.as_str(), m.time), ("Reed, Sam", "Harbour plan", 1_798_390_800_000));
        assert_eq!((m.address.as_str(), m.unread, m.inbox), ("sam@example.com", true, false));
        for from in ["sam@example.com", "<sam@example.com>"] {
            assert_eq!(sender(from), ("sam@example.com".to_string(), "sam@example.com".to_string()));
        }
        assert_eq!(unescape("a &\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}; &#0;&#99999999;"), "a &\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}; \u{0}&#99999999;");
    }
}
