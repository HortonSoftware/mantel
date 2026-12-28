//! One conversation, open in the panel. Its text is only in memory, and goes with the panel.

use crate::api::{plain, Api, Fail};
use crate::mail::{self, message_url, thread_url, Mail};
use crate::prose::Text;
use crate::sheet::{self, cid, join, Body, Place, Sheet};
use mantel_protocol::item::{host, ProseLink, MAX_PROSE, MAX_PROSE_LINKS};
use mantel_protocol::page::MAX_PAGE_PICTURE;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Of a conversation, the newest ones.
pub const MOST_MAILS: usize = 20;
/// Characters that are shown at once.
pub const MOST_TEXT: usize = 60_000;
const MOST_FILES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Loading,
    Failed(&'static str),
    Here,
}

/// No `Debug`, here and below: nothing of a mail may end up in a message of an error.
pub struct Letter {
    /// Each opening has its own, so that a late answer is not taken for that of another one.
    pub n: u64,
    pub thread: String,
    /// `thread` may be the id of a mail instead.
    pub sure: bool,
    /// Somebody is asking for it.
    pub taken: bool,
    pub title: String,
    pub stage: Stage,
    /// Newest first.
    pub pages: Vec<Page>,
    /// Those that are unfolded, the last one last.
    pub open: Vec<String>,
    /// There are older ones.
    pub more: bool,
    /// Pictures that are on their way need not come any more once this has gone.
    pub stop: Stop,
}

#[derive(Default)]
pub struct Stop(pub Arc<AtomicBool>);
impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

pub struct Page {
    pub mail: Mail,
    pub text: Text,
    /// The names of what is attached.
    pub files: Vec<String>,
    /// Gmail has not handed out all of the text.
    pub cut: bool,
    reply: bool,
    /// None: the text says it all.
    pub sheet: Option<Sheet>,
}

/// The conversation as Gmail has it. If it is not sure that `id` is one, it may be a mail in one.
pub fn fetch(api: &Api, id: &str, sure: bool) -> Result<Value, Fail> {
    let get = |id: &str| api.get(&format!("{}?format=full", thread_url(&api.places.mail, id)));
    match get(id) {
        Err(Fail::Missing) if !sure => {
            let v = api.get(&format!("{}?format=minimal&fields=threadId", message_url(&api.places.mail, id)))?;
            get(v["threadId"].as_str().ok_or(Fail::Odd)?)
        }
        r => r,
    }
}

/// The sender as an address to remember, if there is a whole one.
pub fn sender(m: &Mail) -> Option<String> {
    Some(m.address.to_lowercase()).filter(|a| a.contains('@') && !a.contains('\u{2026}'))
}

/// What the person hears about it.
pub fn why(f: &Fail) -> &'static str {
    match f {
        Fail::Unreachable => "Google could not be reached.",
        Fail::Missing | Fail::Gone => "It is not there any more.",
        Fail::Wait(_) => "Google asks for a pause. Try again later.",
        Fail::NotAllowed => "Gmail was not allowed.",
        Fail::NotOn => "Gmail is not switched on in your Google project.",
        _ => "Gmail does not answer.",
    }
}

impl Letter {
    pub fn new(n: u64, thread: String, sure: bool, title: Option<String>) -> Letter {
        Letter { n, thread, sure, taken: false, title: title.unwrap_or_else(|| "Mail".into()), stage: Stage::Loading, pages: Vec::new(), open: Vec::new(), more: false, stop: Stop::default() }
    }

    /// False: there is nothing in it.
    pub fn fill(&mut self, v: &Value) -> bool {
        let all: Vec<&Value> = v["messages"].as_array().into_iter().flatten().collect();
        // A conversation that is in the bin as a whole can still be read.
        let good: Vec<&Value> = all.iter().copied().filter(|v| mail::counts(v)).collect();
        let mut all = if good.is_empty() { all } else { good };
        all.sort_by_key(|v| mail::time(v));
        let first = all.first().and_then(|v| v["id"].as_str()).unwrap_or("").to_string();
        self.more = all.len() > MOST_MAILS;
        // What a reply quotes is only left out if it is there to be read.
        self.pages = all.iter().rev().take(MOST_MAILS).filter_map(|v| page(v, v["id"] != first.as_str())).collect();
        let Some(newest) = self.pages.first() else { return false };
        self.open = vec![newest.mail.id.clone()];
        self.title = newest.mail.subject.clone();
        self.thread = newest.mail.thread.clone();
        (self.sure, self.stage) = (true, Stage::Here);
        true
    }
}

#[derive(Default)]
struct Found {
    files: Vec<String>,
    /// Those with a name that the HTML can use.
    pictures: BTreeMap<String, Place>,
}

/// Whether the subject says that somebody hands a mail on. Then that mail is what it is about, and Outlook marks it like one that is
/// answered. Some of these mean an answer elsewhere, which then shows more than it has to.
fn forwarded(subject: &str) -> bool {
    const WORDS: &[&str] = &["fw", "fwd", "wg", "tr", "vs", "vb", "vl", "rv", "enc", "i", "pd", "doorst", "tov", "i\u{307}lt", "ilt", "fs", "пересл", "転送", "转发", "轉寄", "轉發", "전달"];
    let mut s = subject.trim_start();
    // What companies and lists put before it.
    while let Some((_, rest)) = s.strip_prefix('[').and_then(|s| s.split_once(']')) {
        s = rest.trim_start();
    }
    s.split_once([':', '：']).is_some_and(|(w, _)| WORDS.contains(&w.trim().to_lowercase().as_str()))
}

fn page(v: &Value, reply: bool) -> Option<Page> {
    let mail = mail::read(v)?;
    let mut found = Found::default();
    let reply = reply && !forwarded(&mail.subject);
    let bodies = bodies(&v["payload"], reply, 0, &mut found);
    let more = found.files.len().saturating_sub(MOST_FILES);
    found.files.truncate(MOST_FILES);
    if more > 0 {
        found.files.push(format!("{more} more"));
    }
    let (text, cut) = (join(bodies.iter().map(|b| &b.text)), bodies.iter().any(Body::is_apart));
    Some(Page { mail, text, files: found.files, cut, reply, sheet: Sheet::new(bodies, found.pictures) })
}

impl Page {
    /// What Gmail kept apart has come, in the order in which it was asked for.
    pub fn fill(&mut self, got: Vec<Vec<u8>>) {
        let Some(sheet) = self.sheet.as_mut().filter(|s| !s.is_whole()) else { return };
        let (text, good) = sheet.fill(got, self.reply);
        (self.text, self.cut) = (text, false);
        if !good {
            self.sheet = None;
        }
    }
}

fn header<'a>(p: &'a Value, name: &str) -> Option<&'a str> {
    p["headers"].as_array()?.iter().find(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))?["value"].as_str()
}

/// What there is to read in a part of a mail and in those in it.
fn bodies(p: &Value, reply: bool, deep: usize, found: &mut Found) -> Vec<Body> {
    if deep > 20 {
        return Vec::new();
    }
    let kind = p["mimeType"].as_str().unwrap_or("").to_ascii_lowercase();
    let within = |found: &mut Found| p["parts"].as_array().into_iter().flatten().map(|p| bodies(p, reply, deep + 1, found)).collect::<Vec<_>>();
    if kind == "multipart/alternative" {
        // The same in several forms, the best one last. A web page keeps its links, so it goes before the others.
        let mut all = within(found);
        all.retain(|b| b.iter().any(|b| !b.blank()));
        let Some(i) = all.iter().rposition(|b| b.iter().any(|b| b.html && !b.blank())).or(all.len().checked_sub(1)) else { return Vec::new() };
        let mut best = all.swap_remove(i);
        // One of pictures only, or one that is not here yet, has no words of its own.
        if best.iter().all(|b| b.text.text.trim().is_empty()) {
            let words = join(all.iter().flatten().map(|b| &b.text));
            if let Some(b) = best.first_mut() {
                b.text = words;
            }
        }
        return best;
    }
    if kind.starts_with("multipart/") {
        return within(found).into_iter().flatten().filter(|b| !b.blank()).collect();
    }
    let name = plain(p["filename"].as_str().unwrap_or(""), 80);
    let html = kind == "text/html";
    let (data, apart) = (p["body"]["data"].as_str(), p["body"]["attachmentId"].as_str());
    if !name.is_empty() || !(html || kind == "text/plain") {
        if let Some(id) = header(p, "Content-ID").filter(|_| !kind.starts_with("text/") && p["body"]["size"].as_u64().unwrap_or(0) <= MAX_PAGE_PICTURE as u64) {
            let place = data.map(|d| Place::Here(unbase64(d).into())).or(apart.map(|a| Place::Apart(a.into())));
            found.pictures.extend(place.map(|p| (cid(id), p)));
        }
        let inline = header(p, "Content-Disposition").is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("inline"));
        match () {
            // It belongs to the web page and not to the person.
            _ if inline && kind.starts_with("image/") => {}
            _ if !name.is_empty() => found.files.push(name),
            _ if kind == "message/rfc822" => found.files.push("Forwarded mail".into()),
            _ => {}
        }
        return Vec::new();
    }
    let charset = header(p, "Content-Type").and_then(sheet::charset);
    match (data, apart) {
        (Some(d), _) => vec![Body::read(html, unbase64(d), charset.as_deref(), reply)],
        (_, Some(id)) => vec![Body::apart(html, id.into(), charset)],
        _ => Vec::new(),
    }
}

/// The alphabet for addresses, and the usual one as well.
pub fn unbase64(text: &str) -> Vec<u8> {
    let (mut out, mut bits, mut n) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}

/// The text in pieces that each fit into one `prose`, at most so many characters in all. How many those were, and whether
/// something is left.
pub fn pieces(t: &Text, most: usize) -> (Vec<Text>, usize, bool) {
    let chars: Vec<char> = t.text.chars().collect();
    let end = chars.len().min(most);
    let links: Vec<&ProseLink> = t.links.iter().filter(|l| l.from < l.to && host(&l.link).is_some()).collect();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < end {
        let mut to = end.min(at + MAX_PROSE);
        if to < end {
            to = chars[at..to].iter().rposition(|c| *c == '\n').map_or(to, |n| at + n + 1);
        }
        let mut here: Vec<&ProseLink> = links.iter().copied().filter(|l| l.from >= at && l.from < to).collect();
        if let Some(l) = here.get(MAX_PROSE_LINKS) {
            to = l.from;
        }
        // A link is not torn, unless there is nothing before it.
        if let Some(l) = here.iter().find(|l| l.from > at && l.from < to && l.to > to && to < end) {
            to = l.from;
        }
        here.retain(|l| l.from < to);
        let links = here.into_iter().map(|l| ProseLink { from: l.from - at, to: l.to.min(to) - at, link: l.link.clone() }).collect();
        let piece = Text { text: chars[at..to].iter().collect(), links, left_out: false };
        if !piece.text.trim().is_empty() {
            out.push(piece);
        }
        at = to;
    }
    (out, end, end < chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn part(kind: &str, data: &str) -> Value {
        json!({ "mimeType": kind, "filename": "", "body": { "data": data } })
    }
    fn body(p: Value) -> (String, Found) {
        let mut found = Found::default();
        let all = bodies(&p, false, 0, &mut found);
        (join(all.iter().map(|b| &b.text)).text, found)
    }

    #[test]
    fn the_body_of_a_mail_is_found() {
        assert_eq!(unbase64("U8OpZSA-Pz8_"), "S\u{e9}e >???".as_bytes());
        assert_eq!(unbase64("U8OpZSA+Pz8/\r\nQQ=="), "S\u{e9}e >???A".as_bytes());
        // "Plain", "<b>Page</b>" and "More".
        let (a, b, c) = (part("text/plain", "UGxhaW4"), part("text/html", "PGI-UGFnZTwvYj4"), part("text/plain", "TW9yZQ"));
        let both = json!({ "mimeType": "multipart/alternative", "parts": [a, b] });
        assert_eq!(body(both.clone()).0, "Page");
        let file = json!({ "mimeType": "text/plain", "filename": "tides.txt", "body": { "attachmentId": "x" } });
        let sign = json!({ "mimeType": "image/png", "filename": "logo.png", "headers": [{ "name": "Content-Disposition", "value": "inline; filename=logo.png" }], "body": {} });
        let (text, found) = body(json!({ "mimeType": "multipart/mixed", "parts": [both, file, sign, c] }));
        assert_eq!((text.as_str(), found.files), ("Page\n\nMore", vec!["tides.txt".to_string()]));
        let empty = json!({ "mimeType": "multipart/alternative", "parts": [a, part("text/html", "PGI-PC9iPg")] });
        assert_eq!(body(empty).0, "Plain", "a page with nothing on it");
        assert!(bodies(&json!({ "mimeType": "text/plain", "body": { "attachmentId": "x" } }), false, 0, &mut Found::default())[0].is_apart());
        assert_eq!(body(Value::Null).0, "");
    }

    #[test]
    fn pictures_inside_a_mail_are_found() {
        let picture = |id: &str, place: Value| json!({ "mimeType": "image/gif", "filename": "map.gif", "headers": [{ "name": "Content-ID", "value": id }, { "name": "Content-Disposition", "value": "inline" }], "body": place });
        // "GIF89a", and "<img src=cid:map>".
        let html = part("text/html", "PGltZyBzcmM9Y2lkOm1hcD4");
        let all = json!([
            html,
            picture("<Map@Harbour>", json!({ "data": "R0lGODlh" })),
            picture("<far%1>", json!({ "attachmentId": "a1", "size": 9 })),
            picture("<huge>", json!({ "attachmentId": "a2", "size": 9 << 20 }))
        ]);
        let v =
            json!({ "id": "m1", "threadId": "t-1", "payload": { "mimeType": "multipart/alternative", "parts": [part("text/plain", "UGxhaW4"), { "mimeType": "multipart/related", "parts": all }] } });
        let p = page(&v, false).unwrap();
        assert!(p.text.text == "Plain" && p.files.is_empty(), "the words are those of the other form");
        let s = p.sheet.unwrap();
        for name in ["cid:map@harbour", "CID:Map%40Harbour"] {
            assert!(matches!(s.find(name), Some((k, Place::Here(b))) if k == "cid:map@harbour" && *b == *b"GIF89a"), "{name}");
        }
        assert!(matches!(s.find("cid:far%1"), Some((_, Place::Apart(a))) if a == "a1"));
        assert!(["cid:huge", "cid:other", "map@harbour", "https://harbour.example/map.gif"].iter().all(|n| s.find(n).is_none()));
    }

    #[test]
    fn a_mail_that_is_handed_on_is_known_by_its_subject() {
        for s in ["Fwd: Plan", "FW: Plan", "WG: Plan", "TR : Plan", "RV: Plan", "[External] Fw: Plan", "转发：Plan"] {
            assert!(forwarded(s), "{s}");
        }
        for s in ["Re: Fwd: Plan", "AW: Plan", "Plan", "Forward: the plan", "Harbour plan: Fwd", "[Harbour] Plan", ""] {
            assert!(!forwarded(s), "{s}");
        }
    }

    #[test]
    fn a_long_text_comes_in_pieces_with_its_links() {
        let link = |from: usize, to: usize| ProseLink { from, to, link: "https://harbour.example/".into() };
        let line = format!("{}\n", "\u{e9}".repeat(99));
        let t = Text { text: line.repeat(450), links: vec![link(100, 105), link(25_000, 25_005), link(44_990, 44_999)], left_out: false };
        let (p, used, cut) = pieces(&t, MOST_TEXT);
        assert_eq!((p.len(), used, cut), (3, 45_000, false));
        assert_eq!(p.iter().map(|p| p.text.as_str()).collect::<String>(), t.text);
        assert_eq!((p[1].links[0].from, p[2].links[0].to), (5000, 4999));
        // Without lines, a link moves on as a whole, and the end tears it.
        let t = Text { text: "a".repeat(30_000), links: vec![link(19_995, 20_005), link(20_995, 21_005)], left_out: false };
        let (p, used, cut) = pieces(&t, 21_000);
        assert_eq!((p.len(), p[0].text.len(), used, cut), (2, 19_995, 21_000, true));
        assert_eq!(p[1].links, [link(0, 10), link(1000, 1005)]);
        let t = Text { text: "a ".repeat(500), links: (0..500).map(|i| link(2 * i, 2 * i + 1)).collect(), left_out: false };
        assert_eq!(pieces(&t, 1000).0.iter().map(|p| p.links.len()).collect::<Vec<_>>(), [200, 200, 100]);
    }
}
