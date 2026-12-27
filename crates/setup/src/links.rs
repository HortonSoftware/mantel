//! What Windows shows of an installed Mantel: two lines in the Start menu, one in the list of installed apps, and starting with Windows.
use crate::files::{delete, wrong};
use crate::places::Places;
use crate::{reg, takeover, Result};
use std::path::Path;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

const NAME: &str = "Mantel";
const LINKS: [&str; 2] = ["Mantel.lnk", "Mantel Setup.lnk"];

fn link(at: &Path, to: &Path) -> Result<()> {
    if let Some(d) = at.parent() {
        std::fs::create_dir_all(d).map_err(|e| wrong("This folder could not be made", d, e))?;
    }
    // SAFETY: COM is there for this thread, and all texts live through the calls.
    let go = || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(to))?;
        // Never the folder of the program, see `places::neutral`.
        l.SetWorkingDirectory(&HSTRING::from("%USERPROFILE%"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    };
    go().map_err(|e: windows::core::Error| format!("The Start menu could not be changed: {}", e.message()))
}

pub fn write(p: &Places, version: &str) -> Result<()> {
    p.step()?;
    link(&p.start_menu().join(LINKS[0]), &p.bar())?;
    link(&p.start_menu().join(LINKS[1]), &p.setup())?;
    p.step()?;
    let (key, setup) = (p.uninstall(), p.setup().display().to_string());
    for (k, v) in [
        ("DisplayName", NAME),
        ("DisplayVersion", version),
        ("Publisher", "Mantel"),
        ("DisplayIcon", &p.bar().display().to_string()),
        ("InstallLocation", &p.package().display().to_string()),
        ("UninstallString", &format!("\"{setup}\" remove")),
        ("QuietUninstallString", &format!("\"{setup}\" remove --yes")),
    ] {
        reg::set_text(&key, k, v)?;
    }
    let size = crate::package::Package::read(&p.package()).map_or(0, |l| l.files.iter().map(|f| f.size).sum::<u64>() / 1024);
    for (k, v) in [("EstimatedSize", size as u32), ("NoModify", 1), ("NoRepair", 1)] {
        reg::set_number(&key, k, v)?;
    }
    Ok(())
}
/// Whether they are there, and for this version.
pub fn written(p: &Places, version: &str) -> bool {
    reg::text(&p.uninstall(), "DisplayVersion").is_some_and(|v| v == version) && LINKS.iter().all(|l| p.start_menu().join(l).is_file())
}
pub fn erase(p: &Places) -> Result<()> {
    for l in LINKS {
        delete(&p.start_menu().join(l))?;
    }
    reg::delete_tree(&p.uninstall());
    Ok(())
}

/// How a program starts with Windows: its command, and the switch of Task Manager.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Auto {
    pub run: Option<String>,
    pub switch: Option<Vec<u8>>,
}
impl Auto {
    pub fn read(p: &Places, name: &str) -> Auto {
        Auto { run: reg::text(&p.run(), name), switch: reg::bytes(&p.approved(), name) }
    }
    pub fn on(&self) -> bool {
        self.run.is_some() && self.switch.as_ref().is_none_or(|b| b.first().is_none_or(|b| b & 1 == 0))
    }
    pub fn write(&self, p: &Places, name: &str) -> Result<()> {
        match &self.run {
            Some(v) => reg::set_text(&p.run(), name, v)?,
            None => reg::delete(&p.run(), name),
        }
        self.write_switch(p, name)
    }
    pub fn write_switch(&self, p: &Places, name: &str) -> Result<()> {
        match &self.switch {
            Some(v) => reg::set_bytes(&p.approved(), name, v),
            None => {
                reg::delete(&p.approved(), name);
                Ok(())
            }
        }
    }
}
/// Mantel starts with Windows from now on.
pub fn start_with_windows(p: &Places) -> Result<()> {
    p.step()?;
    Auto { run: Some(format!("\"{}\"", p.bar().display())), switch: None }.write(p, NAME)
}
pub fn mantel(p: &Places) -> Auto {
    Auto::read(p, NAME)
}
pub fn put_mantel(p: &Places, a: &Auto) -> Result<()> {
    a.write(p, NAME)
}
/// The way Task Manager does it: the command stays, and can be switched on again there.
pub fn switch_off(p: &Places, app: takeover::App) -> Result<()> {
    if !Auto::read(p, app.name()).on() {
        return Ok(());
    }
    // SAFETY: only returns the time.
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let mut b = vec![3, 0, 0, 0];
    b.extend(t.dwLowDateTime.to_le_bytes());
    b.extend(t.dwHighDateTime.to_le_bytes());
    reg::set_bytes(&p.approved(), app.name(), &b)
}
