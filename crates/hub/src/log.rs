//! What happened, not what was said: names of modules and commands, states and numbers. Inputs, answers,
//! settings, texts of modules and names nobody declared never come here.

use crate::lock;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// Then the file becomes the old one, and the one that was old goes.
const MAX: u64 = 256 * 1024;

pub struct Log {
    folder: PathBuf,
    max: u64,
    file: Mutex<Option<(File, u64)>>,
}

impl Log {
    pub fn open(folder: PathBuf) -> io::Result<Log> {
        Self::with_max(folder, MAX)
    }

    fn with_max(folder: PathBuf, max: u64) -> io::Result<Log> {
        fs::create_dir_all(&folder)?;
        let log = Log { folder, max, file: Mutex::new(None) };
        *lock(&log.file) = log.file().ok();
        Ok(log)
    }

    fn file(&self) -> io::Result<(File, u64)> {
        let file = OpenOptions::new().create(true).append(true).open(self.folder.join("core.log"))?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    /// A log that cannot be written is no reason to stop anything.
    pub fn line(&self, text: &str) {
        // SAFETY: no arguments, returns a value.
        let t = unsafe { GetLocalTime() };
        let line = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {}\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, text.replace(['\r', '\n'], " "));
        let mut file = lock(&self.file);
        if file.as_ref().is_none_or(|(_, size)| size + line.len() as u64 > self.max) {
            // Closed first, or it could not be renamed.
            if file.take().is_some() {
                let _ = fs::rename(self.folder.join("core.log"), self.folder.join("core.old.log"));
            }
            *file = self.file().ok();
        }
        if let Some((f, size)) = file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                *size += line.len() as u64;
            }
        }
    }
}

/// Codes come from other programs, which could put anything in there.
pub(crate) fn code(code: &str) -> &str {
    let plain = (1..=40).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if plain {
        code
    } else {
        "another code"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_keeps_two_small_files() {
        let folder = std::env::temp_dir().join(format!("mantel-log-{}", std::process::id()));
        let log = Log::with_max(folder.clone(), 1000).unwrap();
        for i in 0..200 {
            log.line(&format!("line {i}\nstill the same"));
        }
        drop(log);
        let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
        let (new, old) = (read("core.log"), read("core.old.log"));
        fs::remove_dir_all(&folder).unwrap();
        assert!(new.len() <= 1000 && old.len() <= 1000);
        assert!(new.ends_with("line 199 still the same\n"));
        let last = old.lines().last().unwrap().split("line ").nth(1).unwrap().split(' ').next().unwrap().parse::<u32>().unwrap();
        assert!(new.lines().next().unwrap().contains(&format!("line {} ", last + 1)), "nothing is lost in between");
    }

    #[test]
    fn log_takes_no_words_for_a_code() {
        assert_eq!(code("disk_full"), "disk_full");
        assert_eq!(code("My password is x"), "another code");
    }
}
