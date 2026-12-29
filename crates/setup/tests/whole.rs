//! The program itself against stand-ins, each test with a folder for the whole computer and a key of the registry of its own. Nothing
//! real is asked, started, stopped or changed.
use mantel_setup::links::Auto;
use mantel_setup::places::{Places, KILLED, PROGRAM, ROOT, TRIP, TRIPPED};
use mantel_setup::procs;
use mantel_setup::running;
use mantel_setup::sign::{hex, sha256};
use mantel_setup::takeover::{taken, App};
use mantel_setup::{folder::installed, reg};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const STAND_IN: &str = env!("CARGO_BIN_EXE_mantel-setup-stand-in");
const SETUP: &str = env!("CARGO_BIN_EXE_mantel-setup");
const OFF: u8 = 3;

struct Pc {
    root: PathBuf,
    p: Places,
}
impl Drop for Pc {
    fn drop(&mut self) {
        self.stop();
        self.p.forget_test();
        for _ in 0..50 {
            if fs::remove_dir_all(&self.root).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Whoever was just being ended may have written there once more.
        self.p.forget_test();
    }
}

fn eventually(what: &str, good: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !good() {
        assert!(Instant::now() < until, "never {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn put(path: &Path, b: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b).unwrap();
}

impl Pc {
    fn new(what: &str) -> Pc {
        let root = std::env::temp_dir().join(format!("mantel setup {what} {}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root = PathBuf::from(fs::canonicalize(&root).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string());
        let p = Places::at(&root);
        p.forget_test();
        Pc { root, p }
    }
    fn stop(&self) {
        for _ in 0..5 {
            let all = procs::under(&self.root);
            if all.is_empty() {
                break;
            }
            all.iter().for_each(|x| x.end());
            procs::gone(&all, Duration::from_secs(2));
        }
    }
    /// A package of this version whose bar does this.
    fn package(&self, version: &str, how: &str) -> PathBuf {
        let d = self.root.join("packages").join(format!("{version}-{how}_"));
        let mut files = vec![];
        let mut add = |name: &str, b: Vec<u8>| {
            put(&d.join(name), &b);
            files.push(serde_json::json!({ "path": name, "size": b.len(), "sha256": hex(&sha256(&b).unwrap()) }));
        };
        let play = fs::read(STAND_IN).unwrap();
        add("mantel.exe", play.clone());
        add("mantel-core.exe", play);
        add(PROGRAM, fs::read(SETUP).unwrap());
        add("version.txt", version.into());
        add("how.txt", how.into());
        let data = if version >= "0.7.0" { 2 } else { 1 };
        add("modules/demo/module.json", format!(r#"{{ "id": "demo", "name": "Demo", "data_version": {data} }}"#).into());
        add("tools/import-toru.ps1", fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/import-toru.ps1")).unwrap());
        // With the mark that PowerShell puts in front.
        put(&d.join("package.json"), "\u{feff}".to_string() + &serde_json::json!({ "version": version, "files": files }).to_string());
        d
    }
    /// Another program as the person has it: installed, started by Windows, and running.
    fn have(&self, app: App, how: &str) {
        let exe = self.p.programs().join(app.name()).join(format!("{}.exe", app.name().to_lowercase()));
        put(&exe, fs::read(STAND_IN).unwrap());
        put(&exe.with_file_name("how.txt"), how);
        let words = if app == App::Toru { " --startup" } else { "" };
        reg::set_text(&self.p.run(), app.name(), &format!("\"{}\"{words}", exe.display())).unwrap();
        procs::start(&self.p, &exe, words.trim(), None).unwrap();
        eventually("running", || app.runs(&self.p).is_some());
        if app == App::Smooth {
            put(&self.p.local.join("Smooth/config.toml"), "theirs");
            eventually("hidden", || self.p.local.join("Smooth/taskbar.txt").exists());
        } else {
            put(&self.p.roaming.join("toru/captures/a.png"), "a picture");
            put(&self.root.join("Videos/Toru Replays/Game/clip.mp4"), "a clip");
            // Such as an agent has.
            procs::start(&self.p, &exe, "mcp", None).unwrap();
        }
    }
    fn command(&self, exe: &Path, words: &[&str]) -> Command {
        let mut c = Command::new(exe);
        c.args(words).env(ROOT, &self.root).env_remove(TRIP).stdin(Stdio::null());
        c
    }
    fn setup(&self, words: &[&str]) -> (i32, String) {
        self.tripped("", words)
    }
    fn tripped(&self, trip: &str, words: &[&str]) -> (i32, String) {
        let own = self.p.setup();
        let exe = if own.is_file() { own } else { SETUP.into() };
        let o = self.command(&exe, words).env(TRIP, trip).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr))
    }
    fn good(&self, words: &[&str]) -> String {
        let (code, said) = self.setup(words);
        assert_eq!(code, 0, "{words:?}: {said}");
        said
    }
    fn bad(&self, words: &[&str], why: &str) {
        let (code, said) = self.setup(words);
        assert!(code == 1 && said.contains(why), "{words:?}: {code} {said}");
    }
    fn log(&self) -> String {
        fs::read_to_string(self.root.join("log.txt")).unwrap_or_default()
    }
    fn auto(&self, app: App) -> Auto {
        Auto::read(&self.p, app.name())
    }
    /// Whatever has just happened: somebody has the taskbar, one alone, or it is that of Windows.
    fn sound(&self) {
        let p = &self.p;
        eventually("a taskbar", || {
            let (m, s) = (running::bar(p), App::Smooth.runs(p).is_some());
            assert!(!(m && s), "two bars");
            (m || !p.hidden().exists()) && (s || !p.local.join("Smooth/taskbar.txt").exists())
        });
        let log = self.log();
        assert!(!log.contains("both") && !log.contains("old core"), "{log}");
    }
    /// Nothing is left of the work itself.
    fn clean(&self) {
        let p = &self.p;
        assert!(!p.new_package().exists() && !p.old_package().exists() && !p.home().join("swap.json").exists());
        let once = p.run().replace(r"\Run", r"\RunOnce");
        assert_eq!(reg::text(&once, "MantelSetup"), None);
    }
    fn mantel_is(&self, version: Option<&str>) -> bool {
        installed(&self.p).as_deref() == version
    }
    fn as_before(&self) {
        let p = &self.p;
        for app in [App::Smooth, App::Toru] {
            eventually(app.name(), || app.runs(p).is_some());
            assert!(self.auto(app).on(), "{} does not start with Windows", app.name());
        }
        assert_eq!(App::Toru.runs(p).unwrap().words(), "--startup");
        assert!(!running::bar(p) && !running::core(p) && Auto::read(p, "Mantel").run.is_none() && taken(p).is_empty());
    }
    fn is_taken(&self) {
        let p = &self.p;
        eventually("Mantel", || running::bar(p) && running::core(p));
        assert!(App::Smooth.runs(p).is_none() && App::Toru.runs(p).is_none());
        for app in [App::Smooth, App::Toru] {
            let a = self.auto(app);
            assert!(a.run.is_some() && a.switch.unwrap()[0] == OFF, "switched off, and the command still there");
        }
        assert!(Auto::read(p, "Mantel").on());
        assert_eq!(fs::read_to_string(p.data().join("config.toml")).unwrap(), "theirs");
        assert_eq!(fs::read_dir(p.data().join("data/capture/pictures")).unwrap().count(), 1);
        assert!(p.data().join("data/recording/videos/clip.mp4").is_file());
    }
}

/// Goes wrong at every step in turn, killed or with a full disk, and is put right by whoever comes next.
fn at_every_step(what: &str, ready: impl Fn(&Pc) + Sync, words: impl Fn(&Pc) -> Vec<String> + Sync, before: impl Fn(&Pc) -> bool + Sync, after: impl Fn(&Pc) -> bool + Sync, least: u32) {
    let all = &|how: &str| {
        let mut n = 1;
        loop {
            let pc = Pc::new(&format!("{what} {how} {n}"));
            ready(&pc);
            let words = words(&pc);
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let (code, said) = pc.tripped(&format!("{how}:{n}"), &words);
            let at = format!("{how} at step {n}: {code} {said}");
            if !pc.root.join(TRIPPED).exists() {
                assert!(code == 0 && after(&pc), "{at}");
                break;
            }
            assert_eq!(code == KILLED, how == "kill", "{at}");
            pc.sound();
            let again = pc.p.setup();
            // As Windows does at the next sign-in, if it was told to. Otherwise there is nothing in use that would need it.
            let (code, more) = if again.is_file() { pc.setup(&["resume"]) } else { (0, String::new()) };
            assert_eq!(code, 0, "{at} / {more}");
            pc.sound();
            let until = Instant::now() + Duration::from_secs(4);
            while !(before(&pc) || after(&pc)) {
                assert!(Instant::now() < until, "half of it is done, {at} / {more} / {}", pc.log());
                std::thread::sleep(Duration::from_millis(30));
            }
            if pc.p.setup().is_file() {
                pc.clean();
            }
            n += 1;
        }
        assert!(n > least, "only {n} steps");
    };
    std::thread::scope(|s| ["kill", "full"].map(|how| s.spawn(move || all(how))).into_iter().for_each(|t| t.join().unwrap()));
}
fn text(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn installing_is_whole_or_not_at_all() {
    let nothing = |pc: &Pc| {
        let p = &pc.p;
        !p.package().exists() && !running::bar(p) && !p.start_menu().join("Mantel.lnk").exists() && reg::text(&p.uninstall(), "DisplayName").is_none() && Auto::read(p, "Mantel").run.is_none()
    };
    let all = |pc: &Pc| {
        let p = &pc.p;
        pc.mantel_is(Some("0.6.0"))
            && running::bar(p)
            && p.start_menu().join("Mantel Setup.lnk").is_file()
            && reg::text(&p.uninstall(), "DisplayVersion").as_deref() == Some("0.6.0")
            && Auto::read(p, "Mantel").on()
    };
    at_every_step("install", |_| {}, |pc| vec!["install".into(), text(&pc.package("0.6.0", ""))], nothing, all, 14);
}

#[test]
fn beside_smooth_mantel_is_installed_and_waits() {
    let pc = Pc::new("beside");
    pc.have(App::Smooth, "");
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    assert!(!running::bar(&pc.p) && Auto::read(&pc.p, "Mantel").run.is_none() && App::Smooth.runs(&pc.p).is_some());
    pc.sound();
    pc.clean();
    assert!(pc.good(&["state"]).contains("Mantel 0.6.0 is installed."));

    // Closed for the moment, but it is still the one that Windows starts.
    let pc = Pc::new("closed");
    pc.have(App::Smooth, "");
    pc.stop();
    let _ = fs::remove_file(pc.p.local.join("Smooth/taskbar.txt"));
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    assert!(!running::bar(&pc.p) && Auto::read(&pc.p, "Mantel").run.is_none());
}

/// A program that was opened from the bar runs on, and Windows moves no folder in which a program is.
#[test]
fn what_was_opened_from_the_bar_is_not_in_the_way() {
    let pc = Pc::new("opened");
    let other = pc.root.join("Other/other.exe");
    put(&other, fs::read(STAND_IN).unwrap());
    pc.good(&["install", &text(&pc.package("0.6.0", "opens"))]);
    eventually("opened", || !procs::of(&other).is_empty());
    let link = fs::read(pc.p.start_menu().join("Mantel.lnk")).unwrap();
    let at: Vec<u8> = "%USERPROFILE%".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(link.windows(at.len()).any(|w| w == at), "the same goes for the Start menu");
    pc.good(&["update", &text(&pc.package("0.7.0", "opens"))]);
    assert!(pc.mantel_is(Some("0.7.0")));
    // Started from its own folder, as the Start menu once did.
    let o = pc.command(&pc.p.setup(), &["remove", "--yes"]).current_dir(pc.p.home()).output().unwrap();
    assert!(o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == "Mantel is removed.", "{o:?}");
    assert!(!pc.p.home().exists() && !pc.p.package().exists() && !procs::of(&other).is_empty());
}

#[test]
fn an_update_waits_for_what_is_going_on() {
    let pc = Pc::new("busy");
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    let bar = running::main_of(&pc.p.bar()).unwrap().id;
    let new = pc.package("0.7.0", "");
    put(&pc.p.data().join("busy.txt"), "Recording: Recording\n");
    pc.bad(&["update", &text(&new)], "in the middle of something (Recording: Recording)");
    pc.have(App::Toru, "");
    pc.bad(&["take", "toru"], "in the middle of something");
    assert!(running::main_of(&pc.p.bar()).unwrap().id == bar && App::Toru.runs(&pc.p).is_some() && taken(&pc.p).is_empty());
    pc.clean();
    fs::remove_file(pc.p.data().join("busy.txt")).unwrap();
    pc.good(&["update", &text(&new)]);
}

#[test]
fn what_could_not_be_put_right_is_tried_at_every_sign_in() {
    let pc = Pc::new("again");
    let p = &pc.p;
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    pc.stop();
    let _ = fs::remove_file(p.hidden());
    // The power went between the two folders.
    fs::rename(p.package(), p.old_package()).unwrap();
    put(&p.home().join("swap.json"), r#"{"phase":"swapping","from":"0.6.0","to":"0.7.0","bar":true,"core":true}"#);
    let once = p.run().replace(r"\Run", r"\RunOnce");
    assert_eq!(reg::text(&once, "MantelSetup"), None, "Windows has forgotten it by now");
    {
        let _held = fs::File::open(p.old_package().join("version.txt")).unwrap();
        pc.bad(&["resume"], "still using");
        assert!(reg::text(&once, "MantelSetup").is_some());
    }
    pc.good(&["resume"]);
    eventually("the old one", || running::bar(p));
    let notes = fs::read_to_string(p.data().join("update.json")).unwrap();
    assert!(pc.mantel_is(Some("0.6.0")) && notes.contains("because that was interrupted"), "{notes}");
    pc.clean();
}

#[test]
fn a_broken_package_changes_nothing() {
    let pc = Pc::new("broken");
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    let bar = running::main_of(&pc.p.bar()).unwrap().id;
    let new = pc.package("0.7.0", "");
    let words = ["update", &text(&new)];
    let list = fs::read(new.join("package.json")).unwrap();
    put(&new.join("version.txt"), "0.7.1");
    pc.bad(&words, "version.txt is not what it should be");
    fs::remove_file(new.join("version.txt")).unwrap();
    pc.bad(&words, "could not be read");
    put(&new.join("version.txt"), "0.7.0");
    put(&new.join("package.json"), &list[..list.len() / 2]);
    pc.bad(&words, "its list cannot be read");
    put(&new.join("package.json"), String::from_utf8(list).unwrap().replace("tools/import", "../../import"));
    pc.bad(&words, "makes no sense");
    pc.bad(&["update", &text(&pc.package("0.7.0", "liar"))], "of another version");
    pc.bad(&["update", &text(&pc.root)], "no package");
    pc.bad(&["update", &text(&pc.package("0.5.0", ""))], "newer than 0.5.0");
    pc.bad(&["update", &text(&pc.p.package())], "installed copy itself");
    pc.bad(&["update"], "whom to believe");
    assert_eq!(running::main_of(&pc.p.bar()).unwrap().id, bar, "it was never closed");
    assert!(pc.mantel_is(Some("0.6.0")));
    pc.clean();
}

#[test]
fn an_update_is_whole_or_not_at_all() {
    let version = |v: &'static str| move |pc: &Pc| pc.mantel_is(Some(v)) && running::bar(&pc.p) && running::core(&pc.p);
    let ready = |pc: &Pc| drop(pc.good(&["install", &text(&pc.package("0.6.0", ""))]));
    at_every_step("update", ready, |pc| vec!["update".into(), text(&pc.package("0.7.0", ""))], version("0.6.0"), version("0.7.0"), 14);
}

#[test]
fn a_version_that_does_not_come_up_is_taken_back() {
    for (how, why) in [("dies", "ends as soon"), ("mute", "does not come up"), ("falls", "ended again"), ("hangs", "and hangs"), ("no-core", "its Core did not")] {
        let pc = Pc::new(how);
        pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
        put(&pc.p.data().join("update.json"), r#"{"ran":"0.6.0","told":"0.7.0"}"#);
        pc.bad(&["update", &text(&pc.package("0.7.0", how))], why);
        eventually("the old one", || running::bar(&pc.p) && running::core(&pc.p));
        assert!(pc.mantel_is(Some("0.6.0")), "{how}");
        let notes: serde_json::Value = serde_json::from_slice(&fs::read(pc.p.data().join("update.json")).unwrap()).unwrap();
        assert_eq!(notes, serde_json::json!({ "ran": "0.6.0", "told": "0.7.0", "failed": "0.7.0" }));
        pc.sound();
        pc.clean();
    }
    // The first one ever: nothing is left of it.
    let pc = Pc::new("first");
    pc.bad(&["install", &text(&pc.package("0.6.0", "mute"))], "Nothing was installed");
    pc.sound();
    assert!(!pc.p.package().exists() && Auto::read(&pc.p, "Mantel").run.is_none());
}

#[test]
fn a_file_in_use_stops_an_update_and_a_bar_that_hangs_does_not() {
    let pc = Pc::new("locked");
    pc.good(&["install", &text(&pc.package("0.6.0", "stuck"))]);
    let new = text(&pc.package("0.7.0", ""));
    {
        let _held = fs::File::open(pc.p.package().join("version.txt")).unwrap();
        pc.bad(&["update", &new], "still using");
        eventually("the old one", || running::bar(&pc.p));
        assert!(pc.mantel_is(Some("0.6.0")));
        let notes = fs::read_to_string(pc.p.data().join("update.json")).unwrap();
        assert!(notes.contains("Mantel 0.7.0 was not installed. Something is still using"), "the bar that asked is gone: {notes}");
        pc.sound();
        pc.clean();
    }
    pc.good(&["update", &new]);
    assert!(pc.mantel_is(Some("0.7.0")) && pc.log().ends_with("up 0.7.0\n"));
    pc.sound();
}

#[test]
fn going_back_a_version_says_whose_data_is_too_new() {
    let pc = Pc::new("older");
    pc.good(&["install", &text(&pc.package("0.7.0", ""))]);
    put(&pc.p.data().join("core.json"), r#"{"demo":{"off":false,"data_version":2}}"#);
    put(&pc.p.data().join("stash.sealed"), "sealed");
    let old = text(&pc.package("0.6.0", ""));
    let said = pc.good(&["update", &old, "--older"]);
    assert!(said.contains("Demo") && said.contains("what was copied") && pc.mantel_is(Some("0.6.0")), "{said}");
}

/// The copy of this program that lies in the package cannot stay there while the folder is exchanged.
#[test]
fn started_from_the_installed_folder_it_hands_over() {
    let pc = Pc::new("hands over");
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
    let new = text(&pc.package("0.7.0", ""));
    fs::remove_file(pc.p.setup()).unwrap();
    assert!(pc.command(&pc.p.package().join(PROGRAM), &["update", &new]).status().unwrap().success());
    eventually("the new one", || pc.mantel_is(Some("0.7.0")) && running::bar(&pc.p) && !pc.p.home().join("swap.json").exists());
    pc.sound();
}

fn both(pc: &Pc) {
    pc.have(App::Smooth, "");
    pc.have(App::Toru, "");
    pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
}
fn quietly(f: impl Fn()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_ok()
}

#[test]
fn taking_over_is_whole_or_not_at_all() {
    let before = |pc: &Pc| quick(pc, false);
    let after = |pc: &Pc| quick(pc, true);
    at_every_step("take", both, |_| ["take", "smooth", "toru"].map(String::from).to_vec(), before, after, 10);
}
#[test]
fn going_back_is_brought_to_its_end() {
    let ready = |pc: &Pc| {
        both(pc);
        pc.good(&["take", "smooth", "toru"]);
        pc.is_taken();
    };
    at_every_step("back", ready, |_| vec!["back".into()], |pc| quick(pc, true), |pc| quick(pc, false), 5);
}
/// Everybody where they were, or everybody in the new place.
fn quick(pc: &Pc, taken_over: bool) -> bool {
    let p = &pc.p;
    let (bar, smooth, toru) = (running::bar(p), App::Smooth.runs(p).is_some(), App::Toru.runs(p).is_some());
    let now = [bar, !smooth, !toru, Auto::read(p, "Mantel").on(), !pc.auto(App::Smooth).on(), !pc.auto(App::Toru).on(), taken(p).len() == 2];
    now.iter().all(|x| *x == taken_over)
}

#[test]
fn taking_over_and_going_back() {
    let pc = Pc::new("there and back");
    both(&pc);
    // The person had switched something else in Task Manager before.
    let other = reg::set_bytes(&pc.p.approved(), "Other", &[2, 0, 0, 0]);
    other.unwrap();
    reg::set_bytes(&pc.p.approved(), "Smooth", &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    pc.bad(&["take", "toru"], "beside Smooth");
    let said = pc.good(&["take", "smooth", "toru"]);
    assert_eq!(said.trim(), "Mantel has taken the place of Smooth and Toru. Copied from Toru: 1 picture, 1 clip.");
    pc.is_taken();
    pc.sound();
    pc.clean();
    pc.bad(&["take", "smooth"], "already");
    // An update in between, and Mantel that does not start any more.
    pc.good(&["update", &text(&pc.package("0.7.0", ""))]);
    pc.is_taken();
    pc.stop();
    let _ = fs::remove_file(pc.p.package().join("mantel.exe"));
    put(&pc.p.hidden(), "2");
    assert_eq!(pc.good(&["back"]).trim(), "Smooth and Toru are back.");
    pc.as_before();
    pc.sound();
    pc.clean();
    assert_eq!(pc.auto(App::Smooth).switch, Some(vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(pc.auto(App::Toru).switch, None);
    pc.bad(&["back"], "nobody's place");
}

#[test]
fn toru_can_stay_and_can_come_back_alone() {
    let pc = Pc::new("alone");
    both(&pc);
    pc.good(&["take", "smooth"]);
    assert!(App::Toru.runs(&pc.p).is_some() && pc.auto(App::Toru).on() && running::bar(&pc.p));
    pc.good(&["take", "toru"]);
    pc.is_taken();
    pc.good(&["back", "toru"]);
    assert!(App::Toru.runs(&pc.p).is_some() && running::bar(&pc.p) && taken(&pc.p) == [App::Smooth]);
    pc.sound();
    pc.good(&["back"]);
    pc.as_before();
    pc.sound();
}

#[test]
fn whoever_does_not_quit_is_not_forced() {
    for app in [App::Smooth, App::Toru] {
        let pc = Pc::new(&format!("stuck {}", app.name()));
        for a in [App::Smooth, App::Toru] {
            pc.have(a, if a == app { "stuck" } else { "" });
        }
        pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
        let id = app.runs(&pc.p).unwrap().id;
        pc.bad(&["take", "smooth", "toru"], "does not quit");
        assert_eq!(app.runs(&pc.p).unwrap().id, id);
        pc.as_before();
        pc.sound();
        pc.clean();
    }
}

/// It was counted as one that stays, and then it went all the same.
#[test]
fn whoever_quits_too_late_is_started_again() {
    for app in [App::Smooth, App::Toru] {
        let pc = Pc::new(&format!("late {}", app.name()));
        for a in [App::Smooth, App::Toru] {
            pc.have(a, if a == app { "slow" } else { "" });
        }
        pc.good(&["install", &text(&pc.package("0.6.0", ""))]);
        let id = app.runs(&pc.p).unwrap().id;
        pc.bad(&["take", "smooth", "toru"], "Everything is as it was.");
        assert_ne!(app.runs(&pc.p).expect("it runs").id, id);
        pc.as_before();
        pc.sound();
        pc.clean();
    }
}

#[test]
fn going_back_can_be_tried_again() {
    let pc = Pc::new("owed");
    both(&pc);
    let switch = vec![2, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0];
    reg::set_bytes(&pc.p.approved(), "Smooth", &switch).unwrap();
    pc.good(&["take", "smooth", "toru"]);
    let exe = App::Smooth.file(&pc.p);
    put(&exe, "broken");
    pc.bad(&["back"], "smooth.exe could not be started");
    assert!(App::Toru.runs(&pc.p).is_some() && pc.p.home().join("taken.json").exists());
    // It stands in the way of nothing else, and is still there to be taken.
    pc.good(&["update", &text(&pc.package("0.7.0", ""))]);
    put(&exe, fs::read(STAND_IN).unwrap());
    pc.good(&["back"]);
    pc.as_before();
    assert_eq!(pc.auto(App::Smooth).switch, Some(switch));
    pc.clean();
    pc.bad(&["back"], "nobody's place");
}

/// Mantel stays, and nobody is to be started who is not there.
#[test]
fn whoever_was_removed_since_does_not_come_back() {
    let mantel_alone = |pc: &Pc| {
        eventually("Mantel", || running::bar(&pc.p) && running::core(&pc.p));
        assert!(Auto::read(&pc.p, "Mantel").on());
    };
    let remove = |pc: &Pc, app: App| {
        let d = pc.p.programs().join(app.name());
        // Those of agents, which taking over leaves alone.
        let left = procs::under(&d);
        left.iter().for_each(|x| x.end());
        procs::gone(&left, Duration::from_secs(5));
        eventually("removed", || !d.exists() || fs::remove_dir_all(&d).is_ok());
    };
    let pc = Pc::new("both removed");
    both(&pc);
    pc.good(&["take", "smooth", "toru"]);
    [App::Smooth, App::Toru].into_iter().for_each(|a| remove(&pc, a));
    pc.good(&["resume"]);
    for a in [App::Smooth, App::Toru] {
        assert_eq!(pc.auto(a), Auto::default());
    }
    assert!(taken(&pc.p).is_empty() && !pc.p.home().join("taken.json").exists());
    mantel_alone(&pc);
    pc.good(&["update", &text(&pc.package("0.7.0", ""))]);
    pc.bad(&["back"], "nobody's place");
    mantel_alone(&pc);
    pc.clean();
    pc.good(&["remove", "--yes"]);
    assert!(!running::bar(&pc.p) && !pc.p.hidden().exists() && Auto::read(&pc.p, "Mantel").run.is_none());

    // Toru can still come back, and that costs Mantel nothing.
    let pc = Pc::new("one removed");
    both(&pc);
    pc.good(&["take", "smooth", "toru"]);
    remove(&pc, App::Smooth);
    pc.good(&["back"]);
    assert!(App::Toru.runs(&pc.p).is_some() && pc.auto(App::Toru).on());
    mantel_alone(&pc);
    pc.clean();
}

/// Its settings may name other folders, and what stays behind is said.
#[test]
fn what_toru_has_comes_along_or_is_named() {
    let pc = Pc::new("import");
    let p = &pc.p;
    both(&pc);
    let (clips, pictures, videos) = (pc.root.join("My [best] clips \u{e4}"), p.data().join("data/capture/pictures"), p.data().join("data/recording/videos"));
    put(&p.roaming.join("toru/replay.json"), serde_json::json!({ "saveDir": clips, "recordingsDir": "" }).to_string());
    put(&p.local.join("toru/recordings/r1700000000-00000001.ts"), "a piece");
    // One that was cut off the last time.
    put(&pictures.join("Capture.png.copying"), "a pic");
    let said = pc.good(&["take", "smooth", "toru"]);
    assert!(said.contains("1 picture, 0 clips.") && said.contains(&format!("no clips in {}", clips.display())) && said.contains("Its recordings stay in"), "{said}");
    assert_eq!(fs::read_dir(&pictures).unwrap().count(), 1);
    pc.good(&["back"]);
    put(&clips.join("Game/one.mp4"), "1");
    put(&clips.join("Other/one.mp4"), "22");
    let said = pc.good(&["take", "smooth", "toru"]);
    assert!(said.contains("0 pictures, 2 clips. 1 more was here already.") && !said.contains("no clips"), "{said}");
    assert!(videos.join("one.mp4").is_file() && videos.join("one (2).mp4").is_file());
}

#[test]
fn a_mantel_that_does_not_come_up_leaves_smooth_as_it_was() {
    for how in ["mute", "dies", "falls", "hangs"] {
        let pc = Pc::new(&format!("no bar {how}"));
        pc.have(App::Smooth, "");
        pc.have(App::Toru, "");
        pc.good(&["install", &text(&pc.package("0.6.0", how))]);
        pc.bad(&["take", "smooth", "toru"], "Everything is as it was.");
        pc.as_before();
        pc.sound();
        pc.clean();
    }
    // Settings that cannot be copied are no reason.
    let pc = Pc::new("no adopt");
    pc.have(App::Smooth, "");
    pc.good(&["install", &text(&pc.package("0.6.0", "no-adopt"))]);
    assert!(pc.good(&["take", "smooth"]).contains("settings of Smooth could not be copied"));
}

#[test]
fn removing_gives_everything_back_and_keeps_what_the_person_made() {
    let ready = |pc: &Pc| {
        both(pc);
        pc.good(&["take", "smooth", "toru"]);
        for f in ["core.json", "settings/demo.json", "data/capture/list.json", "data/send/list.json"] {
            put(&pc.p.data().join(f), "{}");
        }
    };
    let gone = |pc: &Pc| {
        let p = &pc.p;
        !p.package().exists() && !p.home().exists() && !p.old_package().exists() && !p.start_menu().join("Mantel.lnk").exists() && reg::text(&p.uninstall(), "DisplayName").is_none()
    };
    let pc = Pc::new("remove");
    ready(&pc);
    pc.good(&["remove", "--yes"]);
    assert!(gone(&pc));
    quietly(|| pc.as_before()).then_some(()).expect("as before");
    pc.sound();
    let has = |f: &str| pc.p.data().join(f).exists();
    assert!(["config.toml", "core.json", "settings/demo.json", "data/capture/list.json", "data/recording/videos/clip.mp4"].iter().all(|f| has(f)));
    assert!(pc.log().contains("--forget\n"));

    let pc = Pc::new("remove settings");
    ready(&pc);
    pc.good(&["remove", "--yes", "--settings"]);
    let left: Vec<_> = fs::read_dir(pc.p.data().join("data")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, ["capture", "recording"]);
    assert_eq!(fs::read_dir(pc.p.data()).unwrap().count(), 1, "only the pictures and recordings");
    assert_eq!(fs::read_dir(pc.p.data().join("data/capture/pictures")).unwrap().count(), 1);

    let pc = Pc::new("remove all");
    ready(&pc);
    pc.good(&["remove", "--yes", "--settings", "--files"]);
    assert!(gone(&pc) && !pc.p.data().exists());
    assert!(pc.root.join("Videos/Toru Replays/Game/clip.mp4").is_file() && pc.p.roaming.join("toru/captures/a.png").is_file(), "those of Toru stay");

    // Once begun it is brought to its end, except where the first note could not even be written.
    let whole = |pc: &Pc| pc.mantel_is(Some("0.6.0")) && quick(pc, true);
    at_every_step("removing", ready, |_| ["remove", "--yes"].map(String::from).to_vec(), whole, |pc| gone(pc) && quick(pc, false), 8);
}
