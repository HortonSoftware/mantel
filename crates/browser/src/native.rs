//! How the extension reaches a module. A browser only talks to a program that is written down for it in the registry, for this one extension,
//! and starts it itself, outside of Core's job. So the program of the module is started a second time, connects to its pipe and passes on
//! what is said. Both ways it is four bytes of length and then JSON, as browsers want it.
//!
//! `MANTEL_BROWSER_HOST` replaces the `mantel` in the names of the hosts, for tests: it has to start with `test.`, so the pipes are others too,
//! and is written down only for Chromium, which the Chrome of a person does not read.
use mantel_protocol::pipe::{connect, PipeName};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, FILETIME};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// Follows from the "key" in the manifest of the extension, wherever its folder lies.
pub const EXTENSION: &str = "gmnoibiigojhjablieiojlmmjkmlkbjh";
pub const VARIABLE: &str = "MANTEL_BROWSER_HOST";
/// Far more than anything we say.
const MOST: usize = 256 * 1024;

pub fn test_host() -> Option<String> {
    std::env::var(VARIABLE).ok().filter(|h| h.starts_with("test."))
}
pub fn origin() -> String {
    format!("chrome-extension://{EXTENSION}/")
}

/// A module, as browsers know it. The extension has the same names.
#[derive(Clone, Copy)]
pub struct Host(pub &'static str);
impl Host {
    /// Small letters, digits and dots only.
    pub fn name(&self) -> String {
        format!("{}.{}", test_host().as_deref().unwrap_or("mantel"), self.0)
    }
    pub fn pipe(&self) -> io::Result<PipeName> {
        PipeName::of_user(&self.name())
    }
}

/// The keys of the browsers that are here. Edge is served too: the same extension can be loaded there.
fn keys(host: &Host) -> Vec<String> {
    let browsers: &[(&str, bool)] = if test_host().is_some() { &[(r"Software\Chromium", false)] } else { &[(r"Software\Google\Chrome", false), (r"Software\Microsoft\Edge", true)] };
    browsers.iter().filter(|(b, only)| !only || exists(b)).map(|(b, _)| format!(r"{b}\NativeMessagingHosts\{}", host.name())).collect()
}
fn exists(key: &str) -> bool {
    let mut k = HKEY::default();
    // SAFETY: the name lives through the call, and what was opened is closed.
    unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, KEY_READ, &mut k) == ERROR_SUCCESS && RegCloseKey(k) == ERROR_SUCCESS }
}

/// A browser that can have the extension.
#[derive(Clone, Debug, PartialEq)]
pub struct Browser {
    pub name: &'static str,
    /// Where its extensions are.
    pub page: &'static str,
    pub program: Option<PathBuf>,
}
const BROWSERS: [(&str, &str, &str); 2] = [("Chrome", "chrome://extensions", "chrome.exe"), ("Edge", "edge://extensions", "msedge.exe")];
/// The one that is wanted, such as "msedge", else the one that Windows opens pages with, else Chrome, else Edge: whichever is here.
pub fn browser(wanted: Option<&str>) -> Browser {
    let https = w!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice");
    let usual = text(HKEY_CURRENT_USER, https, w!("ProgId")).unwrap_or_default();
    let mut all = BROWSERS;
    all.sort_by_key(|b| rank(b.2, wanted, &usual));
    let mut here = all.iter().map(|&(name, page, exe)| Browser { name, page, program: program(exe) });
    here.find(|b| b.program.is_some()).unwrap_or(Browser { name: BROWSERS[0].0, page: BROWSERS[0].1, program: None })
}
/// `usual` is what Windows calls its choice: ChromeHTML, MSEdgeHTM.
fn rank(exe: &str, wanted: Option<&str>, usual: &str) -> u8 {
    let stem = exe.trim_end_matches(".exe");
    match () {
        () if wanted == Some(stem) => 0,
        () if usual.to_lowercase().starts_with(stem) => 1,
        () => 2,
    }
}
fn text(root: HKEY, key: PCWSTR, value: PCWSTR) -> Option<String> {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    // SAFETY: the buffer is as large as said, and the callers keep the names.
    let read = unsafe { RegGetValueW(root, key, value, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
    (read == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1).min(b.len())]))
}
/// Where Windows itself looks for it when somebody types its name.
fn program(exe: &str) -> Option<PathBuf> {
    let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let path = PathBuf::from(text(root, PCWSTR(key.as_ptr()), PCWSTR::null())?.trim_matches('"'));
        path.is_file().then_some(path)
    })
}
/// How long this browser has been running. Without a name: any of them. None: it does not run.
pub fn runs(exe: Option<&str>) -> Option<Duration> {
    let ours = |name: &str| exe.map_or_else(|| BROWSERS.iter().any(|b| b.2 == name), |e| e == name);
    let all = processes()?;
    // One that may not be asked is taken for old. A browser has many processes, and the first one is the browser.
    all.iter().filter(|(_, (_, name))| ours(name)).map(|(id, _)| age(*id).unwrap_or(Duration::MAX)).max()
}
fn age(process: u32) -> Option<Duration> {
    let (mut born, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
    let [a, b, c] = &mut other;
    // SAFETY: the times live through the call, and the handle is closed.
    let now = unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let asked = GetProcessTimes(p, &mut born, a, b, c);
        let _ = CloseHandle(p);
        asked.ok()?;
        GetSystemTimeAsFileTime()
    };
    let of = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some(Duration::from_micros(of(now).saturating_sub(of(born)) / 10))
}
/// The program of a process, in small letters.
pub fn name_of(process: u32) -> Option<String> {
    processes()?.remove(&process).map(|p| p.1)
}
/// What people call it.
pub fn called(exe: &str) -> &'static str {
    BROWSERS.iter().find(|b| b.2 == exe).map_or("the browser", |b| b.0)
}

/// From now on browsers start `program` for our extension.
pub fn register(host: &Host, program: &Path, data: &Path) -> io::Result<()> {
    let file = data.join("browser.json");
    let say = json!({ "name": host.name(), "description": "Mantel", "path": program, "type": "stdio", "allowed_origins": [origin()] });
    std::fs::write(&file, serde_json::to_vec_pretty(&say)?)?;
    let value: Vec<u16> = file.to_string_lossy().encode_utf16().chain([0]).collect();
    for key in keys(host) {
        // SAFETY: names and value live through the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), None, REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2) }.ok().map_err(io::Error::other)?;
    }
    Ok(())
}
/// Only what leads to this folder: another copy of Mantel may have written itself down after us.
pub fn unregister(host: &Host, data: &Path) {
    let ours = data.join("browser.json");
    for key in keys(host) {
        let key = HSTRING::from(key);
        let (mut b, mut n) = ([0u16; 1024], 2048u32);
        // SAFETY: the buffer is as large as said.
        unsafe {
            let read = RegGetValueW(HKEY_CURRENT_USER, &key, None, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n));
            if read == ERROR_SUCCESS && String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]) == ours.to_string_lossy() {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &key);
            }
        }
    }
    let _ = std::fs::remove_file(ours);
}

pub fn read(from: &mut impl Read) -> io::Result<Value> {
    let mut n = [0; 4];
    from.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n) as usize;
    if n > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; n];
    from.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}
pub fn write(to: &mut impl Write, v: &Value) -> io::Result<()> {
    let b = serde_json::to_vec(v)?;
    // In one piece: the reader on the other side is woken once.
    to.write_all(&[&(b.len() as u32).to_le_bytes(), &b[..]].concat())?;
    to.flush()
}

/// Started by the browser. Ends as soon as one of the two is gone; then the other notices.
pub fn relay(host: &Host) -> io::Result<()> {
    let mut ends = connect(&host.pipe()?, Duration::from_secs(2))?.ends()?;
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut ends.write);
        std::process::exit(0);
    });
    let (mut out, mut b) = (io::stdout().lock(), [0; 4096]);
    loop {
        match ends.read.read(&mut b)? {
            0 => return Ok(()),
            n => out.write_all(&b[..n]).and_then(|()| out.flush())?,
        }
    }
}

/// Every process with its parent and its name in small letters.
fn processes() -> Option<HashMap<u32, (u32, String)>> {
    let mut all = HashMap::new();
    // SAFETY: the size is set, and the snapshot is closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut p);
        while more.is_ok() {
            let end = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            all.insert(p.th32ProcessID, (p.th32ParentProcessID, String::from_utf16_lossy(&p.szExeFile[..end]).to_lowercase()));
            more = Process32NextW(snap, &mut p);
        }
        let _ = CloseHandle(snap);
    }
    Some(all)
}
/// The browser that has started this process. There can be a command shell in between.
pub fn browser_of(process: u32) -> Option<u32> {
    let all = processes()?;
    let mut at = all.get(&process)?.0;
    for _ in 0..4 {
        let (parent, name) = all.get(&at)?;
        if name != "cmd.exe" {
            return Some(at);
        }
        at = *parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_known_by_its_name_and_its_age() {
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(name_of(std::process::id()), Some(me.clone()));
        std::thread::sleep(Duration::from_millis(30));
        let old = runs(Some(&me)).unwrap();
        assert!(old >= Duration::from_millis(30) && old < Duration::from_secs(3600), "{old:?}");
        assert_eq!(runs(Some("nobody has this.exe")), None);
        assert_eq!((called("msedge.exe"), called("chrome.exe")), ("Edge", "Chrome"));
    }
    #[test]
    fn the_browser_that_plays_goes_before_the_usual_one() {
        let first = |wanted, usual: &str| {
            let mut all = BROWSERS;
            all.sort_by_key(|b| rank(b.2, wanted, usual));
            all[0].0
        };
        assert_eq!((first(Some("msedge"), "ChromeHTML"), first(Some("chrome"), "MSEdgeHTM")), ("Edge", "Chrome"));
        assert_eq!((first(None, "MSEdgeHTM"), first(None, "FirefoxURL-1"), first(None, "")), ("Edge", "Chrome", "Chrome"));
    }
    #[test]
    fn what_is_said_arrives_in_whole_pieces() {
        let mut b = vec![];
        for v in [json!({ "can": true }), json!({ "drag": "se" })] {
            write(&mut b, &v).unwrap();
        }
        let mut r = &b[..];
        assert_eq!((read(&mut r).unwrap(), read(&mut r).unwrap()), (json!({ "can": true }), json!({ "drag": "se" })));
        assert_eq!(read(&mut r).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(read(&mut &[255u8, 255, 255, 0, 1][..]).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
    #[test]
    fn the_extension_is_ours_and_asks_for_little() {
        let m: Value = serde_json::from_str(include_str!("../extension/manifest.json")).unwrap();
        // The id is the start of the hash of the key, with a to p for the digits. Without a crate for that, Windows is asked.
        let key = base64(m["key"].as_str().unwrap());
        let mut hash = [0; 32];
        unsafe {
            use windows::Win32::Security::Cryptography::*;
            assert!(BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &key, &mut hash).is_ok());
        }
        let id: String = hash[..16].iter().flat_map(|b| [b >> 4, b & 15]).map(|d| (b'a' + d) as char).collect();
        assert_eq!(id, EXTENSION);
        assert_eq!(m["permissions"], json!(["alarms", "nativeMessaging", "scripting", "storage", "tabGroups"]));
        assert!(m["host_permissions"].as_array().unwrap().iter().all(|h| h.as_str().unwrap().contains("youtube")), "all others only once the person agrees");
        assert_eq!(m["optional_permissions"], json!(["downloads"]), "a big one, so it is asked for on a press");
        assert_eq!(Host("downloads").name(), "mantel.downloads");
        assert!(include_str!("../extension/back.js").contains("const HOST = 'mantel.miniplayer';"));
        assert!(include_str!("../extension/downloads.js").contains("const HOST = 'mantel.downloads';"));
    }
    fn base64(s: &str) -> Vec<u8> {
        let digit = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|d| *d == c).map(|p| p as u32);
        let d: Vec<u32> = s.bytes().filter_map(digit).collect();
        d.chunks(4).flat_map(|c| (0..c.len() - 1).map(|i| ((c[i] << (2 + 2 * i)) | (c[i + 1] >> (4 - 2 * i))) as u8)).collect()
    }
}
