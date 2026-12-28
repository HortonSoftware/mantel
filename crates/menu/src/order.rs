//! What stands where. The entries are those of Windows and the programs of the person; here they only get an order: what is used most
//! as a row of icons, what opens things, our own few, and then the rest as it came. Nothing here touches the computer.
use crate::entry::{Entry, Pixels};
use mantel_kit::Key;

/// What we add ourselves.
#[derive(Clone, Debug, PartialEq)]
pub enum Own {
    /// Only opens what is in it.
    Group,
    NewFolder,
    Refresh,
    /// By their places in [`crate::ours::LOOKS`], [`crate::ours::SORTS`] and [`crate::ours::FLAGS`].
    Look(usize),
    Sort(usize),
    Descending(bool),
    Flag(usize),
    Display,
    Personalise,
    /// With the module Send Files.
    Send,
    /// With the module Phone.
    ToPhone,
    CopyPath,
    Terminal,
    Hide(String),
    ShowAgain(String),
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Spot {
    /// As an icon in the first row.
    Quick,
    First,
    #[default]
    Middle,
    Last,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OwnLine {
    pub own: Own,
    pub text: String,
    pub glyph: &'static str,
    pub spot: Spot,
    pub chosen: bool,
    pub apart: bool,
    pub kids: Vec<OwnLine>,
}
impl OwnLine {
    pub fn new(own: Own, text: &str, glyph: &'static str, spot: Spot) -> OwnLine {
        OwnLine { own, text: text.into(), glyph, spot, chosen: false, apart: false, kids: vec![] }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// By its node.
    Theirs(u32),
    Own(Own),
    /// The menu of Windows.
    More,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub letter: Option<char>,
    pub keys: String,
    pub verb: String,
    /// The verb means what it means in Windows, so the window of the files may do it. Programs may give theirs the same names.
    pub sure: bool,
    pub glyph: &'static str,
    pub picture: Option<Pixels>,
    pub off: bool,
    pub chosen: bool,
    pub strong: bool,
    pub apart: bool,
    pub opens: bool,
    pub kids: Vec<OwnLine>,
    /// The person has hidden it, and it is only here because everything was asked for.
    pub hidden: bool,
    pub act: Act,
}
impl Line {
    fn theirs(e: &Entry) -> Line {
        Line {
            text: e.text.clone(),
            letter: e.letter,
            keys: e.keys.clone(),
            verb: e.verb.to_lowercase(),
            sure: false,
            glyph: if e.picture.is_some() { "" } else { glyph(&e.verb) },
            picture: e.picture.clone(),
            off: e.off,
            chosen: e.chosen,
            strong: e.main,
            apart: e.apart,
            opens: e.opens,
            kids: vec![],
            hidden: false,
            act: Act::Theirs(e.node),
        }
    }
    fn own(o: &OwnLine) -> Line {
        Line { opens: !o.kids.is_empty(), kids: o.kids.clone(), chosen: o.chosen, apart: o.apart, glyph: o.glyph, ..Line::plain(&o.text, Act::Own(o.own.clone())) }
    }
    fn plain(text: &str, act: Act) -> Line {
        Line {
            text: text.into(),
            letter: None,
            keys: String::new(),
            verb: String::new(),
            sure: false,
            glyph: "",
            picture: None,
            off: false,
            chosen: false,
            strong: false,
            apart: false,
            opens: false,
            kids: vec![],
            hidden: false,
            act,
        }
    }
    /// What it is remembered by when it is hidden. `None`: it cannot be.
    pub fn key(&self) -> Option<String> {
        (!matches!(self.act, Act::More)).then(|| key(&self.text)).filter(|k| !k.is_empty())
    }
}
/// The words of an entry without the names of files in them: `Add to "boat.zip"` is the same for every file.
pub fn key(text: &str) -> String {
    let parts: Vec<&str> = text.split('"').collect();
    // Without a second mark it is no name.
    let words = if parts.len() % 2 == 1 { parts.into_iter().step_by(2).collect::<Vec<_>>().join("\u{2026}") } else { text.into() };
    words.trim().trim_end_matches(['.', '\u{2026}']).trim().chars().take(80).collect()
}

/// Signs for what Windows shows without a picture.
fn glyph(verb: &str) -> &'static str {
    match verb.to_lowercase().as_str() {
        "open" | "opennewwindow" | "opennewtab" | "opennewprocess" => "open",
        "openas" => "window",
        "edit" => "edit",
        "cut" => "cut",
        "copy" | "copyaspath" => "copy",
        "paste" | "pastelink" => "paste",
        "rename" => "rename",
        "delete" => "trash",
        "undo" => "undo",
        "redo" => "redo",
        "sendto" => "send",
        "new" => "plus",
        "link" => "link",
        "properties" => "info",
        "previousversions" => "history",
        "windows.share" => "person",
        "windows.modernshare" => "share",
        "pintohome" | "pintostartscreen" | "taskbarpin" => "pin",
        "unpinfromhome" => "unpin",
        "pintohomefile" => "star",
        "runas" | "runasuser" => "key",
        "sevenzip" => "archive",
        v if TERMINAL.contains(&v) => "window",
        _ => "",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sheet {
    pub quick: Vec<Line>,
    pub lines: Vec<Line>,
}
/// Verbs of the row of icons, in its order, with the name for those who cannot see it when Windows has none.
const QUICK: [&str; 5] = ["cut", "copy", "paste", "rename", "delete"];
/// Stands with `open`.
const OPENING: [&str; 5] = ["opennewtab", "opennewwindow", "opennewprocess", "openas", "runas"];
/// Known to open a terminal, by the names Windows Terminal and PowerShell have here.
const TERMINAL: [&str; 3] = ["{9f156763-7844-4dc4-b2b1-901f640f5155}", "openterminalhere", "powershell"];

#[derive(Clone, Copy, Default)]
pub struct Wish<'a> {
    pub hidden: &'a [String],
    /// Shift: everything, also what is hidden.
    pub all: bool,
    /// There is a menu of Windows to go to.
    pub more: bool,
    /// It is for a folder itself and not for things in it.
    pub back: bool,
}

pub fn arrange(entries: &[Entry], own: &[OwnLine], wish: Wish) -> Sheet {
    let has = |verbs: &[&str]| entries.iter().any(|e| verbs.contains(&e.verb.to_lowercase().as_str()));
    let own: Vec<&OwnLine> = own.iter().filter(|o| !(o.own == Own::Terminal && has(&TERMINAL) || o.own == Own::CopyPath && has(&["copyaspath"]))).collect();
    // A separator belongs to the next line that is there.
    let mut rest: Vec<Line> = vec![];
    let mut apart = false;
    let mut taken: Vec<Line> = vec![];
    for e in entries {
        apart |= e.apart;
        if e.text.is_empty() && e.picture.is_none() {
            continue;
        }
        let mut l = Line::theirs(e);
        // With two of the same name nobody knows which is the one of Windows. Both keep their words then, and are done by who brought them.
        l.sure = !e.opens && !l.verb.is_empty() && entries.iter().filter(|o| o.verb.eq_ignore_ascii_case(&l.verb)).count() == 1;
        if l.sure && QUICK.contains(&l.verb.as_str()) && (!wish.back || l.verb == "paste") {
            taken.push(l);
            continue;
        }
        l.apart = std::mem::take(&mut apart);
        rest.push(l);
    }
    let mut out = Sheet::default();
    for v in QUICK {
        out.quick.extend(taken.iter().position(|l| l.verb == v).map(|i| taken.swap_remove(i)));
    }
    let of = |s: Spot| own.iter().filter(move |o| o.spot == s).map(|o| Line::own(o));
    out.quick.extend(of(Spot::Quick));
    out.quick.iter_mut().for_each(|l| {
        l.apart = false;
        if l.glyph.is_empty() {
            l.glyph = glyph(&l.verb);
        }
    });

    let mut pull = |want: &dyn Fn(&Line) -> bool| -> Vec<Line> {
        let mut got = vec![];
        let mut i = 0;
        while i < rest.len() {
            if !want(&rest[i]) {
                i += 1;
                continue;
            }
            let l = rest.remove(i);
            // The line it had above itself goes to the next one.
            if let Some(next) = rest.get_mut(i).filter(|_| l.apart) {
                next.apart = true;
            }
            got.push(l);
        }
        got
    };
    let mut open = pull(&|l| l.strong);
    open.extend(pull(&|l| OPENING.contains(&l.verb.as_str())));
    let fresh = pull(&|l| l.verb == "new");
    let near = pull(&|l| TERMINAL.contains(&l.verb.as_str()) || ["copyaspath", "sendto"].contains(&l.verb.as_str()));
    let last = pull(&|l| l.verb == "properties");

    // A line above and below a single entry says nothing.
    for i in 1..rest.len() {
        if rest[i].apart && rest.get(i + 1).is_none_or(|n| n.apart) {
            rest[i].apart = false;
        }
    }

    let group = |mut g: Vec<Line>, keep: bool| {
        if !keep {
            g.iter_mut().for_each(|l| l.apart = false);
        }
        if let Some(l) = g.first_mut() {
            l.apart = true;
        }
        g
    };
    let mut lines = group(open, false);
    lines.extend(group(of(Spot::First).collect(), true));
    lines.extend(group(fresh, false));
    lines.extend(group(of(Spot::Middle).chain(near).collect(), false));
    lines.extend(group(rest, true));
    let mut end: Vec<Line> = of(Spot::Last).chain(last).collect();
    if wish.more {
        end.push(Line { glyph: "more", ..Line::plain("More options", Act::More) });
    }
    lines.extend(group(end, false));

    let mut apart = false;
    for mut l in lines {
        apart |= l.apart;
        l.hidden = l.key().is_some_and(|k| wish.hidden.contains(&k));
        if l.hidden && !wish.all {
            continue;
        }
        l.apart = std::mem::take(&mut apart) && !out.lines.is_empty();
        out.lines.push(l);
    }
    out
}
/// A menu that comes out of a line, in the order it has.
pub fn under(entries: &[Entry]) -> Sheet {
    let mut lines: Vec<Line> = vec![];
    let mut apart = false;
    for e in entries {
        apart |= e.apart;
        if !e.text.is_empty() || e.picture.is_some() {
            lines.push(Line { apart: std::mem::take(&mut apart) && !lines.is_empty(), strong: false, ..Line::theirs(e) });
        }
    }
    Sheet { quick: vec![], lines }
}
pub fn own_under(kids: &[OwnLine]) -> Sheet {
    Sheet { quick: vec![], lines: kids.iter().map(Line::own).collect() }
}

/// One thing on a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Quick(usize),
    Line(usize),
}
/// What a key does in a menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Go(At),
    /// Do it, or open what is in it.
    Press(At),
    /// Close this menu and go back to the one before.
    Back,
    Close,
    Nothing,
}
impl Sheet {
    pub fn get(&self, at: At) -> Option<&Line> {
        match at {
            At::Quick(i) => self.quick.get(i),
            At::Line(i) => self.lines.get(i),
        }
    }
    fn can(&self, at: At) -> bool {
        self.get(at).is_some_and(|l| !l.off)
    }
    /// Where the arrows go: the row of icons is one stop, and each line is one.
    pub fn key(&self, at: Option<At>, key: Key, deep: bool) -> Step {
        let quick = |i: Option<usize>| i.map(At::Quick);
        let first = || quick((0..self.quick.len()).find(|i| self.can(At::Quick(*i))));
        // The row counts as line -1.
        let n = self.lines.len() as isize;
        let seek = |from: isize, by: isize| {
            let mut i = from;
            for _ in 0..=n + 1 {
                i += by;
                i = if i > n - 1 {
                    -1
                } else if i < -1 {
                    n - 1
                } else {
                    i
                };
                match i {
                    -1 => {
                        if let Some(a) = first() {
                            return Step::Go(a);
                        }
                    }
                    i if self.can(At::Line(i as usize)) => return Step::Go(At::Line(i as usize)),
                    _ => {}
                }
            }
            Step::Nothing
        };
        let here = match at {
            Some(At::Line(i)) => i as isize,
            _ => -1,
        };
        let along = |i: usize, by: isize| {
            let n = self.quick.len() as isize;
            (1..=n).map(|k| At::Quick((i as isize + by * k).rem_euclid(n) as usize)).find(|a| self.can(*a)).map_or(Step::Nothing, Step::Go)
        };
        match (key, at) {
            (Key::Escape, _) => {
                if deep {
                    Step::Back
                } else {
                    Step::Close
                }
            }
            (Key::Enter | Key::Space, Some(a)) => {
                if self.can(a) {
                    Step::Press(a)
                } else {
                    Step::Nothing
                }
            }
            (Key::Down, None) => first().map_or_else(|| seek(-1, 1), Step::Go),
            (Key::Up | Key::End, None) => seek(n, -1),
            (Key::End, _) => seek(n, -1),
            (Key::Home, _) => first().map_or_else(|| seek(-1, 1), Step::Go),
            (Key::Down, _) => seek(here, 1),
            (Key::Up, _) => seek(here, -1),
            (Key::Left | Key::Right, Some(At::Quick(i))) => along(i, if key == Key::Left { -1 } else { 1 }),
            (Key::Right, Some(a)) if self.get(a).is_some_and(|l| l.opens && !l.off) => Step::Press(a),
            (Key::Left, _) if deep => Step::Back,
            (Key::Tab, _) => seek(here, 1),
            (Key::Char(c), _) => self.letter(at, c),
            _ => Step::Nothing,
        }
    }
    /// The underlined letters first, then the first ones. If only one has it, it is done at once.
    fn letter(&self, at: Option<At>, c: char) -> Step {
        let c = c.to_lowercase().next().unwrap_or(c);
        let all = || (0..self.quick.len()).map(At::Quick).chain((0..self.lines.len()).map(At::Line)).filter(|a| self.can(*a));
        let marked: Vec<At> = all().filter(|a| self.get(*a).and_then(|l| l.letter) == Some(c)).collect();
        let begins = |l: &Line| l.text.chars().next().and_then(|f| f.to_lowercase().next()) == Some(c);
        let (found, sure) = if marked.is_empty() { (all().filter(|a| self.get(*a).is_some_and(begins)).collect(), false) } else { (marked, true) };
        match found[..] {
            [] => Step::Nothing,
            [one] if sure => Step::Press(one),
            _ => Step::Go(at.and_then(|a| found.iter().position(|f| *f == a)).map_or(found[0], |i| found[(i + 1) % found.len()])),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn entry(node: u32, raw: &str, verb: &str) -> Entry {
        Entry { node, verb: verb.into(), ..Entry::titled(raw) }
    }
    /// As Windows gives them for a text file, with some programs that have added theirs.
    pub(crate) fn file() -> Vec<Entry> {
        let line = |e: Entry| Entry { apart: true, ..e };
        let opens = |e: Entry| Entry { opens: true, ..e };
        vec![
            Entry { main: true, ..entry(1, "&Open", "open") },
            entry(2, "&Print", "print"),
            opens(entry(3, "Archive", "Zipper")),
            opens(entry(4, "Open wit&h", "openas")),
            line(opens(entry(5, "&Give access to", "Windows.Share"))),
            entry(6, "Copy &as path", "copyaspath"),
            entry(7, "Restore previous &versions", "PreviousVersions"),
            line(opens(entry(8, "Se&nd to", "sendto"))),
            line(entry(9, "Cu&t", "cut")),
            entry(10, "&Copy", "copy"),
            line(entry(11, "Create &shortcut", "link")),
            entry(12, "&Delete", "delete"),
            entry(13, "Rena&me", "rename"),
            line(entry(14, "P&roperties", "properties")),
        ]
    }
    fn words(s: &Sheet) -> Vec<String> {
        s.lines.iter().map(|l| format!("{}{}", if l.apart { "-" } else { "" }, l.text)).collect()
    }
    const MORE: Wish = Wish { hidden: &[], all: false, more: true, back: false };

    #[test]
    fn what_is_used_most_comes_first_and_nothing_is_lost() {
        let own = [
            OwnLine::new(Own::Send, "Send with Send Files", "send", Spot::Middle),
            OwnLine::new(Own::ToPhone, "Send to phone", "phone", Spot::Middle),
            OwnLine::new(Own::CopyPath, "Copy path", "copy", Spot::Middle),
            OwnLine::new(Own::Terminal, "Open in terminal", "window", Spot::Middle),
        ];
        let s = arrange(&file(), &own, MORE);
        assert_eq!(s.quick.iter().map(|l| l.verb.as_str()).collect::<Vec<_>>(), ["cut", "copy", "rename", "delete"]);
        assert_eq!(
            words(&s),
            [
                "Open",
                "Open with",
                "-Send with Send Files",
                "Send to phone",
                "Open in terminal",
                "Copy as path",
                "Send to",
                "-Print",
                "Archive",
                "-Give access to",
                "Restore previous versions",
                "Create shortcut",
                "-Properties",
                "More options"
            ],
            "Windows has a line for the path, so ours is not needed"
        );
        let nodes: std::collections::BTreeSet<u32> = s.quick.iter().chain(&s.lines).filter_map(|l| if let Act::Theirs(n) = l.act { Some(n) } else { None }).collect();
        assert_eq!(nodes.len(), file().len());
        assert!(s.lines[0].strong && s.quick.iter().all(|l| l.sure));
    }
    #[test]
    fn a_terminal_that_windows_offers_is_not_offered_twice() {
        let own = [OwnLine::new(Own::Terminal, "Open in terminal", "window", Spot::Middle)];
        let theirs = [entry(1, "Open in &Terminal", "{9F156763-7844-4DC4-B2B1-901F640F5155}")];
        assert_eq!(words(&arrange(&theirs, &own, MORE)), ["Open in Terminal", "-More options"]);
    }
    #[test]
    fn the_background_has_its_own_first_row() {
        let own = [
            OwnLine::new(Own::NewFolder, "New folder", "folder", Spot::Quick),
            OwnLine { kids: vec![OwnLine::new(Own::Look(0), "Details", "", Spot::Middle)], ..OwnLine::new(Own::Group, "View", "show", Spot::First) },
        ];
        let theirs =
            [Entry { off: true, ..entry(1, "&Paste", "paste") }, Entry { opens: true, apart: true, ..entry(2, "Ne&w", "New") }, Entry { apart: true, ..entry(3, "P&roperties", "properties") }];
        let s = arrange(&theirs, &own, Wish { back: true, ..MORE });
        assert_eq!(s.quick.iter().map(|l| (l.text.as_str(), l.off, l.glyph)).collect::<Vec<_>>(), [("Paste", true, "paste"), ("New folder", false, "folder")]);
        assert_eq!(words(&s), ["View", "-New", "-Properties", "More options"]);
        assert!(s.lines[0].opens);
        assert_eq!(own_under(&s.lines[0].kids).lines[0].act, Act::Own(Own::Look(0)));
    }
    #[test]
    fn a_name_that_a_program_has_taken_is_not_the_one_of_windows() {
        // Something else that is called "delete", in the menu of a folder itself.
        let theirs = [entry(1, "&Paste", "paste"), entry(2, "Clear the harbour", "delete")];
        let s = arrange(&theirs, &[], Wish { back: true, ..MORE });
        assert_eq!((s.quick.len(), words(&s)), (1, vec!["Clear the harbour".to_string(), "-More options".into()]), "with its words, not as a bin");
        // Beside the one of Windows.
        let mut all = file();
        all.push(entry(20, "Remove from the list", "Delete"));
        let s = arrange(&all, &[], MORE);
        assert!(s.quick.iter().all(|l| l.verb != "delete"));
        assert_eq!(s.lines.iter().filter(|l| l.verb == "delete").map(|l| l.sure).collect::<Vec<_>>(), [false, false]);
        // In a menu that comes out of a line.
        assert!(!under(&[entry(1, "Remove from the list", "delete")]).lines[0].sure);
    }
    #[test]
    fn hidden_entries_stay_away_until_everything_is_asked_for() {
        assert_eq!(key("Add to \"boat.zip\""), "Add to \u{2026}".trim_end_matches('\u{2026}').trim());
        assert_eq!(key("Compress to \"boat.zip\" and email"), "Compress to \u{2026} and email");
        assert_eq!((key("5\" disk"), key("Options...")), ("5\" disk".into(), "Options".into()));
        let hidden = ["Archive".to_string(), "Print".into(), "Give access to".into(), "More options".into()];
        let s = arrange(&file(), &[], Wish { hidden: &hidden, ..MORE });
        assert_eq!(words(&s), ["Open", "Open with", "-Copy as path", "Send to", "-Restore previous versions", "Create shortcut", "-Properties", "More options"], "the way to Windows always stays");
        let s = arrange(&file(), &[], Wish { hidden: &hidden, all: true, ..MORE });
        assert_eq!(s.lines.iter().filter(|l| l.hidden).map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Print", "Archive", "Give access to"]);
    }
    #[test]
    fn separators_never_stand_alone() {
        let empty = Entry { apart: true, ..Entry::default() };
        let s = under(&[empty.clone(), entry(1, "One", ""), empty.clone(), empty.clone(), entry(2, "Two", ""), empty]);
        assert_eq!(words(&s), ["One", "-Two"]);
        assert_eq!(arrange(&[], &[], Wish::default()), Sheet::default());
    }
    #[test]
    fn arrows_go_round_and_pass_over_what_is_off() {
        let mut s = arrange(&file(), &[], MORE);
        s.quick[0].off = true;
        s.lines[1].off = true;
        let last = At::Line(s.lines.len() - 1);
        let go = |at, k| s.key(at, k, false);
        assert_eq!(go(None, Key::Down), Step::Go(At::Quick(1)));
        assert_eq!(go(None, Key::Up), Step::Go(last));
        assert_eq!(go(Some(At::Quick(1)), Key::Left), Step::Go(At::Quick(3)));
        assert_eq!(go(Some(At::Quick(3)), Key::Down), Step::Go(At::Line(0)));
        assert_eq!(go(Some(At::Line(0)), Key::Down), Step::Go(At::Line(2)));
        assert_eq!(go(Some(At::Line(0)), Key::Up), Step::Go(At::Quick(1)));
        assert_eq!(go(Some(last), Key::Down), Step::Go(At::Quick(1)));
        assert_eq!(go(Some(At::Line(0)), Key::Enter), Step::Press(At::Line(0)));
        assert_eq!(go(Some(At::Line(0)), Key::Right), Step::Nothing);
        assert_eq!((go(None, Key::Escape), s.key(None, Key::Escape, true), s.key(Some(last), Key::Left, true)), (Step::Close, Step::Back, Step::Back));
        let archive = At::Line(s.lines.iter().position(|l| l.text == "Archive").unwrap());
        assert_eq!(go(Some(archive), Key::Right), Step::Press(archive));
        assert_eq!(Sheet::default().key(None, Key::Down, false), Step::Nothing);
    }
    #[test]
    fn letters_do_what_they_do_in_windows() {
        let s = arrange(&file(), &[], MORE);
        assert_eq!(s.key(None, Key::Char('t'), false), Step::Press(At::Quick(0)));
        assert_eq!(s.key(None, Key::Char('O'), false), Step::Press(At::Line(0)));
        let two = under(&[entry(1, "&Row", ""), entry(2, "&Rest", ""), entry(3, "Sail", "")]);
        assert_eq!(two.key(None, Key::Char('r'), true), Step::Go(At::Line(0)));
        assert_eq!(two.key(Some(At::Line(0)), Key::Char('r'), true), Step::Go(At::Line(1)));
        assert_eq!(two.key(Some(At::Line(1)), Key::Char('r'), true), Step::Go(At::Line(0)));
        assert_eq!(two.key(None, Key::Char('s'), true), Step::Go(At::Line(2)), "without a mark it is only found");
        assert_eq!(two.key(None, Key::Char('x'), true), Step::Nothing);
    }
}
