//! Files and folders, so that a power cut leaves the old or the new and nothing between.
use crate::places::Places;
use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub fn wrong(what: &str, path: &Path, e: std::io::Error) -> String {
    format!("{what}: {} ({e})", path.display())
}

pub fn write(path: &Path, b: &[u8]) -> Result<()> {
    let go = || {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(b)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    };
    go().map_err(|e| wrong("This could not be written", path, e))
}
/// A note of this program to itself.
pub fn note<T: Serialize>(p: &Places, name: &str, v: &T) -> Result<()> {
    p.step()?;
    write(&p.home().join(name), &serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?)
}
pub fn noted<T: DeserializeOwned>(p: &Places, name: &str) -> Option<T> {
    serde_json::from_slice(&fs::read(p.home().join(name)).ok()?).ok()
}
pub fn unnote(p: &Places, name: &str) -> Result<()> {
    delete(&p.home().join(name))
}
pub fn delete(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(wrong("This could not be deleted", path, e)),
        _ => Ok(()),
    }
}

/// Windows refuses while anything in the folder is open. What looks for viruses lets go after a moment.
pub fn move_folder(p: &Places, from: &Path, to: &Path) -> Result<()> {
    patiently(p, || fs::rename(from, to)).map_err(|e| wrong("Something is still using this folder", from, e))
}
pub fn delete_folder(p: &Places, path: &Path) -> Result<()> {
    patiently(p, || match fs::remove_dir_all(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        r => r,
    })
    .map_err(|e| wrong("This folder could not be deleted", path, e))
}
fn patiently(p: &Places, f: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    let until = Instant::now() + p.time(10_000, 700);
    loop {
        match f() {
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            r => return r,
        }
    }
}

/// So that a removal can delete it. Nobody else can open it for writing meanwhile.
const FILE_SHARE_DELETE: u32 = 4;

/// Only one of us at a time, for as long as the file is held.
pub fn claim(p: &Places) -> Result<fs::File> {
    let path = p.home().join("lock");
    fs::create_dir_all(p.home()).map_err(|e| wrong("This folder could not be made", &p.home(), e))?;
    let until = Instant::now() + p.time(3000, 3000);
    loop {
        match fs::OpenOptions::new().create(true).truncate(false).write(true).share_mode(FILE_SHARE_DELETE).open(&path) {
            Ok(f) => return Ok(f),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return Err("Mantel Setup is busy already.".into()),
        }
    }
}

/// What was done and when, for whoever has to find out why it went wrong. Holds no settings of anybody.
pub fn log(p: &Places, what: &str) {
    let path = p.home().join("setup.log");
    if !p.home().is_dir() {
        return;
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    // SAFETY: no pointers.
    let t = unsafe { GetLocalTime() };
    let (h, half) = (if t.wHour % 12 == 0 { 12 } else { t.wHour % 12 }, if t.wHour < 12 { "AM" } else { "PM" });
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}-{:02}-{:02} {h}:{:02}:{:02} {half}  {what}", t.wYear, t.wMonth, t.wDay, t.wMinute, t.wSecond);
    }
}
