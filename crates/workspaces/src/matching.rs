//! Which window is which. Titles change, handles are new after each start, and one program may have several windows, so it is a matter
//! of what speaks for a window.
use crate::geom::{area, pair, screen_of, Area, Screen};
use crate::set::*;

/// A window as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub window: isize,
    pub program: Program,
    /// For people.
    pub name: String,
    pub class: String,
    pub title: String,
    /// What a window of File Explorer shows.
    pub folder: Option<String>,
    /// As in [`Place::area`].
    pub area: Area,
    pub state: State,
    pub hidden: bool,
    /// Without a frame and a title bar.
    pub bare: bool,
    /// It runs as administrator and we do not.
    pub lofty: bool,
    /// On another virtual desktop.
    pub away: bool,
    /// The person is moving it right now.
    pub held: bool,
}

pub fn same_path(a: &str, b: &str) -> bool {
    let f = |p: &str| p.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    f(a) == f(b)
}

pub fn same_program(a: &Program, b: &Program) -> bool {
    let same = match (&a.app, &b.app) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => !a.path.is_empty() && steady(&a.path) == steady(&b.path),
        _ => false,
    };
    // A page that is an app of its own is neither the browser nor another such page.
    same && page(a) == page(b)
}
fn page(p: &Program) -> Option<&str> {
    p.group.as_deref().filter(|g| g.contains("_crx_"))
}
/// Of a program that is started through a small one, the name of the one that has the window.
fn shows(path: &str) -> String {
    match stem(path).as_str() {
        "wt" => "windowsterminal".into(),
        s => s.strip_suffix("_proxy").unwrap_or(s).into(),
    }
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
}
/// How much two titles have in common, from 0 to 30.
fn alike(a: &str, b: &str) -> u32 {
    let (a, b) = (words(a), words(b));
    let most = a.len().max(b.len()) as u32;
    if most == 0 {
        return 0;
    }
    30 * a.iter().filter(|w| b.contains(w)).count() as u32 / most
}

/// How much speaks for it, or nothing if it cannot be. `strict`: it has to show the document or project it is about.
pub fn score(item: &Item, seen: &Seen, near: Option<&Area>, strict: bool) -> Option<u32> {
    let title = seen.title.to_lowercase();
    let mut n = 1;
    match &item.what {
        // Its tab in the browser cannot be told from others.
        What::Web { .. } => return None,
        What::Folder { path } => return seen.folder.as_ref().filter(|f| same_path(f, path)).map(|_| 100 + !seen.away as u32),
        _ => {}
    }
    match item.wants() {
        Some(w) if says(&title, &w) => n += 60,
        Some(_) if strict => return None,
        _ => {}
    }
    match (&item.what, item.program.path.is_empty() && item.program.app.is_none()) {
        // By hand: any program may show a file, so only the title speaks for it.
        (What::File { .. }, true) => {
            if n == 1 {
                return None;
            }
        }
        (What::Program { path, args, .. }, true) => {
            let app = args.iter().any(|a| a.starts_with("--app-id="));
            // Packaged programs are often started through a small one with another path.
            if app != page(&seen.program).is_some() || !(steady(path) == steady(&seen.program.path) || shows(path) == shows(&seen.program.path)) {
                return None;
            }
        }
        _ => {
            if !same_program(&item.program, &seen.program) {
                return None;
            }
        }
    }
    if !item.title.is_empty() {
        n += alike(&item.title, &seen.title) + if item.title == seen.title { 20 } else { 0 };
    }
    if item.program.group.is_some() && item.program.group == seen.program.group {
        n += 25;
    }
    if !item.class.is_empty() && item.class == seen.class {
        n += 15;
    }
    if !seen.away {
        n += 10;
    }
    if near.is_some_and(|a| a.near(&seen.area, 40)) {
        n += 12;
    }
    Some(n)
}

/// The best pairs of `items` and `seen`, as places in the two. Each is used once. `open` says whether two may come together.
pub fn pairs(items: &[(usize, &Item, Option<Area>)], seen: &[(usize, &Seen)], strict: &dyn Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut all: Vec<(u32, usize, usize)> = vec![];
    for (i, item, near) in items {
        for (j, s) in seen {
            all.extend(score(item, s, near.as_ref(), strict(*j)).map(|n| (n, *i, *j)));
        }
    }
    // Of equals the front one goes to the front one.
    all.sort_by_key(|(n, i, j)| (std::cmp::Reverse(*n), *i, *j));
    let mut out: Vec<(usize, usize)> = vec![];
    for (_, i, j) in all {
        if !out.iter().any(|(a, b)| *a == i || *b == j) {
            out.push((i, j));
        }
    }
    out
}

/// Where every item of a set goes on the screens of now.
pub fn targets(set: &Set, now: &[Screen]) -> Vec<Option<Target>> {
    let (to, same) = (pair(&set.screens, now), crate::geom::same(&set.screens, now));
    let one = |p: &Place| {
        let from = set.screens.get(p.screen)?;
        let to = now.get(*to.get(p.screen)?)?;
        let area = match p.state {
            State::Full => to.area,
            _ if same && p.area.shared(&from.area) > 0 => {
                let (dx, dy) = (to.area.x - from.area.x, to.area.y - from.area.y);
                area(p.area.x + dx, p.area.y + dy, p.area.w, p.area.h)
            }
            _ => crate::geom::moved(&p.area, from, to),
        };
        Some(Target { area, state: p.state, hidden: p.hidden, screen: to.area })
    };
    set.items.iter().map(|i| i.place.as_ref().and_then(one)).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub area: Area,
    pub state: State,
    pub hidden: bool,
    /// All of the screen it is on.
    pub screen: Area,
}
impl Target {
    pub fn met(&self, s: &Seen) -> bool {
        if self.hidden != s.hidden || (self.state != s.state && self.state != State::Full) {
            return false;
        }
        match self.state {
            // Where a minimised one goes from there is only known with its unseen frame.
            State::Normal => self.area.near(&s.area, if self.hidden { 24 } else { 2 }),
            // Only the screen counts.
            State::Max | State::Full => s.area.shared(&self.screen) * 2 > s.area.w as i64 * s.area.h as i64,
        }
    }
    /// In its place, but it does not get smaller or larger than it wants.
    pub fn stubborn(&self, s: &Seen) -> bool {
        self.state == State::Normal && s.state == State::Normal && !s.hidden && !self.hidden && (s.area.x - self.area.x).abs() <= 2 && (s.area.y - self.area.y).abs() <= 2
    }
}

pub fn place_of(s: &Seen, screens: &[Screen]) -> Place {
    Place { screen: screen_of(&s.area, screens), area: s.area, state: s.state, hidden: s.hidden }
}

/// The items of a set that are open now, as places in `set.items` and in `seen`.
pub fn found(set: &Set, screens: &[Screen], seen: &[Seen]) -> Vec<(usize, usize)> {
    let t = targets(set, screens);
    let items: Vec<_> = set.items.iter().enumerate().map(|(i, item)| (i, item, t[i].map(|t| t.area))).collect();
    pairs(&items, &seen.iter().enumerate().collect::<Vec<_>>(), &|_| true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::geom::tests::three;

    pub fn seen(window: isize, path: &str, title: &str) -> Seen {
        Seen { window, program: Program { path: path.into(), ..Program::default() }, name: stem(path), class: "Main".into(), title: title.into(), area: area(100, 100, 800, 600), ..Seen::default() }
    }
    pub fn item(path: &str, title: &str, a: Area) -> Item {
        Item {
            name: stem(path),
            what: What::Program { path: path.into(), args: vec![], folder: None },
            program: Program { path: path.into(), ..Program::default() },
            class: "Main".into(),
            title: title.into(),
            place: Some(Place { screen: screen_of(&a, &three()), area: a, ..Place::default() }),
            hand: false,
            lofty: false,
            tile: None,
        }
    }
    pub fn set(items: Vec<Item>) -> Set {
        Set { id: 1, name: "Work".into(), key: None, screens: three(), items, tiles: vec![] }
    }

    #[test]
    fn several_windows_of_a_program_find_their_places_by_their_titles() {
        let a = area(0, 100, 900, 600);
        let s = set(vec![item("write.exe", "Harbour plan - Write", a), item("write.exe", "Shopping - Write", a), item("mail.exe", "Inbox (4)", a)]);
        let now = [seen(1, "write.exe", "Shopping list - Write"), seen(2, "mail.exe", "Inbox (9)"), seen(3, "other.exe", "Harbour plan - Write"), seen(4, "write.exe", "* Harbour plan - Write")];
        assert_eq!(found(&s, &three(), &now), [(0, 3), (1, 0), (2, 1)]);
        assert_eq!(found(&s, &three(), &now[1..2]), [(2, 0)]);
    }
    #[test]
    fn titles_that_say_nothing_leave_it_to_the_place() {
        let (l, r) = (area(0, 100, 900, 600), area(1000, 100, 900, 600));
        let s = set(vec![item("term.exe", "Term", l), item("term.exe", "Term", r)]);
        let now = [Seen { area: r, ..seen(1, "term.exe", "Term") }, Seen { area: l, ..seen(2, "term.exe", "Term") }];
        assert_eq!(found(&s, &three(), &now), [(0, 1), (1, 0)]);
        // One that is on this desktop goes before one that is not.
        let now = [Seen { away: true, ..seen(1, "term.exe", "Term") }, seen(2, "term.exe", "Term")];
        assert_eq!(found(&set(s.items[..1].to_vec()), &three(), &now), [(0, 1)]);
    }
    #[test]
    fn programs_are_told_apart() {
        let with = |app: Option<&str>, group: Option<&str>| Program { path: "chrome.exe".into(), app: app.map(Into::into), group: group.map(Into::into) };
        assert!(same_program(&with(None, Some("Chrome")), &with(None, None)));
        assert!(!same_program(&with(None, Some("Chrome._crx_a")), &with(None, Some("Chrome"))), "a page as an app");
        assert!(same_program(&with(Some("A!App"), None), &Program { path: "elsewhere.exe".into(), ..with(Some("a!app"), None) }));
        assert!(!same_program(&with(Some("A!App"), None), &with(None, None)));
        assert!(!same_program(&Program::default(), &Program::default()), "nothing is known of either");
    }
    #[test]
    fn folders_files_and_projects_have_to_be_the_very_ones() {
        let by_hand = |what| Item { name: String::new(), what, program: Program::default(), class: String::new(), title: String::new(), place: None, hand: true, lofty: false, tile: None };
        let folder = by_hand(What::Folder { path: r"C:\Work\".into() });
        let ex = |f: &str| Seen { folder: Some(f.into()), ..seen(1, "explorer.exe", "Work") };
        assert!(score(&folder, &ex(r"c:\work"), None, false).is_some() && score(&folder, &ex(r"C:\Work\A"), None, false).is_none());
        let file = by_hand(What::File { path: r"C:\Work\Plan.pdf".into() });
        assert!(score(&file, &seen(1, "any.exe", "plan - Reader"), None, false).is_some() && score(&file, &seen(1, "any.exe", "Reader"), None, false).is_none());
        let project = by_hand(What::Program { path: r"C:\X\Code.exe".into(), args: vec![r"C:\Work\Harbour".into()], folder: None });
        let code = |t: &str| seen(1, r"C:\X\Code.exe", t);
        assert!(score(&project, &code("a.rs - Harbour - Code"), None, true).is_some());
        assert!(score(&project, &code("a.rs - Boat - Code"), None, true).is_none(), "another project is not this one");
        assert!(score(&project, &code("Starting"), None, false).is_some(), "but what has just come up may still be");
        assert!(score(&project, &code("a.rs - Harbourmaster - Code"), None, true).is_none(), "nor one whose name only begins like it");
        let run = |path: &str| by_hand(What::Program { path: path.into(), args: vec![], folder: None });
        let store = |path: &str| Seen { program: Program { path: path.into(), app: Some("Any!App".into()), group: None }, ..seen(1, path, "Any") };
        assert!(score(&run(r"C:\X\boat.exe"), &store(r"C:\Y\calc.exe"), None, true).is_none(), "an app from the Store is not just any program");
        assert!(score(&run(r"C:\X\wt.exe"), &store(r"C:\Y\WindowsTerminal.exe"), None, true).is_some());
        assert!(score(&by_hand(What::Web { address: "https://example.com".into() }), &seen(1, "chrome.exe", "example.com"), None, false).is_none());
    }
    #[test]
    fn places_follow_the_screens() {
        let mut s = set(vec![item("a.exe", "", area(-300, 900, 800, 600)), item("b.exe", "", area(2560, 40, 960, 1040))]);
        s.items[0].place.as_mut().unwrap().screen = 0;
        s.items[1].place.as_mut().unwrap().hidden = true;
        let t = |now: &[Screen]| targets(&s, now).into_iter().map(|t| t.unwrap()).collect::<Vec<_>>();
        assert_eq!(t(&three())[0].area, area(-300, 900, 800, 600), "nothing has changed, so it may hang over the edge");
        let two = &three()[1..];
        assert_eq!((t(two)[1].area, t(two)[1].hidden), (area(2560, 40, 960, 1040), true));
        for only in [&three()[1..], &three()[1..2], &three()[..1]] {
            assert!(t(only).iter().all(|t| only.iter().any(|s| t.area.within(&s.work))));
        }
        s.items[0].place.as_mut().unwrap().screen = 7;
        assert_eq!(targets(&s, &three())[0], None, "a broken file harms nobody");
    }
}
