//! Where everything lies: folders, and keys of the registry. A test has all of them somewhere else.
use crate::sign::{self, Key};
use crate::{reg, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// A folder that stands for the whole computer, for tests. Only with it do the next two count.
pub const ROOT: &str = "MANTEL_SETUP_ROOT";
/// `kill:3` ends the program at the third step, `full:3` lets that step fail as on a full disk.
pub const TRIP: &str = "MANTEL_SETUP_TRIP";
/// Written into the root when that has happened.
pub const TRIPPED: &str = "tripped";
pub const KILLED: i32 = 99;

pub const PROGRAM: &str = "mantel-setup.exe";

pub struct Places {
    pub local: PathBuf,
    pub roaming: PathBuf,
    /// The part of the registry that holds what is ours to change, below the current user.
    key: String,
    /// Not the real computer.
    pub root: Option<PathBuf>,
    /// Who may sign a release.
    pub keys: Vec<Key>,
    /// Hears what is being done.
    pub say: Box<dyn Fn(&str) + Send + Sync>,
    steps: AtomicU32,
    trip: Option<(bool, u32)>,
}

/// Where programs are started, and where we are ourselves: the folder of the person. Windows neither moves nor deletes a folder in which a
/// program is, and what a program opens starts out where that one is. So it must never be a folder of ours.
pub fn neutral() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
    Some(var("USERPROFILE")).filter(|d| d.is_dir()).unwrap_or_else(|| var("SystemRoot").join("System32"))
}

impl Places {
    pub fn current() -> Result<Places> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(root) = var(ROOT) {
            let mut p = Places::at(&root);
            let trip = std::env::var(TRIP).unwrap_or_default();
            p.trip = trip.split_once(':').and_then(|(how, n)| Some((how == "kill", n.parse().ok()?)));
            return Ok(p);
        }
        let (Some(local), Some(roaming)) = (var("LOCALAPPDATA"), var("APPDATA")) else { return Err("Windows does not say where your programs are.".into()) };
        Ok(Places { local, roaming, key: "Software".into(), root: None, keys: sign::ours(), say: Box::new(|_| {}), steps: AtomicU32::new(0), trip: None })
    }
    /// All of it below one folder, and a key of the registry that belongs to that folder.
    pub fn at(root: &Path) -> Places {
        let id = root.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        Places {
            local: root.join("Local"),
            roaming: root.join("Roaming"),
            key: format!(r"Software\MantelSetupTest\{id:016x}"),
            root: Some(root.into()),
            keys: vec![],
            say: Box::new(|_| {}),
            steps: AtomicU32::new(0),
            trip: None,
        }
    }
    /// Takes the keys of a test away.
    pub fn forget_test(&self) {
        if self.root.is_some() {
            reg::delete_tree(&self.key);
            reg::delete_empty(r"Software\MantelSetupTest");
        }
    }

    pub fn programs(&self) -> PathBuf {
        self.local.join("Programs")
    }
    /// The bar, Core and the modules.
    pub fn package(&self) -> PathBuf {
        self.programs().join("Mantel")
    }
    /// The next one, until it is whole.
    pub fn new_package(&self) -> PathBuf {
        self.programs().join("Mantel.new")
    }
    /// The last one, until the next one has proved itself.
    pub fn old_package(&self) -> PathBuf {
        self.programs().join("Mantel.old")
    }
    /// This program and its notes.
    pub fn home(&self) -> PathBuf {
        self.programs().join("Mantel Setup")
    }
    pub fn setup(&self) -> PathBuf {
        self.home().join(PROGRAM)
    }
    pub fn bar(&self) -> PathBuf {
        self.package().join("mantel.exe")
    }
    pub fn core(&self) -> PathBuf {
        self.package().join("mantel-core.exe")
    }
    /// Settings, lists, pictures and recordings.
    pub fn data(&self) -> PathBuf {
        self.local.join("Mantel")
    }
    /// There while the bar has the taskbar of Windows hidden.
    pub fn hidden(&self) -> PathBuf {
        self.data().join("taskbar.txt")
    }
    pub fn start_menu(&self) -> PathBuf {
        self.roaming.join(r"Microsoft\Windows\Start Menu\Programs")
    }

    fn windows(&self, rest: &str) -> String {
        format!(r"{}\Microsoft\Windows\CurrentVersion\{rest}", self.key)
    }
    pub fn run(&self) -> String {
        self.windows("Run")
    }
    /// The switches of Task Manager.
    pub fn approved(&self) -> String {
        self.windows(r"Explorer\StartupApproved\Run")
    }
    pub fn uninstall(&self) -> String {
        self.windows(r"Uninstall\Mantel")
    }
    /// Come back at the next sign-in, in case this does not get to its end.
    pub fn again(&self, on: bool) {
        let key = self.windows("RunOnce");
        if on {
            let _ = reg::set_text(&key, "MantelSetup", &format!("\"{}\" resume", self.setup().display()));
        } else {
            reg::delete(&key, "MantelSetup");
        }
    }

    pub fn time(&self, real: u64, test: u64) -> Duration {
        Duration::from_millis(if self.root.is_some() { test } else { real })
    }
    pub fn say(&self, what: &str) {
        crate::files::log(self, what);
        (self.say)(what);
    }
    /// Stands before every change. Tests let it fail here.
    pub fn step(&self) -> Result<()> {
        let n = self.steps.fetch_add(1, Ordering::SeqCst) + 1;
        let (Some((kill, at)), Some(root)) = (self.trip, &self.root) else { return Ok(()) };
        if n != at {
            return Ok(());
        }
        let _ = std::fs::write(root.join(TRIPPED), n.to_string());
        if kill {
            std::process::exit(KILLED);
        }
        Err("There is not enough space on the disk.".into())
    }
}
