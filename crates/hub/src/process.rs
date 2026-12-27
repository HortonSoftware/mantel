//! Starting a module so that it cannot outlive whoever started it.

use mantel_protocol::Launch;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// Windows ends everything in it when its last handle is closed, and closes that when we die, however we do.
pub struct Job(OwnedHandle);

impl Job {
    fn new() -> io::Result<Job> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // A program that a module opens for the person, such as a browser, may leave the job if it is started so. The
        // module's own helpers stay in it.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        // SAFETY: the handle is new and ours; the structure is the one that belongs to the class, and lives through the call.
        unsafe {
            let job = Job(OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0));
            SetInformationJobObject(job.raw(), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
            Ok(job)
        }
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.0.as_raw_handle())
    }

    /// Ends all of it now.
    pub fn end(&self) {
        // SAFETY: the handle is open.
        let _ = unsafe { TerminateJobObject(self.raw(), 1) };
    }
}

/// Where to be when it does not matter: the folder of the person. Windows neither moves nor deletes a folder in which a program is, and a
/// program that is opened for the person starts out in the folder of whoever opened it.
pub fn neutral() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_default();
    Some(var("USERPROFILE")).filter(|d| d.is_dir()).unwrap_or_else(|| var("SystemRoot").join("System32"))
}

/// Starts the program in this folder and writes the launch line, or nothing at all, as if a person had started it. No window,
/// no console, and nothing of ours but the line.
pub fn start(program: &Path, folder: &Path, launch: Option<&Launch>) -> io::Result<(Child, Job)> {
    // Handed down to the child: if it crashes, Windows shows no message on the desktop.
    // SAFETY: only flags.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let job = Job::new()?;
    let mut child = Command::new(program).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
    // It waits for the line, so it has done nothing yet. If we die right here, it finds an empty input and ends.
    // SAFETY: both handles are open.
    let joined = unsafe { AssignProcessToJobObject(job.raw(), HANDLE(child.as_raw_handle())) };
    if let Err(e) = joined {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e.into());
    }
    if let (Some(input), Some(launch)) = (child.stdin.take(), launch) {
        // If it is gone already, whoever waits for it will see that.
        let _ = launch.write(input);
    }
    Ok((child, job))
}
