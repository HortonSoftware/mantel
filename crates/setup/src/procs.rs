//! Programs that run, always found by the file they were started from and never by their name alone: another program may have the same.
use crate::places::{Places, ROOT};
use crate::Result;
use std::ffi::c_void;
use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;

pub struct Proc {
    pub id: u32,
    pub file: PathBuf,
    /// Keeps the number from being given to another program.
    handle: OwnedHandle,
}

fn low(p: &Path) -> String {
    let long = std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    let s = long.to_string_lossy().to_lowercase();
    s.strip_prefix(r"\\?\").map_or(s.clone(), Into::into)
}
/// All that were started from this folder or from anything below it.
pub fn under(folder: &Path) -> Vec<Proc> {
    let f = low(folder) + "\\";
    all(|p| p.starts_with(&f))
}
pub fn of(file: &Path) -> Vec<Proc> {
    let f = low(file);
    all(|p| p == f)
}
fn all(want: impl Fn(&str) -> bool) -> Vec<Proc> {
    let mut out = vec![];
    // SAFETY: each handle is ours, and closed once by its owner.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let snap = OwnedHandle::from_raw_handle(snap.0);
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(HANDLE(snap.as_raw_handle()), &mut e).is_ok();
        while more {
            let (id, see) = (e.th32ProcessID, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE);
            // One that belongs to an administrator can be seen but not ended.
            if let Ok(h) = OpenProcess(see | PROCESS_TERMINATE, false, id).or_else(|_| OpenProcess(see, false, id)) {
                let handle = OwnedHandle::from_raw_handle(h.0);
                let mut b = [0u16; 1024];
                let mut n = b.len() as u32;
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
                    let file = String::from_utf16_lossy(&b[..n as usize]);
                    // One that has ended stays in the list for as long as anybody holds on to it.
                    if want(&file.to_lowercase()) && WaitForSingleObject(h, 0) != WAIT_OBJECT_0 {
                        out.push(Proc { id, file: file.into(), handle });
                    }
                }
            }
            more = Process32NextW(HANDLE(snap.as_raw_handle()), &mut e).is_ok();
        }
    }
    out
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(process: *mut c_void, class: u32, to: *mut c_void, size: u32, used: *mut u32) -> i32;
}
const COMMAND_LINE: u32 = 60;

impl Proc {
    /// With what words it was started, without the program itself.
    pub fn words(&self) -> String {
        let mut b = vec![0u64; 8192];
        let mut used = 0;
        // SAFETY: Windows writes a length, and a pointer to that many bytes within the same buffer.
        let line = unsafe {
            if NtQueryInformationProcess(self.handle.as_raw_handle(), COMMAND_LINE, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut used) < 0 {
                return String::new();
            }
            let n = *b.as_ptr().cast::<u16>() as usize / 2;
            let at = b[1] as *const u16;
            if at.is_null() {
                return String::new();
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(at, n))
        };
        split(&line).1
    }
    pub fn gone(&self, time: Duration) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), time.as_millis() as u32) == WAIT_OBJECT_0 }
    }
    pub fn end(&self) {
        // SAFETY: as above.
        let _ = unsafe { TerminateProcess(HANDLE(self.handle.as_raw_handle()), 1) };
    }
}
/// Whether all of them are gone in time.
pub fn gone(all: &[Proc], time: Duration) -> bool {
    let until = Instant::now() + time;
    all.iter().all(|p| p.gone(until.saturating_duration_since(Instant::now())))
}

/// A command as it stands in the registry: the program, and the rest.
pub fn split(line: &str) -> (PathBuf, String) {
    let line = line.trim();
    if let Some((exe, rest)) = line.strip_prefix('"').and_then(|l| l.split_once('"')) {
        return (exe.into(), rest.trim().into());
    }
    let end = line.to_ascii_lowercase().find(".exe").map(|i| i + 4).or_else(|| line.find(' ')).unwrap_or(line.len());
    (line[..end].into(), line[end..].trim().into())
}

fn command(p: &Places, file: &Path, words: &str) -> Command {
    let mut c = Command::new(file);
    c.raw_arg(words).stdin(Stdio::null());
    if let Some(d) = file.parent().filter(|d| d.is_dir()) {
        c.current_dir(d);
    }
    // An installed copy never lives in the surroundings of a trial.
    for v in ["MANTEL_HOME", "MANTEL_PIPE", "MANTEL_TRIAL", "MANTEL_TEST", "MANTEL_SCREEN"] {
        c.env_remove(v);
    }
    if let Some(root) = &p.root {
        c.env(ROOT, root).env("MANTEL_HOME", p.data());
    }
    c
}
/// Starts a program that stays, also when whoever started us goes.
pub fn start(p: &Places, file: &Path, words: &str, var: Option<(&str, &str)>) -> Result<Child> {
    let go = |flags: PROCESS_CREATION_FLAGS| {
        let mut c = command(p, file, words);
        c.envs(var).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags.0).spawn()
    };
    go(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| go(CREATE_NO_WINDOW)).map_err(|e| format!("{} could not be started: {e}", name(file)))
}
pub fn name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub struct Said {
    pub code: i32,
    pub out: String,
    pub err: String,
}
/// Runs a program to its end, which is not later than that.
pub fn ask(p: &Places, file: &Path, words: &str, time: Duration, vars: &[(&str, &str)]) -> Result<Said> {
    let mut c = command(p, file, words);
    c.envs(vars.iter().copied()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
    let mut child = c.spawn().map_err(|e| format!("{} could not be started: {e}", name(file)))?;
    let listen = |r: Option<Box<dyn Read + Send>>| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = r.map(|r| r.take(1 << 20).read_to_end(&mut b));
            let _ = tx.send(String::from_utf8_lossy(&b).trim().to_string());
        });
        rx
    };
    let (out, err) = (listen(child.stdout.take().map(|r| Box::new(r) as _)), listen(child.stderr.take().map(|r| Box::new(r) as _)));
    // SAFETY: the handle belongs to the child, which is still there.
    let ended = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), time.as_millis() as u32) } == WAIT_OBJECT_0;
    if !ended {
        let _ = child.kill();
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    if !ended {
        return Err(format!("{} does not answer.", name(file)));
    }
    let words = |rx: std::sync::mpsc::Receiver<String>| rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok(Said { code, out: words(out), err: words(err) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_taken_apart() {
        let s = |l: &str| {
            let (a, b) = split(l);
            (a.to_string_lossy().into_owned(), b)
        };
        assert_eq!(s(r#""C:\My Apps\toru.exe" --startup"#), (r"C:\My Apps\toru.exe".into(), "--startup".into()));
        assert_eq!(s(r"C:\My Apps\smooth.exe"), (r"C:\My Apps\smooth.exe".into(), String::new()));
        assert_eq!(s(r#"C:\a.EXE --like "it was""#), (r"C:\a.EXE".into(), r#"--like "it was""#.into()));
    }
    #[test]
    fn a_running_program_is_found_by_its_file() {
        let me = std::env::current_exe().unwrap();
        let all = of(&me);
        assert!(all.iter().any(|p| p.id == std::process::id()));
        assert!(under(me.parent().unwrap()).iter().any(|p| p.id == std::process::id()));
        assert!(of(&me.with_extension("other")).is_empty());
    }
}
