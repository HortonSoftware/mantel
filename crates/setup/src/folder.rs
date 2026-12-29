//! The folder of the package: put there, exchanged and taken back as a whole.
//!
//! The next one is copied beside the one in use and checked there, while everything runs on. Only then the bar, Core and the modules end,
//! all of them, and two folders change their names. So no bar ever meets a Core of another version. The old folder stays until the new
//! one has come up and stayed up.
use crate::files::{self, delete_folder, move_folder, note, noted, unnote};
use crate::package::{self, version, Package};
use crate::places::{Places, PROGRAM};
use crate::running::{self, main_of, quit_mantel, start_bar};
use crate::takeover::App;
use crate::{links, procs, reg, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::Duration;

const NOTE: &str = "swap.json";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    /// The new folder is being filled. Nothing that is in use has been touched.
    Copying,
    /// From closing the old one until the new one has proved itself.
    Swapping,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Swap {
    phase: Phase,
    /// Nothing if Mantel was not there.
    from: Option<String>,
    to: String,
    /// Whether the bar and Core ran.
    bar: bool,
    core: bool,
}

/// The version that is installed. One without a list came from the time when the bar installed itself.
pub fn installed(p: &Places) -> Option<String> {
    match Package::read(&p.package()) {
        Ok(l) => Some(l.version),
        Err(_) => p.bar().is_file().then(|| "0.0.0".into()),
    }
}
fn smooth_starts(p: &Places) -> bool {
    links::Auto::read(p, App::Smooth.name()).on()
}

/// Installs the package in `from`, or exchanges the one that is there for it.
pub fn install(p: &Places, from: &Path, older: bool) -> Result<String> {
    let list = Package::read(from)?;
    let same = |a: &Path, b: &Path| fs::canonicalize(a).ok().zip(fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
    if [p.package(), p.new_package(), p.old_package()].iter().any(|f| same(f, from)) {
        return Err("This is the installed copy itself.".into());
    }
    let had = installed(p);
    let back = had.as_ref().is_some_and(|h| version(&list.version) < version(h));
    if back && !older {
        return Err(format!("Mantel {} is installed, which is newer than {}.", had.unwrap_or_default(), list.version));
    }
    let empty = fs::read_dir(p.package()).map_or(true, |mut d| d.next().is_none());
    if had.is_none() && !empty {
        return Err(format!("{} is something else, and stays.", p.package().display()));
    }
    let mut s = Swap { phase: Phase::Copying, from: had.clone(), to: list.version.clone(), bar: running::bar(p), core: running::core(p) };
    running::free(p)?;
    note(p, NOTE, &s)?;
    p.say(&format!("Copying Mantel {}", list.version));
    // One that was left behind must not be taken for the version from before.
    let clean = || [p.new_package(), p.old_package()].iter().try_for_each(|f| delete_folder(p, f));
    let ready = clean().and_then(|()| list.copy(p, from, &p.new_package())).and_then(|()| proves(p, &list.version)).and_then(|()| {
        // Copying takes a while, and somebody may have begun something in the meantime.
        running::free(p)?;
        // Before anything can go wrong that it would have to put right.
        if !p.setup().is_file() {
            replace_setup(p, &p.new_package())?;
        }
        s.phase = Phase::Swapping;
        p.again(true);
        note(p, NOTE, &s)
    });
    if let Err(e) = ready {
        // The note may say that it had begun already; nothing has been touched all the same.
        let _ = delete_folder(p, &p.new_package());
        let _ = unnote(p, NOTE);
        p.again(false);
        return Err(e);
    }
    let mut failed = false;
    if let Err(e) = swap(p, &s, &mut failed) {
        p.say(&e);
        let why = if failed { String::new() } else { format!("Mantel {} was not installed. {e}", s.to) };
        roll_back(p, &s, &why)?;
        return Err(match &s.from {
            Some(_) => format!("{e} The version from before is back."),
            None => format!("{e} Nothing was installed."),
        });
    }
    p.again(false);
    tidy(p);
    let _ = delete_folder(p, &p.home().join("download"));
    let mut said = format!("Mantel {} is installed.", list.version);
    let behind = if back { package::behind(p, &p.package()) } else { vec![] };
    if !behind.is_empty() {
        said += &format!(" These modules stay off until the newer version is back, because it has written their data: {}.", behind.join(", "));
    }
    if back && new_list(p, &list.version) {
        said += " It cannot read the list of what was copied, which is sealed, and begins a new one. The newer version finds the old one again.";
    }
    p.say(&said);
    Ok(said)
}
/// Whether this version does not know the sealed list of the bar (`stash.sealed`, after 0.11.0), and the plain one from before is gone.
fn new_list(p: &Places, to: &str) -> bool {
    let there = |f: &str| p.data().join(f).exists();
    version(to) <= Some([0, 11, 0]) && there("stash.sealed") && !there("stash.json")
}

/// The program itself says the same as the list.
fn proves(p: &Places, version: &str) -> Result<()> {
    p.step()?;
    let said = procs::ask(p, &p.new_package().join("mantel.exe"), "--version", Duration::from_secs(20), &[])?;
    if said.out.split_whitespace().last() != Some(version) {
        return Err("The package is damaged: its program is of another version.".into());
    }
    Ok(())
}

/// `failed`: the new one did not come up, which the person will want to know.
fn swap(p: &Places, s: &Swap, failed: &mut bool) -> Result<()> {
    p.step()?;
    quit_mantel(p)?;
    p.step()?;
    if s.from.is_some() {
        move_folder(p, &p.package(), &p.old_package())?;
    } else {
        // An empty one would be in the way.
        let _ = fs::remove_dir(p.package());
    }
    p.step()?;
    move_folder(p, &p.new_package(), &p.package())?;
    p.step()?;
    if s.from.is_none() {
        links::write(p, &s.to)?;
        if !smooth_starts(p) {
            links::start_with_windows(p)?;
        }
    }
    // Beside Smooth it would not start, and before it has taken over it would only be in the way of Smooth's settings.
    if s.bar || s.from.is_none() && main_of(&App::Smooth.file(p)).is_none() && !smooth_starts(p) {
        start_bar(p, s.core).inspect_err(|_| *failed = true)?;
    }
    p.step()?;
    // From here on it is the new one.
    unnote(p, NOTE)
}

/// Everything as it was before. Can be done again if it does not get to its end. `why`: empty if the new one did not come up.
fn roll_back(p: &Places, s: &Swap, why: &str) -> Result<()> {
    let old = p.old_package().exists();
    if s.phase == Phase::Swapping {
        if (old || s.from.is_none()) && p.package().exists() {
            quit_mantel(p)?;
            delete_folder(p, &p.new_package())?;
            move_folder(p, &p.package(), &p.new_package())?;
        }
        if old {
            move_folder(p, &p.old_package(), &p.package())?;
        }
        if s.from.is_none() {
            links::erase(p)?;
            links::put_mantel(p, &Default::default())?;
        }
        if s.bar && s.from.is_some() {
            // Whoever asked for it was the bar, and that is gone.
            tell_failed(p, &s.to, why);
        }
        if s.bar && !running::bar(p) {
            // It ran before, so there is nothing to wait for.
            procs::start(p, &p.bar(), "", None)?;
        }
    }
    delete_folder(p, &p.new_package())?;
    unnote(p, NOTE)?;
    p.again(false);
    Ok(())
}
pub fn pending(p: &Places) -> bool {
    noted::<Swap>(p, NOTE).is_some()
}
pub fn resume(p: &Places) -> Result<Option<String>> {
    let Some(s) = noted::<Swap>(p, NOTE) else { return Ok(None) };
    roll_back(p, &s, &format!("Mantel {} was not installed, because that was interrupted.", s.to))?;
    let said = if s.from.is_some() { "An update was interrupted. The version from before is back." } else { "Installing was interrupted. Nothing of it is left." };
    p.say(said);
    Ok(Some(said.into()))
}

/// The bar says it when it starts, from its own notes. Those hold nothing but versions.
fn tell_failed(p: &Places, version: &str, why: &str) {
    let path = p.data().join("update.json");
    let mut v = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}));
    v["failed"] = version.into();
    if !why.is_empty() {
        v["why"] = why.into();
    }
    let _ = files::write(&path, v.to_string().as_bytes());
}

/// What is left once a version has proved itself. Done again after an interruption, so none of it is ever in the way.
pub fn tidy(p: &Places) {
    if pending(p) {
        return;
    }
    // What was fetched stays: whoever tries again does not have to fetch it again.
    for f in [p.old_package(), p.new_package(), p.home().join(r"download\package")] {
        let _ = delete_folder(p, &f);
    }
    let _ = fs::remove_file(p.setup().with_extension("old.exe"));
    let Ok(list) = Package::read(&p.package()) else { return };
    if !links::written(p, &list.version) {
        let _ = links::write(p, &list.version);
    }
    let _ = replace_setup(p, &p.package());
}
/// Our own copy, from the package. A running program cannot be written over, but it can be called something else.
pub fn replace_setup(p: &Places, from: &Path) -> Result<()> {
    let (new, to) = (from.join(PROGRAM), p.setup());
    let b = fs::read(&new).map_err(|e| files::wrong("This could not be read", &new, e))?;
    if fs::read(&to).is_ok_and(|t| t == b) {
        return Ok(());
    }
    p.step()?;
    let next = to.with_extension("new.exe");
    files::write(&next, &b)?;
    let old = to.with_extension("old.exe");
    let _ = fs::remove_file(&old);
    let had = fs::rename(&to, &old).is_ok();
    fs::rename(&next, &to).map_err(|e| {
        if had {
            let _ = fs::rename(&old, &to);
        }
        files::wrong("This could not be written", &to, e)
    })?;
    let _ = fs::remove_file(&old);
    Ok(())
}

/// Takes the folder away, first out of the way and then for good.
pub fn erase(p: &Places) -> Result<()> {
    if p.package().exists() {
        delete_folder(p, &p.old_package())?;
        p.step()?;
        move_folder(p, &p.package(), &p.old_package())?;
    }
    p.step()?;
    delete_folder(p, &p.old_package())?;
    delete_folder(p, &p.new_package())?;
    links::erase(p)?;
    links::put_mantel(p, &Default::default())?;
    reg::delete_tree(&p.uninstall());
    Ok(())
}
