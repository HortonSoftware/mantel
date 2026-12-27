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
    /// `asked`: whoever has not ended in time. It cannot be told that it may stay, so it may still do so.
    fn quit(self, p: &Places, asked: &mut Option<Asked>) -> Result<()> {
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
        *asked = Some((self, main));
        // Nobody is forced: there may be something in it that is not saved.
        Err(format!("{} does not quit. Close what is open in it and try again.", self.name()))
    }
}

type Asked = (App, Proc);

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

/// Also those that should have their place back and could not get it yet.
pub fn booked(p: &Places) -> Vec<App> {
    noted::<Book>(p, NOTE).unwrap_or_default().apps.iter().map(|t| t.app).collect()
}
pub fn any(p: &Places) -> bool {
    !booked(p).is_empty()
}
pub fn pending(p: &Places) -> bool {
    noted::<Book>(p, NOTE).is_some_and(|b| b.apps.iter().any(|t| !t.done))
}

/// Whoever the person has removed since does not come back: there is nothing to start, and Windows need not try to.
pub fn forget_removed(p: &Places) -> Result<()> {
    let Some(mut b) = noted::<Book>(p, NOTE) else { return Ok(()) };
    let gone: Vec<App> = b.apps.iter().filter(|t| t.done && !t.app.there(p)).map(|t| t.app).collect();
    if gone.is_empty() {
        return Ok(());
    }
    b.apps.retain(|t| !gone.contains(&t.app));
    if gone.contains(&App::Smooth) {
        // Mantel is the only bar now, so it also stays when Toru gets its place back.
        (b.ran, b.auto) = (true, links::mantel(p));
    }
    if b.apps.is_empty() {
        unnote(p, NOTE)?;
    } else {
        note(p, NOTE, &b)?;
    }
    for a in gone {
        Auto::default().write(p, a.name())?;
        p.say(&format!("{} was removed, so Mantel keeps its place.", a.name()));
    }
    Ok(())
}

pub fn take(p: &Places, which: &[App]) -> Result<String> {
    if folder::installed(p).is_none() {
        return Err("Mantel is not installed yet.".into());
    }
    let mut b = noted::<Book>(p, NOTE).unwrap_or_else(|| Book { apps: vec![], ran: running::bar(p), auto: links::mantel(p) });
    let new: Vec<App> = APPS.into_iter().filter(|a| which.contains(a) && !b.apps.iter().any(|t| t.app == *a && t.done)).collect();
    if new.is_empty() {
        return Err("Mantel has taken their place already.".into());
    }
    if let Some(a) = new.iter().find(|a| !a.there(p)) {
        return Err(format!("{} is not installed.", a.name()));
    }
    if !new.contains(&App::Smooth) && App::Smooth.runs(p).is_some() {
        return Err("Mantel cannot run beside Smooth. Take its place as well.".into());
    }
    if new.contains(&App::Toru) {
        // Its pictures come while Mantel is closed.
        running::free(p)?;
    }
    for a in &new {
        let runs = a.runs(p);
        // One that is still to be given back is written down already, as it was at first.
        if let Some(t) = b.apps.iter_mut().find(|t| t.app == *a) {
            t.ran |= runs.is_some();
            continue;
        }
        b.apps.push(Taken { app: *a, done: false, ran: runs.is_some(), words: runs.map(|r| r.words()).unwrap_or_default(), auto: Auto::read(p, a.name()) });
    }
    note(p, NOTE, &b)?;
    p.again(true);
    let (mut left, mut asked) = (vec![], None);
    if let Err(e) = go(p, &mut b, &new, &mut left, &mut asked) {
        p.say(&e);
        return Err(match give_back(p, asked) {
            Ok(late) => {
                p.again(false);
                match late {
                    None => format!("{e} Everything is as it was."),
                    Some(a) => format!("{e} Everything is as it was. If {} still closes, start it again.", a.name()),
                }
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
fn go(p: &Places, b: &mut Book, new: &[App], left: &mut Vec<String>, asked: &mut Option<Asked>) -> Result<()> {
    if new.contains(&App::Toru) {
        // Its pictures go where the modules of Mantel keep theirs, and those must not be writing there. Smooth is still there.
        p.step()?;
        quit_mantel(p)?;
        p.step()?;
        App::Toru.quit(p, asked)?;
        p.step()?;
        left.extend(import(p)?);
    }
    if new.contains(&App::Smooth) {
        p.step()?;
        App::Smooth.quit(p, asked)?;
        p.step()?;
        // The bar knows its settings and those of Smooth, and says nothing about what is in them.
        let from = p.local.join("Smooth");
        let said = procs::ask(p, &p.bar(), &format!("--adopt \"{}\"", from.display()), Duration::from_secs(20), &[]);
        match said {
            Ok(s) if s.code == 0 => left.extend(s.out.lines().map(String::from)),
            _ => left.push("The settings of Smooth could not be copied.".into()),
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
    b.apps.iter_mut().filter(|t| new.contains(&t.app)).for_each(|t| t.done = true);
    note(p, NOTE, b)
}

/// Gives the lines of the script: what came, and what stays with Toru.
fn import(p: &Places) -> Result<Vec<String>> {
    let script = p.package().join(r"tools\import-toru.ps1");
    if !script.is_file() {
        return Ok(vec!["The pictures of Toru were not copied: this package has no script for it.".into()]);
    }
    p.say("Copying the pictures and clips of Toru");
    let mut words = format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" -To \"{}\"", script.display(), p.data().display());
    if let Some(root) = &p.root {
        let places = [("From", p.roaming.join("toru")), ("Clips", root.join(r"Videos\Toru Replays")), ("Recordings", p.local.join(r"toru\recordings"))];
        places.iter().for_each(|(name, f)| words += &format!(" -{name} \"{}\"", f.display()));
    }
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let said = procs::ask(p, &shell, &words, Duration::from_secs(3600), &[])?;
    if said.code != 0 {
        let why = said.err.lines().next().unwrap_or_default().chars().take(300).collect::<String>();
        return Err(format!("The pictures of Toru could not be copied. {why}"));
    }
    Ok(said.out.lines().map(String::from).collect())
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
    give_back(p, None)?;
    p.again(false);
    let said = format!("{} {} back.", names.join(" and "), if names.len() == 1 { "is" } else { "are" });
    p.say(&said);
    Ok(said)
}
pub fn resume(p: &Places) -> Result<Option<String>> {
    if !pending(p) {
        return Ok(None);
    }
    give_back(p, None)?;
    let said = "Changing over was interrupted. Everything is as it was before.";
    p.say(said);
    Ok(Some(said.into()))
}

fn give_back(p: &Places, asked: Option<Asked>) -> Result<Option<App>> {
    noted::<Book>(p, NOTE).map_or(Ok(None), |b| give(p, b, asked))
}
/// Does all of it that can be done, and can be done again if something is left: that stays in the note. Gives the one of `asked` if it runs
/// and may still end.
fn give(p: &Places, mut b: Book, asked: Option<Asked>) -> Result<Option<App>> {
    let mut wrong: Vec<String> = vec![];
    // Whose place is still not theirs.
    let mut owed: Vec<App> = vec![];
    let mut late = None;
    let (mut gives, stay): (Vec<Taken>, Vec<Taken>) = b.apps.drain(..).partition(|t| !t.done);
    b.apps = stay;
    // First what counts at the next sign-in.
    let _ = p.step();
    let smooth = gives.iter().find(|t| t.app == App::Smooth);
    let ours = smooth.is_some() || b.apps.is_empty();
    if ours {
        if let Err(e) = links::put_mantel(p, &b.auto) {
            wrong.push(e);
            owed.extend(gives.iter().map(|t| t.app));
        }
    }
    for t in &gives {
        let _ = p.step();
        let now = Auto::read(p, t.app.name());
        // It may have moved in the meantime, and then it knows better where it is.
        let auto = Auto { run: now.run.or(t.auto.run.clone()), switch: t.auto.switch.clone() };
        if let Err(e) = auto.write(p, t.app.name()) {
            wrong.push(e);
            owed.push(t.app);
        }
    }
    let _ = p.step();
    let stop = smooth.is_some_and(|t| t.ran) || ours && !b.ran;
    if stop {
        // Two bars would fight over the taskbar.
        quit_mantel(p)?;
    }
    // The others do not have to wait for it.
    gives.sort_by_key(|t| asked.as_ref().is_some_and(|a| a.0 == t.app));
    for t in gives.iter().filter(|t| t.ran) {
        let _ = p.step();
        if let Some((_, main)) = asked.as_ref().filter(|a| a.0 == t.app) {
            p.say(&format!("Waiting for {}", t.app.name()));
            if !main.gone(p.time(60_000, 6000)) {
                late = Some(t.app);
                continue;
            }
        }
        if t.app.runs(p).is_some() {
            continue;
        }
        if !t.app.there(p) {
            // Trying again would not bring it back.
            wrong.push(format!("{} is not there any more.", t.app.name()));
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
        if let Err(e) = started {
            wrong.push(e);
            owed.push(t.app);
        }
    }
    if !stop && b.ran && !running::bar(p) {
        wrong.extend(start_bar(p, false).err());
    }
    let _ = p.step();
    b.apps.extend(gives.into_iter().filter(|t| owed.contains(&t.app)));
    if b.apps.is_empty() {
        unnote(p, NOTE)?;
    } else {
        note(p, NOTE, &b)?;
    }
    if wrong.is_empty() {
        Ok(late)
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
    give(p, b, None).map(|_| ())
}
