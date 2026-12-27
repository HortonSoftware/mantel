//! The order of a folder, and finding in it by text. Names are ordered as in Explorer: `file2` before `file10`, whatever the case.
//!
//! Windows makes a key of each name once, and all comparing is of those bytes. These keys give the same order as `StrCmpLogicalW`, which
//! Explorer asks, but that one would read both names again for every comparison.
use crate::seen::{By, Item, Order};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{LCMapStringEx, LCMAP_SORTKEY, NORM_IGNORECASE, SORT_DIGITSASNUMBERS};

/// More names than this are shared out, as making keys is the slow part.
const MANY: usize = 3000;

/// Where a name belongs. Made once, for as long as its item is there.
#[derive(Clone, Debug)]
pub struct Key {
    /// The first bytes, which settle most comparisons without looking anywhere else.
    head: u64,
    all: Box<[u8]>,
}
impl Key {
    pub fn of(name: &OsStr) -> Key {
        Maker::default().key(name)
    }
}

#[derive(Default)]
struct Maker {
    name: Vec<u16>,
    room: Vec<u16>,
}
impl Maker {
    fn key(&mut self, name: &OsStr) -> Key {
        self.name.clear();
        self.name.extend(name.encode_wide());
        let mut all: Box<[u8]> = Box::default();
        if !self.name.is_empty() {
            let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS.0;
            let wanted = self.name.len() * 8 + 64;
            if self.room.len() < wanted {
                self.room.resize(wanted, 0);
            }
            // SAFETY: both slices are ours. For a key Windows counts the room in bytes, so it uses at most half of it.
            let mut n = unsafe { LCMapStringEx(PCWSTR::null(), flags, &self.name, Some(&mut self.room), None, None, LPARAM(0)) };
            if n <= 0 {
                // SAFETY: as above, and without room it only says how much it needs.
                let needs = unsafe { LCMapStringEx(PCWSTR::null(), flags, &self.name, None, None, None, LPARAM(0)) };
                if needs > 0 {
                    self.room.resize((needs as usize).max(self.room.len()), 0);
                    // SAFETY: as above.
                    n = unsafe { LCMapStringEx(PCWSTR::null(), flags, &self.name, Some(&mut self.room), None, None, LPARAM(0)) };
                }
            }
            all = if n > 0 {
                self.room.iter().flat_map(|w| w.to_le_bytes()).take(n as usize).collect()
            } else {
                // Windows can make none: at least the same order every time.
                name.to_string_lossy().to_lowercase().into_bytes().into()
            };
        }
        let mut head = [0; 8];
        let n = all.len().min(8);
        head[..n].copy_from_slice(&all[..n]);
        Key { head: u64::from_be_bytes(head), all }
    }
}

pub fn keys(items: &[Item]) -> Vec<Key> {
    let some = |items: &[Item]| {
        let mut maker = Maker::default();
        items.iter().map(|i| maker.key(&i.name)).collect::<Vec<_>>()
    };
    let hands = if items.len() < MANY { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4) };
    if hands == 1 {
        return some(items);
    }
    std::thread::scope(|s| {
        let parts: Vec<_> = items.chunks(items.len().div_ceil(hands)).map(|part| (part, std::thread::Builder::new().spawn_scoped(s, move || some(part)))).collect();
        // Without a thread it is done here.
        parts.into_iter().flat_map(|(part, hand)| hand.ok().and_then(|h| h.join().ok()).unwrap_or_else(|| some(part))).collect()
    })
}

fn by_name(a: (&Item, &Key), b: (&Item, &Key)) -> Ordering {
    // Names that Windows takes for alike, such as those that differ in case only, still have a place of their own.
    a.1.head.cmp(&b.1.head).then_with(|| a.1.all.cmp(&b.1.all)).then_with(|| a.0.name.cmp(&b.0.name))
}
/// What is behind the last dot. Folders have no kind.
fn ending(item: &Item) -> &[u8] {
    let name = item.name.as_encoded_bytes();
    match name.iter().rposition(|&b| b == b'.') {
        Some(at) if !item.folder => &name[at + 1..],
        _ => &[],
    }
}
fn by_ending(a: &[u8], b: &[u8]) -> Ordering {
    let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
}
fn turned(o: Ordering, down: bool) -> Ordering {
    if down {
        o.reverse()
    } else {
        o
    }
}

/// How two items stand. Down turns round only what is ordered by: folders stay in front, and those that are alike go by name.
pub fn compare(a: (&Item, &Key), b: (&Item, &Key), order: Order) -> Ordering {
    let main = match order.by {
        By::Name => return b.0.folder.cmp(&a.0.folder).then_with(|| turned(by_name(a, b), order.down)),
        By::Changed => a.0.changed.cmp(&b.0.changed),
        By::Size => a.0.size.cmp(&b.0.size),
        By::Kind => by_ending(ending(a.0), ending(b.0)),
    };
    b.0.folder.cmp(&a.0.folder).then(turned(main, order.down)).then_with(|| by_name(a, b))
}

/// The places of the items in this order. Quick for what is in order already.
pub fn places(items: &[Item], keys: &[Key], order: Order) -> Vec<u32> {
    struct Row {
        file: bool,
        main: u64,
        head: u64,
        at: u32,
    }
    let kinds: HashMap<&[u8], u64> = if order.by == By::Kind {
        // A folder has few kinds, so each gets a number and is looked at as text only here.
        let mut all: Vec<&[u8]> = items.iter().map(ending).collect::<std::collections::HashSet<_>>().into_iter().collect();
        all.sort_unstable_by(|a, b| by_ending(a, b));
        let mut n = 0;
        let mut kinds = HashMap::with_capacity(all.len());
        for (i, kind) in all.iter().enumerate() {
            n += u64::from(i > 0 && by_ending(all[i - 1], kind).is_ne());
            kinds.insert(*kind, n);
        }
        kinds
    } else {
        HashMap::new()
    };
    let mut rows: Vec<Row> = items
        .iter()
        .zip(keys)
        .enumerate()
        .map(|(at, (i, k))| Row {
            file: !i.folder,
            main: match order.by {
                By::Name => 0,
                By::Changed => i.changed,
                By::Size => i.size,
                By::Kind => kinds[ending(i)],
            },
            head: k.head,
            at: at as u32,
        })
        .collect();
    let names_down = order.down && order.by == By::Name;
    rows.sort_by(|a, b| {
        a.file.cmp(&b.file).then(turned(a.main.cmp(&b.main), order.down)).then_with(|| {
            let (i, j) = (a.at as usize, b.at as usize);
            turned(a.head.cmp(&b.head).then_with(|| by_name((&items[i], &keys[i]), (&items[j], &keys[j]))), names_down)
        })
    });
    rows.into_iter().map(|r| r.at).collect()
}

/// For whoever has only a list: made-up folders, and tests.
pub fn sort(items: &mut Vec<Item>, order: Order) {
    let places = places(items, &keys(items), order);
    *items = places.iter().map(|&at| items[at as usize].clone()).collect();
}

/// One case, letter by letter. The two small sigmas are one letter, of which the second only stands at the end of a word.
fn plain(text: &str, into: &mut String) {
    into.clear();
    if text.is_ascii() {
        into.push_str(text);
        into.make_ascii_lowercase();
    } else {
        into.extend(text.chars().flat_map(char::to_lowercase).map(|c| if c == 'ς' { 'σ' } else { c }));
    }
}
/// The items whose name has every word of the text somewhere in it. All of them for an empty text.
pub fn find(items: &[Item], text: &str) -> Vec<usize> {
    let mut name = String::new();
    plain(text, &mut name);
    let words: Vec<String> = name.split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return (0..items.len()).collect();
    }
    let mut has = |item: &Item| {
        plain(&item.name.to_string_lossy(), &mut name);
        words.iter().all(|w| name.contains(w.as_str()))
    };
    (0..items.len()).filter(|&at| has(&items[at])).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::StrCmpLogicalW;

    pub fn item(name: &str, folder: bool, size: u64, changed: u64) -> Item {
        Item { name: name.into(), folder, link: false, hidden: false, away: false, size, changed }
    }
    fn files(names: &[&str]) -> Vec<Item> {
        names.iter().map(|n| item(n, false, 0, 0)).collect()
    }
    fn names(items: &[Item]) -> Vec<String> {
        items.iter().map(|i| i.name.to_string_lossy().into_owned()).collect()
    }
    fn sorted(mut items: Vec<Item>, by: By, down: bool) -> Vec<String> {
        sort(&mut items, Order { by, down, hidden: false });
        names(&items)
    }

    #[test]
    fn order_numbers_in_names_count_as_numbers() {
        assert_eq!(sorted(files(&["file10", "File2", "file1", "FILE20", "file3"]), By::Name, false), ["file1", "File2", "file3", "file10", "FILE20"]);
        assert_eq!(sorted(files(&["file10", "File2", "file1"]), By::Name, true), ["file10", "File2", "file1"]);
    }
    #[test]
    fn order_is_the_one_of_explorer() {
        let mut all: Vec<String> = [
            "file2",
            "file10",
            "File3",
            "file 2",
            "file-1",
            "file_1",
            "file.1",
            "file01",
            "file001",
            "file1",
            "a-b",
            "ab",
            "a b",
            "a'b",
            "co-op",
            "coop",
            "-a",
            "_a",
            "(1)",
            "[x]",
            "!",
            "#1",
            "~tmp",
            ".git",
            "0",
            "00",
            "9",
            "10",
            "a1b",
            "a01b",
            "a1b2",
            "a1b10",
            "é",
            "e",
            "f",
            "E2",
            "ß",
            "ss",
            "Über",
            "uber",
            "日本",
            "ä",
            "z",
            "Z1",
            "1.10",
            "1.9",
            "1.2.3",
            "$x",
            "@x",
            "+x",
            "copy (2)",
            "copy (10)",
            "a,b",
            "a;b",
            "2020-01-02",
            "2020-1-3",
            "99999999999999999999999",
            "100000000000000000000000",
        ]
        .map(String::from)
        .into();
        for (folder, step) in [("C:/Windows/System32", 23), ("C:/Windows/WinSxS", 211)] {
            all.extend(std::fs::read_dir(folder).unwrap().step_by(step).filter_map(|e| e.ok()?.file_name().into_string().ok()));
        }
        let of: Vec<_> = all.iter().map(|n| (HSTRING::from(n), item(n, false, 0, 0), Key::of(OsStr::new(n)))).collect();
        for a in &of {
            for b in &of {
                // SAFETY: both texts live and end with a zero.
                let explorer = unsafe { StrCmpLogicalW(&a.0, &b.0) }.cmp(&0);
                assert_eq!((a.2.head, &a.2.all).cmp(&(b.2.head, &b.2.all)), explorer, "{} and {}", a.0, b.0);
            }
        }
    }
    #[test]
    fn order_folders_first_up_and_down_and_alike_by_name() {
        let all = || vec![item("b.txt", false, 5, 1), item("z", true, 0, 9), item("a10.PNG", false, 5, 3), item("a2.png", false, 5, 3), item("y", true, 0, 9), item("c", false, 70, 2)];
        assert_eq!(sorted(all(), By::Name, false), ["y", "z", "a2.png", "a10.PNG", "b.txt", "c"]);
        assert_eq!(sorted(all(), By::Name, true), ["z", "y", "c", "b.txt", "a10.PNG", "a2.png"]);
        assert_eq!(sorted(all(), By::Size, false), ["y", "z", "a2.png", "a10.PNG", "b.txt", "c"]);
        assert_eq!(sorted(all(), By::Size, true), ["y", "z", "c", "a2.png", "a10.PNG", "b.txt"]);
        assert_eq!(sorted(all(), By::Changed, true), ["y", "z", "a2.png", "a10.PNG", "c", "b.txt"]);
        assert_eq!(sorted(all(), By::Kind, false), ["y", "z", "c", "a2.png", "a10.PNG", "b.txt"]);
        assert_eq!(sorted(all(), By::Kind, true), ["y", "z", "b.txt", "a2.png", "a10.PNG", "c"]);
    }
    #[test]
    fn order_two_by_two_is_the_same_as_all_at_once() {
        let mut all: Vec<Item> = (0..400u64)
            .map(|n| item(&format!("{}{}.{}", ["a", "B", "ü"][n as usize % 3], n * 7919 % 211, ["txt", "PNG", "png", "7z"][n as usize % 4]), n % 5 == 0, n * 31 % 17, n * 13 % 11))
            .collect();
        for by in [By::Name, By::Changed, By::Kind, By::Size] {
            for down in [false, true] {
                let order = Order { by, down, hidden: false };
                sort(&mut all, order);
                let keys = keys(&all);
                assert!((1..all.len()).all(|n| compare((&all[n - 1], &keys[n - 1]), (&all[n], &keys[n]), order).is_le()), "{order:?}");
            }
        }
    }
    #[test]
    fn order_names_that_are_no_unicode_or_alike_have_a_place() {
        let odd = |last: u16| Item { name: OsString::from_wide(&[b'x' as u16, 0xD800, last]), ..item("", false, 0, 0) };
        let mut one = vec![odd(2), item("A", false, 0, 0), odd(1), item("a", false, 0, 0), item(&"n".repeat(255), false, 0, 0)];
        let mut other: Vec<Item> = one.iter().rev().cloned().collect();
        sort(&mut one, Order::default());
        sort(&mut other, Order::default());
        assert_eq!(one, other);
        assert_eq!(names(&one)[..2], ["A", "a"]);
    }
    #[test]
    fn order_finds_by_words() {
        let all = files(&["Holiday Rome 2024.jpg", "rome.txt", "ROMA.png", "Ünder.TXT", "ΟΔΟΣ"]);
        assert_eq!(find(&all, "rome"), [0, 1]);
        assert_eq!(find(&all, " 2024  ROME "), [0]);
        assert_eq!(find(&all, "üNDER"), [3]);
        assert_eq!(find(&all, "οδος"), [4]);
        assert_eq!(find(&all, "  ").len(), 5);
        assert!(find(&all, "rome q").is_empty());
    }
}
