//! What concerns the installed copy: starting with Windows, the way to `mantel-setup`, which installs, updates and removes it, and the
//! connection to Claude Code. All that is written outside the data folder belongs to the current user and can be undone.
use crate::guard;
use smooth_core::config::Config;
use smooth_core::i18n::{pair, tr};
use smooth_core::store::write_atomic;
use smooth_core::APP;
use smooth_platform::{util, vault};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{Error, HSTRING};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};
use windows::Win32::UI::WindowsAndMessaging::*;

type Done = windows::core::Result<()>;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

fn exe() -> PathBuf {
    found(std::env::current_exe().unwrap_or_default(), std::process::id())
}
/// Where the program is that was started from there. Somebody may have moved or renamed it since. An update does so too, but
/// puts the new one in its place.
fn found(start: PathBuf, pid: u32) -> PathBuf {
    if start.is_file() {
        return start;
    }
    util::process_path(pid).map_or(start, PathBuf::from)
}
fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// The views do not offer any of it during a trial. This is for the way that somebody forgets.
fn lasting() -> Result<(), String> {
    if guard::tried() {
        Err("Not while Mantel is only being tried".into())
    } else {
        Ok(())
    }
}

/// Whether what stands there still starts something.
fn starts(entry: &str) -> bool {
    let there = |p: &str| Path::new(p).is_file();
    there(&smooth_core::removal::split(entry, there).0)
}
pub fn autostart() -> bool {
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    !off && util::reg_text(HKEY_CURRENT_USER, RUN, APP).is_some_and(|e| starts(&e))
}
pub fn set_autostart(on: bool) -> Done {
    lasting().map_err(wrong)?;
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    if on {
        util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe().display()))
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
        Ok(())
    }
}

fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
/// Where the program that installs, updates and removes Mantel belongs. Only for the copy that it has installed itself.
fn setup_place() -> Option<PathBuf> {
    let programs = folder("LOCALAPPDATA", "Programs");
    let ours = !guard::tried() && exe().parent().is_some_and(|d| d == programs.join("Mantel"));
    ours.then(|| programs.join(r"Mantel Setup\mantel-setup.exe"))
}
pub fn setup() -> Option<PathBuf> {
    setup_place().filter(|p| p.is_file())
}
/// Whether `mantel-setup` has not yet made up its mind about this version, and may bring back the one from before (`folder.rs` there).
pub fn on_trial() -> bool {
    setup_place().is_some_and(|p| p.with_file_name("swap.json").exists())
}
/// It exchanges itself by changing two names, and a power cut between them leaves none. The package has another copy.
pub fn mend_setup() {
    if let Some(to) = setup_place() {
        mend(&exe().with_file_name("mantel-setup.exe"), &to);
    }
}
fn mend(from: &Path, to: &Path) {
    // Without its folder it has been removed on purpose.
    if to.is_file() || !to.parent().is_some_and(|d| d.is_dir()) {
        return;
    }
    if let Ok(b) = std::fs::read(from) {
        let _ = write_atomic(to, &b);
    }
}
/// Lets it do something, and gives what it said. If that is an update, nobody is here any more to hear it.
pub fn ask_setup(words: &str) -> Result<String, String> {
    let setup = setup().ok_or("mantel-setup.exe is missing")?;
    let go = |flags: u32| Command::new(&setup).arg(words).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(flags).spawn();
    // It goes on when this program ends, and also when a job does that this one is in.
    let child = go(CREATE_NO_WINDOW.0 | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| go(CREATE_NO_WINDOW.0)).map_err(|e| e.to_string())?;
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if done.status.success() {
        Ok(text(&done.stdout))
    } else {
        Err(text(&done.stderr))
    }
}

/// Mantel is about to be removed, and nothing outside its folders may still name it. Settings and lists stay unless `all` is said.
pub fn forget(all: bool) -> Result<(), String> {
    lasting()?;
    let line = claude_undo();
    if line.is_ok() {
        // Both were only there to give the status line back.
        for f in [earlier_line(), before_us(&claude_settings())] {
            let _ = std::fs::remove_file(f);
        }
    }
    let to = util::data_dir();
    if all {
        smooth_core::store::erase(&to)
    } else {
        smooth_core::store::forget(&to)
    }
    line
}

/// Takes over the settings, to-dos and events of Smooth from its folder, where Mantel has none yet. Only reads there, and says nothing of
/// what it has read: among the settings may be the private address of a calendar. Gives a line for what did not come along.
pub fn adopt(from: &Path) -> Result<Vec<String>, String> {
    lasting()?;
    adopt_into(from, &util::data_dir())
}
fn adopt_into(from: &Path, to: &Path) -> Result<Vec<String>, String> {
    let read = |name: &str| match std::fs::read(from.join(name)) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{name}: {e}")),
    };
    let (mut own, mut broken, mut stay) = (vec![], vec![], vec![]);
    if let Some(b) = read("config.toml")? {
        if to.join("config.toml").exists() {
            own.push("settings");
        } else {
            // Key by key: what Mantel does not know, or cannot read, is left out and costs nothing else.
            Config::parse(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}')).save(&to.join("config.toml")).map_err(|e| e.to_string())?;
        }
    }
    let json = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).ok();
    for (name, what) in [("todos.json", "to-dos"), ("events.json", "events")] {
        let Some(b) = read(name)? else { continue };
        if to.join(name).exists() {
            own.push(what);
        } else if json(&b).is_none() {
            broken.push(what);
        } else {
            write_atomic(&to.join(name), &b).map_err(|e| e.to_string())?;
        }
    }
    // The shelf names its pictures by their place in the folder of Smooth. It is sealed, and one that cannot be opened was not empty.
    let some = |b: Vec<u8>| vault::unseal(b).map_or(true, |b| json(&b).is_some_and(|v| v["items"].as_array().is_some_and(|i| !i.is_empty())));
    if read("stash.json")?.is_some_and(some) {
        stay.push("what was copied");
    }
    if from.join("screen.json").exists() {
        stay.push("screen time");
    }
    let line = |before: &str, what: Vec<&str>, after: &str| (!what.is_empty()).then(|| format!("{before}{}{after}", what.join(", ")));
    Ok([line("Mantel had its own already and keeps them: ", own, "."), line("Smooth has these in a form that cannot be read: ", broken, "."), line("These stay in Smooth: ", stay, ".")]
        .into_iter()
        .flatten()
        .collect())
}

pub fn failed(e: &Error) {
    tell(&e.message(), MB_ICONERROR);
}
/// One line, for when there is no bar to say it.
pub fn say(text: &str) {
    tell(text, MB_ICONINFORMATION);
}
fn tell(text: &str, kind: MESSAGEBOX_STYLE) {
    if std::env::var_os("MANTEL_TEST").is_some() || guard::awaited() {
        return eprintln!("{text}");
    }
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), MB_OK | kind);
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command
// is the documented way to know, and needs no access to the user's account.

/// Not the one of Smooth: its line counts as any other the user had before, and goes on running behind ours.
const FLAG: &str = "--mantel-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".claude")).join("settings.json")
}
/// Whose limits a status line tells. Who has several accounts gives each a folder of its own; the usual one is where every program is sent.
fn claude_account() -> String {
    let usual = util::reg_text(HKEY_CURRENT_USER, "Environment", "CLAUDE_CONFIG_DIR").map_or_else(|| folder("USERPROFILE", ".claude"), PathBuf::from);
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).filter(|d| *d != usual);
    dir.map_or(String::new(), |d| smooth_core::usage::claude_account(&d.to_string_lossy()))
}
/// How the settings of Claude Code were before Mantel first changed them.
fn before_us(settings: &Path) -> PathBuf {
    settings.with_extension("json.before-mantel")
}
/// The status line the user had before, which keeps working.
fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}
fn read_settings() -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(pair(tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}
fn line_of(m: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}
/// Connected, and to a copy of Mantel that is still there: whoever moves or deletes it can connect again.
/// Never in a trial: the status line of an installed copy tells that copy, not this one.
pub fn claude_ready() -> bool {
    !guard::tried() && read_settings().is_ok_and(|m| line_of(&m).is_some_and(|l| l.contains(FLAG) && copy(l).is_none_or(|p| p.is_file())))
}
/// Which copy of Mantel a status line runs. `None` if that is not plain to see: whoever has put a command of their own around it knows better.
fn copy(line: &str) -> Option<&Path> {
    let before = line.split_once(FLAG)?.0.trim();
    let p = before.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(before);
    (Path::new(p).is_absolute() && !p.contains('"') && p.matches(':').count() == 1).then_some(Path::new(p))
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    lasting()?;
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let copy = before_us(&p);
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    // Runs in whatever shell Claude Code uses: forward slashes work in all of them.
    let path = util::short_path(&exe()).replace('\\', "/");
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{path} {FLAG}").into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}
/// Give the user their own status line back, and forget what Claude Code told.
pub fn claude_undo() -> Result<(), String> {
    for (_, f) in smooth_core::store::claude_files(&util::data_dir()) {
        let _ = std::fs::remove_file(f);
    }
    // A trial has connected nothing. What is there belongs to an installed copy, and the line from before is in the folder of that one.
    if guard::tried() {
        return Ok(());
    }
    let mut m = read_settings()?;
    if !line_of(&m).is_some_and(|c| c.contains(FLAG)) {
        return Ok(());
    }
    match std::fs::read_to_string(earlier_line()) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(_) => {
            m.shift_remove("statusLine");
        }
    }
    write_settings(m)
}

/// Windows would look in its own folder first and find the `bash` of its Linux subsystem there.
fn git_bash() -> Option<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase();
    let path = std::env::var_os("PATH")?;
    let told = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from);
    let found = std::env::split_paths(&path).filter(|d| {
        let d = d.to_string_lossy().to_lowercase();
        !d.starts_with(&windows) && !d.contains("windowsapps")
    });
    told.into_iter().chain(found.map(|d| d.join("bash.exe"))).find(|p| p.is_file())
}

/// The status line itself: remember the limits, then print what the user's own line prints.
pub fn claude_line() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let plan = smooth_core::usage::claude(&json, util::now());
    let file = crate::jobs::claude_file(&claude_account());
    if let Some(note) = smooth_core::usage::claude_note(&std::fs::read_to_string(&file).unwrap_or_default(), &json) {
        let _ = write_atomic(&file, note.as_bytes());
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        let bash = (std::env::var_os("MSYSTEM").is_some() || std::env::var_os("SHELL").is_some()).then(git_bash).flatten();
        let args = if bash.is_some() { &["-c"][..] } else { &["-NoProfile", "-Command"][..] };
        let mut c = Command::new(bash.unwrap_or_else(|| util::system(r"WindowsPowerShell\v1.0\powershell.exe").into()));
        c.args(args).arg(line).stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
        if let Ok(mut p) = c.spawn() {
            if let Some(mut i) = p.stdin.take() {
                let _ = i.write_all(json.as_bytes());
            }
            let _ = p.wait();
            return;
        }
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let ai = Config::load(&crate::app::file("config.toml")).ai;
    let what = if ai.count == smooth_core::config::Count::Left { "left" } else { "used" };
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}% {what}", if w.length < 86400 { "5h" } else { "7d" }, ai.shown(w.used / 100.0) * 100.0);
    }
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::config::Week;

    /// Starts itself again as a trial, with folders of its own for everything that could be written.
    #[test]
    fn a_trial_leaves_the_settings_of_claude_code_alone() {
        const MINE: &str = "MANTEL_TEST_SETTINGS";
        if std::env::var_os(MINE).is_some() {
            assert!(claude_setup().is_err());
            assert!(!claude_ready());
            assert_eq!(claude_undo(), Ok(()));
            return;
        }
        let dir = std::env::temp_dir().join(format!("mantel-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // One without a line that could be replaced, and one that an installed copy has connected.
        let ours = serde_json::json!({ "statusLine": { "type": "command", "command": format!("\"{}\" {FLAG}", exe().display()) } }).to_string();
        for before in ["{}", ours.as_str()] {
            std::fs::write(dir.join("settings.json"), before).unwrap();
            let done = Command::new(exe())
                .args(["--exact", "install::tests::a_trial_leaves_the_settings_of_claude_code_alone"])
                .envs([(MINE, "1"), ("MANTEL_TRIAL", "nobody")])
                .env("CLAUDE_CONFIG_DIR", &dir)
                .env("MANTEL_HOME", dir.join("home"))
                .creation_flags(CREATE_NO_WINDOW.0)
                .output()
                .unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
            assert_eq!(std::fs::read_to_string(dir.join("settings.json")).unwrap(), before);
            assert!(!dir.join("settings.json.before-mantel").exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_smooth_has_comes_over_once_and_key_by_key() {
        let dir = std::env::temp_dir().join(format!("mantel-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        assert_eq!(adopt_into(&from, &to), Ok(vec![]), "there is nothing, which is fine");
        assert!(!to.join("config.toml").exists(), "so Mantel starts with its own");
        let theirs = "[general]\nupdates = true\nsize = \"gigantic\"\nweek_starts_monday = false\nunknown = 3\n[dance]\nx = 1\n[feeds]\ncalendars = [\"https://example.com/a.ics\"]\n";
        std::fs::write(from.join("config.toml"), theirs).unwrap();
        std::fs::write(from.join("todos.json"), "[]").unwrap();
        std::fs::write(from.join("events.json"), "[broken").unwrap();
        std::fs::write(from.join("stash.json"), r#"{"items":[{"id":1}]}"#).unwrap();
        let said = |s: &[&str]| Ok(s.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(adopt_into(&from, &to), said(&["Smooth has these in a form that cannot be read: events.", "These stay in Smooth: what was copied."]));
        let c = Config::load(&to.join("config.toml"));
        assert_eq!((c.general.week, c.general.size, c.feeds.calendars.len()), (Week::Sunday, Config::default().general.size, 1));
        assert!(to.join("todos.json").exists() && !to.join("events.json").exists());
        assert_eq!(std::fs::read_to_string(from.join("config.toml")).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&from).unwrap().count(), 4, "nothing is moved or renamed there");
        std::fs::write(from.join("config.toml"), "[general]\nweek_starts_monday = true\n").unwrap();
        std::fs::remove_file(from.join("stash.json")).unwrap();
        std::fs::remove_file(from.join("events.json")).unwrap();
        assert_eq!(adopt_into(&from, &to), said(&["Mantel had its own already and keeps them: settings, to-dos."]));
        assert_eq!(Config::load(&to.join("config.toml")).general.week, Week::Sunday, "what is there stays");
        std::fs::write(from.join("stash.json"), b"Smooth sealed 1\nnot by us").unwrap();
        assert_eq!(adopt_into(&from, &to), said(&["Mantel had its own already and keeps them: settings, to-dos.", "These stay in Smooth: what was copied."]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_setup_is_put_back_from_the_package() {
        let dir = std::env::temp_dir().join(format!("mantel-mend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("a.exe"), dir.join("home").join("b.exe"));
        std::fs::write(&from, "new").unwrap();
        mend(&from, &to);
        assert!(!to.exists(), "it was removed");
        std::fs::create_dir_all(dir.join("home")).unwrap();
        mend(&from, &to);
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        std::fs::write(&from, "newer").unwrap();
        mend(&from, &to);
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new", "exchanging it is not our business");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_a_program_that_was_moved_while_it_runs() {
        let dir = std::env::temp_dir().join(format!("mantel-moved-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Programs")).unwrap();
        let (start, moved) = (dir.join("a.exe"), dir.join("Programs").join("b (1).exe"));
        std::fs::copy(util::system("ping.exe"), &start).unwrap();
        let mut running = Command::new(&start).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().unwrap();
        let at_first = found(start.clone(), running.id());
        std::fs::rename(&start, &moved).unwrap();
        let later = found(start.clone(), running.id());
        // An update puts another file there.
        std::fs::write(&start, "new").unwrap();
        let updated = found(start.clone(), running.id());
        let _ = running.kill();
        let _ = running.wait();
        let same = later.canonicalize().ok() == moved.canonicalize().ok();
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!((at_first, updated), (start.clone(), start));
        assert!(same, "{later:?}");
    }
    #[test]
    fn notices_that_the_copy_to_start_is_gone() {
        let here = std::env::current_exe().unwrap().display().to_string();
        assert!(starts(&format!("\"{here}\"")) && starts(&here) && starts(&format!("\"{here}\" --later")));
        for gone in [format!("\"{here}.gone.exe\""), String::new(), r#""C:\Nowhere\mantel.exe"#.into()] {
            assert!(!starts(&gone), "{gone}");
        }
    }
    #[test]
    fn knows_which_copy_a_status_line_runs() {
        assert_eq!(copy("C:/Apps/mantel.exe --mantel-statusline"), Some(Path::new("C:/Apps/mantel.exe")));
        assert_eq!(copy("\"C:/My Apps/mantel.exe\" --mantel-statusline"), Some(Path::new("C:/My Apps/mantel.exe")));
        for own in [
            "bash -c 'C:/Apps/mantel.exe --mantel-statusline | head -1'",
            "& \"C:/Apps/mantel.exe\" --mantel-statusline",
            "C:/wrap.exe C:/Apps/mantel.exe --mantel-statusline",
            "~/mantel.exe --mantel-statusline",
            "ccusage statusline",
            // Another program's, even one that stands this close.
            "C:/Apps/smooth.exe --claude-statusline",
        ] {
            assert_eq!(copy(own), None, "{own}");
        }
    }
}
