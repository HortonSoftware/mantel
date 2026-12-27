//! What Steam is loading, from the files that it writes beside its games: `steamapps/appmanifest_<number>.acf` in each library, and
//! `steamapps/libraryfolders.vdf` with the list of the libraries. Steam documents neither. That they hold a name, state flags and how many
//! bytes of how many have arrived is known from many public descriptions; how often Steam writes them while it loads is not.
//!
//! So nothing is believed that has not changed while we were watching: an old file of an update that was once stopped is not a download.
//! Windows says when something in these folders has changed; nobody looks at intervals.
use crate::book::{plain, News, Source, State};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};

/// Another folder than that of the Steam that is installed. Tests always say one.
pub const VARIABLE: &str = "MANTEL_STEAM";
const LIBRARIES: &str = "libraryfolders.vdf";
/// Steam writes several files at once, and a new one beside the old one.
const SETTLE: Duration = Duration::from_millis(250);
/// Far more than any of these files is.
const LARGE: u64 = 4 << 20;

/// Where Steam is. None: there is none, or this is a test that says nothing about it.
pub fn folder() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os(VARIABLE) {
        return Some(f.into());
    }
    if mantel_browser::native::test_host().is_some() || std::env::var_os("MANTEL_TEST").is_some() {
        return None;
    }
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    // SAFETY: the buffer is as large as said.
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(r"Software\Valve\Steam"), &HSTRING::from("SteamPath"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    (read == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).replace('/', "\\").into())
}

/// The words of such a file: names and values in quotes, and braces.
#[derive(Debug, PartialEq)]
enum Word {
    Text(String),
    Open,
    Close,
}
fn words(s: &str) -> Vec<Word> {
    let (mut out, mut c) = (vec![], s.chars().peekable());
    while let Some(x) = c.next() {
        match x {
            '{' => out.push(Word::Open),
            '}' => out.push(Word::Close),
            '"' => {
                let mut t = String::new();
                while let Some(x) = c.next() {
                    match x {
                        '"' => break,
                        '\\' => t.extend(c.next()),
                        x => t.push(x),
                    }
                }
                out.push(Word::Text(t));
            }
            '/' if c.peek() == Some(&'/') => while c.next().is_some_and(|x| x != '\n') {},
            _ => {}
        }
    }
    out
}
/// Every value with its depth and its name in small letters.
fn values(s: &str) -> Vec<(usize, String, String)> {
    let (mut out, mut depth, mut name) = (vec![], 0usize, None);
    for w in words(s) {
        match (w, name.take()) {
            (Word::Open, _) => depth += 1,
            (Word::Close, _) => depth = depth.saturating_sub(1),
            (Word::Text(v), Some(n)) => out.push((depth, n, v)),
            (Word::Text(n), None) => name = Some(n.to_lowercase()),
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub app: u32,
    pub name: String,
    pub flags: u32,
    pub got: u64,
    pub all: u64,
}
/// There is something to load, now or some time.
const REQUIRED: u32 = 2;
const INSTALLED: u32 = 4;
const PAUSED: u32 = 512;
/// An update runs, has begun, or something is being loaded, put in place, checked or added.
const WORKING: u32 = 256 | 1024 | 65_536 | 131_072 | 262_144 | 524_288 | 1_048_576 | 2_097_152 | 4_194_304;
impl Game {
    pub fn read(text: &str) -> Option<Game> {
        let all = values(text);
        // The state itself is one deep. What is deeper belongs to parts of the game.
        let get = |n: &str| all.iter().find(|v| v.0 == 1 && v.1 == n).map(|v| v.2.as_str());
        let number = |n: &str| get(n).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let app = get("appid")?.parse().ok()?;
        let name = get("name").map(plain).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Game {app}"));
        Some(Game { app, name, flags: number("stateflags") as u32, got: number("bytesdownloaded"), all: number("bytestodownload") })
    }
    fn state(&self) -> Option<State> {
        match self.flags {
            f if f & PAUSED != 0 => Some(State::Paused),
            f if f & WORKING != 0 && self.all > 0 => Some(State::Running),
            f if f & (WORKING | REQUIRED) == 0 && f & INSTALLED != 0 => Some(State::Done),
            _ => None,
        }
    }
    fn news(&self, state: State) -> News {
        News {
            source: Source::Steam(self.app),
            name: self.name.clone(),
            path: None,
            got: if state == State::Done { self.all } else { self.got.min(self.all) },
            all: (self.all > 0).then_some(self.all),
            state,
            more: false,
        }
    }
}

/// What has happened between two looks at the files.
#[derive(Debug, PartialEq)]
pub enum Said {
    News(News),
    /// It is not being loaded any more, and not done either.
    Left(u32),
}

type Stamp = (Option<SystemTime>, u64);
/// All manifests as they were at the last look.
#[derive(Default)]
struct Files {
    known: HashMap<PathBuf, (Stamp, Option<Game>)>,
    /// Those that were seen loading.
    loading: HashMap<u32, State>,
}
impl Files {
    /// The first look only remembers.
    fn look(&mut self, folders: &[PathBuf], first: bool) -> Vec<Said> {
        let mut out = vec![];
        let mut there = vec![];
        for e in folders.iter().filter_map(|f| std::fs::read_dir(f).ok()).flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let (path, Ok(m)) = (e.path(), std::fs::metadata(e.path())) else { continue };
            there.push(path.clone());
            let stamp = (m.modified().ok(), m.len());
            if m.len() > LARGE || self.known.get(&path).is_some_and(|k| k.0 == stamp) {
                continue;
            }
            // Just being written: it says so again when that is done.
            let Ok(b) = std::fs::read(&path) else { continue };
            let Some(game) = Game::read(&String::from_utf8_lossy(&b)) else { continue };
            let was = self.known.insert(path, (stamp, Some(game.clone()))).and_then(|k| k.1);
            if !first && was.as_ref() != Some(&game) {
                out.extend(self.changed(was.as_ref(), &game));
            }
        }
        let gone: Vec<_> = self.known.keys().filter(|p| !there.contains(p)).cloned().collect();
        for p in gone {
            let game = self.known.remove(&p).and_then(|k| k.1);
            // A library on a drive that is away for a moment looks the same. Then it begins anew.
            if let Some(app) = game.map(|g| g.app).filter(|a| self.loading.remove(a).is_some()) {
                out.push(Said::Left(app));
            }
        }
        out
    }
    fn changed(&mut self, was: Option<&Game>, game: &Game) -> Option<Said> {
        let known = self.loading.contains_key(&game.app);
        match game.state() {
            Some(State::Done) if known => {
                self.loading.remove(&game.app);
                // The numbers may be back at nothing by then.
                let last = Game { all: game.all.max(was.map_or(0, |w| w.all)), ..game.clone() };
                Some(Said::News(last.news(State::Done)))
            }
            // Only one that was loading can be paused.
            Some(s) if s == State::Running || s == State::Paused && known => {
                self.loading.insert(game.app, s);
                Some(Said::News(game.news(s)))
            }
            _ => self.loading.remove(&game.app).map(|_| Said::Left(game.app)),
        }
    }
}

/// `steamapps` in every library.
fn libraries(steam: &Path) -> Vec<PathBuf> {
    let main = steam.join("steamapps");
    let text = std::fs::read(main.join(LIBRARIES)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut all = vec![main];
    for v in values(&text) {
        // Long ago the path was the value itself.
        let old = v.0 == 1 && v.1.parse::<u32>().is_ok();
        let folder = PathBuf::from(v.2).join("steamapps");
        if (old || v.1 == "path") && folder.is_absolute() && !all.iter().any(|a| a.as_os_str().eq_ignore_ascii_case(folder.as_os_str())) {
            all.push(folder);
        }
    }
    all
}

struct Handles(Vec<HANDLE>);
// SAFETY: events and watches may be used from any thread.
unsafe impl Send for Handles {}
unsafe impl Sync for Handles {}

/// Watches until it is dropped.
pub struct Watch {
    stop: Arc<Handles>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Watch {
    pub fn start(steam: PathBuf, tell: impl Fn(Said) + Send + 'static) -> io::Result<Watch> {
        // SAFETY: no pointers.
        let stop = Arc::new(Handles(vec![unsafe { CreateEventW(None, true, false, None) }?]));
        let ours = stop.clone();
        let thread = std::thread::spawn(move || watch(&steam, ours.0[0], tell));
        Ok(Watch { stop, thread: Some(thread) })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the event is closed only after its thread has ended.
        unsafe {
            let _ = SetEvent(self.stop.0[0]);
            let _ = self.thread.take().map(|t| t.join());
            let _ = CloseHandle(self.stop.0[0]);
        }
    }
}
fn watch(steam: &Path, stop: HANDLE, tell: impl Fn(Said)) {
    let mut files = Files::default();
    let mut first = true;
    loop {
        let folders = libraries(steam);
        let list = |p: &Path| std::fs::read(p.join("steamapps").join(LIBRARIES)).ok();
        let libraries = list(steam);
        let mut waits = vec![stop];
        // Before the first look, so that nothing is missed in between.
        for f in folders.iter().take(60) {
            // SAFETY: the name lives through the call. What was opened is closed below.
            waits.extend(unsafe { FindFirstChangeNotificationW(&HSTRING::from(f.as_path()), false, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) }.ok());
        }
        let again = loop {
            files.look(&folders, first).into_iter().for_each(&tell);
            first = false;
            // SAFETY: all handles are open.
            let woke = unsafe { WaitForMultipleObjects(&waits, false, INFINITE) }.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if woke == 0 || woke >= waits.len() {
                break false;
            }
            std::thread::sleep(SETTLE);
            // SAFETY: as above.
            if unsafe { FindNextChangeNotification(waits[woke]) }.is_err() || list(steam) != libraries {
                break true;
            }
        };
        for w in &waits[1..] {
            // SAFETY: opened above, and nobody waits for it any more.
            let _ = unsafe { FindCloseChangeNotification(*w) };
        }
        // SAFETY: the event is open. A folder that is away must not be asked for in a circle.
        if !again || unsafe { WaitForMultipleObjects(&[stop], false, 2000) } == WAIT_OBJECT_0 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Made up after public descriptions.
    fn manifest(app: u32, flags: u32, got: u64, all: u64) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{app}\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"Harbour \\\"{app}\\\"\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"Harbour\"\n\t\"BytesToDownload\"\t\t\"{all}\"\n\t\"BytesDownloaded\"\t\t\"{got}\"\n\t\"InstalledDepots\"\n\t{{\n\t\t\"5\"\n\t\t{{\n\t\t\t\"name\"\t\t\"not this\"\n\t\t}}\n\t}}\n\t\"UserConfig\"\n\t{{\n\t}}\n}}\n")
    }
    struct Scratch(PathBuf);
    impl Scratch {
        fn new(what: &str) -> Scratch {
            let f = std::env::temp_dir().join(format!("mantel-steam-{what}-{}", std::process::id()));
            std::fs::create_dir_all(f.join("steamapps")).unwrap();
            Scratch(f)
        }
        fn put(&self, app: u32, text: &str) {
            let f = self.0.join("steamapps").join(format!("appmanifest_{app}.acf"));
            std::fs::write(f.with_extension("tmp"), text).unwrap();
            std::fs::rename(f.with_extension("tmp"), f).unwrap();
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_manifest_is_read_whatever_is_in_it() {
        assert_eq!(Game::read(&manifest(7, 1026, 25, 100)).unwrap(), Game { app: 7, name: "Harbour \"7\"".into(), flags: 1026, got: 25, all: 100 });
        for half in ["", "\"AppState\" {", "\"AppState\" { \"appid\" \"x\" }", "}}}{{\"", "\"a\" \"\\"] {
            assert_eq!(Game::read(half), None);
        }
        let state = |f, all| Game { app: 1, name: String::new(), flags: f, got: 0, all }.state();
        assert_eq!(
            [state(4, 0), state(1026, 9), state(1030, 9), state(1026 | 512, 9), state(6, 9), state(1026, 0)],
            [Some(State::Done), Some(State::Running), Some(State::Running), Some(State::Paused), None, None]
        );
    }
    #[test]
    fn libraries_are_found_in_the_new_and_the_old_list() {
        let s = Scratch::new("list");
        let main = s.0.join("steamapps");
        assert_eq!(libraries(&s.0), [main.clone()]);
        std::fs::write(main.join(LIBRARIES), r#""libraryfolders" { "0" { "path" "D:\\Games" "apps" { "7" "123" } } "1" { "path" "E:\\More" } }"#).unwrap();
        assert_eq!(libraries(&s.0), [main.clone(), r"D:\Games\steamapps".into(), r"E:\More\steamapps".into()]);
        std::fs::write(main.join(LIBRARIES), r#""LibraryFolders" { "TimeNextStatsReport" "5" "1" "D:\\Games" }"#).unwrap();
        assert_eq!(libraries(&s.0), [main, r"D:\Games\steamapps".into()]);
    }
    #[test]
    fn only_what_changes_while_we_watch_is_a_download() {
        let s = Scratch::new("watch");
        // Stopped long ago.
        s.put(1, &manifest(1, 1026, 50, 100));
        s.put(2, &manifest(2, 4, 0, 0));
        let (to, from) = channel();
        let w = Watch::start(s.0.clone(), move |x| drop(to.send(x))).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let next = || match from.recv_timeout(Duration::from_secs(5)) {
            Ok(Said::News(n)) => (n.source, n.got, n.all, Some(n.state)),
            Ok(Said::Left(a)) => (Source::Steam(a), 0, None, None),
            Err(e) => panic!("{e}"),
        };
        for (flags, got, all, to) in [
            (1026, 0, 1000, (0, Some(1000), Some(State::Running))),
            (1026, 400, 1000, (400, Some(1000), Some(State::Running))),
            (1026 | 512, 400, 1000, (400, Some(1000), Some(State::Paused))),
            (1026, 1000, 1000, (1000, Some(1000), Some(State::Running))),
            (4, 0, 0, (1000, Some(1000), Some(State::Done))),
        ] {
            s.put(3, &manifest(3, flags, got, all));
            assert_eq!(next(), (Source::Steam(3), to.0, to.1, to.2));
        }
        // An installed game that only notes when it was played last.
        s.put(2, &manifest(2, 4, 0, 0).replace("Harbour\"\n", "Harbour\"\n\t\"LastPlayed\"\t\"9\"\n"));
        s.put(3, &manifest(3, 1026, 1, 10));
        assert_eq!(next().1, 1);
        std::fs::remove_file(s.0.join("steamapps").join("appmanifest_3.acf")).unwrap();
        assert_eq!(next(), (Source::Steam(3), 0, None, None));
        drop(w);
        assert!(from.try_recv().is_err(), "nothing else was said");
    }
}
