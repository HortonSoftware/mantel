//! How things are said: names, sizes, times and kinds.
use crate::path::ending;
use crate::seen::Item;
use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::hash::BuildHasher;
use std::sync::OnceLock;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// 100 ns in a day.
const DAY: u64 = 864_000_000_000;

/// For showing only. Signs that turn the direction of writing can make a program look like a picture, so they are seen for what they are.
pub fn plain(name: &OsStr) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let s = name.to_string_lossy();
    if s.contains(odd) {
        s.replace(odd, "\u{fffd}")
    } else {
        s.into_owned()
    }
}
/// In a sentence.
pub fn called(name: &OsStr) -> String {
    format!("\u{201c}{}\u{201d}", plain(name))
}
/// Why nothing can have this name, in a line for the person. It is not about whether there is one already.
pub fn wrong_name(name: &OsStr) -> Option<String> {
    let text = name.to_string_lossy();
    if text.is_empty() {
        return Some("A name is needed.".into());
    }
    if text.encode_utf16().count() > 255 {
        return Some("This name is too long.".into());
    }
    if text.contains(|c: char| c < ' ' || r#"\/:*?"<>|"#.contains(c)) {
        return Some(r#"A name cannot have any of these: \ / : * ? " < > |"#.into());
    }
    if text.ends_with(['.', ' ']) {
        return Some("A name cannot end in a dot or a space.".into());
    }
    let first = text.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let port = |p: &str| first.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| "123456789\u{b9}\u{b2}\u{b3}".contains(c)));
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&first.as_str()) || port("COM") || port("LPT") {
        return Some(format!("Windows keeps the name {} for itself.", called(first.as_ref())));
    }
    None
}
/// The same for as long as something is called the same, whatever comes and goes around it. Another one every time the program runs: with
/// a number that anybody can work out, somebody could name two files so that they are taken for one.
pub fn key(name: &OsStr) -> u64 {
    static OURS: OnceLock<RandomState> = OnceLock::new();
    OURS.get_or_init(RandomState::new).hash_one(name.as_encoded_bytes())
}
/// The same number every time, for what has to be known again later. Never to tell things apart.
pub fn steady(name: &OsStr) -> u64 {
    name.as_encoded_bytes().iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

pub fn number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
pub fn items(n: usize) -> String {
    format!("{} {}", number(n), if n == 1 { "item" } else { "items" })
}
pub fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut unit = "";
    for u in ["KB", "MB", "GB", "TB", "PB"] {
        (v, unit) = (v / 1024.0, u);
        if v < 999.5 {
            break;
        }
    }
    if v < 9.95 {
        format!("{v:.1} {unit}")
    } else {
        format!("{v:.0} {unit}")
    }
}

pub fn now() -> u64 {
    // SAFETY: only gives back the time.
    let t = unsafe { GetSystemTimeAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
/// The clock of this place, with the summer time of that day.
fn local(ticks: u64) -> Option<SYSTEMTIME> {
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain numbers in and out.
    unsafe { FileTimeToSystemTime(&file, &mut utc).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)) }.ok()?;
    Some(here)
}
type Day = (u16, u16, u16);
fn day(t: &SYSTEMTIME) -> Day {
    (t.wYear, t.wMonth, t.wDay)
}
/// What "today" and "yesterday" are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Today {
    today: Day,
    yesterday: Day,
    /// In milliseconds: how long it stays so.
    pub left: u64,
}
impl Today {
    pub fn at(now: u64) -> Today {
        let Some(t) = local(now) else { return Today::default() };
        let gone = (t.wHour as u64 * 60 + t.wMinute as u64) * 60_000 + t.wSecond as u64 * 1000;
        // From noon to noon, so that a day of 23 hours is one, too.
        let noon = now.saturating_sub(gone * 10_000) + DAY / 2;
        Today { today: day(&t), yesterday: local(noon.saturating_sub(DAY)).map(|t| day(&t)).unwrap_or_default(), left: 86_400_000 - gone.min(86_400_000) + 1000 }
    }
}
pub fn when(ticks: u64, today: &Today) -> String {
    if ticks == 0 {
        return String::new();
    }
    let Some(t) = local(ticks) else { return String::new() };
    let clock = format!("{}:{:02} {}", (t.wHour + 11) % 12 + 1, t.wMinute, if t.wHour < 12 { "AM" } else { "PM" });
    let d = day(&t);
    if d == today.today {
        return format!("Today, {clock}");
    }
    if d == today.yesterday {
        return format!("Yesterday, {clock}");
    }
    let month = MONTHS[(t.wMonth as usize).clamp(1, 12) - 1];
    if t.wYear == today.today.0 {
        format!("{month} {}, {clock}", t.wDay)
    } else {
        format!("{month} {}, {}, {clock}", t.wDay, t.wYear)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Picture,
    Video,
    Sound,
    Archive,
    Program,
    Other,
}
pub fn sort(ending: &str) -> Sort {
    match ending {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "heic" | "avif" | "tif" | "tiff" | "ico" | "raw" | "psd" => Sort::Picture,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "mpg" | "mpeg" => Sort::Video,
        "mp3" | "wav" | "flac" | "m4a" | "ogg" | "opus" | "aac" | "wma" | "mid" => Sort::Sound,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "cab" => Sort::Archive,
        "exe" | "msi" | "com" => Sort::Program,
        _ => Sort::Other,
    }
}
/// The ending is always in it, so that a list ordered by it looks ordered.
pub fn kind(i: &Item) -> String {
    match (i.folder, i.link) {
        (true, true) => return "Link to a folder".into(),
        (true, false) => return "Folder".into(),
        (false, true) => return "Link".into(),
        _ => {}
    }
    let e = ending(&i.name);
    if e.is_empty() || e.chars().count() > 12 {
        return "File".into();
    }
    let of = match sort(&e) {
        Sort::Picture => "picture",
        Sort::Video => "video",
        Sort::Sound => "sound",
        Sort::Archive => "archive",
        Sort::Program => "program",
        Sort::Other => "file",
    };
    format!("{} {of}", plain(OsStr::new(&e)).to_uppercase())
}

const DOTS: &str = "\u{2026}";
/// How many of these letters fit, with something behind them.
fn fits(c: &[char], w: f32, behind: &str, measure: &dyn Fn(&str) -> f32) -> usize {
    let (mut low, mut high) = (0, c.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        let s: String = c[..mid].iter().collect();
        if measure(&(s + behind)) <= w {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}
/// A name in one line. One that is too long is cut in its middle, because the end tells what it is, and which of several it is.
pub fn fit(name: &str, w: f32, measure: &dyn Fn(&str) -> f32) -> String {
    if measure(name) <= w {
        return name.into();
    }
    let c: Vec<char> = name.chars().collect();
    let ending = c.iter().rposition(|c| *c == '.').map(|i| c.len() - i).filter(|n| *n <= 8 && *n < c.len()).unwrap_or(0);
    for before in [6, 3, 0] {
        let n = (ending + before).min(c.len() / 2);
        let tail: String = c[c.len() - n..].iter().collect();
        let head = fits(&c[..c.len() - n], w, &format!("{DOTS}{tail}"), measure);
        if head >= 6.max(n / 2) {
            let head: String = c[..head].iter().collect();
            return format!("{}{DOTS}{}", head.trim_end(), tail.trim_start());
        }
    }
    let head: String = c[..fits(&c, w, DOTS, measure)].iter().collect();
    format!("{}{DOTS}", head.trim_end())
}
/// A name in up to two lines.
pub fn two(name: &str, w: f32, measure: &dyn Fn(&str) -> f32) -> (String, String) {
    if measure(name) <= w {
        return (name.into(), String::new());
    }
    let c: Vec<char> = name.chars().collect();
    let most = fits(&c, w, "", measure).max(1);
    // Behind a gap in the name, if there is one that leaves the first line not too short.
    // The ending does not go alone.
    let last = c.iter().rposition(|c| *c == '.').map_or(0, |i| i + 1);
    let gap = (1..=most).rev().take_while(|i| *i * 5 >= most * 2).find(|i| *i != last && matches!(c[i - 1], ' ' | '-' | '_' | '.' | ',' | ')'));
    let at = gap.unwrap_or(most);
    let one: String = c[..at].iter().collect();
    let rest: String = c[at..].iter().collect();
    (one.trim_end().into(), fit(rest.trim_start(), w, measure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_cannot_be_are_known() {
        for n in ["", "a/b", "a\\b", "a:b", "what?", "a\tb", "end.", "end ", "nul", "NUL.txt", "com1.log", "Lpt\u{b2}", "con .txt", &"a".repeat(256)] {
            assert!(wrong_name(n.as_ref()).is_some(), "{n:?}");
        }
        for n in ["a", ".secret", " a", "com", "com10.txt", "null.txt", "console", "a.b.c", "\u{e4}\u{1f6a2}", &"a".repeat(255)] {
            assert_eq!(wrong_name(n.as_ref()), None, "{n:?}");
        }
    }
    #[test]
    fn sizes_and_numbers_are_short() {
        for (n, s) in [(0, "0 B"), (999, "999 B"), (1000, "1.0 KB"), (1536, "1.5 KB"), (10_240, "10 KB"), (1_023_600, "1.0 MB"), (5_368_709_120, "5.0 GB"), (u64::MAX, "16384 PB")] {
            assert_eq!(size(n), s);
        }
        assert_eq!((items(1), items(0), items(100_000), items(999)), ("1 item".into(), "0 items".into(), "100,000 items".into(), "999 items".into()));
    }
    #[test]
    fn times_are_said_by_day() {
        // Somewhen in September 2026. The place of this computer is not known, so only what holds everywhere is looked at.
        let now = 134_347_000_000_000_000;
        let t = Today::at(now);
        assert!(when(now, &t).starts_with("Today, ") && when(now, &t).ends_with('M'));
        let noon = now - (now % DAY) - DAY * 40;
        assert!(!when(noon, &t).contains("day") && !when(noon, &t).contains("2026"), "{}", when(noon, &t));
        assert!(when(now - DAY * 400, &t).contains("2025"));
        assert!((1..=5).any(|i| when(now - DAY * i / 4, &t).starts_with("Yesterday, ")));
        assert_eq!(when(0, &t), "");
        assert!(t.left > 0 && t.left <= 86_401_000);
        // Later on the same day it is still that day, and then it is not.
        assert_eq!(Today::at(now + (t.left - 2000) * 10_000).today, t.today);
        assert_eq!(Today::at(now + (t.left + 1000) * 10_000).yesterday, t.today);
    }
    #[test]
    fn long_names_keep_their_ending() {
        let ten = |s: &str| s.chars().count() as f32 * 10.0;
        assert_eq!(fit("boat.txt", 100.0, &ten), "boat.txt");
        assert_eq!(fit("Report of the harbour 2026 final.docx", 200.0, &ten), "Report o\u{2026}final.docx");
        assert_eq!(fit("Report of the harbour 2026 final.docx", 120.0, &ten), "Report\u{2026}.docx");
        assert_eq!(fit("Report of the harbour 2026 final.docx", 60.0, &ten), "Repor\u{2026}");
        assert_eq!(two("Report of the harbour.docx", 160.0, &ten), ("Report of the".into(), "harbour.docx".into()));
        assert_eq!(two("Boat with a red sail.png", 210.0, &ten), ("Boat with a red".into(), "sail.png".into()));
        assert_eq!(two("aaaaaaaaaaaaaaaaaaaaaaaa", 100.0, &ten), ("aaaaaaaaaa".into(), "aa\u{2026}".to_string().replace("aa\u{2026}", &fit("aaaaaaaaaaaaaa", 100.0, &ten))));
        for w in 0..60 {
            let s = fit("Report of the harbour 2026 final.docx", w as f32 * 10.0, &ten);
            assert!(w == 0 || ten(&s) <= w as f32 * 10.0, "{s} in {w}");
        }
    }
    #[test]
    fn names_hide_nothing() {
        assert_eq!(plain(OsStr::new("photo\u{202e}gnp.exe")), "photo\u{fffd}gnp.exe");
        let i = |name: &str, folder, link| Item { name: name.into(), folder, link, hidden: false, away: false, size: 0, changed: 0 };
        for (n, folder, link, want) in [
            ("a.PNG", false, false, "PNG picture"),
            ("a", false, false, "File"),
            ("a.b", true, false, "Folder"),
            ("a.xyz", false, false, "XYZ file"),
            ("a", true, true, "Link to a folder"),
            (".gitignore", false, false, "File"),
        ] {
            assert_eq!(kind(&i(n, folder, link)), want);
        }
    }
}
