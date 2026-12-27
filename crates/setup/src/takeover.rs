//! Taking the place of Smooth and of Toru, and giving it back. Both stay installed with everything they have. They are quit in their own
//! way and switched off where Task Manager does it, and how that was before is written down.
use crate::files::{note, noted, unnote};
use crate::links::{self, Auto};
use crate::places::Places;
use crate::procs::{self, Proc};
use crate::running::{self, main_of, quit_mantel, start_bar};
use crate::{folder, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const NOTE: &str = "taken.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    /// The taskbar.
    Smooth,
    /// The screenshots.
    Toru,
}
pub const APPS: [App; 2] = [App::Smooth, App::Toru];

impl App {
    /// Also what it is called where Windows starts it.
    pub fn name(self) -> &'static str {
        match self {
            App::Smooth => "Smooth",
            App::Toru => "Toru",
        }
    }
    pub fn read(word: &str) -> Option<App> {
        APPS.into_iter().find(|a| a.name().eq_ignore_ascii_case(word))
    }
    /// What Windows starts, or where it is installed.
    pub fn file(self, p: &Places) -> PathBuf {
        let started = Auto::read(p, self.name()).run.map(|r| procs::split(&r).0).filter(|f| f.is_file());
        started.unwrap_or_else(|| p.programs().join(self.name()).join(format!("{}.exe", self.name().to_lowercase())))
    }
    pub fn there(self, p: &Places) -> bool {
        self.file(p).is_file()
    }
    /// The one that matters. Smooth has others for a moment, and agents start more of Toru for themselves.
    pub fn runs(self, p: &Places) -> Option<Proc> {
        match self {
            App::Smooth => main_of(&self.file(p)),
            App::Toru => door(p).map(|d| d.1).or_else(|| procs::of(&self.file(p)).into_iter().find(|x| !["mcp", "ctl"].iter().any(|w| x.words().starts_with(w)))),
        }
    }
    fn quit(self, p: &Places) -> Result<()> {
        let Some(main) = self.runs(p) else { return Ok(()) };
        p.say(&format!("Closing {}", self.name()));
        match self {
            App::Smooth => {
                let all = procs::of(&main.file);
                let _ = procs::ask(p, &main.file, "--quit", p.time(15_000, 3000), &[]);
                // Its guard goes last, once the taskbar of Windows is there.
                if main.gone(p.time(10_000, 1500)) {
                    procs::gone(&all, p.time(6000, 3000));
                    return Ok(());
                }
            }
            App::Toru => {
                // What its own "Quit" does in the end: the window that keeps it alive is closed.
                if let Some((window, _)) = door(p) {
                    // SAFETY: no pointers.
                    let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                if main.gone(p.time(20_000, 1500)) {
                    return Ok(());
                }
            }
        }
        // Nobody is forced: there may be something in it that is not saved.
        Err(format!("{} does not quit. Close what is open in it and try again.", self.name()))
    }
}

/// The hidden window that Toru lives by, and its process.
fn door(p: &Places) -> Option<(isize, Proc)> {
    let all = procs::of(&App::Toru.file(p));
    if all.is_empty() {
        return None;
    }
    let mut after = None;
    // SAFETY: only asks whose window it is.
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, w!("WailsWebviewWindow"), w!("__wails_hidden_mainthread")) {
            let mut id = 0;
            GetWindowThreadProcessId(h, Some(&mut id));
            if all.iter().any(|x| x.id == id) {
                return all.into_iter().find(|x| x.id == id).map(|x| (h.0 as isize, x));
            }
            after = Some(h);
        }
    }
    None
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Taken {
    app: App,
    /// Until then it is to be given back.
    done: bool,
    ran: bool,
    /// With what words.
    words: String,
    auto: Auto,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Book {
    apps: Vec<Taken>,
    /// How Mantel was before.
    ran: bool,
    auto: Auto,
}

pub fn taken(p: &Places) -> Vec<App> {
    noted::<Book>(p, NOTE).unwrap_or_default().apps.iter().filter(|t| t.done).map(|t| t.app).collect()
}

pub fn take(p: &Places, which: &[App]) -> Result<String> {
    if folder::installed(p).is_none() {
        return Err("Mantel is not installed yet.".into());
    }
    let mut b = noted::<Book>(p, NOTE).unwrap_or_else(|| Book { apps: vec![], ran: running::bar(p), auto: links::mantel(p) });
    let new: Vec<App> = APPS.into_iter().filter(|a| which.contains(a) && !b.apps.iter().any(|t| t.app == *a)).collect();
    if new.is_empty() {
        return Err("Mantel has taken their place already.".into());
    }
    if let Some(a) = new.iter().find(|a| !a.there(p)) {
        return Err(format!("{} is not installed.", a.name()));
    }
    if !new.contains(&App::Smooth) && App::Smooth.runs(p).is_some() {
        return Err("Mantel cannot run beside Smooth. Take its place as well.".into());
    }
    for a in &new {
        let runs = a.runs(p);
        b.apps.push(Taken { app: *a, done: false, ran: runs.is_some(), words: runs.map(|r| r.words()).unwrap_or_default(), auto: Auto::read(p, a.name()) });
    }
    note(p, NOTE, &b)?;
    p.again(true);
    let mut left = vec![];
    if let Err(e) = go(p, &mut b, &new, &mut left) {
        p.say(&e);
        return Err(match give_back(p) {
            Ok(()) => {
                p.again(false);
                format!("{e} Everything is as it was.")
            }
            Err(more) => format!("{e} {more}"),
        });
    }
    p.again(false);
    let names: Vec<_> = new.iter().map(|a| a.name()).collect();
    left.insert(0, format!("Mantel has taken the place of {}.", names.join(" and ")));
    let said = left.join(" ");
    p.say(&said);
    Ok(said)
}

/// `left`: what did not work and is no reason to stop.
fn go(p: &Places, b: &mut Book, new: &[App], left: &mut Vec<String>) -> Result<()> {
    if new.contains(&App::Toru) {
        // Its pictures go where the modules of Mantel keep theirs, and those must not be writing there. Smooth is still there.
        p.step()?;
        quit_mantel(p)?;
        p.step()?;
        App::Toru.quit(p)?;
        p.step()?;
        left.extend(import(p)?);
    }
    if new.contains(&App::Smooth) {
        p.step()?;
        App::Smooth.quit(p)?;
        p.step()?;
        // The bar knows its settings and those of Smooth, and says nothing about what is in them.
        let from = p.local.join("Smooth");
        let said = procs::ask(p, &p.bar(), &format!("--adopt \"{}\"", from.display()), Duration::from_secs(20), &[]);
        if !said.is_ok_and(|s| s.code == 0) {
            left.push("The settings of Smooth could not be copied.".into());
        }
    }
    p.step()?;
    if !running::bar(p) {
        start_bar(p, false)?;
    }
    links::start_with_windows(p)?;
    for a in new {
        p.step()?;
        links::switch_off(p, *a)?;
    }
    b.apps.iter_mut().for_each(|t| t.done = true);
    note(p, NOTE, b)
}

fn import(p: &Places) -> Result<Option<String>> {
    let script = p.package().join(r"tools\import-toru.ps1");
    if !script.is_file() {
        return Ok(Some("The pictures of Toru were not copied: this package has no script for it.".into()));
    }
    p.say("Copying the pictures and clips of Toru");
    let mut words = format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -To \"{}\"", script.display(), p.data().display());
    if let Some(root) = &p.root {
        words += &format!(" -Pictures \"{}\" -Clips \"{}\"", p.roaming.join(r"toru\captures").display(), root.join("Videos").display());
    }
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let said = procs::ask(p, &shell, &words, Duration::from_secs(3600), &[])?;
    if said.code != 0 {
        let why = said.err.lines().next().unwrap_or_default().chars().take(300).collect::<String>();
        return Err(format!("The pictures of Toru could not be copied. {why}"));
    }
    Ok(None)
}

/// Gives these their place back, or all.
pub fn back(p: &Places, which: &[App]) -> Result<String> {
    let mut b = noted::<Book>(p, NOTE).filter(|b| !b.apps.is_empty()).ok_or("Mantel has taken nobody's place.")?;
    let mut names = vec![];
    for t in &mut b.apps {
        if which.is_empty() || which.contains(&t.app) {
            t.done = false;
            names.push(t.app.name());
        }
    }
    if names.is_empty() {
        return Err("Mantel has not taken its place.".into());
    }
    note(p, NOTE, &b)?;
    p.again(true);
    give_back(p)?;
    p.again(false);
    let said = format!("{} {} back.", names.join(" and "), if names.len() == 1 { "is" } else { "are" });
    p.say(&said);
    Ok(said)
}
pub fn resume(p: &Places) -> Result<Option<String>> {
    let Some(b) = noted::<Book>(p, NOTE) else { return Ok(None) };
    if b.apps.iter().all(|t| t.done) {
        return Ok(None);
    }
    give_back(p)?;
    let said = "Changing over was interrupted. Everything is as it was before.";
    p.say(said);
    Ok(Some(said.into()))
}

fn give_back(p: &Places) -> Result<()> {
    noted::<Book>(p, NOTE).map_or(Ok(()), |b| give(p, b))
}
/// Does all of it that can be done, and can be done again if something is left.
fn give(p: &Places, mut b: Book) -> Result<()> {
    let mut wrong: Vec<String> = vec![];
    let (gives, stay): (Vec<Taken>, Vec<Taken>) = b.apps.drain(..).partition(|t| !t.done);
    b.apps = stay;
    // First what counts at the next sign-in.
    let _ = p.step();
    let smooth = gives.iter().find(|t| t.app == App::Smooth);
    let ours = smooth.is_some() || b.apps.is_empty();
    if ours {
        wrong.extend(links::put_mantel(p, &b.auto).err());
    }
    for t in &gives {
        let _ = p.step();
        let now = Auto::read(p, t.app.name());
        // It may have moved in the meantime, and then it knows better where it is.
        let auto = Auto { run: now.run.or(t.auto.run.clone()), switch: t.auto.switch.clone() };
        wrong.extend(auto.write(p, t.app.name()).err());
    }
    let _ = p.step();
    let stop = smooth.is_some_and(|t| t.ran) || ours && !b.ran;
    if stop {
        // Two bars would fight over the taskbar.
        quit_mantel(p)?;
    }
    for t in gives.iter().filter(|t| t.ran) {
        let _ = p.step();
        if t.app.runs(p).is_some() {
            continue;
        }
        p.say(&format!("Starting {}", t.app.name()));
        let started = procs::start(p, &t.app.file(p), &t.words, None).and_then(|mut c| {
            std::thread::sleep(p.time(1500, 100));
            match c.try_wait() {
                Ok(Some(_)) if t.app.runs(p).is_none() => Err(format!("{} ends as soon as it is started.", t.app.name())),
                _ => Ok(()),
            }
        });
        wrong.extend(started.err());
    }
    if !stop && b.ran && !running::bar(p) {
        wrong.extend(start_bar(p, false).err());
    }
    let _ = p.step();
    if b.apps.is_empty() {
        unnote(p, NOTE)?;
    } else {
        note(p, NOTE, &b)?;
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join(" "))
    }
}
/// Everybody is to have their place back, for whoever removes Mantel.
pub fn back_all(p: &Places) -> Result<()> {
    let Some(mut b) = noted::<Book>(p, NOTE) else { return Ok(()) };
    b.apps.iter_mut().for_each(|t| t.done = false);
    // Mantel does not stay, however it was.
    (b.ran, b.auto) = (false, Auto::default());
    // Without room for the note they come back all the same.
    let _ = note(p, NOTE, &b);
    give(p, b)
}
