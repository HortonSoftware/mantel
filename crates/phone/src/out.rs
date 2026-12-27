//! An address from a notification goes to the browser of the person, because they pressed the button that names it.

use mantel_protocol::item::host;
use std::os::windows::process::CommandExt;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW};

/// False: it is none that may be opened, or Windows did not do it. Outside of our job, or the browser would close with the module.
pub fn open(link: &str) -> bool {
    // Looked at again: it has been to the bar and back.
    if host(link).is_none() {
        return false;
    }
    let Some(folder) = std::env::var_os("SystemRoot") else { return false };
    let program = std::path::Path::new(&folder).join("System32").join("rundll32.exe");
    std::process::Command::new(program).arg("url.dll,FileProtocolHandler").arg(link).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0 | CREATE_NO_WINDOW.0).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn nothing_but_a_website_is_opened() {
        for bad in ["C:\\Windows\\notepad.exe", "file:///C:/a", "ms-settings:", "https://a.example/ /x", "https://a@b.example/", "https://", ""] {
            assert!(!super::open(bad), "{bad}");
        }
    }
}
