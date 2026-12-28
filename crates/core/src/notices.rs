//! What modules have to tell, beside the notifications of Windows: one list of both, which of it comes out as a card, and what
//! the person has dismissed. The notices themselves stay in [`Modules`]; this only remembers what became of them.
use crate::ext::item::{Notice, Show, MAX_NOTICES};
use crate::ext::Modules;
use mantel_protocol::message::ItemRef;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// What happened longer ago than this, in milliseconds, is not news, whatever the module says.
const FRESH: u64 = 10 * 60_000;
/// So many cards of one module may come out within this time. The others are only in the list.
const CARDS: usize = 3;
const SPAN: u64 = 30_000;
/// How far apart the times may be that Windows and a module give for the same thing.
const SAME: u64 = 60_000;
/// Cards remembered for each module: more than it can have at once, so none that is still there is forgotten.
const KEPT: usize = 2 * MAX_NOTICES;

/// A notification that came through Windows.
#[derive(Clone, Copy, Debug)]
pub struct Other<'a> {
    pub id: u32,
    pub app: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// Milliseconds since 1970, UTC.
    pub time: u64,
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Windows(u32),
    /// `twin`: the same thing as Windows has it. It has no line of its own.
    Module {
        at: ItemRef,
        twin: Option<u32>,
    },
}

/// Which cards have come out, so that none does again after a restart. Numbers made from ids, because an id may say something
/// about the person and this is written to a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Told(BTreeMap<String, Vec<u64>>);

impl Told {
    /// Those of `listed` that are new. All of them count as told from now on.
    fn add(&mut self, module: &str, listed: &[u64]) -> HashSet<u64> {
        let all = self.0.entry(module.into()).or_default();
        let new: HashSet<u64> = listed.iter().copied().filter(|k| !all.contains(k)).collect();
        // What is still there goes to the end, and the start is forgotten first.
        all.retain(|k| !listed.contains(k));
        all.extend(listed);
        all.drain(..all.len().saturating_sub(KEPT));
        new
    }
}

/// FNV-1a. The hasher of the standard library may be another one in the next version of Rust.
fn key(id: &str, time: u64) -> u64 {
    id.bytes().chain(time.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Dismissed here, and still among the items of its module.
#[derive(Clone, Copy, Debug)]
struct Gone {
    /// With another time it is about something new.
    time: u64,
    /// The module could not do it, or nobody knows.
    failed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Notices {
    gone: BTreeMap<ItemRef, Gone>,
    /// When the last cards of each module came out.
    out: HashMap<String, VecDeque<u64>>,
    pub told: Told,
    /// What Windows told within the last minute, also if it is gone again: a program takes its own away when it has been read.
    passed: Vec<Passed>,
}

#[derive(Clone, Debug, PartialEq)]
struct Passed {
    app: String,
    title: String,
    body: String,
    time: u64,
}

impl Notices {
    /// After every news of the modules. `module`: whose items came, even if they are the same as before. What it failed to dismiss
    /// is in the list again then. True if there is something like that.
    pub fn hear(&mut self, ext: &Modules, module: Option<&str>) -> bool {
        let mut back = false;
        self.gone.retain(|at, g| {
            let same = ext.notice(at).is_some_and(|n| n.time == g.time);
            let failed = g.failed && module == Some(&at.module);
            back |= same && failed;
            same && !failed
        });
        back
    }
    /// Out of sight at once. The module is asked by whoever calls this.
    pub fn dismiss(&mut self, at: &ItemRef, time: u64) {
        self.gone.insert(at.clone(), Gone { time, failed: false });
    }
    /// The module has answered. True if its items have to be looked at again, because it did not do it or nobody knows.
    pub fn answered(&mut self, at: &ItemRef, time: u64, done: bool) -> bool {
        match self.gone.get_mut(at).filter(|g| g.time == time && !done) {
            Some(g) => {
                g.failed = true;
                true
            }
            None => false,
        }
    }
    /// The notice, unless it was dismissed.
    pub fn get<'a>(&self, ext: &'a Modules, at: &ItemRef) -> Option<&'a Notice> {
        ext.notice(at).filter(|n| self.gone.get(at).is_none_or(|g| g.time != n.time))
    }

    /// Remember what Windows tells, for what a module tells of the same a little later.
    pub fn saw(&mut self, windows: &[Other], now: u64) {
        self.passed.retain(|p| p.time + 2 * SAME > now);
        for w in windows.iter().filter(|w| w.time + 2 * SAME > now) {
            let p = Passed { app: w.app.into(), title: w.title.into(), body: w.body.into(), time: w.time };
            if !self.passed.contains(&p) {
                self.passed.push(p);
            }
        }
    }

    /// Everything there is, the newest first. What belongs together stands together, where the newest of it is.
    pub fn list(&self, ext: &Modules, windows: &[Other]) -> Vec<Entry> {
        let ours: Vec<_> = ext.notices().filter(|(at, _)| self.get(ext, at).is_some()).collect();
        let twins = twins(&ours, windows);
        let mut newest: HashMap<(&str, &str), u64> = HashMap::new();
        for (at, n) in &ours {
            if let Some(g) = &n.group {
                let t = newest.entry((&at.module, g)).or_default();
                *t = n.time.max(*t);
            }
        }
        let paired: HashSet<u32> = twins.values().copied().collect();
        let mut all = vec![];
        for w in windows.iter().filter(|w| !paired.contains(&w.id)) {
            all.push(((Reverse(w.time), None, Reverse(w.time)), Entry::Windows(w.id)));
        }
        for (i, (at, n)) in ours.iter().enumerate() {
            let group = n.group.as_deref().map(|g| (at.module.as_str(), g));
            let block = group.map_or(n.time, |g| newest[&g]);
            all.push(((Reverse(block), group, Reverse(n.time)), Entry::Module { at: at.clone(), twin: twins.get(&i).copied() }));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.into_iter().map(|x| x.1).collect()
    }

    /// Which notices of this module come out by themselves now, the newest last. The others count as told too: a card that was
    /// kept back does not come out later. `list` is what `list` gives. The second is true if `told` is different now.
    pub fn cards(&mut self, ext: &Modules, module: &str, list: &[Entry], now: u64) -> (Vec<ItemRef>, bool) {
        let mut cards: Vec<_> = ext.notices().filter(|(at, n)| at.module == module && n.show == Show::Card).collect();
        if cards.is_empty() {
            return (vec![], false);
        }
        cards.sort_by_key(|(_, n)| Reverse(n.time));
        let keys: Vec<u64> = cards.iter().map(|(at, n)| key(&at.item, n.time)).collect();
        let new = self.told.add(module, &keys);
        // Windows has told the same already, or was not allowed to.
        let known: HashSet<&ItemRef> = list.iter().filter_map(|e| if let Entry::Module { at, twin: Some(_) } = e { Some(at) } else { None }).collect();
        let passed = |n: &Notice| {
            let as_other = |p: &Passed| same(n, &Other { id: 0, app: &p.app, title: &p.title, body: &p.body, time: p.time });
            self.passed.iter().any(as_other)
        };
        let out = self.out.entry(module.into()).or_default();
        while out.front().is_some_and(|t| t + SPAN <= now) {
            out.pop_front();
        }
        let mut groups = HashSet::new();
        let mut show = vec![];
        for ((at, n), _) in cards.into_iter().zip(&keys).filter(|(_, k)| new.contains(k)) {
            let fresh = n.time + FRESH > now && !self.gone.contains_key(&at) && !known.contains(&at) && !passed(n);
            // Of one conversation the last word is enough.
            if fresh && n.group.as_ref().is_none_or(|g| groups.insert(g)) && out.len() < CARDS {
                out.push_back(now);
                show.push(at);
            }
        }
        show.reverse();
        (show, !new.is_empty())
    }
}

/// Which notices are also there through Windows, by their place in `ours`. Each one counts once, and those that say it in exactly the
/// same words come before those that only say the same.
fn twins(ours: &[(ItemRef, &Notice)], windows: &[Other]) -> HashMap<usize, u32> {
    let mut free: Vec<&Other> = windows.iter().collect();
    let mut out = HashMap::new();
    for fits in [exactly, same] {
        for (i, (_, n)) in ours.iter().enumerate() {
            if out.contains_key(&i) {
                continue;
            }
            let best = (0..free.len()).filter(|k| fits(n, free[*k])).min_by_key(|k| free[*k].time.abs_diff(n.time));
            if let Some(k) = best {
                out.insert(i, free.swap_remove(k).id);
            }
        }
    }
    out
}
fn near(n: &Notice, w: &Other) -> bool {
    !w.app.trim().is_empty() && w.app.trim().to_lowercase() == n.source.trim().to_lowercase() && w.time.abs_diff(n.time) <= SAME
}
fn exactly(n: &Notice, w: &Other) -> bool {
    let eq = |a: &str, b: &str| a.split_whitespace().eq(b.split_whitespace());
    near(n, w) && eq(w.title, &n.title) && eq(w.body, n.text.as_deref().unwrap_or(""))
}
/// The same message of the same person, as a program on the computer and its app on the phone tell it: the phone often has the line
/// before as well, and the name in front of each. The message itself has to be the same, and the name has to be there on both sides.
fn same(n: &Notice, w: &Other) -> bool {
    if !near(n, w) {
        return false;
    }
    let text = n.text.as_deref().unwrap_or("").trim();
    let last = text.lines().next_back().unwrap_or("");
    [text, last].into_iter().any(|t| {
        let named = t.split_once(": ").filter(|(who, _)| who.chars().count() <= 60 && !who.contains('\n'));
        let who = |name: &str| inside(name, w.title) || inside(w.title, name);
        says(t, w.body) && who(&n.title) || named.is_some_and(|(name, t)| says(t, w.body) && (inside(name, w.title) || who(&n.title)))
    })
}
/// Whether two texts are the same, or one is the beginning of the other and says that it was cut off.
fn says(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (a, b) = (plain(a), plain(b));
    let cut = |short: &str, long: &str| short.strip_suffix('\u{2026}').or_else(|| short.strip_suffix("...")).is_some_and(|s| s.chars().count() >= 20 && long.starts_with(s.trim_end()));
    !a.is_empty() && (a == b || cut(&a, &b) || cut(&b, &a))
}
/// Whether all the words of a name are in a title, one after the other.
fn inside(name: &str, title: &str) -> bool {
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect::<Vec<_>>();
    let (name, title) = (words(name), words(title));
    !name.is_empty() && title.windows(name.len()).any(|w| w == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::{at, read, News};
    use serde_json::{json, Value};

    const NOW: u64 = 1_790_000_000_000;

    fn notice(title: &str, time: u64, show: &str) -> Value {
        json!({ "item": "notice", "source": "Mail", "title": title, "text": "Bring the blue folder", "time": time, "show": show, "dismiss": { "command": "hide" } })
    }
    fn on(ids: &[&str]) -> Modules {
        let mut m = Modules::default();
        m.hear(News::On(ids.iter().map(|i| (i.to_string(), i.to_string())).collect()));
        m
    }
    fn set(m: &mut Modules, module: &str, items: Value) {
        m.hear(News::Items(module.into(), read(&items)));
    }
    /// The names in the list, with a * for one that Windows has as well.
    fn names(list: &[Entry]) -> String {
        let name = |e: &Entry| match e {
            Entry::Windows(id) => format!("w{id}"),
            Entry::Module { at, twin } => format!("{}{}", at.item, if twin.is_some() { "*" } else { "" }),
        };
        list.iter().map(name).collect::<Vec<_>>().join(" ")
    }
    fn window(id: u32, title: &'static str, time: u64) -> Other<'static> {
        Other { id, app: "mail", title, body: "Bring the\nblue folder", time }
    }
    fn cards(n: &mut Notices, m: &Modules, module: &str, now: u64) -> String {
        let list = n.list(m, &[]);
        n.cards(m, module, &list, now).0.iter().map(|a| a.item.clone()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_list_is_in_order_and_groups_stay_together() {
        let mut m = on(&["mail", "phone"]);
        let mut old = notice("First word", NOW - 9000, "history");
        old["group"] = json!("talk");
        let mut new = notice("Last word", NOW - 1000, "history");
        new["group"] = json!("talk");
        set(&mut m, "mail", json!({ "old": old, "new": new, "single": notice("Tide table", NOW - 3000, "history") }));
        // The same name of a group in another module means nothing.
        old["title"] = json!("Elsewhere");
        set(&mut m, "phone", json!({ "other": old }));
        let list = Notices::default().list(&m, &[window(1, "A", NOW - 2000), window(2, "B", NOW - 20_000)]);
        assert_eq!(names(&list), "new old w1 single other w2");
    }

    #[test]
    fn the_same_through_windows_is_one_line_only_if_it_is_certain() {
        let mut m = on(&["mail"]);
        set(&mut m, "mail", json!({ "a": notice("Harbour plan", NOW, "history"), "b": notice("Harbour plan", NOW - 20_000, "history") }));
        let n = Notices::default();
        // Each has one twin, the one that is nearest.
        let list = n.list(&m, &[window(1, "Harbour plan", NOW - 19_000), window(2, "Harbour  plan", NOW + 1000), window(3, "Harbour plan", NOW + 2000)]);
        assert_eq!(names(&list), "w3 a* b*");
        assert!(list.contains(&Entry::Module { at: at("mail", "a"), twin: Some(2) }));
        // Other words, another app or another time are something else.
        let app = Other { app: "Messages", ..window(1, "Harbour plan", NOW) };
        for w in [window(1, "Harbour plans", NOW), window(1, "Harbour plan", NOW + SAME + 1), app, Other { app: "", ..app }, Other { body: "", ..window(1, "Harbour plan", NOW) }] {
            assert_eq!(n.list(&m, &[w]).len(), 3, "{w:?}");
        }
    }

    #[test]
    fn a_message_on_the_phone_and_on_the_computer_is_one() {
        let chat = |title: &str, text: &str, time: u64| json!({ "item": "notice", "source": "Discord", "title": title, "text": text, "time": time, "show": "card", "dismiss": { "command": "hide" } });
        let pc = |id, title: &'static str, body: &'static str, time| Other { id, app: "Discord", title, body, time };
        let long = "The tide is in at noon, so let us meet at the bridge";
        // How both say it, and whether it is the same.
        for (title, text, w, one) in [
            ("Ola", "Are you there?", pc(1, "Ola", "Are you there?", NOW - 9000), true),
            ("Ola", "Are you there?\nBring the blue folder", pc(1, "Ola", "Bring the blue folder", NOW - 9000), true),
            ("#harbour (Boats)", "Per: Yes\nOla: Bring the blue folder", pc(1, "Ola (#harbour, Talk)", "Bring the blue folder", NOW + 9000), true),
            ("Ola", long, pc(1, "Ola", "The tide is in at noon, so let\u{2026}", NOW), true),
            ("Ola", "Note: at noon", pc(1, "Ola", "Note: at noon", NOW), true),
            ("Ola", "Bring the blue folder", pc(1, "Ola", "Bring the red folder", NOW), false),
            ("Ola", "Yes", pc(1, "Per", "Yes", NOW), false),
            ("Ola", "Yes", pc(1, "Olaf", "Yes", NOW), false),
            ("Ola", "Bring the blue folder\nYes", pc(1, "Ola", "Bring the blue folder", NOW), false),
            ("Ola", "Yes", pc(1, "Ola", "Yes", NOW - SAME - 1), false),
            ("Ola", "Yes", Other { app: "Messages", ..pc(1, "Ola", "Yes", NOW) }, false),
        ] {
            let mut m = on(&["phone"]);
            set(&mut m, "phone", json!({ "n": chat(title, text, NOW) }));
            let mut n = Notices::default();
            let list = n.list(&m, &[w]);
            assert_eq!(list.len(), if one { 1 } else { 2 }, "{title}: {text} / {w:?}");
            assert_eq!(n.clone().cards(&m, "phone", &list, NOW).0.is_empty(), one, "{text}");
            // Also when the program has taken its own away before the phone tells it.
            n.saw(&[w], NOW);
            let list = n.list(&m, &[]);
            assert_eq!(n.cards(&m, "phone", &list, NOW).0.is_empty(), one, "gone already: {text}");
        }
        // Two messages are two, and each finds its own.
        let mut m = on(&["phone"]);
        set(&mut m, "phone", json!({ "a": chat("Ola", "Hello", NOW), "b": chat("Per", "Hello", NOW - 1) }));
        let list = Notices::default().list(&m, &[pc(1, "Per (#harbour)", "Hello", NOW), pc(2, "Ola (#harbour)", "Hello", NOW), pc(3, "Ola", "Again", NOW - 5)]);
        assert_eq!(names(&list), "a* b* w3");
    }

    #[test]
    fn a_card_comes_out_once_and_also_not_again_after_a_restart() {
        let mut m = on(&["mail"]);
        let mut n = Notices::default();
        set(&mut m, "mail", json!({ "new": notice("A", NOW, "card"), "old": notice("B", NOW - FRESH, "card"), "quiet": notice("C", NOW, "history") }));
        assert_eq!(cards(&mut n, &m, "mail", NOW), "new");
        assert_eq!(cards(&mut n, &m, "mail", NOW), "");
        // The bar starts anew, and the file has no names in it.
        let file = serde_json::to_string(&n.told).unwrap();
        assert!(!file.contains("new"));
        let mut n = Notices { told: serde_json::from_str(&file).unwrap(), ..Notices::default() };
        assert_eq!(cards(&mut n, &m, "mail", NOW), "");
        // The module was off for a while.
        set(&mut m, "mail", json!({}));
        cards(&mut n, &m, "mail", NOW);
        set(&mut m, "mail", json!({ "new": notice("A", NOW, "card") }));
        assert_eq!(cards(&mut n, &m, "mail", NOW), "");
        // Something new under the same id.
        set(&mut m, "mail", json!({ "new": notice("A", NOW + 5, "card") }));
        assert_eq!(cards(&mut n, &m, "mail", NOW + 5), "new");
    }

    #[test]
    fn many_at_once_are_no_flood_of_cards() {
        let mut m = on(&["mail", "phone"]);
        let mut n = Notices::default();
        let all: serde_json::Map<String, Value> = (0..150).map(|i| (format!("n{i:03}"), notice("A", NOW + i, "card"))).collect();
        set(&mut m, "mail", all.clone().into());
        assert_eq!(n.list(&m, &[]).len(), MAX_NOTICES);
        assert_eq!(cards(&mut n, &m, "mail", NOW), "n147 n148 n149");
        // Those kept back do not come later, and new ones have to wait.
        set(&mut m, "mail", json!({ "x": notice("A", NOW + 200, "card"), "n100": all["n100"] }));
        assert_eq!(cards(&mut n, &m, "mail", NOW + SPAN - 1), "");
        set(&mut m, "mail", json!({ "y": notice("A", NOW + SPAN, "card"), "x": notice("A", NOW + 200, "card"), "n100": all["n100"] }));
        assert_eq!(cards(&mut n, &m, "mail", NOW + SPAN), "y");
        // One module does not use up what is there for another.
        let talk = |t: u64| {
            let mut one = notice("A", NOW + t, "card");
            one["group"] = json!("talk");
            one
        };
        set(&mut m, "phone", json!({ "1": talk(1), "2": talk(2), "3": notice("A", NOW, "card") }));
        assert_eq!(cards(&mut n, &m, "phone", NOW), "3 2");
        // Memory has an end, but what is still there is not forgotten.
        for i in 0..1000 {
            n.told.add("mail", &[7, 1_000_000 + i]);
        }
        assert_eq!(n.told.0["mail"].len(), KEPT);
        assert!(n.told.add("mail", &[7]).is_empty());
    }

    #[test]
    fn what_windows_has_told_is_not_told_again() {
        let mut m = on(&["mail"]);
        let mut n = Notices::default();
        set(&mut m, "mail", json!({ "a": notice("Harbour plan", NOW, "card") }));
        let list = n.list(&m, &[window(1, "Harbour plan", NOW)]);
        assert_eq!(n.cards(&m, "mail", &list, NOW), (vec![], true));
    }

    #[test]
    fn dismissed_is_gone_at_once_and_comes_back_quietly_if_it_failed() {
        let mut m = on(&["mail"]);
        let mut n = Notices::default();
        let items = json!({ "a": notice("A", NOW, "card"), "b": notice("B", NOW - 1, "card") });
        set(&mut m, "mail", items.clone());
        assert_eq!(cards(&mut n, &m, "mail", NOW), "b a");
        n.dismiss(&at("mail", "a"), NOW);
        assert_eq!(names(&n.list(&m, &[])), "b");
        assert!(n.get(&m, &at("mail", "a")).is_none());

        // Still there while nobody has answered, and with a yes that comes before the change.
        assert!(!n.hear(&m, Some("mail")) && !n.answered(&at("mail", "a"), NOW, true) && !n.hear(&m, Some("mail")));
        assert_eq!(names(&n.list(&m, &[])), "b");

        // It did not work: the next look at the module brings it back, and news of others do not.
        assert!(n.answered(&at("mail", "a"), NOW, false));
        assert!(!n.hear(&m, None) && !n.hear(&m, Some("phone")));
        assert_eq!(names(&n.list(&m, &[])), "b");
        assert!(n.hear(&m, Some("mail")));
        assert_eq!(names(&n.list(&m, &[])), "a b");
        assert_eq!(cards(&mut n, &m, "mail", NOW), "", "without a card");

        // An answer about what it was before says nothing about what it is now.
        n.dismiss(&at("mail", "a"), NOW);
        set(&mut m, "mail", json!({ "a": notice("New", NOW + 9, "card") }));
        n.hear(&m, Some("mail"));
        assert_eq!(names(&n.list(&m, &[])), "a");
        assert!(!n.answered(&at("mail", "a"), NOW, false));
        // Gone for good before the answer that nobody got.
        n.dismiss(&at("mail", "a"), NOW + 9);
        set(&mut m, "mail", json!({}));
        n.hear(&m, Some("mail"));
        assert!(!n.answered(&at("mail", "a"), NOW + 9, false));
    }

    #[test]
    fn a_module_that_goes_takes_its_notices_along() {
        let mut m = on(&["mail", "phone"]);
        let mut n = Notices::default();
        set(&mut m, "mail", json!({ "a": notice("A", NOW, "card") }));
        set(&mut m, "phone", json!({ "b": notice("B", NOW, "card"), "c": notice("C", NOW, "history") }));
        n.dismiss(&at("phone", "c"), NOW);
        m.hear(News::On([("mail".to_string(), "Mail".to_string())].into()));
        n.hear(&m, None);
        assert_eq!(names(&n.list(&m, &[window(1, "W", NOW - 1)])), "a w1");
        assert!(n.gone.is_empty(), "nothing waits for a module that is not there");
        m.hear(News::Gone);
        n.hear(&m, None);
        assert_eq!(names(&n.list(&m, &[window(1, "W", NOW - 1)])), "w1");
    }
}
