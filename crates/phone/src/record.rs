//! What was noted about the link: when it was up, when it broke, and how long a dismissal took in each direction, with how deep the
//! phone slept. No contents, no names and no addresses, so it lies on the disk as plain lines.

use crate::talk::{Line, State, What};
use crate::when::{clock, day_and_clock, length, now, HOUR};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// So many lines are kept, and up to twice as many until the file is written anew.
const MOST: usize = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Pc,
    Phone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub side: Side,
    #[serde(flatten)]
    pub line: Line,
}

pub struct Record {
    path: PathBuf,
    entries: Vec<Entry>,
    /// Lines in the file.
    written: usize,
}

impl Record {
    pub fn open(folder: &Path) -> Record {
        let path = folder.join("record.jsonl");
        let entries = read(&path);
        Record { path, written: entries.len(), entries }
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    /// The number of the last line that the phone has sent.
    pub fn seen(&self) -> u64 {
        self.entries.iter().rev().find(|e| e.side == Side::Phone).map_or(0, |e| e.line.n)
    }
    /// If the disk is full the record has a hole, and nothing else suffers.
    pub fn add(&mut self, side: Side, lines: impl IntoIterator<Item = Line>) {
        let new: Vec<Entry> = lines.into_iter().map(|line| Entry { side, line }).collect();
        let text = say(&new);
        self.written += new.len();
        self.entries.extend(new);
        if self.written < 2 * MOST {
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).and_then(|mut f| f.write_all(text.as_bytes()));
        } else {
            self.entries.drain(..self.entries.len() - MOST);
            self.written = MOST;
            let new = self.path.with_extension("new");
            let _ = std::fs::write(&new, say(&self.entries)).and_then(|()| std::fs::rename(&new, &self.path));
        }
    }
}

fn say(entries: &[Entry]) -> String {
    entries.iter().filter_map(|e| serde_json::to_string(e).ok()).fold(String::new(), |t, l| t + &l + "\n")
}
/// A line that was cut off by a power cut is passed over.
fn read(path: &Path) -> Vec<Entry> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// For the command line: reads the file that the module writes, also while it runs.
pub fn print(hours: Option<u64>) -> Result<(), Box<dyn std::error::Error>> {
    let home = match std::env::var_os("MANTEL_HOME") {
        Some(h) => PathBuf::from(h),
        // Core has its modules and what they keep in the same folder, wherever that is.
        None => home_of(&std::env::current_exe()?).map_or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| Path::new(&l).join("Mantel")).ok_or("There is no folder of the person."), Ok)?,
    };
    let file = home.join("data").join(crate::ID).join("record.jsonl");
    if !file.is_file() {
        return Err(format!("Nothing has been noted yet in {}.", file.display()).into());
    }
    print!("{}", report(&read(&file), now(), hours));
    Ok(())
}
/// Of `<home>\modules\phone\mantel-phone.exe`.
fn home_of(program: &Path) -> Option<PathBuf> {
    let modules = program.parent()?.parent()?;
    modules.file_name()?.eq_ignore_ascii_case("modules").then(|| modules.parent().map(Path::to_path_buf))?
}

/// Since the last test was begun, or the last `hours`; without either the last day.
pub fn report(all: &[Entry], now: u64, hours: Option<u64>) -> String {
    let test = all.iter().rev().find(|e| e.side == Side::Pc && e.line.what == What::Test).map(|e| e.line.at);
    let from = match (hours, test) {
        (Some(h), _) => now.saturating_sub(h.saturating_mul(HOUR)),
        (None, Some(t)) => t,
        (None, None) => now.saturating_sub(24 * HOUR),
    };
    let mut out = format!("{} to {}\n", day_and_clock(from), day_and_clock(now));
    link(&mut out, all, from, now);
    let of = |side, what| all.iter().filter(|e| e.side == side && e.line.what == what && e.line.at >= from && e.line.at <= now).map(|e| &e.line).collect::<Vec<_>>();
    times(&mut out, "Dismissed on the PC, gone on the phone", &of(Side::Pc, What::Dismissed));
    times(&mut out, "Removed on the phone, gone on the PC", &of(Side::Phone, What::Removed));
    times(&mut out, "New on the phone, there on the PC", &of(Side::Phone, What::Posted));
    let missed = of(Side::Pc, What::Missed).len();
    if missed > 0 {
        let _ = writeln!(out, "\n{missed} tests could not be done: the link was down, or the phone may not post notifications.");
    }
    idle(&mut out, all, from, now);
    out
}

fn link(out: &mut String, all: &[Entry], from: u64, now: u64) {
    let (mut up, mut since, mut total) = (false, from, 0);
    let mut breaks: Vec<(u64, Option<u64>)> = Vec::new();
    for l in all.iter().filter(|e| e.side == Side::Pc && e.line.at <= now).map(|e| &e.line) {
        // A new start of the program ends whatever was before, also if it could not say so.
        let next = match l.what {
            What::Up => true,
            What::Down | What::Start => false,
            _ => continue,
        };
        if l.at < from {
            up = next;
            continue;
        }
        match (up, next) {
            (true, false) => {
                total += l.at.saturating_sub(since);
                breaks.push((l.at, None));
            }
            (false, true) => {
                since = l.at;
                if let Some((at, back @ None)) = breaks.last_mut() {
                    *back = Some(l.at.saturating_sub(*at));
                }
            }
            _ => {}
        }
        up = next;
    }
    if up {
        total += now.saturating_sub(since);
    }
    let _ = writeln!(out, "\nLink\n  up {} of {}, broke {} times", length(total), length(now - from), breaks.len());
    const SHOWN: usize = 20;
    if breaks.len() > SHOWN {
        let _ = writeln!(out, "  the last {SHOWN}:");
    }
    for (at, back) in breaks.iter().skip(breaks.len().saturating_sub(SHOWN)) {
        let _ = match back {
            Some(b) => writeln!(out, "  {:>8}  back after {}", clock(*at), length(*b)),
            None => writeln!(out, "  {:>8}  not back yet", clock(*at)),
        };
    }
}

fn times(out: &mut String, title: &str, lines: &[&Line]) {
    let _ = writeln!(out, "\n{title}");
    if lines.is_empty() {
        let _ = writeln!(out, "  never");
        return;
    }
    const STATES: [(Option<State>, &str); 6] = [
        (Some(State::Awake), "in use"),
        (Some(State::ScreenOff), "screen off"),
        (Some(State::LightIdle), "light idle"),
        (Some(State::DeepIdle), "deep idle"),
        (Some(State::Unknown), "unknown"),
        (None, "no answer"),
    ];
    for (state, name) in STATES {
        let some: Vec<_> = lines.iter().filter(|l| l.state == state).collect();
        let mut ms: Vec<u64> = some.iter().filter_map(|l| l.ms).collect();
        ms.sort_unstable();
        let lost = some.len() - ms.len();
        match (ms.get(ms.len() / 2), ms.last()) {
            (Some(usual), Some(most)) => {
                let _ = write!(out, "  {name:<11}{:>4} times   usually {:<8} slowest {}", ms.len(), length(*usual), length(*most));
                let _ = if lost > 0 { writeln!(out, "   and {lost} without an answer") } else { writeln!(out) };
            }
            _ if lost > 0 => {
                let _ = writeln!(out, "  {name:<11}{lost:>4} times without an answer");
            }
            _ => {}
        }
    }
}

/// How long the phone was in which state, as it said itself.
fn idle(out: &mut String, all: &[Entry], from: u64, now: u64) {
    let mut sums = [0u64; 2];
    let mut last: Option<(u64, State)> = None;
    let mut told = false;
    let lines = all.iter().filter(|e| e.side == Side::Phone && e.line.what == What::Idle && e.line.at <= now);
    for (at, state) in lines.filter_map(|e| Some((e.line.at, e.line.state?))).chain([(now, State::Unknown)]) {
        if let Some((since, s)) = last {
            let sum = match s {
                State::LightIdle => Some(0),
                State::DeepIdle => Some(1),
                _ => None,
            };
            if let Some(i) = sum {
                sums[i] += at.saturating_sub(since.max(from));
                told |= at > from;
            }
        }
        last = Some((at, state));
    }
    if told {
        let _ = writeln!(out, "\nThe phone was in light idle for {} and in deep idle for {}.", length(sums[0]), length(sums[1]));
    } else {
        let _ = writeln!(out, "\nThe phone was not idle, or has not said so.");
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn the_record_is_found_beside_the_program() {
        assert_eq!(home_of(Path::new(r"C:\Mantel\modules\phone\mantel-phone.exe")), Some(r"C:\Mantel".into()));
        assert_eq!(home_of(Path::new(r"C:\build\target\release\mantel-phone.exe")), None);
    }

    pub fn line(at: u64, what: What) -> Line {
        Line { n: 0, at, what, ms: None, state: None, trial: false }
    }
    const T: u64 = 1_790_000_000_000;
    const M: u64 = 60_000;

    #[test]
    fn a_night_gives_an_answer() {
        let pc = |l: Line| Entry { side: Side::Pc, line: l };
        let phone = |l: Line| Entry { side: Side::Phone, line: l };
        let took = |at, what, ms, state| Line { ms, state, ..line(at, what) };
        let all = [
            pc(line(T - 90 * M, What::Start)),
            pc(line(T - 89 * M, What::Up)),
            pc(took(T - 80 * M, What::Dismissed, Some(9000), Some(State::Awake))),
            pc(line(T, What::Test)),
            phone(took(T + 30 * M, What::Idle, None, Some(State::LightIdle))),
            pc(took(T + 40 * M, What::Dismissed, Some(110), Some(State::LightIdle))),
            phone(took(T + 60 * M, What::Idle, None, Some(State::DeepIdle))),
            pc(took(T + 80 * M, What::Dismissed, Some(400), Some(State::DeepIdle))),
            pc(took(T + 100 * M, What::Dismissed, Some(300), Some(State::DeepIdle))),
            pc(took(T + 120 * M, What::Dismissed, Some(2100), Some(State::DeepIdle))),
            pc(took(T + 130 * M, What::Dismissed, None, None)),
            pc(line(T + 130 * M, What::Down)),
            pc(line(T + 134 * M, What::Up)),
            phone(took(T + 140 * M, What::Removed, Some(90), Some(State::DeepIdle))),
            phone(took(T + 480 * M, What::Idle, None, Some(State::Awake))),
            pc(line(T + 490 * M, What::Missed)),
        ];
        let r = report(&all, T + 500 * M, None);
        println!("{r}");
        for part in [
            "up 8 h 16 min of 8 h 20 min, broke 1 times",
            "back after 4 min",
            "light idle    1 times   usually 0.11 s   slowest 0.11 s",
            "deep idle     3 times   usually 0.40 s   slowest 2.10 s",
            "no answer     1 times without an answer",
            "deep idle     1 times   usually 0.09 s",
            "1 tests could not be done",
            "light idle for 30 min and in deep idle for 7 h 0 min",
        ] {
            assert!(r.contains(part), "{part}\n{r}");
        }
        // From before the test.
        assert!(!r.contains("9.00 s") && report(&all, T + 500 * M, Some(24)).contains("9.00 s"));
        assert!(report(&[], T, None).contains("up 0.00 s"));
    }

    #[test]
    fn the_file_does_not_grow_for_ever() {
        let dir = std::env::temp_dir().join(format!("mantel-phone-record-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut r = Record::open(&dir);
        r.add(Side::Phone, (1..=2 * MOST as u64 - 1).map(|n| Line { n, ..line(n, What::Posted) }));
        assert_eq!(Record::open(&dir).entries().len(), 2 * MOST - 1);
        r.add(Side::Pc, [line(7, What::Up)]);
        let again = Record::open(&dir);
        assert_eq!((again.entries().len(), again.seen()), (MOST, 2 * MOST as u64 - 1));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
