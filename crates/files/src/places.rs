//! Where one can go: the known folders of the person, their clouds, and the drives.
//!
//! Each drive is asked on a thread of its own, as one that sleeps or is on a server may take long. It is in the list as soon as it has
//! answered. While it has not, nobody asks it again, so there is never more than one thread for a letter.
use crate::lock;
use crate::seen::{Places, Shortcut, Sign, Told};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::core::{GUID, HSTRING};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

/// The numbers that `GetDriveTypeW` gives.
const NO_ROOT: u32 = 1;
const REMOVABLE: u32 = 2;
const REMOTE: u32 = 4;
const DISC: u32 = 5;

/// What asks Windows, so that tests can have drives that never answer.
trait Ask: Send + Sync {
    fn known(&self) -> Vec<Shortcut>;
    /// A bit for each letter.
    fn letters(&self) -> u32;
    fn drive(&self, letter: char) -> Option<Shortcut>;
}

#[derive(Default)]
struct Letter {
    asking: bool,
    /// It has to be asked once more, as it may be another drive by now.
    more: bool,
    is: Option<Shortcut>,
}
#[derive(Default)]
struct Desk {
    known: Vec<Shortcut>,
    letters: [Letter; 26],
    looking: bool,
    more: bool,
}
struct Inside {
    ask: Box<dyn Ask>,
    desk: Mutex<Desk>,
    all: Mutex<Arc<Vec<Shortcut>>>,
    told: Told,
}

/// The places of this PC.
pub struct Real(Arc<Inside>);
impl Real {
    /// Begins to look, and comes back at once.
    pub fn new(told: Told) -> Real {
        Real::with(Box::new(Windows), told)
    }
    fn with(ask: Box<dyn Ask>, told: Told) -> Real {
        let real = Real(Arc::new(Inside { ask, desk: Mutex::default(), all: Mutex::default(), told }));
        real.again();
        real
    }
}
impl Places for Real {
    fn all(&self) -> Arc<Vec<Shortcut>> {
        lock(&self.0.all).clone()
    }
    fn again(&self) {
        {
            let mut d = lock(&self.0.desk);
            if std::mem::replace(&mut d.looking, true) {
                d.more = true;
                return;
            }
        }
        let inside = self.0.clone();
        if thread(move || inside.look()).is_err() {
            lock(&self.0.desk).looking = false;
        }
    }
}
fn thread(work: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new().name("files-places".into()).spawn(work).map(drop)
}

impl Inside {
    fn look(self: Arc<Self>) {
        crate::disk::prepare_thread();
        loop {
            let (known, there) = (self.ask.known(), self.ask.letters());
            let mut ask = vec![];
            {
                let mut d = lock(&self.desk);
                d.known = known;
                for (n, l) in d.letters.iter_mut().enumerate() {
                    if there & 1 << n == 0 {
                        l.is = None;
                        // What is still being asked is about one that has gone.
                        l.more = l.asking;
                    } else if std::mem::replace(&mut l.asking, true) {
                        l.more = true;
                    } else {
                        ask.push(n);
                    }
                }
                self.publish(&d);
            }
            for n in ask {
                let inside = self.clone();
                if thread(move || inside.ask(n)).is_err() {
                    lock(&self.desk).letters[n].asking = false;
                }
            }
            let mut d = lock(&self.desk);
            if !std::mem::take(&mut d.more) {
                d.looking = false;
                return;
            }
        }
    }
    fn ask(&self, n: usize) {
        crate::disk::prepare_thread();
        loop {
            let is = if self.ask.letters() & 1 << n == 0 { None } else { self.ask.drive(char::from(b'A' + n as u8)) };
            let mut d = lock(&self.desk);
            let l = &mut d.letters[n];
            if std::mem::take(&mut l.more) {
                continue;
            }
            (l.asking, l.is) = (false, is);
            self.publish(&d);
            return;
        }
    }
    fn publish(&self, d: &Desk) {
        let all: Vec<Shortcut> = d.known.iter().chain(d.letters.iter().filter_map(|l| l.is.as_ref())).cloned().collect();
        {
            let mut now = lock(&self.all);
            if **now == all {
                return;
            }
            *now = Arc::new(all);
        }
        (self.told)();
    }
}

struct Windows;
impl Ask for Windows {
    fn known(&self) -> Vec<Shortcut> {
        let mut all: Vec<Shortcut> = [
            ("Home", FOLDERID_Profile, Sign::Home),
            ("Desktop", FOLDERID_Desktop, Sign::Desktop),
            ("Documents", FOLDERID_Documents, Sign::Documents),
            ("Downloads", FOLDERID_Downloads, Sign::Downloads),
            ("Pictures", FOLDERID_Pictures, Sign::Pictures),
            ("Music", FOLDERID_Music, Sign::Music),
            ("Videos", FOLDERID_Videos, Sign::Videos),
        ]
        .into_iter()
        .filter_map(|(name, id, sign)| Some(Shortcut { name: name.into(), path: known(&id).filter(|p| may_be_there(p))?, sign, room: None }))
        .collect();
        // The one of the person, and those of a school or firm, which have its name in theirs.
        let clouds = known(&FOLDERID_OneDrive).into_iter().chain(["OneDriveConsumer", "OneDriveCommercial", "OneDrive"].iter().filter_map(|v| std::env::var_os(v).map(PathBuf::from)));
        for path in clouds {
            if all.iter().all(|s| s.path != path) && may_be_there(&path) {
                let name = path.file_name().map_or_else(|| "OneDrive".into(), |n| n.to_string_lossy().into_owned());
                all.push(Shortcut { name, path, sign: Sign::Cloud, room: None });
            }
        }
        all
    }
    fn letters(&self) -> u32 {
        // SAFETY: nothing is handed over.
        unsafe { GetLogicalDrives() }
    }
    fn drive(&self, letter: char) -> Option<Shortcut> {
        let path = format!(r"{letter}:\");
        let root = HSTRING::from(&path);
        // SAFETY: the text ends with a zero and lives.
        let kind = unsafe { GetDriveTypeW(&root) };
        let mut label = [0u16; 261];
        // SAFETY: as above, and the room is ours.
        let answers = unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) }.is_ok();
        // Without a disk in it, or without its server, one cannot go there. A drive in this PC may be locked, and is still one.
        if kind == NO_ROOT || !answers && [REMOVABLE, REMOTE, DISC].contains(&kind) {
            return None;
        }
        let (mut free, mut all) = (0u64, 0u64);
        // SAFETY: as above, and both places are ours.
        let room = answers && unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut all), None) }.is_ok();
        let label = OsString::from_wide(&label[..label.iter().position(|&c| c == 0).unwrap_or(label.len())]);
        Some(Shortcut {
            name: drive_name(&label.to_string_lossy(), kind, letter),
            path: path.into(),
            sign: match kind {
                REMOVABLE | DISC => Sign::Removable,
                REMOTE => Sign::Network,
                _ => Sign::Drive,
            },
            room: (room && all > 0).then_some((free, all)),
        })
    }
}
fn drive_name(label: &str, kind: u32, letter: char) -> String {
    let label = match (label.trim(), kind) {
        ("", REMOVABLE) => "Removable Disk",
        ("", REMOTE) => "Network Drive",
        ("", DISC) => "Disc",
        ("", _) => "Local Disk",
        (label, _) => label,
    };
    format!("{label} ({letter}:)")
}
fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the text that comes back is ours to free, after it has been copied. It is only looked up where the folder should be.
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        Some(path.into())
    }
}
/// One on a server is not asked for, as all others would have to wait for it.
fn may_be_there(path: &Path) -> bool {
    crate::disk::is_far(path) || path.is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::{Duration, Instant};

    fn until(what: &str, is: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !is() {
            assert!(Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn places_of_this_pc() {
        let told = Arc::new(AtomicUsize::new(0));
        let count = told.clone();
        let begun = Instant::now();
        let real = Real::new(Arc::new(move || _ = count.fetch_add(1, Ordering::SeqCst)));
        assert!(begun.elapsed() < Duration::from_millis(100));
        until("the drive of Windows", || real.all().iter().any(|s| s.path == Path::new(r"C:\") && s.room.is_some_and(|(free, all)| free < all)));
        let all = real.all();
        assert_eq!((all[0].sign, all[0].name.as_str()), (Sign::Home, "Home"));
        assert!(all.iter().any(|s| s.sign == Sign::Desktop) && all[0].path.is_absolute());
        assert!(all.iter().filter(|s| s.path == Path::new(r"C:\")).all(|s| s.name.ends_with(" (C:)") && s.sign == Sign::Drive));
        assert!(told.load(Ordering::SeqCst) >= 2);
    }

    /// C answers, Z only when it is let, and which letters there are can be changed.
    struct Made {
        letters: Arc<AtomicU32>,
        asked: Arc<AtomicUsize>,
        wait: Mutex<Receiver<()>>,
    }
    impl Ask for Made {
        fn known(&self) -> Vec<Shortcut> {
            vec![Shortcut { name: "Home".into(), path: r"C:\home".into(), sign: Sign::Home, room: None }]
        }
        fn letters(&self) -> u32 {
            self.letters.load(Ordering::SeqCst)
        }
        fn drive(&self, letter: char) -> Option<Shortcut> {
            if letter == 'Z' {
                self.asked.fetch_add(1, Ordering::SeqCst);
                let _ = lock(&self.wait).recv();
            }
            Some(Shortcut { name: letter.into(), path: format!(r"{letter}:\").into(), sign: Sign::Drive, room: None })
        }
    }
    fn made(letters: u32) -> (Real, Arc<AtomicU32>, Arc<AtomicUsize>, Sender<()>) {
        let (go, wait) = channel();
        let (letters, asked) = (Arc::new(AtomicU32::new(letters)), Arc::new(AtomicUsize::new(0)));
        (Real::with(Box::new(Made { letters: letters.clone(), asked: asked.clone(), wait: Mutex::new(wait) }), Arc::new(|| {})), letters, asked, go)
    }
    fn names(real: &Real) -> String {
        real.all().iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn places_a_drive_that_does_not_answer_comes_later() {
        const C_Z: u32 = 1 << 2 | 1 << 25;
        let (real, letters, asked, go) = made(C_Z);
        until("the others", || names(&real) == "Home C");
        until("it is asked", || asked.load(Ordering::SeqCst) == 1);
        for _ in 0..5 {
            real.again();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 1, "only one thread waits for it");
        go.send(()).unwrap();
        go.send(()).unwrap();
        until("it came", || names(&real) == "Home C Z");
        assert_eq!(asked.load(Ordering::SeqCst), 2, "once more, for all who asked meanwhile");
        letters.store(1 << 2, Ordering::SeqCst);
        real.again();
        until("it went", || names(&real) == "Home C");
        letters.store(C_Z | 1 << 3, Ordering::SeqCst);
        real.again();
        until("another one", || names(&real) == "Home C D");
        // It goes while it is asked, so its answer does not count.
        until("it is asked", || asked.load(Ordering::SeqCst) == 3);
        letters.store(1 << 2, Ordering::SeqCst);
        real.again();
        until("both went", || names(&real) == "Home C");
        go.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(names(&real), "Home C");
    }
    #[test]
    fn places_names_of_drives() {
        assert_eq!(drive_name("Games", 3, 'D'), "Games (D:)");
        assert_eq!(drive_name(" ", 3, 'C'), "Local Disk (C:)");
        assert_eq!(drive_name("", REMOVABLE, 'E'), "Removable Disk (E:)");
    }
}
