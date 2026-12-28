//! The HTML of a mail as text that can be read in a narrow column, with the places of its links.
//!
//! Mails come from anybody, so nothing here trusts them: no step depends on how deep something is nested, everything is read once from
//! front to back, and what comes out is limited. Three parts: [`Reader`] finds tags, [`Flow`] knows what they mean, and [`Out`] puts
//! down letters with the space between them.

use mantel_protocol::item::{host, ProseLink, MAX_LINK, MAX_PROSE_LINKS};
use std::collections::HashMap;
use std::sync::OnceLock;

/// Characters. More than a person reads, and more than the bar takes.
pub const MAX: usize = 60_000;
/// Elements that are open at the same time. Those further in are read, but do not count for how it looks.
const DEEP: usize = 256;
/// A cell with more than this is no cell of a table of data.
const CELL: usize = 60;
const NONE: usize = usize::MAX;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    pub links: Vec<ProseLink>,
    /// Text of an earlier mail was in it, and is not in `text`.
    pub left_out: bool,
}

/// Only in a `reply` is an earlier mail left out. Elsewhere it is nowhere else to be read.
pub fn from_html(html: &str, reply: bool) -> Text {
    let mut flow = Flow { reply, ..Flow::default() };
    let mut reader = Reader { html, at: 0 };
    while let Some(t) = reader.next() {
        match t {
            Token::Text(t) => flow.text(t),
            Token::Open(name, a) => match kind(name) {
                Kind::Raw => reader.skip_raw(name),
                k => flow.open(name, k, &a),
            },
            Token::Close(name) => flow.close(name),
        }
        if flow.out.full {
            break;
        }
    }
    flow.end()
}

// ---- Tags ----

enum Token<'a> {
    Text(&'a str),
    Open(&'a str, Attrs<'a>),
    Close(&'a str),
}

/// The ones that say something here, as they stand in the source.
#[derive(Default)]
struct Attrs<'a> {
    href: Option<&'a str>,
    alt: Option<&'a str>,
    style: Option<&'a str>,
    class: Option<&'a str>,
    id: Option<&'a str>,
    kind: Option<&'a str>,
    width: Option<&'a str>,
    height: Option<&'a str>,
    start: Option<&'a str>,
    value: Option<&'a str>,
    hidden: Option<&'a str>,
}
impl<'a> Attrs<'a> {
    fn put(&mut self, name: &str, value: &'a str) {
        let all = [
            ("href", &mut self.href),
            ("alt", &mut self.alt),
            ("style", &mut self.style),
            ("class", &mut self.class),
            ("id", &mut self.id),
            ("type", &mut self.kind),
            ("width", &mut self.width),
            ("height", &mut self.height),
            ("start", &mut self.start),
            ("value", &mut self.value),
            ("hidden", &mut self.hidden),
        ];
        // The first one counts.
        if let Some((_, to)) = all.into_iter().find(|a| a.0.eq_ignore_ascii_case(name)) {
            to.get_or_insert(value);
        }
    }
    fn has_class(&self, f: impl Fn(&str) -> bool) -> bool {
        self.class.is_some_and(|c| c.split_ascii_whitespace().any(f))
    }
}

struct Reader<'a> {
    html: &'a str,
    at: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

impl<'a> Reader<'a> {
    fn byte(&self, at: usize) -> Option<u8> {
        self.html.as_bytes().get(at).copied()
    }
    /// The next place from `from` with one of these letters, or the end.
    fn find(&self, from: usize, f: impl Fn(u8) -> bool) -> usize {
        self.html.as_bytes()[from..].iter().position(|b| f(*b)).map_or(self.html.len(), |i| from + i)
    }
    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            let at = self.at;
            if self.byte(at)? == b'<' {
                match self.byte(at + 1) {
                    Some(b) if b.is_ascii_alphabetic() => return self.tag(at + 1).map(|(name, a)| Token::Open(name, a)),
                    Some(b'/') => match self.byte(at + 2) {
                        Some(b) if b.is_ascii_alphabetic() => return self.tag(at + 2).map(|(name, _)| Token::Close(name)),
                        Some(_) => {
                            self.past(at + 2, ">");
                            continue;
                        }
                        None => {}
                    },
                    Some(b'!') if self.html[at..].starts_with("<!--") => {
                        // These two are whole comments.
                        match &self.html[at + 4..] {
                            s if s.starts_with('>') => self.at = at + 5,
                            s if s.starts_with("->") => self.at = at + 6,
                            _ => self.past(at + 4, "-->"),
                        }
                        continue;
                    }
                    // What Outlook writes: <![if !mso]>, <?xml ...>.
                    Some(b'!' | b'?') => {
                        self.past(at + 2, ">");
                        continue;
                    }
                    _ => {}
                }
            }
            self.at = self.find(at + 1, |b| b == b'<');
            return Some(Token::Text(&self.html[at..self.at]));
        }
    }
    /// Without an end it goes to the end of all, as in a browser. So nothing is read twice.
    fn past(&mut self, from: usize, end: &str) {
        self.at = self.html[from..].find(end).map_or(self.html.len(), |i| from + i + end.len());
    }
    /// The name, and what is in the tag. None if it never ends: then there is nothing behind it either.
    fn tag(&mut self, from: usize) -> Option<(&'a str, Attrs<'a>)> {
        let html = self.html;
        let mut at = self.find(from, |b| is_space(b) || b == b'/' || b == b'>');
        let name = &html[from..at];
        let mut attrs = Attrs::default();
        // For every way out before the end.
        self.at = html.len();
        loop {
            at = self.find(at, |b| !is_space(b) && b != b'/');
            if self.byte(at)? == b'>' {
                self.at = at + 1;
                return Some((name, attrs));
            }
            let start = at;
            at = self.find(at + 1, |b| is_space(b) || matches!(b, b'/' | b'>' | b'='));
            let name = &html[start..at];
            let is = self.find(at, |b| !is_space(b));
            let mut value = "";
            if self.byte(is) == Some(b'=') {
                let from = self.find(is + 1, |b| !is_space(b));
                match self.byte(from)? {
                    q @ (b'"' | b'\'') => {
                        let end = self.find(from + 1, |b| b == q);
                        value = &html[from + 1..end.max(from + 1)];
                        at = end + 1;
                        self.byte(end)?;
                    }
                    _ => {
                        at = self.find(from, |b| is_space(b) || b == b'>');
                        value = &html[from..at];
                    }
                }
            }
            attrs.put(name, value);
        }
    }
    /// What is in there is no HTML.
    fn skip_raw(&mut self, name: &str) {
        let bytes = self.html.as_bytes();
        loop {
            self.at = self.find(self.at, |b| b == b'<');
            let Some(b) = self.byte(self.at + 1) else { return self.at = bytes.len() };
            let end = self.at + 2 + name.len();
            if b == b'/' && bytes.get(self.at + 2..end).is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes())) && self.byte(end).is_none_or(|b| !b.is_ascii_alphanumeric()) {
                return;
            }
            self.at += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Paragraph,
    Heading,
    Block,
    Item,
    List,
    Table,
    Row,
    Cell,
    Quote,
    Pre,
    Link,
    Image,
    Break,
    Rule,
    Head,
    Body,
    Sup,
    /// Left out with all that is in it.
    Drop,
    /// The same, and there are no tags in it.
    Raw,
    /// Has no end and shows nothing.
    Empty,
    Inline,
}
impl Kind {
    fn ends_paragraph(self) -> bool {
        use Kind::*;
        matches!(self, Paragraph | Heading | Block | Item | List | Table | Quote | Pre | Rule)
    }
    fn is_empty(self) -> bool {
        matches!(self, Kind::Image | Kind::Break | Kind::Rule | Kind::Empty)
    }
}

fn kind(name: &str) -> Kind {
    let mut small = [0u8; 12];
    let Some(to) = small.get_mut(..name.len()) else { return Kind::Inline };
    to.copy_from_slice(name.as_bytes());
    to.make_ascii_lowercase();
    match &*to {
        b"p" => Kind::Paragraph,
        b"h1" | b"h2" | b"h3" | b"h4" | b"h5" | b"h6" => Kind::Heading,
        b"div" | b"section" | b"article" | b"header" | b"footer" | b"main" | b"nav" | b"aside" | b"address" | b"figure" | b"figcaption" | b"center" | b"form" | b"fieldset" | b"legend" | b"dl"
        | b"dt" | b"dd" | b"caption" | b"details" | b"summary" => Kind::Block,
        b"li" => Kind::Item,
        b"ul" | b"ol" | b"menu" | b"dir" => Kind::List,
        b"table" => Kind::Table,
        b"tr" => Kind::Row,
        b"td" | b"th" => Kind::Cell,
        b"blockquote" => Kind::Quote,
        b"pre" | b"listing" => Kind::Pre,
        b"a" => Kind::Link,
        b"img" | b"image" => Kind::Image,
        b"br" => Kind::Break,
        b"hr" => Kind::Rule,
        b"head" => Kind::Head,
        b"body" | b"html" => Kind::Body,
        b"sup" => Kind::Sup,
        b"select" | b"datalist" | b"template" | b"svg" | b"math" | b"xml" | b"audio" | b"video" | b"canvas" | b"map" => Kind::Drop,
        b"script" | b"style" | b"title" | b"textarea" | b"xmp" | b"iframe" | b"noembed" | b"noframes" => Kind::Raw,
        b"meta" | b"link" | b"base" | b"input" | b"area" | b"col" | b"embed" | b"param" | b"source" | b"track" | b"wbr" | b"bgsound" | b"frame" | b"keygen" => Kind::Empty,
        _ => Kind::Inline,
    }
}
/// Tells names apart well enough to find the start that belongs to an end.
fn key(name: &str) -> u64 {
    name.bytes().take(8).fold(name.len() as u64, |k, b| (k << 7) ^ u64::from(b.to_ascii_lowercase()))
}

// ---- Styles ----

/// What a `style` says that matters for text.
#[derive(Default)]
struct Css {
    none: bool,
    flat: bool,
    clipped: bool,
    clear: bool,
    unseen: Option<bool>,
    tiny: Option<bool>,
    block: Option<bool>,
    /// Beside the others, with room between them.
    aside: bool,
    pre: Option<bool>,
    bare: bool,
    above: bool,
    below: bool,
    /// Not larger than a dot.
    dot: bool,
    /// A line above and none around, as Outlook has it before an earlier mail.
    line: bool,
}

/// The number at the front, and its unit.
fn number(v: &str) -> Option<(f32, &str)> {
    let end = v.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+')).unwrap_or(v.len());
    Some((v[..end].parse().ok()?, v[end..].trim()))
}
fn nought(v: &str) -> bool {
    number(v).is_some_and(|n| n.0 == 0.0)
}
/// Whether letters of this size cannot be seen. None: as large as around it.
fn tiny(v: &str) -> Option<bool> {
    match number(v) {
        Some((n, "em" | "%" | "ex")) if n != 0.0 => None,
        Some((n, "rem" | "vw" | "vh")) if n != 0.0 => Some(false),
        Some((n, _)) => Some(n <= 1.0),
        None => (!matches!(v, "inherit" | "larger" | "smaller" | "unset")).then_some(false),
    }
}

fn css(style: &str) -> Css {
    let mut c = Css::default();
    let small = decoded(style).to_ascii_lowercase();
    let (mut low, mut hidden) = (false, false);
    // Later ones win.
    for d in small.split(';') {
        let Some((k, v)) = d.split_once(':') else { continue };
        let v = v.trim();
        let v = v.strip_suffix("!important").unwrap_or(v).trim();
        match k.trim() {
            "display" => {
                c.none = v == "none";
                c.aside = v.starts_with("inline-");
                c.block = match v {
                    "inline" => Some(false),
                    "block" | "flex" | "grid" | "table" | "list-item" => Some(true),
                    _ => None,
                };
            }
            "visibility" => c.unseen = Some(matches!(v, "hidden" | "collapse")),
            "font-size" => c.tiny = tiny(v),
            // The size stands before the height of the line and the name.
            "font" => c.tiny = Some(v.split([' ', '/']).find(|p| p.starts_with(|c: char| c.is_ascii_digit() || c == '.')).and_then(tiny) == Some(true)),
            "max-height" => c.clipped = nought(v),
            "height" => {
                low = nought(v);
                c.dot |= number(v).is_some_and(|n| n.0 <= 3.0 && matches!(n.1, "" | "px" | "pt"));
            }
            "width" => c.dot |= number(v).is_some_and(|n| n.0 <= 3.0 && matches!(n.1, "" | "px" | "pt")),
            "overflow" => hidden = v == "hidden",
            "opacity" => c.clear = nought(v),
            "white-space" => c.pre = Some(v.starts_with("pre") || v == "break-spaces"),
            "list-style" | "list-style-type" => c.bare = v.split_whitespace().any(|v| v == "none"),
            "margin" => {
                let mut all = v.split_whitespace();
                let top = all.next().unwrap_or("");
                (c.above, c.below) = (nought(top), nought(all.nth(1).unwrap_or(top)));
            }
            "margin-top" => c.above = nought(v),
            "margin-bottom" => c.below = nought(v),
            "border-top" => c.line = v.contains("solid"),
            _ => {}
        }
    }
    c.flat = c.above && c.below;
    c.clipped |= low && hidden;
    c
}

// ---- Letters ----

/// Takes no room, or changes the order of what is around it. None of it belongs into what a person is to judge by reading.
fn invisible(c: char) -> bool {
    matches!(c, '\0'..='\x1f' | '\x7f'..='\u{9f}' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{e000}'..='\u{f8ff}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffc}'
        | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{10ffff}')
}
fn wide_space(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}
/// Joiners hold pictures of several people together, and shape letters in some languages. Between Latin ones they only hide.
fn joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}
fn joins(c: char) -> bool {
    c >= '\u{600}' || variant(c)
}
/// Says whether the sign before it is a picture.
fn variant(c: char) -> bool {
    matches!(c, '\u{fe0e}' | '\u{fe0f}')
}
fn has_variant(c: char) -> bool {
    !variant(c) && (c >= '\u{a9}' || c.is_ascii_digit() || matches!(c, '#' | '*'))
}

/// A place in the text that is there so far.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mark {
    byte: usize,
    char: usize,
}

struct Anchor {
    number: u32,
    link: String,
    from: Option<Mark>,
}

struct Out {
    text: String,
    chars: usize,
    links: Vec<ProseLink>,
    full: bool,
    last: char,
    /// Not written yet, because it depends on whether something follows: new lines, spaces, the end of a cell, a joiner.
    breaks: u8,
    spaces: u8,
    cell: bool,
    joiner: Option<char>,
    /// There was a space that a browser keeps on a line of its own.
    blank: bool,
    /// What a new line begins with.
    quoted: u8,
    indent: u8,
    marker: Option<String>,
    pre: bool,
    link: Option<Anchor>,
    /// Counts what can be seen, for whoever wants to know whether something came.
    seen: usize,
}
impl Default for Out {
    fn default() -> Self {
        Out {
            text: String::new(),
            chars: 0,
            links: vec![],
            full: false,
            last: ' ',
            breaks: 0,
            spaces: 0,
            cell: false,
            joiner: None,
            blank: false,
            quoted: 0,
            indent: 0,
            marker: None,
            pre: false,
            link: None,
            seen: 0,
        }
    }
}

impl Out {
    fn here(&self) -> Mark {
        Mark { byte: self.text.len(), char: self.chars }
    }
    fn raw(&mut self, c: char) {
        if self.chars >= MAX {
            self.full = true;
            return;
        }
        self.text.push(c);
        self.chars += 1;
        self.last = c;
    }
    fn raws(&mut self, s: &str) {
        s.chars().for_each(|c| self.raw(c));
    }
    /// A letter that can be seen, and before it all that was waiting for one.
    fn put(&mut self, c: char) {
        let start = self.breaks > 0 || self.text.is_empty();
        if start {
            if !self.text.is_empty() {
                (0..self.breaks).for_each(|_| self.raw('\n'));
            }
            (0..self.quoted).for_each(|_| self.raws("> "));
            let marker = self.marker.take();
            if self.indent > 0 {
                (1..self.indent).for_each(|_| self.raws("  "));
                self.raws(marker.as_deref().unwrap_or("  "));
            }
            if self.pre {
                (0..self.spaces).for_each(|_| self.raw(' '));
            }
        } else if self.cell {
            self.raws(if self.last == ':' { " " } else { " · " });
        } else if self.spaces > 0 {
            (0..self.spaces).for_each(|_| self.raw(' '));
        } else if let Some(j) = self.joiner.filter(|_| joins(self.last) && joins(c)) {
            self.raw(j);
        }
        (self.breaks, self.spaces, self.cell, self.joiner, self.blank) = (0, 0, false, None, false);
        let here = self.here();
        if let Some(l) = &mut self.link {
            l.from.get_or_insert(here);
        }
        self.raw(c);
        self.seen += 1;
    }
    /// Any letter of a mail.
    fn letter(&mut self, c: char) {
        match c {
            '\n' if self.pre => self.line(),
            '\r' if self.pre => {}
            ' ' if self.pre => self.spaces = (self.spaces + 1).min(40),
            '\t' if self.pre => self.spaces = (self.spaces + 4).min(40),
            ' ' | '\t' | '\n' | '\r' | '\x0c' => self.spaces = self.spaces.max(1),
            '\u{2028}' | '\u{2029}' => self.line(),
            c if wide_space(c) => {
                self.spaces = if self.pre { (self.spaces + 1).min(40) } else { 1 };
                self.blank |= self.breaks > 0;
            }
            c if joiner(c) => self.joiner = Some(c),
            c if variant(c) => {
                if self.breaks == 0 && self.spaces == 0 && !self.cell && has_variant(self.last) {
                    self.raw(c);
                }
            }
            c if invisible(c) => {}
            c => self.put(c),
        }
    }
    /// As `<br>`: the second one in a row makes an empty line.
    fn line(&mut self) {
        self.breaks = if self.breaks == 0 { 1 } else { 2 };
        self.spaces = 0;
    }
    /// At least so many. In a row, the larger one counts.
    fn apart(&mut self, breaks: u8) {
        if breaks > 0 {
            self.breaks = self.breaks.max(breaks);
            (self.spaces, self.cell) = (0, false);
        }
    }
}

// ---- What tags mean ----

/// What holds for everything inside of an element.
#[derive(Clone, Copy, Default)]
struct State {
    /// It and all in it is not there.
    gone: bool,
    /// These two can be taken back further in.
    unseen: bool,
    tiny: bool,
    pre: bool,
    quoted: u8,
    /// How many earlier mails this is in.
    within: u8,
}

#[derive(Clone, Copy, Default)]
struct List {
    depth: u8,
    next: Option<i64>,
    bare: bool,
}

#[derive(Clone, Copy, Default)]
struct RowState {
    from: usize,
    /// A cell in it has more than a few words.
    long: bool,
    /// Several of them have something in them, so it is a line of data unless it is long.
    several: bool,
}

/// How an earlier mail is marked.
#[derive(Clone, Copy, PartialEq)]
enum Earlier {
    No,
    /// By a class of its own.
    Class,
    /// `type=cite`, which also stands around parts that somebody answers one by one.
    Cite,
    /// The line of Outlook, below which there are lines about it.
    Line,
}

/// How far a mail is in what Gmail puts around all that it quotes. Who answers line by line writes in there, too.
#[derive(Clone, Copy, PartialEq)]
enum Between {
    No,
    Begun,
    /// A quote in it has ended.
    Quoted,
    /// There are words behind that quote, so all of it is needed.
    Answered,
}

struct Element {
    key: u64,
    kind: Kind,
    before: State,
    after: u8,
    aside: bool,
    earlier: Earlier,
    /// Where it begins.
    from: Mark,
    seen: usize,
    link: u32,
    fresh: usize,
    row: RowState,
    list: List,
}

struct Cut {
    at: Mark,
    /// Whatever follows belongs to the earlier mail as well.
    all: bool,
}

struct Flow {
    out: Out,
    stack: Vec<Element>,
    /// How many are open beyond [`DEEP`].
    over: usize,
    state: State,
    list: List,
    row: RowState,
    /// Where the innermost cell or item begins. While nothing is in it, new lines are not wanted.
    fresh: usize,
    links: u32,
    /// The last link that got a name from us.
    nameless: String,
    /// A block has ended the paragraph around a link that had no words yet, so they are still to come. How many elements were open then.
    loose: Option<usize>,
    /// Such a block is just beginning.
    keep: bool,
    reply: bool,
    between: Between,
    cut: Option<Cut>,
}
impl Default for Flow {
    fn default() -> Self {
        Flow {
            out: Out::default(),
            stack: vec![],
            over: 0,
            state: State::default(),
            list: List::default(),
            row: RowState::default(),
            fresh: NONE,
            links: 0,
            nameless: String::new(),
            loose: None,
            keep: false,
            reply: false,
            between: Between::No,
            cut: None,
        }
    }
}

impl Flow {
    fn apart(&mut self, breaks: u8) {
        if self.out.chars != self.fresh {
            self.out.apart(breaks);
        }
    }
    fn set(&mut self, state: State) {
        self.state = state;
        (self.out.pre, self.out.quoted) = (state.pre, state.quoted);
        self.out.indent = if self.list.bare { self.list.depth.saturating_sub(1) } else { self.list.depth }.min(4);
    }
    /// A letter of the mail, or of a name for something in it.
    fn letter(&mut self, c: char) {
        let line = matches!(c, '\u{2028}' | '\u{2029}') || c == '\n' && self.state.pre;
        if line && self.out.chars == self.fresh {
            return;
        }
        let before = self.out.seen;
        self.out.letter(c);
        if self.out.seen == before {
            return;
        }
        if self.state.within == 1 && self.between == Between::Quoted {
            self.between = Between::Answered;
        }
        // An answer below an earlier mail makes no sense without it.
        let answer = self.state.within == 0 || self.state.within == 1 && self.between == Between::Answered;
        if answer && self.cut.as_ref().is_some_and(|c| !c.all) {
            self.cut = None;
        }
    }

    fn text(&mut self, s: &str) {
        let st = self.state;
        if st.gone {
            return;
        }
        if st.unseen || st.tiny {
            // It still keeps words apart.
            if s.bytes().any(is_space) {
                self.out.spaces = self.out.spaces.max(1);
            }
            return;
        }
        decode(s, false, &mut |c| {
            self.letter(c);
            !self.out.full
        });
    }

    fn open(&mut self, name: &str, kind: Kind, a: &Attrs) {
        if kind.ends_paragraph() {
            self.keep = true;
            self.end_open(|k| k == Kind::Paragraph, |k| matches!(k, Kind::Cell | Kind::Table | Kind::Item));
            self.keep = false;
        }
        match kind {
            Kind::Item => self.end_open(|k| k == Kind::Item, |k| matches!(k, Kind::List | Kind::Cell)),
            Kind::Cell => self.end_open(|k| k == Kind::Cell, |k| k == Kind::Table),
            Kind::Row => {
                self.end_open(|k| k == Kind::Cell, |k| k == Kind::Table);
                self.end_open(|k| k == Kind::Row, |k| k == Kind::Table);
            }
            // Links are never in each other.
            Kind::Link => self.end_link(),
            _ => {}
        }
        // Whoever forgets to end the head has begun with the rest.
        if !matches!(kind, Kind::Empty | Kind::Drop | Kind::Inline | Kind::Head) {
            self.end_open(|k| k == Kind::Head, |k| k != Kind::Head);
        }
        if kind == Kind::Empty {
            return;
        }
        let css = a.style.map(css).unwrap_or_default();
        let mut state = self.state;
        state.gone |= css.none || css.clipped || css.clear || a.hidden.is_some() || matches!(kind, Kind::Drop | Kind::Head);
        state.unseen = css.unseen.unwrap_or(state.unseen);
        state.tiny = css.tiny.unwrap_or(state.tiny);
        state.pre = css.pre.unwrap_or(state.pre || kind == Kind::Pre);
        match kind {
            _ if kind.is_empty() && state.gone => return,
            Kind::Image => {
                if !state.unseen && !css.dot {
                    self.image(a);
                }
                return;
            }
            Kind::Break => {
                if self.out.chars != self.fresh {
                    self.out.line();
                }
                return;
            }
            Kind::Rule => return self.apart(2),
            _ => {}
        }
        let flat = css.flat || a.has_class(|c| c.starts_with("Mso"));
        let breaks = match kind {
            Kind::Paragraph if flat => 1,
            Kind::List if self.list.depth > 0 => 1,
            _ if css.block == Some(false) && !matches!(kind, Kind::Table | Kind::Row | Kind::Cell) => 0,
            Kind::Paragraph | Kind::Heading | Kind::List | Kind::Quote | Kind::Pre => 2,
            Kind::Block | Kind::Item | Kind::Table | Kind::Row => 1,
            Kind::Inline | Kind::Link if css.block == Some(true) => 1,
            _ => 0,
        };
        if self.stack.len() >= DEEP {
            self.over += 1;
            if !state.gone {
                self.apart(breaks);
            }
            return;
        }
        let mut e = Element {
            key: key(name),
            kind,
            before: self.state,
            after: breaks,
            aside: css.aside && !matches!(kind, Kind::Table | Kind::Row | Kind::Cell),
            earlier: Earlier::No,
            from: self.out.here(),
            seen: self.out.seen,
            link: 0,
            fresh: self.fresh,
            row: self.row,
            list: self.list,
        };
        if state.gone {
            // Nothing of it is there, so it needs no more than its end.
            e.kind = if kind == Kind::Head { kind } else { Kind::Inline };
            (e.after, e.aside) = (0, false);
            // But a cell still ends a cell.
            if matches!(kind, Kind::Cell | Kind::Row | Kind::Table | Kind::Item | Kind::List | Kind::Paragraph) {
                e.kind = kind;
            }
            self.stack.push(e);
            return self.set(state);
        }
        self.apart(breaks);
        // A heading in a cell of its own is told from the part above it only by an empty line.
        if kind == Kind::Heading && breaks == 2 && self.out.chars == self.fresh && self.out.chars == self.row.from && self.out.breaks > 0 {
            self.out.breaks = 2;
        }
        if e.aside {
            self.out.spaces = self.out.spaces.max(1);
        }
        match kind {
            Kind::Link => {
                self.links += 1;
                e.link = self.links;
                if let Some(link) = a.href.and_then(address).filter(|_| self.out.links.len() < MAX_PROSE_LINKS) {
                    self.out.link = Some(Anchor { number: self.links, link, from: None });
                }
            }
            Kind::Quote => state.quoted = (state.quoted + 1).min(3),
            Kind::List => {
                // Below the words that it belongs to.
                if self.list.depth > 0 {
                    self.out.breaks = self.out.breaks.min(1);
                }
                let ordered = name.eq_ignore_ascii_case("ol");
                let start = a.start.and_then(|s| s.trim().parse::<i32>().ok()).unwrap_or(1);
                self.list = List { depth: (self.list.depth + 1).min(100), next: ordered.then_some(start.into()), bare: css.bare };
            }
            Kind::Item => {
                self.fresh = self.out.chars;
                if let (Some(n), Some(v)) = (&mut self.list.next, a.value.and_then(|v| v.trim().parse::<i32>().ok())) {
                    *n = v.into();
                }
                let bare = self.list.bare || css.bare;
                self.out.marker = match &mut self.list.next {
                    _ if bare => None,
                    Some(n) => {
                        *n += 1;
                        Some(format!("{}. ", *n - 1))
                    }
                    None => Some("• ".into()),
                };
                // One without a list has a point, too.
                self.list.depth = self.list.depth.max(1);
            }
            Kind::Row => self.row = RowState { from: self.out.chars, ..RowState::default() },
            Kind::Cell => {
                if self.out.chars > self.row.from {
                    self.row.several = true;
                    (self.out.breaks, self.out.cell) = if self.row.long { (2, false) } else { (0, true) };
                    self.out.spaces = 0;
                }
                self.fresh = self.out.chars;
            }
            Kind::Sup if self.out.last.is_ascii_digit() => self.out.spaces = self.out.spaces.max(1),
            _ => {}
        }
        let cited = kind == Kind::Quote && a.kind.is_some_and(|k| k.trim().eq_ignore_ascii_case("cite"));
        // In a quote it is from a mail before that one, and answers may still follow.
        if state.within == 0 && a.id.is_some_and(|i| i.ends_with("divRplyFwdMsg")) {
            self.earlier(e.from, true);
        } else if a.has_class(|c| matches!(c, "gmail_quote" | "yahoo_quoted" | "protonmail_quote")) {
            // Gmail's button for a quote gives the same class to one that somebody makes by hand.
            e.earlier = if kind == Kind::Quote { Earlier::Cite } else { Earlier::Class };
        } else if cited {
            e.earlier = Earlier::Cite;
        } else if kind == Kind::Block && css.line {
            e.earlier = Earlier::Line;
        }
        if matches!(e.earlier, Earlier::Class | Earlier::Cite) {
            if state.within == 0 {
                // Yahoo has the earlier mail itself in there, and nobody can say whose words those are.
                let around = e.earlier == Earlier::Class && !a.has_class(|c| c == "yahoo_quoted");
                self.between = if around { Between::Begun } else { Between::No };
            }
            state.within = state.within.saturating_add(1);
        }
        self.stack.push(e);
        self.set(state);
    }

    fn close(&mut self, name: &str) {
        let kind = kind(name);
        match kind {
            Kind::Break => {
                if !self.state.gone && self.out.chars != self.fresh {
                    self.out.line();
                }
                return;
            }
            // What stands behind the end still belongs to it.
            Kind::Body => return,
            _ if kind.is_empty() => return,
            _ => {}
        }
        if self.over > 0 {
            self.over -= 1;
            if kind.ends_paragraph() && !self.state.gone {
                self.apart(1);
            }
            return;
        }
        if kind == Kind::Link && self.loose.is_some() {
            return self.end_link();
        }
        let key = key(name);
        let wall = |k: Kind| match kind {
            Kind::Table => false,
            Kind::Row | Kind::Cell => k == Kind::Table,
            _ => k == Kind::Cell,
        };
        let found = self.stack.iter().rposition(|e| e.key == key || wall(e.kind)).filter(|i| self.stack[*i].key == key);
        if let Some(i) = found {
            self.end_from(i);
        }
    }
    /// Ends the innermost of this kind with all in it, if there is none of the others before it.
    fn end_open(&mut self, which: impl Fn(Kind) -> bool, wall: impl Fn(Kind) -> bool) {
        if self.over > 0 {
            return;
        }
        if let Some(i) = self.stack.iter().rposition(|e| which(e.kind) || wall(e.kind)).filter(|i| which(self.stack[*i].kind)) {
            self.end_from(i);
        }
    }
    fn end_from(&mut self, i: usize) {
        while self.stack.len() > i {
            let Some(e) = self.stack.pop() else { return };
            self.ended(&e);
        }
    }

    fn ended(&mut self, e: &Element) {
        let at = self.stack.len();
        if self.loose.is_some_and(|l| at < l) {
            // Not further than the cell or item that the link began in.
            if matches!(e.kind, Kind::Cell | Kind::Item) {
                self.end_link();
            } else {
                self.loose = Some(at);
            }
        }
        if !self.state.gone {
            let some = self.out.chars > e.from.char;
            match e.kind {
                Kind::Link if self.keep && self.out.link.as_ref().is_some_and(|l| l.number == e.link && l.from.is_none()) => self.loose = Some(at),
                Kind::Link if self.out.link.as_ref().is_some_and(|l| l.number == e.link) => self.end_link(),
                Kind::Quote if e.earlier != Earlier::No && e.before.within == 1 && self.between == Between::Begun && self.out.seen > e.seen => self.between = Between::Quoted,
                Kind::Item => {
                    self.fresh = e.fresh;
                    // The number of the next one, and nothing else.
                    self.list.depth = e.list.depth;
                    self.out.marker = None;
                    if some {
                        // Items stay together, also those with paragraphs.
                        self.out.apart(1);
                        self.out.breaks = 1;
                    }
                }
                Kind::Cell => {
                    self.fresh = e.fresh;
                    self.row.long |= some && (self.out.chars - e.from.char > CELL || self.out.text[e.from.byte..].trim_start_matches('\n').contains('\n'));
                }
                Kind::Row => {
                    self.apart(if self.row.long { 2 } else { 1 });
                    if self.row.several && !self.row.long {
                        self.out.breaks = self.out.breaks.min(1);
                    }
                    self.out.cell = false;
                    self.row = e.row;
                }
                Kind::List => self.list = e.list,
                _ => {}
            }
            if self.out.blank && matches!(e.kind, Kind::Paragraph | Kind::Block) && self.out.breaks > 0 && self.out.chars != self.fresh {
                (self.out.breaks, self.out.blank) = (2, false);
            }
            self.apart(e.after);
            if e.aside {
                self.out.spaces = self.out.spaces.max(1);
            }
            if e.before.within == 0 && self.cut.is_none() && self.out.seen > e.seen {
                self.judge(e);
            }
        }
        self.set(e.before);
    }

    /// Is what has just ended an earlier mail?
    fn judge(&mut self, e: &Element) {
        if e.earlier == Earlier::No || !self.reply {
            return;
        }
        let inside = &self.out.text[e.from.byte..];
        let first = line(inside);
        let above = last_line(&self.out.text[..e.from.byte]);
        match e.earlier {
            // Somebody hands it on, so it is what the mail is about.
            _ if first.starts_with("-----") => {}
            Earlier::Class if self.between == Between::Answered => {}
            Earlier::Line => {
                if about(inside) {
                    self.earlier(e.from, true);
                }
            }
            Earlier::Class | Earlier::Cite => {
                if !says_who(first) && above.is_some_and(says_who) {
                    let above = above.unwrap_or_default();
                    let byte = e.from.byte - above.len();
                    self.earlier(Mark { byte, char: e.from.char - above.chars().count() }, false);
                } else if e.earlier == Earlier::Class || says_who(first) {
                    self.earlier(e.from, false);
                }
            }
            Earlier::No => {}
        }
    }
    fn earlier(&mut self, at: Mark, all: bool) {
        if self.reply && self.cut.as_ref().is_none_or(|c| all && !c.all) {
            self.cut = Some(Cut { at, all });
        }
    }

    fn end_link(&mut self) {
        self.loose = None;
        let Some(l) = &self.out.link else { return };
        let link = l.link.clone();
        let site = site(&link).to_string();
        if l.from.is_none() {
            // Pictures side by side that lead to the same place.
            if self.nameless == link || self.state.unseen {
                self.out.link = None;
                return;
            }
            self.out.spaces = self.out.spaces.max(1);
            site.chars().for_each(|c| self.letter(c));
            self.nameless.clone_from(&link);
            self.finish_link(link);
            self.out.spaces = 1;
            return;
        }
        self.finish_link(link);
    }
    fn finish_link(&mut self, link: String) {
        if let Some(from) = self.out.link.take().and_then(|l| l.from) {
            self.out.links.push(ProseLink { from: from.char, to: self.out.chars, link });
        }
    }

    fn image(&mut self, a: &Attrs) {
        let dot = |v: Option<&str>| v.is_some_and(|v| number(v.trim()).is_some_and(|n| n.0 <= 3.0 && matches!(n.1, "" | "px")));
        if dot(a.width) || dot(a.height) {
            return;
        }
        let Some(alt) = a.alt.map(decoded).filter(|t| tells(t)) else { return };
        let pre = std::mem::take(&mut self.out.pre);
        // A picture of a face stands in the middle of words.
        let apart = alt.chars().count() > 4;
        if apart {
            self.letter(' ');
        }
        alt.trim().chars().for_each(|c| self.letter(c));
        if apart {
            self.letter(' ');
        }
        self.out.pre = pre;
    }

    fn end(mut self) -> Text {
        self.end_from(0);
        self.end_link();
        let Out { mut text, mut chars, mut links, full, .. } = self.out;
        if full {
            text.pop();
            text.push('…');
        }
        let mut left_out = false;
        if let Some(cut) = self.cut.filter(|c| !text[..c.at.byte].trim().is_empty()) {
            left_out = !text[cut.at.byte..].trim().is_empty();
            text.truncate(cut.at.byte);
            let end = text.trim_end();
            chars = cut.at.char - text[end.len()..].chars().count();
            text.truncate(end.len());
        }
        links.retain(|l| l.from < l.to && l.to <= chars);
        let text = with_sites(text, &mut links);
        // Mails also have addresses that are only written down.
        let bare: Vec<_> = addresses(&text).into_iter().filter(|b| links.get(links.partition_point(|l| l.to <= b.from)).is_none_or(|l| l.from >= b.to)).collect();
        links.extend(bare);
        links.sort_by_key(|l| l.from);
        links.truncate(MAX_PROSE_LINKS);
        Text { text, links, left_out }
    }
}

/// Whether the text for a picture tells more than that there is one.
fn tells(alt: &str) -> bool {
    let t = alt.trim();
    let small = t.to_ascii_lowercase();
    let file = !t.contains(' ') && [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".bmp"].iter().any(|e| small.ends_with(e));
    let word = matches!(
        small.as_str(),
        "" | "image" | "img" | "picture" | "photo" | "spacer" | "blank" | "pixel" | "icon" | "logo" | "banner" | "bullet" | "divider" | "line" | "arrow" | "*" | "-" | "." | "|" | "_"
    );
    !file && !word && !small.starts_with("http") && t.chars().count() <= 300 && t.chars().any(|c| !invisible(c) && !wide_space(c))
}

/// Not more than so many bytes of it.
fn upto(s: &str, most: usize) -> &str {
    let mut end = most.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
/// The first line with something on it, without what we put before it. Not more than the beginning of a long one.
fn line(s: &str) -> &str {
    let s = s.trim_start_matches(['\n', '>', ' ']);
    let s = upto(s, 600);
    s.split('\n').next().unwrap_or("").trim_end()
}
/// The last line, as it stands there. None if it is long.
fn last_line(s: &str) -> Option<&str> {
    let mut from = s.len().saturating_sub(600);
    while !s.is_char_boundary(from) {
        from += 1;
    }
    let near = &s[from..];
    match near.rfind('\n') {
        Some(i) => Some(&near[i + 1..]),
        None => (near.len() == s.len()).then_some(near),
    }
}
/// "On Monday, Ola wrote:", in any language that ends it like this.
fn says_who(line: &str) -> bool {
    let l = line.trim();
    l.ends_with([':', '：']) && l.chars().count() <= 300 && (l.contains("wrote") || l.contains('@') || l.chars().any(|c| c.is_ascii_digit()))
}
fn is_in(names: &str, name: &str) -> bool {
    names.split('|').any(|n| n == name)
}
/// What stands before the lines about a mail, in the languages of the bar and some others.
const FROM: &str = "from|von|de|da|från|fra|van|od|от|від|kimden|gönderen|feladó|từ|lähettäjä|expéditeur|remitente|mittente|afzender|差出人|送信者|보낸 사람|发件人|\
    寄件者|寄件人";
/// What only mails have. Orders and journeys have a date, and the latter also "from" and "to".
const SENT_SUBJECT: &str = "sent|gesendet|envoyé|envoyé le|enviado|enviado el|enviado em|enviada em|inviato|skickat|sendt|verzonden|lähetetty|wysłano|wysłane|\
    odesláno|odoslané|отправлено|надіслано|gönderildi|gönderme tarihi|elküldve|đã gửi|送信日時|보낸 날짜|发送时间|寄件日期|傳送時間|subject|betreff|objet|\
    asunto|assunto|oggetto|ämne|emne|onderwerp|aihe|temat|předmět|predmet|subiect|тема|konu|tárgy|chủ đề|件名|제목|主题|主旨|主題";
const DATE_TO: &str = "date|datum|fecha|data|dato|päivämäärä|дата|tarih|dátum|ngày|日付|날짜|日期|to|an|à|a|para|til|till|aan|vastaanottaja|do|komu|кому|kime|\
    címzett|đến|tới|宛先|받는 사람|收件人|收件者";
/// The lines about an earlier mail: from, sent, to and subject. Others are kept, such as those about an order, and those in a language
/// that is not known here.
fn about(s: &str) -> bool {
    let s = s.trim_start_matches(['\n', '>', ' ']);
    let s = upto(s, 2000);
    let mut lines = s.lines().take_while(|l| !l.trim().is_empty()).take(8).filter_map(|l| {
        let (name, value) = l.split_once([':', '：'])?;
        Some((name.trim_matches(|c: char| c.is_whitespace() || matches!(c, '*' | '>')).to_lowercase(), value))
    });
    let Some((first, value)) = lines.next() else { return false };
    let address = value.contains('@');
    if !address && !is_in(FROM, &first) {
        return false;
    }
    let (mut known, mut sure) = (0, address);
    for (name, _) in lines {
        let mail = is_in(SENT_SUBJECT, &name);
        sure |= mail;
        known += usize::from(mail || is_in(DATE_TO, &name));
    }
    known >= 2 && sure
}

// ---- Links ----

/// The address as it is opened, if it is one that may be.
fn address(raw: &str) -> Option<String> {
    if raw.len() > 4 * MAX_LINK {
        return None;
    }
    let raw = decoded(raw);
    let raw = raw.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    let mut link = String::with_capacity(raw.len() + 8);
    if raw.starts_with("//") {
        link.push_str("https:");
    }
    for c in raw.chars() {
        match c {
            // Browsers do not see them.
            '\t' | '\n' | '\r' => {}
            c if c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}') => link.push(c),
            c => c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| link.push_str(&format!("%{b:02X}"))),
        }
    }
    host(&link).is_some().then_some(link)
}
fn site(link: &str) -> &str {
    let h = host(link).unwrap_or("");
    h.get(..4).filter(|w| w.eq_ignore_ascii_case("www.") && h[4..].contains('.')).map_or(h, |_| &h[4..])
}

/// Whether these words look like another website than the one they lead to.
fn fools(words: &str, site: &str) -> bool {
    let site = site.to_ascii_lowercase();
    words.split_whitespace().filter_map(looks_like).any(|w| w != site && !site.strip_suffix(w.as_str()).is_some_and(|s| s.ends_with('.')))
}
/// Dots of other scripts, which browsers take for one.
fn wide_dot(c: char) -> bool {
    matches!(c, '。' | '．' | '｡')
}
/// Whether the letter at this place ends the word before it. Chinese and Japanese have no spaces, so a wide dot between their letters does as well.
fn ends_word(text: &str, at: usize, c: char) -> bool {
    let far = |c: Option<char>| c.is_none_or(|c| c >= '\u{2e80}');
    c.is_whitespace() || wide_dot(c) && (far(text[..at].chars().next_back()) || far(text[at + c.len_utf8()..].chars().next()))
}
/// Puts the website of a link behind words that look like another one. What a person reads there is the whole word, also if only a part
/// of it is the link.
fn with_sites(text: String, links: &mut Vec<ProseLink>) -> String {
    struct Note {
        word: usize,
        at: usize,
        sites: Vec<String>,
    }
    if links.is_empty() {
        return text;
    }
    let places: Vec<usize> = text.char_indices().map(|c| c.0).chain([text.len()]).collect();
    let mut room = MAX.saturating_sub(places.len() - 1);
    let mut notes: Vec<Note> = vec![];
    links.retain(|l| {
        let (from, to) = (places[l.from], places[l.to]);
        let site = site(&l.link);
        // Longer than any name of a website.
        let mut start = from;
        for (i, c) in text[..from].char_indices().rev().take(2000) {
            if ends_word(&text, i, c) {
                break;
            }
            start = i;
        }
        let end = text[to..].char_indices().find(|(i, c)| ends_word(&text, to + i, *c)).map_or(text.len(), |(i, _)| to + i);
        // The name around it, without what stands before and behind it in the same word.
        let other = |c: char| !(c.is_alphanumeric() || matches!(c, '-' | '.' | '@') || wide_dot(c));
        let near = text[start..from].rfind(other).map_or(start, |i| start + i + text[start + i..].chars().next().map_or(0, char::len_utf8));
        let until = text[to..end].find(other).map_or(end, |i| to + i);
        if ![&text[from..to], &text[near..until], &text[start..end]].into_iter().any(|w| fools(w, site)) {
            return true;
        }
        let at = to.max(start + closed(&text[start..end]).len());
        let same = notes.last_mut().filter(|n| n.word == end);
        if same.as_ref().is_some_and(|n| n.sites.iter().any(|s| s == site)) {
            return true;
        }
        let long = site.chars().count() + 3;
        if long > room {
            // Nobody could be told.
            return false;
        }
        room -= long;
        match same {
            Some(n) => {
                n.at = n.at.max(at);
                n.sites.push(site.into());
            }
            None => notes.push(Note { word: end, at, sites: vec![site.into()] }),
        }
        true
    });
    let mut out = String::with_capacity(text.len() + 64 * notes.len());
    // Where each one goes, and how many characters it has.
    let mut added = vec![];
    let mut done = 0;
    for n in &notes {
        let note: String = n.sites.iter().map(|s| format!(" ({s})")).collect();
        out.push_str(&text[done..n.at]);
        out.push_str(&note);
        done = n.at;
        added.push((places.partition_point(|p| *p < n.at), note.chars().count()));
    }
    out.push_str(&text[done..]);
    for l in links {
        let before = |f: &dyn Fn(usize) -> bool| added.iter().filter(|a| f(a.0)).map(|a| a.1).sum::<usize>();
        let (from, to) = (before(&|at| at <= l.from), before(&|at| at < l.to));
        (l.from, l.to) = (l.from + from, l.to + to);
    }
    out
}
/// The website that somebody reads in this word.
fn looks_like(word: &str) -> Option<String> {
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let word = word.split_once("://").map_or(word, |w| w.1);
    let word = &word[..word.find(['/', '\\', '?', '#', ':', '>', ')', ']', ',', ';', '"']).unwrap_or(word.len())];
    let word = word.rsplit('@').next().unwrap_or("");
    let name: String = word.chars().map(|c| if wide_dot(c) || c == '․' { '.' } else { c }).flat_map(char::to_lowercase).collect();
    let name = name.trim_matches(|c: char| !c.is_alphanumeric());
    let name = name.strip_prefix("www.").filter(|n| n.contains('.')).unwrap_or(name);
    let parts: Vec<&str> = name.split('.').take(130).collect();
    let good = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-');
    let last = parts.last()?;
    let named = last.chars().count() >= 2 && last.chars().all(char::is_alphabetic) || last.starts_with("xn--");
    let numbers = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    (parts.len() >= 2 && parts.iter().all(good) && (named || numbers)).then(|| name.to_string())
}

/// Addresses that stand in a text, in order.
fn addresses(text: &str) -> Vec<ProseLink> {
    let mut found = vec![];
    let (mut at, mut char, mut before) = (0, 0, ' ');
    while let Some(c) = text[at..].chars().next() {
        let begins = |s: &str| text.as_bytes()[at..].get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s.as_bytes()));
        let bare = begins("www.");
        if before.is_alphanumeric() || !(bare || begins("http://") || begins("https://")) {
            (at, char, before) = (at + c.len_utf8(), char + 1, c);
            continue;
        }
        let rest = &text[at..];
        let whole = &rest[..rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '“' | '”' | '«' | '»' | '、' | '。' | '，' | '」' | '』' | '）')).unwrap_or(rest.len())];
        let own = closed(whole);
        let link = if bare { address(&format!("https://{own}")) } else { address(own) };
        if let Some(link) = link {
            found.push(ProseLink { from: char, to: char + own.chars().count(), link });
            if found.len() == MAX_PROSE_LINKS {
                break;
            }
        }
        // Not looked at again, whatever became of it.
        (at, char, before) = (at + whole.len(), char + whole.chars().count(), ' ');
    }
    found
}
/// Without the signs that belong to the sentence around it.
fn closed(s: &str) -> &str {
    let count = |c: char| s.chars().filter(|x| *x == c).count();
    let (mut round, mut square) = (count(')').saturating_sub(count('(')), count(']').saturating_sub(count('[')));
    let mut end = s;
    while let Some(c) = end.chars().next_back() {
        match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '…' | '’' | '|' => {}
            ')' if round > 0 => round -= 1,
            ']' if square > 0 => square -= 1,
            _ => break,
        }
        end = &end[..end.len() - c.len_utf8()];
    }
    end
}

// ---- Entities ----

fn decoded(s: &str) -> String {
    let mut to = String::with_capacity(s.len());
    decode(s, true, &mut |c| {
        to.push(c);
        true
    });
    to
}
/// Gives out the letters one by one, as long as they are wanted. In a value, names without a `;` count less, for addresses have `&` as well.
pub(crate) fn decode(s: &str, value: bool, to: &mut impl FnMut(char) -> bool) {
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let (c, long) = if c == '&' { entity(&s[at..], value).unwrap_or(('&', 1)) } else { (c, c.len_utf8()) };
        at += long;
        if !to(c) {
            return;
        }
    }
}
/// `s` begins with `&`. The letter, and how many bytes stand for it.
fn entity(s: &str, value: bool) -> Option<(char, usize)> {
    let b = s.as_bytes();
    let close = |end: usize| end + usize::from(b.get(end) == Some(&b';'));
    if b.get(1) == Some(&b'#') {
        let hex = matches!(b.get(2), Some(b'x' | b'X'));
        let from = 2 + usize::from(hex);
        let digits = b[from..].iter().take_while(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }).count();
        if digits == 0 {
            return None;
        }
        let n = b[from..from + digits].iter().fold(0u32, |n, b| n.saturating_mul(if hex { 16 } else { 10 }).saturating_add((*b as char).to_digit(16).unwrap_or(0)));
        return Some((numbered(n), close(from + digits)));
    }
    let long = b[1..].iter().take(32).take_while(|b| b.is_ascii_alphanumeric()).count();
    let name = &s[1..1 + long];
    if b.get(1 + long) == Some(&b';') {
        if let Some(c) = names().get(name) {
            return Some((*c, long + 2));
        }
    }
    // The oldest names count without the `;`, in a text even at the front of a word.
    let old = |n: &str| names().get(n).copied().filter(|c| matches!(c, '\u{a0}'..='\u{ff}' | '&' | '<' | '>' | '"') && n != "apos");
    if value {
        return (b.get(1 + long) != Some(&b'=')).then(|| old(name)).flatten().map(|c| (c, 1 + long));
    }
    (2..=long.min(6)).rev().find_map(|n| old(&name[..n]).map(|c| (c, 1 + n)))
}
/// Numbers in this range are meant as Windows has them.
fn numbered(n: u32) -> char {
    const WINDOWS: [char; 32] =
        ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];
    match n {
        0 => '\u{fffd}',
        0x80..=0x9f => WINDOWS[n as usize - 0x80],
        _ => char::from_u32(n).unwrap_or('\u{fffd}'),
    }
}
fn names() -> &'static HashMap<&'static str, char> {
    static NAMES: OnceLock<HashMap<&'static str, char>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let latin = LATIN.split_ascii_whitespace().zip('\u{a0}'..='\u{ff}');
        let others = OTHERS.split_ascii_whitespace().filter_map(|p| {
            let (name, n) = p.split_once('=')?;
            Some((name, char::from_u32(u32::from_str_radix(n, 16).ok()?)?))
        });
        latin.chain(others).collect()
    })
}
/// In the order of their numbers, from A0 to FF.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo \
    frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times \
    Oslash Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute \
    ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
const OTHERS: &str = "amp=26 lt=3C gt=3E quot=22 AMP=26 LT=3C GT=3E QUOT=22 COPY=A9 REG=AE apos=27 Tab=9 NewLine=A excl=21 num=23 dollar=24 percnt=25 lpar=28 rpar=29 ast=2A plus=2B comma=2C period=2E sol=2F \
    colon=3A semi=3B equals=3D quest=3F commat=40 lsqb=5B lbrack=5B bsol=5C rsqb=5D rbrack=5D Hat=5E lowbar=5F grave=60 lcub=7B lbrace=7B verbar=7C vert=7C rcub=7D rbrace=7D NonBreakingSpace=A0 half=BD div=F7 \
    centerdot=B7 circledR=AE pm=B1 strns=AF \
    Amacr=100 amacr=101 Abreve=102 abreve=103 Aogon=104 aogon=105 Cacute=106 cacute=107 Ccirc=108 ccirc=109 Cdot=10A cdot=10B Ccaron=10C ccaron=10D Dcaron=10E dcaron=10F Dstrok=110 dstrok=111 Emacr=112 emacr=113 \
    Edot=116 edot=117 Eogon=118 eogon=119 Ecaron=11A ecaron=11B Gcirc=11C gcirc=11D Gbreve=11E gbreve=11F Gdot=120 gdot=121 Gcedil=122 Hcirc=124 hcirc=125 Hstrok=126 hstrok=127 Itilde=128 itilde=129 Imacr=12A \
    imacr=12B Iogon=12E iogon=12F Idot=130 imath=131 inodot=131 IJlig=132 ijlig=133 Jcirc=134 jcirc=135 Kcedil=136 kcedil=137 Lacute=139 lacute=13A Lcedil=13B lcedil=13C Lcaron=13D lcaron=13E Lstrok=141 lstrok=142 \
    Nacute=143 nacute=144 Ncedil=145 ncedil=146 Ncaron=147 ncaron=148 Omacr=14C omacr=14D Odblac=150 odblac=151 OElig=152 oelig=153 Racute=154 racute=155 Rcedil=156 rcedil=157 Rcaron=158 rcaron=159 Sacute=15A \
    sacute=15B Scirc=15C scirc=15D Scedil=15E scedil=15F Scaron=160 scaron=161 Tcedil=162 tcedil=163 Tcaron=164 tcaron=165 Tstrok=166 tstrok=167 Utilde=168 utilde=169 Umacr=16A umacr=16B Ubreve=16C ubreve=16D \
    Uring=16E uring=16F Udblac=170 udblac=171 Uogon=172 uogon=173 Wcirc=174 wcirc=175 Ycirc=176 ycirc=177 Yuml=178 Zacute=179 zacute=17A Zdot=17B zdot=17C Zcaron=17D zcaron=17E fnof=192 circ=2C6 caron=2C7 tilde=2DC \
    Alpha=391 Beta=392 Gamma=393 Delta=394 Epsilon=395 Zeta=396 Eta=397 Theta=398 Iota=399 Kappa=39A Lambda=39B Mu=39C Nu=39D Xi=39E Omicron=39F Pi=3A0 Rho=3A1 Sigma=3A3 Tau=3A4 Upsilon=3A5 Phi=3A6 Chi=3A7 Psi=3A8 \
    Omega=3A9 alpha=3B1 beta=3B2 gamma=3B3 delta=3B4 epsilon=3B5 zeta=3B6 eta=3B7 theta=3B8 iota=3B9 kappa=3BA lambda=3BB mu=3BC nu=3BD xi=3BE omicron=3BF pi=3C0 rho=3C1 sigmaf=3C2 sigma=3C3 tau=3C4 upsilon=3C5 \
    phi=3C6 chi=3C7 psi=3C8 omega=3C9 thetasym=3D1 upsih=3D2 piv=3D6 \
    ensp=2002 emsp=2003 emsp13=2004 emsp14=2005 numsp=2007 puncsp=2008 thinsp=2009 hairsp=200A ZeroWidthSpace=200B zwnj=200C zwj=200D lrm=200E rlm=200F hyphen=2010 dash=2010 ndash=2013 mdash=2014 horbar=2015 \
    lsquo=2018 rsquo=2019 rsquor=2019 sbquo=201A lsquor=201A ldquo=201C rdquo=201D rdquor=201D bdquo=201E ldquor=201E dagger=2020 ddagger=2021 Dagger=2021 bull=2022 bullet=2022 nldr=2025 hellip=2026 mldr=2026 permil=2030 \
    prime=2032 Prime=2033 lsaquo=2039 rsaquo=203A oline=203E frasl=2044 MediumSpace=205F NoBreak=2060 euro=20AC image=2111 numero=2116 weierp=2118 real=211C trade=2122 TRADE=2122 ohm=3A9 alefsym=2135 \
    frac13=2153 frac23=2154 frac15=2155 frac25=2156 frac35=2157 frac45=2158 frac16=2159 frac56=215A frac18=215B frac38=215C frac58=215D frac78=215E \
    larr=2190 leftarrow=2190 uarr=2191 rarr=2192 rightarrow=2192 darr=2193 harr=2194 nearr=2197 crarr=21B5 lArr=21D0 uArr=21D1 rArr=21D2 dArr=21D3 hArr=21D4 \
    forall=2200 part=2202 exist=2203 empty=2205 nabla=2207 isin=2208 notin=2209 ni=220B prod=220F sum=2211 minus=2212 lowast=2217 radic=221A prop=221D infin=221E ang=2220 and=2227 or=2228 cap=2229 cup=222A int=222B \
    there4=2234 sim=223C cong=2245 asymp=2248 approx=2248 ne=2260 equiv=2261 le=2264 leq=2264 ge=2265 geq=2265 sub=2282 sup=2283 nsub=2284 sube=2286 supe=2287 oplus=2295 otimes=2297 perp=22A5 sdot=22C5 \
    lceil=2308 rceil=2309 lfloor=230A rfloor=230B lang=27E8 rang=27E9 boxh=2500 boxv=2502 block=2588 squ=25A1 square=25A1 squf=25AA utri=25B5 rtri=25B9 dtri=25BF ltri=25C3 utrif=25B4 rtrif=25B8 dtrif=25BE ltrif=25C2 loz=25CA cir=25CB \
    starf=2605 bigstar=2605 star=2606 phone=260E female=2640 male=2642 spades=2660 clubs=2663 hearts=2665 diams=2666 sung=266A flat=266D natural=266E sharp=266F check=2713 checkmark=2713 cross=2717 malt=2720 \
    fflig=FB00 filig=FB01 fllig=FB02";

// ---- Mails without HTML ----

/// `reply` as in [`from_html`].
pub fn from_plain(text: &str, reply: bool) -> Text {
    let clean = sifted(text);
    let mut lines: Vec<&str> = clean.split('\n').map(str::trim_end).collect();
    let left_out = reply && without_earlier(&mut lines);
    let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    lines.truncate(end);
    // A soft end of a line shows only where the ends are still there.
    let soft: std::collections::HashSet<*const u8> = clean.split('\n').filter(|l| l.ends_with(' ') && !l.ends_with("  ") && *l != "-- ").map(str::as_ptr).collect();
    let mut out = Out::default();
    let mut at = 0;
    while at < lines.len() && !out.full {
        if lines[at].is_empty() {
            out.breaks = 2;
            at += 1;
            continue;
        }
        let end = lines[at..].iter().position(|l| l.is_empty()).map_or(lines.len(), |i| at + i);
        let block = &lines[at..end];
        let joined = wrapped(block, |l| soft.contains(&l.as_ptr()));
        for (i, l) in block.iter().enumerate() {
            if i > 0 && !joined {
                out.breaks = 1;
            }
            let long = !out.text.is_empty();
            (0..out.breaks).filter(|_| long).for_each(|_| out.raw('\n'));
            if i > 0 && joined {
                out.raw(' ');
            }
            out.breaks = 0;
            out.raws(l);
        }
        at = end;
    }
    if out.full {
        out.text.pop();
        out.text.push('…');
    }
    let links = addresses(&out.text);
    Text { text: out.text, links, left_out }
}

/// Without what cannot be seen, and with one kind of new line and space.
fn sifted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut all = text.chars().peekable();
    let mut last = ' ';
    while let Some(c) = all.next() {
        let c = match c {
            '\r' if all.peek() == Some(&'\n') => continue,
            '\r' | '\n' | '\u{2028}' | '\u{2029}' | '\x0b' | '\x0c' => '\n',
            '\t' => {
                out.push_str("   ");
                ' '
            }
            c if wide_space(c) => ' ',
            c if joiner(c) && joins(last) && all.peek().is_some_and(|n| joins(*n) && !invisible(*n) && !wide_space(*n)) => c,
            c if variant(c) && has_variant(last) => c,
            c if invisible(c) => continue,
            c => c,
        };
        out.push(c);
        last = c;
    }
    out
}

/// Takes the earlier mail at the end away, unless there is nothing else. True if there was one.
fn without_earlier(lines: &mut Vec<&str>) -> bool {
    let mut some = false;
    let words = |l: &&str| !l.trim().is_empty();
    // "-----Original Message-----", or a long line, and then who and when.
    let header = |i: usize| about(&lines[i + 1..].iter().take(9).map(|l| upto(l, 600)).collect::<Vec<_>>().join("\n"));
    let begins = |l: &str| {
        let own = l.starts_with("-----") && !l.starts_with("------") && l.ends_with("-----") && l.len() > 10;
        own || l.len() >= 20 && l.bytes().all(|b| b == b'_')
    };
    if let Some(i) = (0..lines.len()).find(|i| begins(lines[*i]) && header(*i)) {
        if lines[..i].iter().any(words) {
            lines.truncate(i);
            some = true;
        }
    }
    let end = lines.iter().rposition(|l| words(l) && !l.starts_with('>')).map_or(0, |i| i + 1);
    if end > 0 && lines[end..].iter().any(|l| l.starts_with('>')) {
        let mut from = end;
        if says_who(lines[end - 1]) {
            from -= 1;
            // It may be so long that it was broken.
            let whole = |l: &str| l.starts_with("On ") || l.starts_with("Am ") || l.starts_with("Den ") || l.starts_with("Le ") || l.starts_with("El ");
            if !whole(lines[from]) && from > 0 && whole(lines[from - 1]) {
                from -= 1;
            }
        }
        if lines[..from].iter().any(words) {
            lines.truncate(from);
            some = true;
        }
    }
    some
}

/// Whether these lines are one paragraph that a program has broken, and not a person.
fn wrapped(block: &[&str], soft: impl Fn(&str) -> bool) -> bool {
    let Some((last, others)) = block.split_last().filter(|b| !b.1.is_empty()) else { return false };
    // Lists, tables, quotes and what is moved in are as they are for a reason.
    let own = |l: &str| {
        let number = l.trim_start_matches(|c: char| c.is_ascii_digit());
        l.starts_with([' ', '>', '-', '*', '+', '•', '·', '|', '#', '=', '_', '–', '—']) || number.len() < l.len() && number.starts_with(['.', ')']) || l.contains("  ") || l.contains(" | ")
    };
    if block.iter().any(|l| own(l)) {
        return false;
    }
    if others.iter().all(|l| soft(l)) {
        return true;
    }
    let long = |l: &str| l.chars().count();
    let width = block.iter().map(|l| long(l)).max().unwrap_or(0);
    // The next word would not have fitted into any of the lines.
    let full = block.windows(2).all(|w| long(w[0]) + 1 + long(w[1].split(' ').next().unwrap_or("")) > width);
    // With only two, the end of a sentence may as well be the end of a line.
    let sure = others.len() > 1 || last.starts_with(char::is_lowercase) || !others[0].ends_with(['.', '!', '?', ':', ',']);
    (60..=80).contains(&width) && full && sure
}

#[cfg(test)]
mod tests {
    use super::*;

    // Most of them are replies. Those that are none say so.
    fn from_html(s: &str) -> Text {
        super::from_html(s, true)
    }
    fn from_plain(s: &str) -> Text {
        super::from_plain(s, true)
    }
    /// Read as a reply and as the first mail of a conversation, nothing is missing.
    fn whole(s: &str) -> String {
        let (reply, first) = (from_html(s), super::from_html(s, false));
        assert!(!reply.left_out && reply == first, "{:?}", reply.text);
        first.text
    }
    /// The lines that Outlook puts before an earlier mail.
    fn outlook(names: [&str; 4]) -> String {
        let [from, sent, to, subject] = names;
        format!(
            "<div><div style='border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0in 0in 0in'><p class=MsoNormal><b>{from}</b> Per Olsen<br><b>{sent}</b> 21.12.2026<br><b>{to}</b> Ola<br><b>{subject}</b> Harbour plan</p></div></div>"
        )
    }

    /// The words of each link, and where it leads.
    fn links(t: &Text) -> Vec<(String, &str)> {
        t.links.iter().map(|l| (t.text.chars().skip(l.from).take(l.to - l.from).collect(), l.link.as_str())).collect()
    }
    fn html(s: &str) -> String {
        from_html(s).text
    }
    /// What holds for every text that comes out, whatever went in.
    fn sound(t: &Text) {
        let long = t.text.chars().count();
        assert!(long <= MAX && t.links.len() <= MAX_PROSE_LINKS);
        assert!(!t.text.contains("\n\n\n") && t.text.trim_matches('\n') == t.text, "{:?}", upto(&t.text, 300));
        assert!(!t.text.chars().any(|c| c != '\n' && invisible(c) && !joiner(c) && !variant(c)));
        let mut end = 0;
        for l in &t.links {
            assert!(end <= l.from && l.from < l.to && l.to <= long && host(&l.link).is_some(), "{l:?} of {long} after {end}");
            end = l.to;
        }
    }

    #[test]
    fn a_personal_mail() {
        let t = from_html(
            "<div dir=\"ltr\"><div>Hi Per,</div><div><br></div><div>the <b>Harbour plan</b> is\n  ready &amp; waiting. See <a href=\"https://plans.example/harbour?a=1&amp;b=2\">the plan</a>.<br>Caf&eacute; at 4?</div>\
             <div>&nbsp;</div><div>Ola \u{1f469}\u{200d}\u{1f680} \u{2764}\u{fe0f}</div></div>\
             <br><div class=\"gmail_quote gmail_quote_container\"><div dir=\"ltr\" class=\"gmail_attr\">On Mon, Dec 21, 2026 at 4:00 PM Per &lt;<a href=\"mailto:per@example.com\">per@example.com</a>&gt; wrote:<br></div>\
             <blockquote class=\"gmail_quote\" style=\"margin:0px 0px 0px 0.8ex\"><div>Is it ready?</div></blockquote></div>",
        );
        assert_eq!(t.text, "Hi Per,\n\nthe Harbour plan is ready & waiting. See the plan.\nCafé at 4?\n\nOla \u{1f469}\u{200d}\u{1f680} \u{2764}\u{fe0f}");
        assert_eq!(links(&t), [("the plan".to_string(), "https://plans.example/harbour?a=1&b=2")]);
        sound(&t);
    }

    #[test]
    fn a_newsletter_of_tables_in_tables() {
        let t = from_html(
            r#"<!DOCTYPE html><html><head><title>News</title><meta charset=utf-8><style>.a{color:red}</style><!--[if mso]><xml><o:x>96</o:x></xml><![endif]--></head>
            <body style="margin:0"><div style="display:none;font-size:1px;max-height:0px">What is new &#847;&zwnj;&nbsp;&#8199;&shy;</div>
            <span class="preheader">&#847;&zwnj;&nbsp;&#8199;&shy;&#847;&zwnj;&nbsp;</span>
            <!--[if (gte mso 9)|(IE)]><table><tr><td>Only for Outlook</td></tr></table><![endif]-->
            <table width="100%"><tbody><tr><td align="center" style="font-size:0px;padding:0">
              <table><tr><td><a href="https://www.harbour.example/"><img src="x.png" width="120" alt="Harbour News"></a></td></tr></table>
              <table><tr><td style="font-size:14px"><h1>Boats   are
                back</h1></td></tr>
                <tr><td style="font-size:14px;line-height:20px">The boats have come back to the harbour, and there is room for three more of them this year.</td></tr>
                <tr><td><table><tr><td style="font-size:16px;background:#06c"><a href="https://click.mailer.example/c/1" style="display:inline-block">Read on</a></td></tr></table></td></tr>
              </table>
              <![if !mso]><table><tr><td style="font-size:14px"><p>Left has a story that is a little longer than a cell of a table with numbers.</p></td><td style="font-size:14px"><p>Right has one as well.</p></td></tr></table><![endif]>
              <table><tr><td><a href="https://social.example/harbour"><img src="s.png" alt=""></a>&nbsp;<a href="https://pictures.example/harbour"><img src="i.png"></a></td></tr></table>
            </td></tr></tbody></table>
            <img src="https://click.mailer.example/o.gif" width="1" height="1" alt="Open"></body></html>"#,
        );
        assert_eq!(
            t.text,
            "Harbour News\n\nBoats are back\n\nThe boats have come back to the harbour, and there is room for three more of them this year.\n\nRead on\n\
             Left has a story that is a little longer than a cell of a table with numbers.\n\nRight has one as well.\n\nsocial.example pictures.example"
        );
        assert_eq!(
            links(&t),
            [
                ("Harbour News".to_string(), "https://www.harbour.example/"),
                ("Read on".to_string(), "https://click.mailer.example/c/1"),
                ("social.example".to_string(), "https://social.example/harbour"),
                ("pictures.example".to_string(), "https://pictures.example/harbour")
            ]
        );
        sound(&t);
    }

    #[test]
    fn a_receipt() {
        let t = from_html(
            "<p>Thank you, Ola.</p><table><thead><tr><th>Item<th>Number<th>Price</thead><tbody>\
             <tr><td>Rope</td><td align=right>2</td><td align=right>&euro;&nbsp;12.50</td></tr>\
             <tr><td><p style=\"margin:0\">Lamp</p></td><td><p style=\"margin:0\">1</p></td><td><p>&#8364;&nbsp;30.00</p></td></tr>\
             <tr><td>&nbsp;</td><td><b>Total:</b></td><td>&euro; 42.50</td></tr></table><p>Paid on 21 December.</p>",
        );
        assert_eq!(t.text, "Thank you, Ola.\n\nItem · Number · Price\nRope · 2 · € 12.50\nLamp · 1 · € 30.00\nTotal: € 42.50\n\nPaid on 21 December.");
        assert!(t.links.is_empty());
    }

    #[test]
    fn an_answer_from_outlook() {
        let new = "<html xmlns:o=\"x\"><head><style><!-- p.MsoNormal {margin:0} --></style></head><body lang=EN><div class=WordSection1>\
            <p class=MsoNormal>Hello Per,<o:p></o:p></p><p class=MsoNormal><o:p>&nbsp;</o:p></p><p class=MsoNormal>that works for me.<o:p></o:p></p>\
            <p class=MsoNormal>Ola<o:p></o:p></p>";
        let web = format!("{new}</div><hr tabindex=\"-1\"><div id=\"divRplyFwdMsg\"><b>From:</b> Per<br><b>Subject:</b> Harbour plan</div><div>Does Monday work?</div></body></html>");
        let desk = format!(
            "{new}<div><div style='border:none;border-top:solid #E1E1E1 1.0pt;padding:3.0pt 0in 0in 0in'><p class=MsoNormal><b>From:</b> Per<br><b>Sent:</b> Monday<br><b>To:</b> Ola<br><b>Subject:</b> Harbour plan</p></div></div>\
             <p class=MsoNormal>Does Monday work?</p></div></body></html>"
        );
        assert_eq!(html(&web), "Hello Per,\n\nthat works for me.\nOla");
        assert_eq!(html(&desk), "Hello Per,\n\nthat works for me.\nOla");
        assert_eq!(html("<div id=divRplyFwdMsg>From: Per</div><div>Does Monday work?</div>"), "From: Per\nDoes Monday work?", "there is nothing else");
    }

    #[test]
    fn a_shipping_notice_that_leads_elsewhere_says_so() {
        let t = from_html(
            "<h2>Your parcel is on its way</h2><ol start=3><li>Packed<li><p>Sent</p><ul><li>by boat</li></ul></li></ol><ul style=\"list-style:none\"><li>Plain</li></ul>\
             <p>Follow it at <a href=\"https://track.evil.example/1\">www.parcels.example/track</a> or <a href='https://mail.parcels.example/2'>parcels.example</a>, \
             not <a href=\"http://192.168.0.1/\">at home</a> or <a href=\"javascript:x()\">here</a>. <a href=\"https://shop.example\"></a> https://parcels.example/help.</p>",
        );
        assert_eq!(
            t.text,
            "Your parcel is on its way\n\n3. Packed\n4. Sent\n  • by boat\n\nPlain\n\n\
             Follow it at www.parcels.example/track (track.evil.example) or parcels.example, not at home or here. shop.example https://parcels.example/help."
        );
        assert_eq!(links(&t).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["www.parcels.example/track", "parcels.example", "shop.example", "https://parcels.example/help"]);
        sound(&t);
        for (words, fooled) in [
            ("Read v2.0 now", false),
            ("BANK.EXAMPLE", false),
            ("https://bank.example@evil.example", true),
            ("bаnk.example", true),
            ("ola@other.example", true),
            ("10.0.0.1", true),
            ("bank。other", true),
        ] {
            assert_eq!(fools(words, "bank.example"), fooled, "{words}");
        }
        assert!(html("<a href='https://evil.example'>bank\u{202e}.exa&shy;mple</a>").ends_with("(evil.example)"), "what is hidden in the name does not help");
    }

    #[test]
    fn earlier_mails_go_only_from_the_end() {
        let quote = "<blockquote type=\"cite\"><div>Is it ready?</div></blockquote>";
        let apple = "<blockquote type=\"cite\"><div>On Dec 21, 2026, at 4:00 PM, Per wrote:</div><br><div>Is it ready?</div></blockquote>";
        assert_eq!(html(&format!("Yes.<div>On 21.12.2026 16:00, Per wrote:<br></div>{quote}")), "Yes.");
        assert_eq!(html(&format!("<div>Yes.</div><br>{apple}")), "Yes.");
        assert_eq!(html(&format!("On 21.12.2026 16:00, Per wrote:<br>{quote}<p>Yes.</p>")), "On 21.12.2026 16:00, Per wrote:\n\n> Is it ready?\n\nYes.");
        assert_eq!(html(&format!("Per said this:{quote}")), "Per said this:\n\n> Is it ready?");
        assert_eq!(html(apple), "> On Dec 21, 2026, at 4:00 PM, Per wrote:\n\n> Is it ready?");
        let on = "FYI<div class=\"gmail_quote\"><div class=\"gmail_attr\">---------- Forwarded message ---------<br>From: Per</div>The plan</div>";
        assert_eq!(html(on), "FYI\n---------- Forwarded message ---------\nFrom: Per\nThe plan", "that is what it is about");
    }

    #[test]
    fn a_first_mail_keeps_all_that_it_hands_on() {
        let desk = format!("<p>FYI</p>{}<p>The plan is attached. Meet at 9.</p>", outlook(["From:", "Sent:", "To:", "Subject:"]));
        let web = "<div>Please handle this</div><hr><div id=\"x_divRplyFwdMsg\"><b>From:</b> Per<br><b>Subject:</b> Gate</div><div>The gate code is 4711</div>";
        let gmail = "FYI<div class=\"gmail_quote\"><div class=\"gmail_attr\">On 21.12.2026 16:00, Per wrote:</div><blockquote class=\"gmail_quote\">Noon</blockquote></div>";
        let apple = "<div>FYI</div><blockquote type=\"cite\"><div>On Dec 21, 2026, at 4:00 PM, Per wrote:</div><div>Noon</div></blockquote>";
        for (mail, own, last) in [(desk.as_str(), "FYI", "Meet at 9."), (web, "Please handle this", "4711"), (gmail, "FYI", "Noon"), (apple, "FYI", "Noon")] {
            let t = super::from_html(mail, false);
            assert!(t.text.starts_with(own) && t.text.ends_with(last) && !t.left_out, "{:?}", t.text);
            let t = from_html(mail);
            assert_eq!((t.text.as_str(), t.left_out), (own, true));
        }
        let header = "From: Per\nSent: Monday\nTo: Ola\nSubject: Plan\n\nThe plan is attached.";
        for plain in [format!("FYI\n\n-----Original Message-----\n{header}"), format!("FYI\n\n{}\n{header}", "_".repeat(32)), "FYI\n\nOn 21.12.2026 16:00, Per wrote:\n> Noon".to_string()] {
            let t = super::from_plain(&plain, false);
            assert_eq!((t.text.as_str(), t.left_out), (plain.as_str(), false));
            let t = from_plain(&plain);
            assert_eq!((t.text.as_str(), t.left_out), ("FYI", true));
        }
    }

    #[test]
    fn a_mail_handed_on_from_gmail_or_apple_stays_also_in_a_conversation() {
        let gmail = "FYI<div class=\"gmail_quote\"><div class=\"gmail_attr\">---------- Forwarded message ---------<br>From: Per</div>The plan\
            <div class=\"gmail_quote\"><div class=\"gmail_attr\">On 20.12.2026 16:00, Ola wrote:</div><blockquote class=\"gmail_quote\">Where?</blockquote></div>At the gate</div>";
        assert_eq!(whole(gmail), "FYI\n---------- Forwarded message ---------\nFrom: Per\nThe plan\nOn 20.12.2026 16:00, Ola wrote:\n\n> Where?\n\nAt the gate");
        let apple = "<div>FYI</div><blockquote type=\"cite\"><div>Begin forwarded message:</div><br><div><b>From: </b>Per</div><div><b>Subject: </b>Gate</div><br><div>4711</div></blockquote>";
        assert!(whole(apple).ends_with("4711"));
    }

    #[test]
    fn the_header_of_outlook_is_known_in_several_languages() {
        let names = [
            ["From:", "Sent:", "To:", "Subject:"],
            ["Von:", "Gesendet:", "An:", "Betreff:"],
            ["De:", "Enviado el:", "Para:", "Asunto:"],
            ["De&nbsp;:", "Envoy&eacute;&nbsp;:", "&Agrave;&nbsp;:", "Objet&nbsp;:"],
            ["发件人:", "发送时间:", "收件人:", "主题:"],
        ];
        for n in names {
            let t = from_html(&format!("<p class=MsoNormal>Yes.</p>{}<p>Is it ready?</p>", outlook(n)));
            assert_eq!((t.text.as_str(), t.left_out), ("Yes.", true), "{n:?}");
        }
        for h in ["Von: Per\nGesendet: Montag\nAn: Ola\nBetreff: Plan", "De: Per\nEnviado: lunes\nPara: Ola\nAsunto: Plano", "*From:* per@example.com\n*Date:* Monday\n*To:* Ola"] {
            assert_eq!(from_plain(&format!("Yes.\n\n-----Mail-----\n{h}\n\nIs it ready?")).text, "Yes.", "{h}");
        }
        assert!(!about("From: Oslo\nTo: Bergen\nDate: 3 May") && !about("Order: 12\nSent: today\nTo: Ola") && !about("From: the harbour\nSent: today\nWeight: 2"));
    }

    #[test]
    fn an_order_and_a_code_are_never_an_earlier_mail() {
        let order = "<p>Thank you for your order.</p><div style=\"border-top:1px solid #ddd\">Order: 1234<br>Date: 21 December<br>Total: 42.50</div>\
            <table><tr><td>Rope</td><td>2</td></tr></table><p>Pick it up at gate 4 with code 9911.</p>";
        assert_eq!(whole(order), "Thank you for your order.\n\nOrder: 1234\nDate: 21 December\nTotal: 42.50\nRope · 2\n\nPick it up at gate 4 with code 9911.");
        let lines = "<p>Thank you.</p><div style=\"border-top:1px solid\"><div>Order: 1234</div><div>Date: today</div><div>Total: 5</div></div><p>Code 9911</p>";
        assert_eq!(whole(lines), "Thank you.\n\nOrder: 1234\nDate: today\nTotal: 5\n\nCode 9911");
        let code = "<p>Somebody signs in.</p><div style=\"border-top:1px solid #ddd\">Code: 471100<br>Device: Laptop<br>Valid until: 4:00 PM</div><p>Tell nobody.</p>";
        assert_eq!(whole(code), "Somebody signs in.\n\nCode: 471100\nDevice: Laptop\nValid until: 4:00 PM\n\nTell nobody.");
        let plain = format!("Thank you.\n{}\nOrder: 12\nDate: today\nTotal: 5\n\nCode 9911", "_".repeat(30));
        assert_eq!(from_plain(&plain), super::from_plain(&plain, false));
        assert_eq!(from_plain(&plain).text, plain);
    }

    #[test]
    fn answers_between_the_lines_of_a_quote_stay() {
        let quote = |s: &str| format!("<blockquote class=\"gmail_quote\">{s}</blockquote>");
        let mail = |inside: &str| format!("<div>See my answers below.</div><br><div class=\"gmail_quote\"><div class=\"gmail_attr\">On 21.12.2026 16:00, Per wrote:<br></div>{inside}</div>");
        let t = whole(&mail(&format!("{}<div>At nine.</div>{}<div>At the gate.</div>", quote("When?"), quote("Where?"))));
        assert_eq!(t, "See my answers below.\n\nOn 21.12.2026 16:00, Per wrote:\n\n> When?\n\nAt nine.\n\n> Where?\n\nAt the gate.");
        // One answer, and the rest of the quote below it.
        assert!(whole(&mail(&format!("{}<div>At nine.</div>{}", quote("When?"), quote("Where?")))).ends_with("At nine.\n\n> Where?"));
        // The earlier mail has answers of its own.
        let deep = quote(&format!("Fine.<div class=\"gmail_quote\"><div class=\"gmail_attr\">On 20.12.2026 16:00, Ola wrote:</div>{}<div>At noon.</div></div>Per", quote("When?")));
        for inside in [quote("When?"), format!("{}<div><br></div>\n&nbsp;", quote("When?")), deep] {
            let t = from_html(&mail(&inside));
            assert_eq!((t.text.as_str(), t.left_out), ("See my answers below.", true));
        }
        let yahoo = "Yes.<div class=yahoo_quoted><div>On 21.12.2026 16:00, Per wrote:</div><blockquote type=cite>When?</blockquote>At noon, says Per</div>";
        assert_eq!((html(yahoo).as_str(), from_html(yahoo).left_out), ("Yes.", true));
    }

    #[test]
    fn a_header_of_outlook_in_a_quote_takes_no_answers_away() {
        let old = "When?<div id=\"m_1divRplyFwdMsg\"><b>From:</b> Ola<br><b>Subject:</b> Gate</div><div>Hello</div>";
        let gmail = format!(
            "See below.<div class=\"gmail_quote\"><div class=\"gmail_attr\">On 21.12.2026 16:00, Per wrote:</div><blockquote class=\"gmail_quote\">{old}</blockquote><div>At nine.</div></div>"
        );
        let apple = format!("See below.<div>On 21.12.2026 16:00, Per wrote:</div><blockquote type=cite>{old}</blockquote><div>At nine.</div>");
        let on = format!("FYI<div class=\"gmail_quote\"><div class=\"gmail_attr\">---------- Forwarded message ---------<br>From: Per</div>{old}<div>At nine.</div></div>");
        for mail in [&gmail, &apple, &on] {
            let t = whole(mail);
            assert!(t.contains("Hello") && t.ends_with("At nine."), "{t:?}");
        }
        // Without an answer all of the quote goes, as ever.
        let t = from_html(&gmail.replace("<div>At nine.</div>", ""));
        assert_eq!((t.text.as_str(), t.left_out), ("See below.", true));
    }

    #[test]
    fn a_quote_made_by_hand_in_gmail_stays() {
        let quote = "<blockquote class=\"gmail_quote\">Closed on Monday</blockquote>";
        assert_eq!(whole(&format!("<div>The sign says:</div>{quote}")), "The sign says:\n\n> Closed on Monday");
        // Older mails of Gmail have no wrapper around it.
        let t = from_html(&format!("Yes.<br><span class=\"gmail_quote\">On 21.12.2026 16:00, Per wrote:</span>{quote}"));
        assert_eq!((t.text.as_str(), t.left_out), ("Yes.", true));
    }

    #[test]
    fn a_button_in_a_paragraph_keeps_its_link() {
        let table = "<table><tr><td>Reset password</td></tr></table>";
        for button in ["<div>Reset password</div>", table, "<div><img src=x.png alt='Reset password'></div>"] {
            let t = from_html(&format!("<p>Hello <a href=https://shop.example/x>{button}</a></p><p>Or not.</p>"));
            assert_eq!(links(&t), [("Reset password".to_string(), "https://shop.example/x")], "{button}");
            assert_eq!(t.text, "Hello\n\nReset password\n\nOr not.", "{button}");
            sound(&t);
        }
        // Without an end it goes no further than its cell, its item or the next link.
        for (mail, words) in [
            ("<table><tr><td><p><a href=https://shop.example/x><div>Reset</div><td>Other</table>", vec!["Reset"]),
            ("<ul><li><p><a href=https://shop.example/x><div>Reset</div><li>Other</ul>", vec!["Reset"]),
            ("<p><a href=https://shop.example/x><div>Reset</div><a href=https://shop.example/y>Help</a> Other", vec!["Reset", "Help"]),
            ("<p><a href=https://shop.example/x>Reset<div>Other</div></a>", vec!["Reset"]),
            ("<p><a href=https://shop.example/x><div></div></a></p>Other", vec!["shop.example"]),
        ] {
            let t = from_html(mail);
            assert_eq!(links(&t).into_iter().map(|l| l.0).collect::<Vec<_>>(), words, "{mail} {:?}", t.text);
            sound(&t);
        }
    }

    #[test]
    fn a_link_on_a_part_of_an_address_says_where_it_leads() {
        let (evil, other) = ("<a href=https://evil.example/>", "<a href=https://other.example/>");
        for (mail, text) in [
            (format!("Go to {evil}bank</a>.com/login or https://bank.{evil}com</a>/login."), "Go to bank.com/login (evil.example) or https://bank.com/login (evil.example)."),
            (format!("Go to {evil}bank</a>.{evil}com</a>/login now"), "Go to bank.com/login (evil.example) now"),
            (format!("Go to {evil}bank</a>.{other}com</a>/login now"), "Go to bank.com/login (evil.example) (other.example) now"),
            (format!("Site:{evil}bank.com</a>, (bank.{evil}com</a>)!"), "Site:bank.com (evil.example), (bank.com) (evil.example)!"),
            (format!("https://x.example/{evil}bank</a>。com"), "https://x.example/bank。com (evil.example)"),
            (format!("Go to {evil}bank</a>.{evil}com or here</a> now"), "Go to bank.com (evil.example) or here (evil.example) now"),
            ("<a href=https://www.bank.com/>bank</a>.com and <a href=https://bank.com/>here</a>.".to_string(), "bank.com and here."),
            (format!("詳細は{evil}こちら</a>をご覧ください。次の案内"), "詳細はこちらをご覧ください。次の案内"),
        ] {
            let t = from_html(&mail);
            assert_eq!(t.text, text);
            sound(&t);
        }
        let t = from_html(&format!("Go to {evil}bank</a>.com or <a href=https://harbour.example/>the harbour</a> or www.boats.example"));
        assert_eq!(links(&t).into_iter().map(|l| l.0).collect::<Vec<_>>(), ["bank", "the harbour", "www.boats.example"]);
        // Where there is no room to say so, there is no link.
        let t = from_html(&format!("{} {evil}bank</a>.com", "x ".repeat((MAX - 10) / 2)));
        assert!(t.text.ends_with("bank.com") && t.links.is_empty());
        sound(&t);
        let long = format!("{evil}x</a>.a").repeat(20_000);
        sound(&from_html(&long));
    }

    #[test]
    fn a_heading_in_a_cell_stands_apart() {
        let mail = |h: &str| format!("<table><tr><td>The Tide Letter</td></tr></table><table><tr><td>{h}</td></tr><tr><td>By the sea.</td></tr></table>");
        assert_eq!(html(&mail("<h1>Five walks</h1>")), "The Tide Letter\n\nFive walks\n\nBy the sea.");
        assert_eq!(html(&mail("<h1 style='display:inline'>Five walks</h1>")), "The Tide Letter\nFive walks\nBy the sea.");
        assert_eq!(html("<table><tr><td><h2>Rope</h2></td><td><h2>2</h2></td></tr></table>"), "Rope · 2");
    }

    #[test]
    fn what_a_browser_would_not_show_is_left_out() {
        let hidden = [
            "style='display:none'",
            "style=\"DISPLAY : NONE !important\"",
            "style='visibility:hidden'",
            "style='font-size:0'",
            "style='font:0/0 a'",
            "style='max-height:0;overflow:hidden'",
            "style='opacity:0'",
            "hidden",
        ];
        for h in hidden {
            assert_eq!(html(&format!("a<div {h}>secret<b>more</b></div>b")), if h.contains("visi") || h.contains("font") { "a\nb" } else { "ab" }, "{h}");
        }
        assert_eq!(html("<div style='visibility:hidden'>a<b style='visibility:visible'>b</b></div>"), "b");
        assert_eq!(html("a<!-- x -- > y -->b<script>if (a</b>) '<p>'</script>c<STYLE>x</STYLE >d<title>t</title><svg><text>v</text></svg>e<!---->f<!-->g"), "abcdefg");
        assert_eq!(html("a<img alt='spacer'><img alt='x.png'><img alt='Two boats' width=1><img alt=' A   lamp '>b<img alt='\u{1f600}'>c"), "a A lamp b\u{1f600}c");
        assert_eq!(html("a\u{200b}b\u{202e}c\u{ad}d\u{feff} \u{a0} e\u{200d}f"), "abcd ef");
        assert_eq!(html("<p style='display:none'>x<p>y"), "y");
        assert_eq!(html("<head><title>x</title>y<p>z"), "z");
    }

    #[test]
    fn space_and_letters_are_as_in_a_browser() {
        assert_eq!(html(" a \n b<b> c </b> d<br/>e<br><br><br>f<p>g</p><p></p><p>h</p><div><div>i</div></div>j"), "a b c d\ne\n\nf\n\ng\n\nh\n\ni\nj");
        assert_eq!(html("<pre>\n  one\n    two\n\n\n\nthree  x</pre>"), "  one\n    two\n\nthree  x");
        assert_eq!(
            html("&lt;b&gt; &amp;amp; &copy2026 &hellip;&#8217;&#x2019;&#146;&#0;&#xD800;&#99999999999; &nope; & &; &Scaron;&ccaron; AT&T 12<sup>99</sup>"),
            "<b> &amp; ©2026 …’’’\u{fffd}\u{fffd}\u{fffd} &nope; & &; Šč AT&T 12 99"
        );
        assert_eq!(html("1 < 2 <3 a<b"), "1 < 2 <3 a", "a tag that never ends");
        assert_eq!(html("<b title='a>b' x=y>c</b></p></nothing></>d"), "cd");
        assert_eq!(address("  https://a.example/x y\n&copy=1 ").as_deref(), Some("https://a.example/x%20y&copy=1"));
        assert_eq!(address("//a.example/å").as_deref(), Some("https://a.example/%C3%A5"));
        for bad in ["http://a", "https://a.example\\@b.example", "https://x@b.example", "ftp://a.example", "data:text/html,x", "", "#top"] {
            assert_eq!(address(bad), None, "{bad}");
        }
        assert_eq!(names().len(), 96 + OTHERS.split_ascii_whitespace().count(), "none is there twice");
    }

    #[test]
    fn a_mail_without_html() {
        let t = from_plain("Hi Per,\r\n\r\nsee https://plans.example/a_(b). Or (www.harbour.example/x), or http://192.168.0.1/.\r\n\r\n\r\n- one\r\n- two\r\n\r\nOla\r\n\r\nOn Mon, Dec 21, 2026 at 4:00 PM Per\r\n<per@example.com> wrote:\r\n\r\n> Is it\r\n>\r\n> ready?\r\n");
        assert_eq!(t.text, "Hi Per,\n\nsee https://plans.example/a_(b). Or (www.harbour.example/x), or http://192.168.0.1/.\n\n- one\n- two\n\nOla");
        assert_eq!(links(&t), [("https://plans.example/a_(b)".to_string(), "https://plans.example/a_(b)"), ("www.harbour.example/x".to_string(), "https://www.harbour.example/x")]);
        assert_eq!(from_plain("> only this\n> is there").text, "> only this\n> is there");
        assert_eq!(from_plain("> Is it?\nYes.").text, "> Is it?\nYes.");
        assert_eq!(from_plain("Yes.\n\nOn Sunday, Ola\n<ola@example.com> wrote:\n> Noon?\n>\n> Ola\n").text, "Yes.");
        for all in ["Yes.\n> Noon?\nNo.", "On Sunday Ola wrote:\n> Noon?"] {
            let t = from_plain(all);
            assert_eq!((t.text.as_str(), t.left_out), (all, false));
        }
        assert_eq!(from_plain("Please look at this:\n> Noon?").text, "Please look at this:", "that line is from the person");
        assert_eq!(from_plain("Yes.\n\n-----Original Message-----\nFrom: Per\nSent: Monday\nTo: Ola\n\nIs it?").text, "Yes.");
        assert_eq!(from_plain("a\u{202e}b\u{200b}c\u{0}\t\u{1f469}\u{200d}\u{1f680}").text, "abc    \u{1f469}\u{200d}\u{1f680}");
        sound(&t);
    }

    #[test]
    fn broken_lines_are_joined_only_where_a_program_broke_them() {
        let broken = "The boats have come back to the harbour, and there is room for three\nmore of them this year. Whoever wants a place for the summer has to say\nso before March.";
        assert_eq!(from_plain(broken).text, broken.replace('\n', " "));
        assert_eq!(from_plain("Short \nlines \nthat flow").text, "Short lines that flow");
        for own in [
            "Ola\nHarbour street 1\nThe town",
            "I will bring the plan for the harbour with me when I come on Monday.\nOla",
            "- The boats have come back to the harbour, and there is room for three\n- more of them this year.",
            "The boats have come back to the harbour, and there is room for all of us\nhere\nand that is good, for whoever wants a place for the summer has to say so",
        ] {
            assert_eq!(from_plain(own).text, own);
        }
    }

    #[test]
    fn large_and_hostile_mails_end_soon() {
        let big = |s: &str| s.repeat(2_000_000 / s.len());
        let began = std::time::Instant::now();
        let all = [
            big("<"),
            format!("<div hidden>{}", big("<")),
            big("<div>"),
            big("<table><tr><td>"),
            format!("{}{}", "<i>".repeat(255), big("</b>")),
            big("<a href=\""),
            big("<a href=https://a.example/>"),
            big("<b x='"),
            big("<!--"),
            big("<title>"),
            big("<style></styl"),
            big("&"),
            big("&#1"),
            big("<blockquote type=cite>x</blockquote>"),
            format!("{}{}", "x".repeat(50_000), big("<blockquote type=cite></blockquote>")),
            format!("{}{}", "x".repeat(50_000), big("<table><tr><td><td>")),
            format!("{}{}", "x".repeat(50_000), big("<div style=border-top:solid><i></i></div>")),
            big("www."),
            big("http://("),
            big("> x\n"),
            big("\n"),
            big("a \n"),
            big("\u{202e}\u{200d}"),
        ];
        for s in &all {
            for t in [from_html(s), from_plain(s)] {
                sound(&t);
            }
        }
        // Far more than it needs also without optimisation. What is not linear takes hours.
        assert!(began.elapsed().as_secs() < 90, "{:?}", began.elapsed());
        assert_eq!(from_html(&"å ".repeat(MAX)).text.chars().count(), MAX);
        assert_eq!(from_html(&"å ".repeat(MAX)).text.chars().last(), Some('…'));
    }

    #[test]
    fn garbage_does_no_harm() {
        const PIECES: [&str; 64] = [
            "<",
            ">",
            "/",
            "\"",
            "'",
            "=",
            " ",
            "\n",
            "&",
            ";",
            "#",
            "<p>",
            "</p>",
            "<div>",
            "</div>",
            "<table>",
            "</table>",
            "<tr>",
            "</tr>",
            "<td>",
            "</td>",
            "<ul>",
            "<ol start=-9>",
            "</ul>",
            "<li>",
            "</li>",
            "<a href='https://a.example/å'>",
            "<a href=//b.example>",
            "</a>",
            "<img alt='A lamp'>",
            "<img>",
            "<br>",
            "<hr>",
            "<pre>",
            "</pre>",
            "<blockquote type=cite>",
            "</blockquote>",
            "<div class=gmail_quote>",
            "<div id=divRplyFwdMsg>",
            "On 1 Per wrote:",
            "<!--",
            "-->",
            "<style>",
            "</style>",
            "<head>",
            "<body>",
            "&nbsp;",
            "&#x1F600;",
            "&zwj;",
            "\u{fe0f}",
            "\u{202e}",
            "å",
            "漢字",
            "\u{1f469}",
            "www.c.example",
            "https://d.example/(x)",
            ".",
            "word",
            "> ",
            "-----",
            "<b style='display:none'>",
            "</b>",
            "<i style='font-size:0'>",
            "</i>",
        ];
        // Always the same, so that a failure can be looked at.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..6000 {
            let s: String = (0..next(80)).map(|_| PIECES[next(PIECES.len())]).collect();
            for t in [from_html(&s), from_plain(&s)] {
                let ok = std::panic::catch_unwind(|| sound(&t));
                assert!(ok.is_ok(), "{s:?}\n{:?}", t);
            }
        }
        for _ in 0..2000 {
            let s: String = (0..next(200))
                .filter_map(|_| {
                    char::from_u32({
                        let most = if next(2) == 0 { 0x80 } else { 0x11_0000 };
                        next(most) as u32
                    })
                })
                .collect();
            sound(&from_html(&s));
            sound(&from_plain(&s));
        }
    }
}
