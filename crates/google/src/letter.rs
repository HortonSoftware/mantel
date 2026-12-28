//! One conversation, open in the panel. Its text is only in memory, and goes with the panel.

use crate::api::{plain, Api, Fail};
use crate::mail::{self, message_url, thread_url, Mail};
use crate::prose::{self, Text};
use mantel_protocol::item::{host, ProseLink, MAX_PROSE, MAX_PROSE_LINKS};
use serde_json::Value;
use std::collections::BTreeSet;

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
    /// Those that are unfolded.
    pub open: BTreeSet<String>,
    /// There are older ones.
    pub more: bool,
}

pub struct Page {
    pub mail: Mail,
    pub text: Text,
    /// The names of what is attached.
    pub files: Vec<String>,
    /// Gmail has not handed out all of the text.
    pub cut: bool,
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
        Letter { n, thread, sure, taken: false, title: title.unwrap_or_else(|| "Mail".into()), stage: Stage::Loading, pages: Vec::new(), open: BTreeSet::new(), more: false }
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
        self.open = BTreeSet::from([newest.mail.id.clone()]);
        self.title = newest.mail.subject.clone();
        self.thread = newest.mail.thread.clone();
        (self.sure, self.stage) = (true, Stage::Here);
        true
    }
}

#[derive(Default)]
struct Found {
    files: Vec<String>,
    cut: bool,
}

fn page(v: &Value, reply: bool) -> Option<Page> {
    let mut found = Found::default();
    let texts = texts(&v["payload"], reply, 0, &mut found);
    let more = found.files.len().saturating_sub(MOST_FILES);
    found.files.truncate(MOST_FILES);
    if more > 0 {
        found.files.push(format!("{more} more"));
    }
    Some(Page { mail: mail::read(v)?, text: join(texts), files: found.files, cut: found.cut })
}

fn blank(t: &Text) -> bool {
    t.text.trim().is_empty()
}

/// The texts of a part of a mail and of those in it, one below the other. With each whether it was a web page.
fn texts(p: &Value, reply: bool, deep: usize, found: &mut Found) -> Vec<(bool, Text)> {
    if deep > 20 {
        return Vec::new();
    }
    let kind = p["mimeType"].as_str().unwrap_or("").to_ascii_lowercase();
    let within = |found: &mut Found| p["parts"].as_array().into_iter().flatten().map(|p| texts(p, reply, deep + 1, found)).collect::<Vec<_>>();
    if kind == "multipart/alternative" {
        // The same in several forms, the best one last. A web page keeps its links, so it goes before the others.
        let mut all = within(found);
        all.retain(|t| t.iter().any(|t| !blank(&t.1)));
        let best = all.iter().rposition(|t| t.iter().any(|t| t.0 && !blank(&t.1))).or(all.len().checked_sub(1));
        return best.map(|i| all.swap_remove(i)).unwrap_or_default();
    }
    if kind.starts_with("multipart/") {
        return within(found).into_iter().flatten().filter(|t| !blank(&t.1)).collect();
    }
    let name = plain(p["filename"].as_str().unwrap_or(""), 80);
    let html = kind == "text/html";
    if !name.is_empty() || !(html || kind == "text/plain") {
        let headers = p["headers"].as_array().into_iter().flatten();
        let inline = headers
            .filter(|h| h["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("Content-Disposition")))
            .any(|h| h["value"].as_str().is_some_and(|v| v.trim_start().to_ascii_lowercase().starts_with("inline")));
        match () {
            // It belongs to the web page and not to the person.
            _ if inline && kind.starts_with("image/") => {}
            _ if !name.is_empty() => found.files.push(name),
            _ if kind == "message/rfc822" => found.files.push("Forwarded mail".into()),
            _ => {}
        }
        return Vec::new();
    }
    let Some(data) = p["body"]["data"].as_str() else {
        found.cut |= p["body"]["attachmentId"].is_string();
        return Vec::new();
    };
    let bytes = unbase64(data);
    let text = String::from_utf8_lossy(&bytes);
    vec![(html, if html { prose::from_html(&text) } else { prose::from_plain(if reply { unquoted(&text) } else { &text }) })]
}

fn join(all: Vec<(bool, Text)>) -> Text {
    let mut out = Text { text: String::new(), links: Vec::new() };
    let mut long = 0;
    for (_, t) in all {
        if long > 0 {
            out.text.push_str("\n\n");
            long += 2;
        }
        out.links.extend(t.links.into_iter().map(|l| ProseLink { from: l.from + long, to: l.to + long, link: l.link }));
        long += t.text.chars().count();
        out.text.push_str(&t.text);
    }
    out
}

/// Without the lines at the end that begin with ">", and the one above them that says who wrote them.
fn unquoted(text: &str) -> &str {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let whole = lines.len();
    let quote = |l: &&str| l.starts_with('>') || l.trim().is_empty();
    while lines.last().is_some_and(quote) {
        lines.pop();
    }
    let end = |l: &[&str]| l.iter().map(|l| l.len()).sum::<usize>();
    if !text[end(&lines)..].lines().any(|l| l.starts_with('>')) || lines.is_empty() {
        return text;
    }
    // "On Dec 27, Ola wrote:". Long ones are broken into two lines.
    if lines.len() < whole && lines.last().is_some_and(|l| l.trim_end().ends_with(':')) {
        lines.pop();
        if lines.last().is_some_and(|l| l.starts_with("On ")) {
            lines.pop();
        }
    }
    let kept = &text[..end(&lines)];
    if kept.trim().is_empty() {
        text
    } else {
        kept
    }
}

/// The alphabet for addresses, and the usual one as well.
fn unbase64(text: &str) -> Vec<u8> {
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
        let piece = Text { text: chars[at..to].iter().collect(), links };
        if !blank(&piece) {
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
        let t = join(texts(&p, false, 0, &mut found));
        (t.text, found)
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
        assert_eq!((text.as_str(), found.files, found.cut), ("Page\n\nMore", vec!["tides.txt".to_string()], false));
        let empty = json!({ "mimeType": "multipart/alternative", "parts": [a, part("text/html", "PGI-PC9iPg")] });
        assert_eq!(body(empty).0, "Plain", "a page with nothing on it");
        assert!(body(json!({ "mimeType": "text/plain", "body": { "attachmentId": "x" } })).1.cut);
        assert_eq!(body(Value::Null).0, "");
    }

    #[test]
    fn a_quote_at_the_end_is_left_out() {
        assert_eq!(unquoted("Yes.\r\n\r\nOn Sunday, Ola\r\n<ola@example.com> wrote:\r\n> Noon?\r\n>\r\n> Ola\r\n"), "Yes.\r\n\r\n");
        for text in ["Yes.\n> Noon?\nNo.\n", "Yes.\n", "", "> Noon?\n", "On Sunday Ola wrote:\n> Noon?\n"] {
            assert_eq!(unquoted(text), text);
        }
    }

    #[test]
    fn a_long_text_comes_in_pieces_with_its_links() {
        let link = |from: usize, to: usize| ProseLink { from, to, link: "https://harbour.example/".into() };
        let line = format!("{}\n", "\u{e9}".repeat(99));
        let t = Text { text: line.repeat(450), links: vec![link(100, 105), link(25_000, 25_005), link(44_990, 44_999)] };
        let (p, used, cut) = pieces(&t, MOST_TEXT);
        assert_eq!((p.len(), used, cut), (3, 45_000, false));
        assert_eq!(p.iter().map(|p| p.text.as_str()).collect::<String>(), t.text);
        assert_eq!((p[1].links[0].from, p[2].links[0].to), (5000, 4999));
        // Without lines, a link moves on as a whole, and the end tears it.
        let t = Text { text: "a".repeat(30_000), links: vec![link(19_995, 20_005), link(20_995, 21_005)] };
        let (p, used, cut) = pieces(&t, 21_000);
        assert_eq!((p.len(), p[0].text.len(), used, cut), (2, 19_995, 21_000, true));
        assert_eq!(p[1].links, [link(0, 10), link(1000, 1005)]);
        let t = Text { text: "a ".repeat(500), links: (0..500).map(|i| link(2 * i, 2 * i + 1)).collect() };
        assert_eq!(pieces(&t, 1000).0.iter().map(|p| p.links.len()).collect::<Vec<_>>(), [200, 200, 100]);
    }
}
