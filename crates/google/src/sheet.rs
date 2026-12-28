//! A mail as its sender made it: the HTML and the pictures in it, in pieces for the bar. Whether a mail is worth a page at all is
//! decided here, too: whoever only writes gets the bar's own text. In memory only, and it goes with the open mail.
//!
//! Nothing here makes the HTML safe. Whoever shows it does that.

use crate::pictures;
use crate::prose::{self, decoded, dot, kind, number, Attrs, Kind, Reader, Text, Token};
use mantel_protocol::item::{host, MAX_LINK};
use mantel_protocol::page::{PagePicture, PageText, MAX_PAGE_PICTURE, MAX_PAGE_PICTURES, MAX_PAGE_PIECE};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

/// The HTML that the bar shows, in bytes, and the `<` in it (`MAX_HTML` and `MAX_TAGS` in `crates/core/src/page.rs`). A page with more
/// would only be loaded to be thrown away.
const MOST_HTML: usize = 2 << 20;
const MOST_TAGS: usize = 60_000;
/// Pictures from the web that one mail can have.
const MOST_WEB: usize = 1000;
/// What stands around the words in an answer: the names, and where to go on.
const AROUND: usize = 100;

pub enum Source {
    Here(String),
    /// Gmail keeps it apart, under this name.
    Apart {
        id: String,
        charset: Option<String>,
    },
}

/// A part of a mail with words in it.
pub struct Body {
    pub html: bool,
    pub text: Text,
    /// Its looks say something that the text does not.
    designed: bool,
    pub source: Source,
}

impl Body {
    pub fn read(html: bool, bytes: Vec<u8>, charset: Option<&str>, reply: bool) -> Body {
        let source = letters(bytes, charset, html);
        let text = if html { prose::from_html(&source, reply) } else { prose::from_plain(&source, reply) };
        Body { html, designed: html && designed(&source, text.left_out), text, source: Source::Here(source) }
    }
    pub fn apart(html: bool, id: String, charset: Option<String>) -> Body {
        Body { html, text: Text::default(), designed: false, source: Source::Apart { id, charset } }
    }
    pub fn is_apart(&self) -> bool {
        matches!(self.source, Source::Apart { .. })
    }
    /// Has it something for a page? One that is not here yet may have.
    fn page(&self) -> bool {
        self.html && (self.designed || self.is_apart())
    }
    pub fn blank(&self) -> bool {
        self.text.text.trim().is_empty() && !self.designed && !self.is_apart()
    }
}

#[derive(Clone)]
pub enum Place {
    Here(Arc<[u8]>),
    Apart(String),
    Web,
}

pub struct Sheet {
    /// Until all of them are here.
    bodies: Vec<Body>,
    html: Option<String>,
    /// The text of all of it. In a reply, that of the mail is without the earlier one, but the page has it.
    pub text: Text,
    /// By `cid:` and the name, or by the address in the web.
    pictures: BTreeMap<String, Place>,
    /// The person wants to see those from the web.
    pub on: bool,
}

impl Sheet {
    /// None: the text says it all, or it is too large.
    pub fn new(bodies: Vec<Body>, pictures: BTreeMap<String, Place>) -> Option<Sheet> {
        if !bodies.iter().any(Body::page) {
            return None;
        }
        let mut s = Sheet { bodies, html: None, text: Text::default(), pictures, on: false };
        s.build().then_some(s)
    }

    /// The names of what Gmail keeps apart, if the HTML is not whole yet.
    pub fn apart(&self) -> Vec<String> {
        self.bodies.iter().filter_map(|b| if let Source::Apart { id, .. } = &b.source { Some(id.clone()) } else { None }).collect()
    }
    /// Takes in what was apart, in the same order. The text of the mail now, and whether it is still good for a page.
    pub fn fill(&mut self, got: Vec<Vec<u8>>, reply: bool) -> (Text, bool) {
        let mut got = got.into_iter();
        for b in &mut self.bodies {
            let Source::Apart { charset, .. } = &b.source else { continue };
            let mut new = Body::read(b.html, got.next().unwrap_or_default(), charset.as_deref(), reply);
            if new.text.text.trim().is_empty() {
                new.text = std::mem::take(&mut b.text);
            }
            *b = new;
        }
        let text = join(self.bodies.iter().map(|b| &b.text));
        (text, self.build())
    }

    fn build(&mut self) -> bool {
        let mut html = String::new();
        let mut whole = Vec::new();
        for b in &self.bodies {
            let Source::Here(s) = &b.source else {
                self.text = join(self.bodies.iter().map(|b| &b.text));
                return true;
            };
            let all = b.text.left_out.then(|| if b.html { prose::from_html(s, false) } else { prose::from_plain(s, false) });
            whole.push(all.filter(|t| !t.text.trim().is_empty()).unwrap_or_else(|| b.text.clone()));
            if !html.is_empty() {
                html.push('\n');
            }
            if b.html {
                html.push_str(s);
            } else {
                html.push_str("<pre style=\"white-space:pre-wrap;font:inherit\">");
                for c in s.chars() {
                    match c {
                        '&' => html.push_str("&amp;"),
                        '<' => html.push_str("&lt;"),
                        c => html.push(c),
                    }
                }
                html.push_str("</pre>");
            }
        }
        if html.len() > MOST_HTML || html.bytes().filter(|b| *b == b'<').count() > MOST_TAGS {
            return false;
        }
        self.text = join(whole.iter());
        self.pictures.extend(from_web(&html).into_iter().map(|a| (a, Place::Web)));
        self.html = Some(html);
        self.bodies.clear();
        true
    }

    pub fn is_whole(&self) -> bool {
        self.html.is_some()
    }
    /// The HTML from this byte on. None: there is no such place.
    pub fn piece(&self, from: usize) -> Option<PageText> {
        piece(self.html.as_deref()?, from)
    }
    pub fn has_web(&self) -> bool {
        self.pictures.range("https:".to_string()..).next().is_some_and(|p| p.0.starts_with("https:"))
    }
    /// A picture as the bar names it. Only those that are in the mail are there.
    pub fn find(&self, part: &str) -> Option<(String, Place)> {
        let keys = match part.get(..4).filter(|p| p.eq_ignore_ascii_case("cid:")) {
            // A browser hands it on as it stands there, which may be escaped.
            Some(_) => [Some(cid(&part[4..])), Some(cid(&unescaped(&part[4..])))],
            None => [web_address(part), None],
        };
        keys.into_iter().flatten().find_map(|k| self.pictures.get(&k).map(|p| (k.clone(), p.clone())))
    }
    /// Keeps a picture for its other pieces. None: it is none, or it is too much.
    pub fn keep(&mut self, key: String, bytes: Vec<u8>) -> Option<Arc<[u8]>> {
        let all: usize = self.pictures.iter().filter(|p| *p.0 != key).map(|p| if let Place::Here(b) = p.1 { b.len() } else { 0 }).sum();
        if pictures::kind(&bytes).is_none() || bytes.len() > MAX_PAGE_PICTURE || all + bytes.len() > MAX_PAGE_PICTURES {
            return None;
        }
        let bytes: Arc<[u8]> = bytes.into();
        self.pictures.insert(key, Place::Here(bytes.clone()));
        Some(bytes)
    }
}

/// One below the other.
pub fn join<'a>(all: impl Iterator<Item = &'a Text>) -> Text {
    use mantel_protocol::item::ProseLink;
    let mut out = Text::default();
    let mut long = 0;
    for t in all.filter(|t| !t.text.trim().is_empty()) {
        if long > 0 {
            out.text.push_str("\n\n");
            long += 2;
        }
        out.links.extend(t.links.iter().map(|l| ProseLink { from: l.from + long, to: l.to + long, link: l.link.clone() }));
        long += t.text.chars().count();
        out.left_out |= t.left_out;
        out.text.push_str(&t.text);
    }
    out
}

// ---- Pieces ----

fn piece(html: &str, from: usize) -> Option<PageText> {
    let rest = html.get(from..).filter(|r| from == 0 || !r.is_empty())?;
    let mut room = MAX_PAGE_PIECE - AROUND;
    let mut end = rest.len();
    for (i, c) in rest.char_indices() {
        // As long as it is in JSON.
        let long = match c {
            '"' | '\\' | '\n' | '\r' | '\t' | '\x08' | '\x0c' => 2,
            '\0'..='\x1f' => 6,
            c => c.len_utf8(),
        };
        if long > room {
            end = i;
            break;
        }
        room -= long;
    }
    Some(PageText { html: rest[..end].into(), next: (end < rest.len()).then_some((from + end) as u64) })
}

/// Each piece but the last is a multiple of three bytes, so they are good one by one and also put together first.
pub fn picture(bytes: &[u8], from: usize) -> Option<PagePicture> {
    const MOST: usize = (MAX_PAGE_PIECE - AROUND) / 4 * 3;
    let kind = pictures::kind(bytes)?;
    let rest = bytes.get(from..).filter(|r| !r.is_empty() && from.is_multiple_of(3))?;
    let piece = &rest[..rest.len().min(MOST)];
    Some(PagePicture { kind: kind.into(), data: base64(piece), next: (piece.len() < rest.len()).then_some((from + piece.len()) as u64) })
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { SIGNS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

// ---- Charsets ----

/// The name behind `charset=`, in a header or in a page.
pub fn charset(text: &str) -> Option<String> {
    let small = text.to_ascii_lowercase();
    let rest = small.split_once("charset")?.1.trim_start().strip_prefix('=')?.trim_start_matches([' ', '"', '\'']);
    let name = &rest[..rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_:.".contains(c))).unwrap_or(rest.len())];
    (!name.is_empty()).then(|| name.into())
}

/// The numbers of Windows for them. None: it is UTF-8, or nobody knows.
fn code_page(name: &str) -> Option<u32> {
    let number = |s: &str| s.parse::<u32>().ok();
    if let Some(n) = name.strip_prefix("windows-").or(name.strip_prefix("cp")).or(name.strip_prefix("x-cp")).and_then(number) {
        return matches!(n, 874 | 932 | 936 | 949 | 950 | 1250..=1258).then_some(n);
    }
    if let Some(n) = name.strip_prefix("iso-8859-").or(name.strip_prefix("iso8859-")).or(name.strip_prefix("iso_8859-")).map(|n| n.split([':', '-']).next().unwrap_or("")).and_then(number) {
        // Browsers read these two as Windows has them, for so they are meant.
        return match n {
            1 => Some(1252),
            9 => Some(1254),
            2..=8 | 13 | 15 => Some(28590 + n),
            _ => None,
        };
    }
    Some(match name {
        // Nobody says, and it is no UTF-8.
        "" | "us-ascii" | "ascii" | "latin1" => 1252,
        "koi8-r" => 20866,
        "koi8-u" => 21866,
        "shift_jis" | "shift-jis" | "sjis" | "x-sjis" | "ms_kanji" | "windows-31j" => 932,
        "euc-jp" | "x-euc-jp" => 20932,
        "iso-2022-jp" => 50220,
        "gb2312" | "gbk" | "x-gbk" => 936,
        "gb18030" => 54936,
        "big5" | "big5-hkscs" => 950,
        "euc-kr" | "ks_c_5601-1987" => 949,
        "iso-2022-kr" => 50225,
        "tis-620" => 874,
        "macintosh" => 10000,
        _ => return None,
    })
}

fn widened(bytes: &[u8], page: u32) -> Option<String> {
    let none = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    if bytes.is_empty() {
        return None;
    }
    // SAFETY: both buffers are ours, and Windows is told how long they are.
    let long = unsafe { MultiByteToWideChar(page, none, bytes, None) };
    let mut out = vec![0u16; usize::try_from(long).ok().filter(|n| *n > 0)?];
    // SAFETY: as above.
    let long = unsafe { MultiByteToWideChar(page, none, bytes, Some(&mut out)) };
    (long > 0).then(|| String::from_utf16_lossy(&out[..long as usize]))
}

/// A part of a mail as letters. Gmail may have made UTF-8 of it already and still name the old charset, so what is good UTF-8 is taken
/// for that. In other charsets hardly anything is so by chance.
fn letters(bytes: Vec<u8>, named: Option<&str>, html: bool) -> String {
    let inside = || charset(&String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]));
    let name = named.map(str::to_ascii_lowercase).or_else(|| html.then(inside).flatten()).unwrap_or_default();
    let page = code_page(&name);
    // These are all ASCII, and an escape sign says when they mean something else.
    let shifts = matches!(page, Some(50220 | 50225)) && bytes.contains(&0x1b);
    let bytes = match String::from_utf8(bytes) {
        Ok(s) if !shifts => return s.strip_prefix('\u{feff}').map(Into::into).unwrap_or(s),
        Ok(s) => s.into_bytes(),
        Err(e) => e.into_bytes(),
    };
    page.and_then(|p| widened(&bytes, p)).unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned())
}

// ---- Text or page? ----

/// Whether this HTML has looks of its own: a table, a picture, a ground, a colour, a size, a heading. What Gmail, Outlook and Apple Mail put
/// around plain writing does not count. If it is not sure, it has. With `left_out`, the earlier mail at its end does not count either.
fn designed(html: &str, left_out: bool) -> bool {
    let mut reader = Reader { html, at: 0 };
    let mut link = false;
    while let Some(t) = reader.next() {
        let (name, a) = match t {
            Token::Open(name, a) => (name, a),
            Token::Close(name) => {
                link &= !name.eq_ignore_ascii_case("a");
                continue;
            }
            Token::Text(_) => continue,
        };
        let kind = kind(name);
        let style = a.style.map(|s| decoded(s).to_ascii_lowercase()).unwrap_or_default();
        if left_out && earlier(kind, &a, &style) {
            return false;
        }
        link |= kind == Kind::Link;
        let drawn = match kind {
            Kind::Table | Kind::Heading => true,
            Kind::Image => !dot(&a) && !hidden(&style),
            Kind::Drop => ["svg", "video", "canvas"].iter().any(|n| name.eq_ignore_ascii_case(n)),
            Kind::Raw => {
                let from = reader.at;
                reader.skip_raw(name);
                name.eq_ignore_ascii_case("style") && designed_rules(&html[from..reader.at])
            }
            _ => false,
        };
        let ground = a.background.is_some_and(|b| !b.trim().is_empty()) || a.bgcolor.is_some_and(|c| !white(&c.trim().to_ascii_lowercase()));
        let font = name.eq_ignore_ascii_case("font")
            && (a.color.is_some_and(|c| !link && !plain_ink(&c.trim().to_ascii_lowercase())) || a.size.is_some_and(|s| !matches!(s.trim(), "2" | "3" | "-1" | "+0" | "")));
        if drawn || ground || font || designed_style(&style, link) {
            return true;
        }
    }
    false
}

/// Where the mail begins that this one answers.
fn earlier(kind: Kind, a: &Attrs, style: &str) -> bool {
    a.has_class(|c| matches!(c, "gmail_quote" | "yahoo_quoted" | "protonmail_quote"))
        || a.id.is_some_and(|i| i.ends_with("divRplyFwdMsg"))
        || kind == Kind::Quote && a.kind.is_some_and(|k| k.trim().eq_ignore_ascii_case("cite"))
        || kind == Kind::Block && declarations(style).any(|(k, v)| k == "border-top" && v.contains("solid"))
}

fn declarations(style: &str) -> impl Iterator<Item = (&str, &str)> {
    style.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim(), v.trim().trim_end_matches("!important").trim_end()))
}
fn hidden(style: &str) -> bool {
    declarations(style).any(|d| d == ("display", "none"))
}

fn designed_style(style: &str, link: bool) -> bool {
    declarations(style).any(|(k, v)| match k {
        "background" | "background-color" | "background-image" => !white(v),
        "color" => !link && !plain_ink(v),
        "font-size" => !plain_size(v),
        // Word has 7pt for the space behind the number of an item.
        "font" => v.split([' ', '/']).find(|p| p.starts_with(|c: char| c.is_ascii_digit() || c == '.')).is_some_and(|s| s != "7.0pt" && !plain_size(s)),
        _ => false,
    })
}

/// The same for what is in a `<style>`. Outlook has a long one in every mail.
fn designed_rules(css: &str) -> bool {
    let mut css = &*without_comments(css).to_ascii_lowercase();
    loop {
        let Some((head, rest)) = css.split_once('{') else { return css.contains("@import") };
        let Some((block, rest)) = rest.split_once('}') else { return true };
        let head = head.trim_start().trim_start_matches("<!--").trim_start();
        let name = head.trim_end();
        if name.contains("@import") {
            return true;
        }
        if name.starts_with('@') {
            // What fonts there are, how it is printed, how items are counted. All others ask how large a window is and so on.
            if !["@font-face", "@page", "@list"].iter().any(|n| name.starts_with(n)) {
                return true;
            }
        } else {
            let link = name.split(',').map(str::trim).all(|s| s == "a" || s.starts_with("a:") || s.starts_with("a.") || s.contains("hyperlink"));
            if designed_style(block, link) {
                return true;
            }
        }
        css = rest;
    }
}
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some((before, comment)) = rest.split_once("/*") {
        out.push_str(before);
        rest = comment.split_once("*/").map_or("", |c| c.1);
    }
    out + rest
}

/// Red, green, blue, and how much of it: 0 is nothing.
fn colour(v: &str) -> Option<([u8; 3], f32)> {
    if let Some(hex) = v.strip_prefix('#') {
        let d: Vec<u8> = hex.chars().map_while(|c| c.to_digit(16)).take(8).map(|d| d as u8).collect();
        return match d.len() {
            3 | 4 => Some(([d[0] * 17, d[1] * 17, d[2] * 17], d.get(3).map_or(1.0, |a| f32::from(*a)))),
            6 | 8 => Some(([d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5]], d.get(6..8).map_or(1.0, |a| f32::from(a[0] + a[1])))),
            _ => None,
        };
    }
    if let Some(rest) = v.strip_prefix("rgba").or(v.strip_prefix("rgb")) {
        let inside = rest.trim_start().strip_prefix('(')?.split(')').next()?;
        let n: Vec<f32> = inside.split([',', ' ', '/']).filter(|n| !n.is_empty()).map_while(|n| n.trim_end_matches('%').parse().ok()).take(4).collect();
        return (n.len() >= 3 && !inside.split('/').next()?.contains('%')).then(|| ([n[0] as u8, n[1] as u8, n[2] as u8], n.get(3).copied().unwrap_or(1.0)));
    }
    let name = &v[..v.find([' ', '/']).unwrap_or(v.len())];
    let c = match name {
        "white" => 0xff,
        "black" | "windowtext" => 0,
        "gray" | "grey" => 0x80,
        "dimgray" | "dimgrey" => 0x69,
        _ => return None,
    };
    Some(([c; 3], 1.0))
}
/// A ground that nobody sees.
fn white(v: &str) -> bool {
    if v.contains("url(") || v.contains("gradient") || v.contains("image") {
        return false;
    }
    let first = v.split_whitespace().next().unwrap_or("");
    matches!(first, "" | "none" | "transparent" | "inherit" | "initial" | "unset" | "window") || colour(v).is_some_and(|(c, much)| much == 0.0 || c.iter().all(|c| *c >= 0xf8))
}
/// Black or grey, or one that these programs take by themselves: Outlook for answers and links, Gmail for links and what is quoted.
fn plain_ink(v: &str) -> bool {
    const THEIRS: [[u8; 3]; 7] = [[0x1f, 0x49, 0x7d], [0x05, 0x63, 0xc1], [0x95, 0x4f, 0x72], [0x46, 0x78, 0x86], [0x96, 0x60, 0x7d], [0x11, 0x55, 0xcc], [0x50, 0, 0x50]];
    matches!(v, "" | "inherit" | "initial" | "unset" | "currentcolor" | "auto" | "text")
        || colour(v).is_some_and(|(c, _)| {
            let (low, high) = (c.iter().min().copied().unwrap_or(0), c.iter().max().copied().unwrap_or(0));
            high - low <= 24 && high <= 0xa0 || THEIRS.contains(&c)
        })
}
fn plain_size(v: &str) -> bool {
    match number(v) {
        Some((n, "pt")) => (9.0..=12.5).contains(&n),
        Some((n, "px")) => (12.0..=17.0).contains(&n),
        Some((n, "em" | "rem")) => (0.8..=1.15).contains(&n),
        Some((n, "%")) => (80.0..=115.0).contains(&n),
        Some(_) => false,
        None => matches!(v, "" | "small" | "medium" | "inherit" | "initial" | "unset"),
    }
}

// ---- Pictures ----

/// The name of a picture inside the mail, as we look for it.
pub fn cid(name: &str) -> String {
    format!("cid:{}", name.trim().trim_start_matches('<').trim_end_matches('>').to_lowercase())
}
fn unescaped(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |at: usize| b.get(at).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The addresses of the pictures that this HTML has from the web. Neither links nor fonts and styles are among them, nor what is too small
/// to be seen: that only tells the sender who reads.
fn from_web(html: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut add = |raw: &str| {
        if found.len() < MOST_WEB {
            found.extend(web_address(raw));
        }
    };
    let mut reader = Reader { html, at: 0 };
    while let Some(t) = reader.next() {
        let Token::Open(name, a) = t else { continue };
        let kind = kind(name);
        if kind == Kind::Raw {
            let from = reader.at;
            reader.skip_raw(name);
            if name.eq_ignore_ascii_case("style") {
                in_css(&without_comments(&html[from..reader.at]), &mut add);
            }
            continue;
        }
        let style = a.style.map(decoded).unwrap_or_default();
        let drawn = kind == Kind::Image || name.eq_ignore_ascii_case("input") || name.eq_ignore_ascii_case("source");
        if drawn && !unseen(&a, &style.to_ascii_lowercase()) {
            a.src.filter(|s| s.len() <= 4 * MAX_LINK).map(decoded).iter().for_each(|s| add(s));
            a.srcset.map(decoded).iter().for_each(|s| in_set(s, &mut add));
        }
        a.background.filter(|s| s.len() <= 4 * MAX_LINK).map(decoded).iter().for_each(|s| add(s));
        in_css(&style, &mut add);
    }
    found
}

/// Not larger than one point, or not there at all.
fn unseen(a: &Attrs, style: &str) -> bool {
    let of = |key: &str, attr: Option<&str>| {
        let set = declarations(style).filter(|d| d.0 == key).last().map(|d| d.1).or(attr.map(str::trim));
        set.and_then(number).filter(|n| matches!(n.1, "" | "px" | "pt")).map(|n| n.0)
    };
    let (w, h) = (of("width", a.width), of("height", a.height));
    hidden(style) || a.hidden.is_some() || w == Some(0.0) || h == Some(0.0) || w.zip(h).is_some_and(|(w, h)| w <= 1.0 && h <= 1.0)
}

/// `a.png 1x, b.png 2x`, where an address may have a comma in it.
fn in_set(set: &str, add: &mut impl FnMut(&str)) {
    let mut rest = set;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() {
            return;
        }
        let (one, after) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
        let bare = one.trim_end_matches(',');
        rest = if bare.len() < one.len() { after } else { after.split_once(',').map_or("", |a| a.1) };
        add(bare);
    }
}

fn in_css(css: &str, add: &mut impl FnMut(&str)) {
    let small = css.to_ascii_lowercase();
    let other = |begin: usize| {
        let d = small[begin..].trim_start();
        d.starts_with("src") || d.starts_with("@import")
    };
    // Whether this declaration is about a font or another style.
    let (mut at, mut skip) = (0, other(0));
    while let Some(i) = small[at..].find("url(") {
        if let Some(d) = small[at..at + i].rfind([';', '{', '}']) {
            skip = other(at + d + 1);
        }
        let inside = &css[at + i + 4..];
        let start = inside.trim_start();
        let from = css.len() - start.len();
        let (from, end) = match start.chars().next() {
            Some(q @ ('"' | '\'')) => (from + 1, css[from + 1..].find(q)),
            _ => (from, css[from..].find(')')),
        };
        let Some(end) = end else { return };
        if !skip {
            add(&css[from..from + end]);
        }
        at = from + end;
    }
}

/// An address as it is fetched and compared. A browser changes what stands in the HTML a little before it asks, so both go through here.
fn web_address(raw: &str) -> Option<String> {
    if raw.len() > 4 * MAX_LINK {
        return None;
    }
    let raw: String = raw.trim_matches(|c: char| c.is_whitespace() || c.is_control()).chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let raw = raw.split('#').next()?;
    let (way, query) = raw.split_once('?').map_or((raw, None), |(w, q)| (w, Some(q)));
    let way = way.replace('\\', "/");
    let after = |s: &str| way.get(..s.len()).filter(|w| w.eq_ignore_ascii_case(s)).map(|_| &way[s.len()..]);
    let (rest, port) = after("https://").map(|r| (r, ":443")).or_else(|| after("http://").map(|r| (r, ":80"))).or_else(|| after("//").map(|r| (r, ":443")))?;
    let (name, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut steps: Vec<&str> = Vec::new();
    let mut all = path.split('/').peekable();
    while let Some(s) = all.next() {
        let last = all.peek().is_none();
        match &*s.to_ascii_lowercase() {
            "." | "%2e" => steps.extend(last.then_some("")),
            ".." | ".%2e" | "%2e." | "%2e%2e" => {
                steps.pop();
                steps.extend(last.then_some(""));
            }
            _ => steps.push(s),
        }
    }
    let mut out = format!("https://{}/", name.strip_suffix(port).unwrap_or(name).to_ascii_lowercase());
    for c in steps.join("/").chars().chain(query.iter().flat_map(|q| "?".chars().chain(q.chars()))) {
        match c {
            c if c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}') => out.push(c),
            c => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| out.push_str(&format!("%{b:02X}"))),
        }
    }
    host(&out).is_some().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_programs_put_around_plain_writing_is_no_design() {
        const GMAIL: &str = "<div dir=\"ltr\"><div class=\"gmail_default\" style=\"font-family:arial,helvetica,sans-serif;font-size:small\">Boats at noon. <a href=\"https://harbour.example/\" style=\"color:rgb(17,85,204)\" target=\"_blank\">The plan</a></div>\
            <span style=\"color:rgb(34,34,34);background-color:rgb(255,255,255);font-size:13px\">See you</span><br clear=\"all\"><div><font color=\"#888888\">Ola</font></div></div>";
        const WORD: &str = "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head><meta name=Generator content=\"Microsoft Word 15 (filtered medium)\"><style><!--\n/* Font Definitions */\n@font-face\n\t{font-family:\"Cambria Math\";\n\tpanose-1:2 4 5 3 5 4 6 3 2 4;}\n\
            /* Style Definitions */\np.MsoNormal, li.MsoNormal\n\t{margin:0cm;\n\tfont-size:11.0pt;\n\tfont-family:\"Calibri\",sans-serif;}\na:link, span.MsoHyperlink\n\t{mso-style-priority:99;\n\tcolor:#0563C1;\n\ttext-decoration:underline;}\n\
            span.EmailStyle17\n\t{font-family:\"Calibri\",sans-serif;\n\tcolor:windowtext;}\n.MsoChpDefault\n\t{font-size:10.0pt;}\n@page WordSection1\n\t{size:612.0pt 792.0pt;}\n@list l0\n\t{mso-list-id:1;}\n--></style><!--[if gte mso 9]><xml><table></table></xml><![endif]--></head>\
            <body lang=EN-US link=\"#0563C1\" vlink=\"#954F72\"><div class=WordSection1><p class=MsoNormal><span style='font-size:11.0pt;color:#1F497D'>Fine.<o:p></o:p></span></p><p><span style='font:7.0pt \"Times New Roman\"'>&nbsp; </span>One</p></div></body></html>";
        const OUTLOOK: &str = "<html><head><style type=\"text/css\" style=\"display:none;\"> P {margin-top:0;margin-bottom:0;} </style></head><body dir=\"ltr\"><div class=\"elementToProof\" style=\"font-family: Aptos, sans-serif; font-size: 12pt; color: rgb(0, 0, 0);\">Fine.</div></body></html>";
        const APPLE: &str = "<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=utf-8\"></head><body style=\"overflow-wrap: break-word; -webkit-nbsp-mode: space; line-break: after-white-space;\" bgcolor=\"#FFFFFF\">Fine.<br><ul><li>One</li></ul><blockquote type=\"cite\">Boats</blockquote><img width=\"1\" height=\"1\" src=\"https://count.example/o\"></body></html>";
        for (name, html) in [("Gmail", GMAIL), ("Word", WORD), ("Outlook", OUTLOOK), ("Apple", APPLE), ("nothing", "Fine.")] {
            assert!(!designed(html, false), "{name}");
        }
    }

    #[test]
    fn looks_that_say_something_are_a_design() {
        for html in [
            "<table><tr><td>Lamp<td>4</table>",
            "<img src=cid:map>",
            "<h1>Harbour</h1>",
            "<p style='background:#eef'>x",
            "<p style='background:url(https://a.example/b.png)'>x",
            "<body bgcolor=navy>",
            "<body background='https://a.example/b.png'>",
            "<p style='color:#c00'>Late</p>",
            "<font color=red>Late</font>",
            "<font size=5>Late</font>",
            "<p style='font-size:24px'>x",
            "<p style='font:bold 24px/28px Arial'>x",
            "<style>p { color: teal }</style>",
            "<style>@media (max-width:600px) { p { margin:0 } }</style>",
            "<style>@import url(https://a.example/a.css);</style>",
            "<style>p { margin:0 ",
            "<svg></svg>",
            // Not known, so it is not sure.
            "<p style='color:var(--ink)'>x",
        ] {
            assert!(designed(html, false), "{html}");
        }
        let quote = "Fine.<div class=gmail_quote><table><tr><td>Lamp</table></div>";
        assert!(designed(quote, false) && !designed(quote, true), "an earlier mail that is left out");
    }

    #[test]
    fn a_mail_in_an_old_charset_is_read() {
        let read = |bytes: &[u8], name: Option<&str>| letters(bytes.to_vec(), name, true);
        assert_eq!(charset("text/html; format=flowed; CHARSET=\"ISO-8859-1\"").as_deref(), Some("iso-8859-1"));
        assert_eq!(charset("text/html"), None);
        assert_eq!(read(b"Bl\xe5 b\xe5t \x96 80 \x80", Some("iso-8859-1")), "Bl\u{e5} b\u{e5}t \u{2013} 80 \u{20ac}");
        assert_eq!(read(b"\xcf\xf0\xe8\xe2\xe5\xf2", Some("windows-1251")), "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}");
        assert_eq!(read(b"\xf0\xd2\xc9\xd7\xc5\xd4", Some("KOI8-R")), "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}");
        assert_eq!(read(b"\x8d\x60", Some("Shift_JIS")), "\u{6e2f}");
        assert_eq!(read(b"\xb9\xc1", Some("euc-jp")), "\u{6e2f}");
        assert_eq!(read(b"\x1b$B9A\x1b(B", Some("iso-2022-jp")), "\u{6e2f}");
        assert_eq!(read(b"\xb8\xdb", Some("gb2312")), "\u{6e2f}");
        assert_eq!(read(b"<meta charset=windows-1252>\xe9", None), "<meta charset=windows-1252>\u{e9}");
        // Made UTF-8 on the way, whatever it says.
        assert_eq!(read("\u{feff}Bl\u{e5}".as_bytes(), Some("iso-8859-1")), "Bl\u{e5}");
        assert_eq!(read(b"a\xff", Some("utf-8")), "a\u{fffd}");
        assert_eq!(read(b"a\xff", Some("made-up")), "a\u{fffd}");
        assert_eq!(read(b"", None), "");
    }

    #[test]
    fn pictures_from_the_web_are_found_as_a_browser_asks_for_them() {
        let html = "<style>/* url(https://no.example/0) */ @import url('https://no.example/1'); @font-face { src: url(https://no.example/2), url(https://no.example/3) } .a { background: #fff url( \"https://a.example/ground.png\" ) }</style>\
            <a href='https://no.example/4'><img src='HTTP://A.example:80/b c.png?x=1&amp;y=2#z'></a><img src='//b.example' srcset='https://b.example/1,2.png 1x,https://b.example/3.png 2x'>\
            <td background='https://c.example/x/./../y.png' style='background-image:url(&quot;https://c.example/z.png&quot;)'>\
            <img src='https://no.example/5' width=1 height=1><img src='https://no.example/6' style='width:1px;height:1px'><img src='https://no.example/7' hidden><img src='https://d.example/line.png' width=600 height=1>\
            <img src='https://192.168.0.1/no.png'><img src='https://box.local/no.png'><img src='file:///C:/no.png'><img src='cid:logo'><img src='https://e.example:8080/no.png'><!-- <img src='https://no.example/8'> -->";
        let found: Vec<String> = from_web(html).into_iter().collect();
        assert_eq!(
            found,
            [
                "https://a.example/b%20c.png?x=1&y=2",
                "https://a.example/ground.png",
                "https://b.example/",
                "https://b.example/1,2.png",
                "https://b.example/3.png",
                "https://c.example/y.png",
                "https://c.example/z.png",
                "https://d.example/line.png",
            ]
        );
        // What comes out stays the same when it goes in again.
        assert!(found.iter().all(|a| web_address(a).as_ref() == Some(a)));
        assert_eq!(web_address("https://a.example/it's?q=\u{e5}").as_deref(), Some("https://a.example/it%27s?q=%C3%A5"));
    }

    #[test]
    fn pieces_fit_and_end_between_letters() {
        let html = format!("<p>{}</p>", "\"\u{6e2f}\n\u{1}".repeat(300_000));
        let (mut at, mut all, mut count) = (0, String::new(), 0);
        loop {
            let p = piece(&html, at).unwrap();
            assert!(serde_json::to_vec(&p).unwrap().len() <= MAX_PAGE_PIECE);
            all.push_str(&p.html);
            count += 1;
            let Some(n) = p.next else { break };
            assert!(n as usize > at);
            at = n as usize;
        }
        assert!(all == html && count > 2);
        assert!(piece("\u{6e2f}", 1).is_none() && piece("a", 1).is_none() && piece("a", 9).is_none());
        assert_eq!(piece("", 0), Some(PageText { html: String::new(), next: None }));
        assert_eq!([&b""[..], b"a", b"ab", b"abc", &[0xfb, 0xff]].map(base64), ["", "YQ==", "YWI=", "YWJj", "+/8="]);

        let bytes = [&b"GIF89a"[..], &vec![7u8; 1_500_000]].concat();
        let one = picture(&bytes, 0).unwrap();
        assert!(serde_json::to_vec(&one).unwrap().len() <= MAX_PAGE_PIECE && one.kind == "image/gif");
        assert!(picture(&bytes, one.next.unwrap() as usize).is_some() && picture(&bytes, 1).is_none() && picture(b"<svg>", 0).is_none());
    }

    #[test]
    fn hostile_html_is_looked_at_soon() {
        let big = |s: &str| s.repeat(2_000_000 / s.len());
        let began = std::time::Instant::now();
        for s in [
            big("<"),
            big("<img src='https://a.example/"),
            format!("<style>{}", big("url( ")),
            format!("<style>{}", big("url()")),
            format!("<style>{}", big("a{b:c}")),
            format!("<style>{}", big("/*")),
            format!("<p style=\"{}\">", big("url(a);")),
            format!("<img srcset='{}'>", big("https://a.example/a ,")),
            format!("<img srcset='{}'>", big(", ")),
            format!("<p style=\"{}\">", big("width:1px;")),
            big("charset="),
        ] {
            designed(&s, false);
            assert!(from_web(&s).len() <= MOST_WEB);
            designed_rules(&s);
            in_css(&s, &mut |_| ());
        }
        assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
    }
}
