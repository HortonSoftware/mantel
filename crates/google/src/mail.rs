//! Unread mail in the inbox. After <https://developers.google.com/workspace/gmail/api/guides/sync>, with one difference: the
//! history says that something is different and what has come, and then the inbox itself is asked. So nothing has to be
//! worked out from single changes, and what was read elsewhere is gone at once. Only who, what about and the first words are
//! fetched, never a whole mail.

use crate::api::{plain, Api, Fail};
use crate::http::escape;
use serde_json::Value;
use std::collections::HashSet;

/// So many are shown. The number of unread ones is right all the same.
pub const SHOWN: usize = 25;

#[derive(Clone, Debug, PartialEq)]
pub struct Mail {
    pub id: String,
    pub thread: String,
    pub from: String,
    pub subject: String,
    /// The first words.
    pub text: String,
    pub time: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbox {
    /// How far the history was heard. None: everything has to be looked at.
    pub history: Option<String>,
    /// The time of the newest mail ever seen. After a full look it tells what is new.
    pub newest: u64,
    pub unread: u64,
    /// Newest first.
    pub mails: Vec<Mail>,
    /// There is a list, and it is not just empty because nobody has looked.
    pub looked: bool,
}

impl Inbox {
    /// They are read or archived now.
    pub fn drop_where(&mut self, gone: impl Fn(&Mail) -> bool) {
        let before = self.mails.len();
        self.mails.retain(|m| !gone(m));
        self.unread = self.unread.saturating_sub((before - self.mails.len()) as u64);
    }
}

pub fn message_url(base: &str, id: &str) -> String {
    format!("{base}/users/me/messages/{}", escape(id))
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

/// "Sam Reed" of `"Sam Reed" <sam@example.com>`.
fn sender(from: &str) -> String {
    let (name, address) = match from.rsplit_once('<') {
        Some((n, a)) => (n, a.trim_end().trim_end_matches('>')),
        None => ("", from),
    };
    let name = name.trim().trim_matches('"').replace("\\\"", "\"");
    let name = plain(&name, 80);
    if name.is_empty() {
        plain(address, 80)
    } else {
        name
    }
}

fn read(v: &Value) -> Option<Mail> {
    let header = |name: &str| v["payload"]["headers"].as_array()?.iter().find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))?["value"].as_str();
    let or = |s: String, other: &str| if s.is_empty() { other.to_string() } else { s };
    Some(Mail {
        id: v["id"].as_str()?.into(),
        thread: v["threadId"].as_str()?.into(),
        from: or(sender(header("From").unwrap_or("")), "Unknown sender"),
        subject: or(plain(header("Subject").unwrap_or(""), 200), "No subject"),
        text: plain(&unescape(v["snippet"].as_str().unwrap_or("")), 300),
        time: time(v),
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
    match api.get(&format!("{}/users/me/threads/{}?format=minimal&fields=messages(id,labelIds,internalDate)", api.places.mail, escape(id))) {
        Err(Fail::Missing | Fail::Gone) => Ok(None),
        r => Ok(Some(r?["messages"].as_array().cloned().unwrap_or_default())),
    }
}

/// When Gmail got it.
pub fn time(v: &Value) -> u64 {
    v["internalDate"].as_str().and_then(|t| t.parse().ok()).or(v["internalDate"].as_u64()).unwrap_or(0)
}

/// Takes over what is different, and says which of the unread ones have come since the last time.
pub fn sync(api: &Api, inbox: &mut Inbox) -> Result<Vec<String>, Fail> {
    let base = &api.places.mail;
    let heard = match &inbox.history {
        Some(h) => match heard(api, h) {
            Err(Fail::Missing) => None,
            r => Some(r?),
        },
        None => None,
    };
    let (history, came) = match heard {
        Some((history, None)) if inbox.looked => {
            inbox.history = Some(history);
            return Ok(Vec::new());
        }
        Some((history, came)) => (history, Some(came.unwrap_or_default())),
        None => {
            // Asked for before the list: what comes in between is heard of twice rather than never.
            (self::history(api)?, None)
        }
    };

    let list = api.get(&format!("{base}/users/me/messages?labelIds=INBOX&labelIds=UNREAD&maxResults={SHOWN}"))?;
    let ids: Vec<&str> = list["messages"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str()).collect();
    let mut mails = Vec::new();
    for id in &ids {
        if let Some(m) = inbox.mails.iter().find(|m| m.id == *id) {
            mails.push(m.clone());
            continue;
        }
        match api.get(&format!("{}?format=metadata&metadataHeaders=From&metadataHeaders=Subject", message_url(base, id))) {
            Ok(v) => mails.extend(read(&v)),
            // Deleted in between.
            Err(Fail::Missing) => {}
            Err(e) => return Err(e),
        }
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
    *inbox = Inbox { history: Some(history), newest, unread: unread.max(mails.len() as u64), mails, looked: true };
    Ok(new)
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
            "id": "a", "threadId": "t", "internalDate": "1798390800000",
            "snippet": "Tides &amp; boats &lt;b&gt;at&lt;/b&gt; 4 &#39;sharp&#x27; &unknown; & more",
            "payload": { "headers": [{ "name": "from", "value": "\"Reed, Sam\" <sam@example.com>" }, { "name": "Subject", "value": "Harbour\r\n plan" }] }
        });
        let m = read(&v).unwrap();
        assert_eq!(m.text, "Tides & boats <b>at</b> 4 'sharp' &unknown; & more");
        assert_eq!((m.from.as_str(), m.subject.as_str(), m.time), ("Reed, Sam", "Harbour plan", 1_798_390_800_000));
        assert_eq!(sender("sam@example.com"), "sam@example.com");
        assert_eq!(sender("<sam@example.com>"), "sam@example.com");
        assert_eq!(unescape("a &\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}; &#0;&#99999999;"), "a &\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}; \u{0}&#99999999;");
    }
}
