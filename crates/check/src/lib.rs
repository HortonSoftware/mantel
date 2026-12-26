//! Checks a module as Core would meet it: the manifest, then the running program against a scripted Core, then
//! recorded conversations with a Core that is newer, broken or gone. Every start is a process of its own, in a job,
//! so nothing is left over.

mod recorded;
mod scripted;
mod session;

use mantel_hub::process;
use mantel_protocol::manifest::FILE;
use mantel_protocol::{Manifest, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Options {
    /// Another program than the one the manifest names, such as one that was just built.
    pub program: Option<PathBuf>,
    /// Commands that may really be done, with their input. They are called as if the person had agreed.
    pub calls: Vec<(String, Value)>,
    /// So long may an answer take. Progress starts it anew.
    pub limit: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { program: None, calls: Vec::new(), limit: Duration::from_secs(5) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// One word that stays the same, such as "flood".
    pub name: &'static str,
    /// A warning does not fail the module.
    pub error: bool,
    pub text: String,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}: {}", if self.error { "error" } else { "warning" }, self.name, self.text)
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub faults: Vec<Fault>,
    /// What was left out, and why.
    pub skipped: Vec<String>,
}

impl Report {
    pub fn passed(&self) -> bool {
        !self.faults.iter().any(|f| f.error)
    }

    pub(crate) fn error(&mut self, name: &'static str, text: impl Into<String>) {
        self.add(Fault { name, error: true, text: text.into() });
    }
    pub(crate) fn warning(&mut self, name: &'static str, text: impl Into<String>) {
        self.add(Fault { name, error: false, text: text.into() });
    }
    /// The same mistake shows up in several conversations. Once is enough.
    fn add(&mut self, fault: Fault) {
        if !self.faults.contains(&fault) {
            self.faults.push(fault);
        }
    }
}

/// What every session needs.
pub(crate) struct Module<'a> {
    pub manifest: Manifest,
    pub folder: PathBuf,
    pub program: PathBuf,
    /// A scratch folder for its data.
    pub data: &'a Path,
    pub options: &'a Options,
}

pub fn check(folder: &Path, options: &Options) -> Report {
    let mut report = Report::default();
    let Some((manifest, folder)) = manifest(folder, options, &mut report) else { return report };
    let program = options.program.clone().unwrap_or_else(|| folder.join(&manifest.program));
    let program = match std::path::absolute(&program) {
        Ok(p) if p.is_file() => p,
        _ => {
            report.error("manifest", format!("the program {} is missing", program.display()));
            return report;
        }
    };
    let data = match Scratch::new() {
        Ok(d) => d,
        Err(e) => {
            report.error("check", format!("no scratch folder can be made: {e}"));
            return report;
        }
    };
    let module = Module { manifest, folder, program, data: &data.0, options };
    scripted::check(&module, &mut report);
    if report.passed() {
        scripted::check_alone(&module, &mut report);
        recorded::check(&module, &mut report);
        by_hand(&module, &mut report);
    } else {
        // Most of them would only find the same again, each after its own wait.
        report.skipped.push("the recorded conversations, and a start by hand, until the errors above are gone".into());
    }
    report
}

fn manifest(folder: &Path, options: &Options, report: &mut Report) -> Option<(Manifest, PathBuf)> {
    let found = std::path::absolute(folder).and_then(|f| std::fs::read_to_string(f.join(FILE)).map(|t| (f, t)));
    let (folder, text) = match found {
        Ok(f) => f,
        Err(e) => {
            report.error("manifest", format!("{FILE} cannot be read: {e}"));
            return None;
        }
    };
    let (manifest, findings) = match Manifest::read(&text) {
        Ok((m, f)) => (Some(m), f),
        Err(f) => (None, f),
    };
    for f in findings {
        let text = if f.at.is_empty() { f.text } else { format!("{}: {}", f.at, f.text) };
        report.add(Fault { name: "manifest", error: f.error, text });
    }
    let manifest = manifest?;
    if options.program.is_none() && folder.file_name().is_none_or(|n| n != manifest.id.as_str()) {
        report.error("manifest", format!("Core wants the folder to be called {}", manifest.id));
    }
    for (command, input) in &options.calls {
        match manifest.command(command).map(|c| c.check_input(input)) {
            None => report.error("check", format!("there is no command {command} to call")),
            Some(Err(why)) => report.error("check", format!("the input for {command} does not fit: {why}")),
            Some(Ok(())) => {}
        }
    }
    report.passed().then_some((manifest, folder))
}

/// Without Core there is nothing on standard input. Then it should say so and end, not wait or run on.
fn by_hand(module: &Module, report: &mut Report) {
    match process::start(&module.program, &module.folder, None) {
        Ok((child, _job)) => match session::exit_within(&child, module.options.limit) {
            None => report.error("by_hand", "started without Core, it does not end"),
            Some(0) => report.warning("by_hand", "started without Core, it ends as if all were well"),
            Some(_) => {}
        },
        Err(e) => report.error("by_hand", format!("it cannot be started: {e}")),
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Scratch> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("mantel-check-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        Ok(Scratch(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
