//! The threads that ask disks and servers. One is there only while there is something to ask.
//!
//! Whoever does not answer keeps a thread for as long as Windows waits, half a minute or more. So there is a lane for each drive and
//! server, with an end to how many may stand in one, and servers together can never take those of the drives in this PC.
use crate::lock;
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Mutex};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX};

/// In one lane, and in all lanes of its sort. A folder may be a link to somewhere that does not answer, so a drive has room for that.
const NEAR: (usize, usize) = (8, 24);
const FAR: (usize, usize) = (2, 16);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lane {
    pub name: String,
    /// On another computer.
    pub far: bool,
}
impl Lane {
    /// Nobody is asked for this, as it is called from the thread that draws.
    pub fn of(path: &Path) -> Lane {
        match path.components().next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    let name = format!("{}:", char::from(d).to_ascii_uppercase());
                    let mut target = [0u16; 512];
                    // SAFETY: the room is ours. This looks up a name and does not go to the drive.
                    let n = unsafe { QueryDosDeviceW(&HSTRING::from(&name), Some(&mut target)) } as usize;
                    let far = is_far(&String::from_utf16_lossy(&target[..n.min(target.len())]));
                    Lane { name, far }
                }
                Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => Lane { name: server.to_string_lossy().to_lowercase(), far: true },
                _ => Lane { name: String::new(), far: false },
            },
            // `\\server` alone.
            _ => Lane { name: String::new(), far: path.as_os_str().as_encoded_bytes().starts_with(br"\\") },
        }
    }
    /// What needs no disk at all.
    pub fn own() -> Lane {
        Lane { name: "own".into(), far: false }
    }
    fn most(&self) -> (usize, usize) {
        if self.far {
            FAR
        } else {
            NEAR
        }
    }
}
/// What stands behind the letter of a drive: `\Device\LanmanRedirector\;Z:0\server\share` and its like for one on a server.
fn is_far(target: &str) -> bool {
    let target = target.split('\0').next().unwrap_or("");
    target.contains(';') || target.starts_with(r"\Device\Mup") || target.starts_with(r"\??\UNC")
}

/// As Windows takes it without changing it: as long as it may be, and with a dot or a space at the end of a name.
pub fn exact(path: &Path) -> PathBuf {
    let whole = |p: &Path| matches!(p.components().next(), Some(Component::Prefix(_))) && p.has_root() && !p.components().any(|c| c == Component::ParentDir);
    let made;
    let path = if whole(path) {
        path
    } else {
        match std::path::absolute(path) {
            Ok(p) if whole(&p) => {
                made = p;
                made.as_path()
            }
            _ => return path.into(),
        }
    };
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return path.into() };
    let mut out = std::ffi::OsString::from(r"\\?\");
    match prefix.kind() {
        Prefix::Disk(d) => out.push(format!("{}:", char::from(d))),
        Prefix::UNC(server, share) => {
            out.push(r"UNC\");
            out.push(server);
            out.push(r"\");
            out.push(share);
        }
        _ => return path.into(),
    }
    let mut out = PathBuf::from(out);
    out.push(parts.as_path());
    // `parts` still begins with the root, which would replace what is there.
    if !out.as_os_str().as_encoded_bytes().starts_with(br"\\?\") {
        return path.into();
    }
    out
}

pub type Job = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct Row {
    busy: usize,
    waiting: VecDeque<Job>,
}
#[derive(Default)]
struct Desk {
    rows: HashMap<Lane, Row>,
    /// Threads for near and far.
    busy: [usize; 2],
}
#[derive(Default)]
pub struct Hands {
    desk: Mutex<Desk>,
}
impl Hands {
    /// Comes back at once, whatever the lane is like.
    pub fn run(self: &Arc<Self>, lane: &Lane, job: Job) {
        let mut d = lock(&self.desk);
        let row = d.rows.entry(lane.clone()).or_default();
        row.waiting.push_back(job);
        let (one, all) = lane.most();
        if row.busy < one && d.busy[usize::from(lane.far)] < all {
            let (hands, begun) = (self.clone(), lane.clone());
            if std::thread::Builder::new().name("files-disk".into()).spawn(move || hands.serve(begun)).is_ok() {
                // The new thread cannot look before this is let go of.
                d.busy[usize::from(lane.far)] += 1;
                d.rows.entry(lane.clone()).or_default().busy += 1;
            }
        }
    }
    fn serve(&self, mut lane: Lane) {
        prepare_thread();
        loop {
            let job = {
                let mut d = lock(&self.desk);
                let d = &mut *d;
                let mut next = d.rows.get_mut(&lane).and_then(|r| r.waiting.pop_front());
                if next.is_none() {
                    self.leave(d, &lane);
                    let other = d.rows.iter().find(|(l, r)| l.far == lane.far && !r.waiting.is_empty() && r.busy < l.most().0).map(|(l, _)| l.clone());
                    let Some(other) = other else {
                        d.busy[usize::from(lane.far)] -= 1;
                        return;
                    };
                    lane = other;
                    let row = d.rows.entry(lane.clone()).or_default();
                    row.busy += 1;
                    next = row.waiting.pop_front();
                }
                next
            };
            if let Some(job) = job {
                // One that fails must not take the place in its lane with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        }
    }
    fn leave(&self, d: &mut Desk, lane: &Lane) {
        if let Some(row) = d.rows.get_mut(lane) {
            row.busy -= 1;
            if row.busy == 0 && row.waiting.is_empty() {
                d.rows.remove(lane);
            }
        }
    }
    #[cfg(test)]
    pub fn threads(&self) -> usize {
        lock(&self.desk).busy.iter().sum()
    }
}

/// For every thread that asks a disk.
pub fn prepare_thread() {
    windows::core::link!("ntdll.dll" "system" fn RtlSetThreadPlaceholderCompatibilityMode(mode: i8) -> i8);
    const EXPOSE: i8 = 2;
    // SAFETY: both only change this thread. A drive without a disk is an error and no question on the screen, and files that are not on
    // this PC say so. For the whole process that would also change what other libraries see.
    unsafe {
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX, None);
        RtlSetThreadPlaceholderCompatibilityMode(EXPOSE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    #[test]
    fn hands_whoever_is_stuck_harms_nobody_else() {
        let hands = Arc::new(Hands::default());
        let (free, stuck) = channel::<()>();
        let stuck = Arc::new(Mutex::new(stuck));
        let (say, said) = channel();
        // More dead servers than there are places, and each asked more than once.
        for n in 0..60 {
            let (stuck, say) = (stuck.clone(), say.clone());
            let lane = Lane { name: format!("server{}", n % 20), far: true };
            hands.run(
                &lane,
                Box::new(move || {
                    let _ = lock(&stuck).recv();
                    let _ = say.send("far");
                }),
            );
        }
        assert_eq!(hands.threads(), FAR.1);
        let begun = Instant::now();
        let near = say.clone();
        hands.run(&Lane { name: "C:".into(), far: false }, Box::new(move || near.send("near").unwrap()));
        assert_eq!(said.recv_timeout(Duration::from_secs(5)), Ok("near"));
        assert!(begun.elapsed() < Duration::from_secs(1));
        drop(free);
        for _ in 0..60 {
            assert_eq!(said.recv_timeout(Duration::from_secs(5)), Ok("far"), "all come to their turn");
        }
        let end = Instant::now() + Duration::from_secs(5);
        while hands.threads() > 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((hands.threads(), lock(&hands.desk).rows.len()), (0, 0));
    }
    #[test]
    fn hands_a_job_that_fails_leaves_its_place() {
        let hands = Arc::new(Hands::default());
        let (say, said) = channel();
        for n in 0..20 {
            let say = say.clone();
            hands.run(&Lane { name: "x".into(), far: true }, Box::new(move || if n < 5 { std::panic::resume_unwind(Box::new(())) } else { say.send(n).unwrap() }));
        }
        for _ in 5..20 {
            assert!(said.recv_timeout(Duration::from_secs(5)).is_ok());
        }
    }
    #[test]
    fn hands_know_the_lane_of_a_path() {
        assert_eq!(Lane::of(Path::new(r"c:\Windows")), Lane { name: "C:".into(), far: false });
        assert_eq!(Lane::of(Path::new(r"\\Server\share\x")), Lane { name: "server".into(), far: true });
        assert!(Lane::of(Path::new(r"\\server")).far);
        assert!(is_far(r"\Device\LanmanRedirector\;Z:000000000003f1a2\server\share"));
        assert!(is_far(r"\??\UNC\server\share"));
        assert!(!is_far(r"\Device\HarddiskVolume3") && !is_far(r"\??\C:\folder"));
    }
    #[test]
    fn hands_leave_names_as_they_are() {
        for (path, is) in [
            (r"C:\", r"\\?\C:\"),
            (r"C:\a/b\.\c.", r"\\?\C:\a\b\c."),
            (r"C:\a\ends with space ", r"\\?\C:\a\ends with space "),
            (r"C:\a\..\b", r"\\?\C:\b"),
            (r"\\server\share", r"\\?\UNC\server\share\"),
            (r"\\server\share\x", r"\\?\UNC\server\share\x"),
            (r"\\?\C:\x.", r"\\?\C:\x."),
        ] {
            assert_eq!(exact(Path::new(path)).as_os_str(), is, "{path}");
        }
    }
}
