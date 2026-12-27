//! The command line. Without a word the program is Core; with one it asks the Core that runs.

use crate::keyboard::{HotKeys, Keyboard, NoKeyboard};
use crate::{Core, Home, StartError, Times};
use mantel_protocol::names::{self, ModuleState, Modules};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::io::{ErrorKind, Read, Write};
use std::process::ExitCode;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);

const HELP: &str = "\
mantel-core                       be Core, until quit
mantel-core status                what runs
mantel-core list                  modules and their commands
mantel-core call <module>/<command> [json | -] [--confirmed]
                                  - reads the input from standard input
mantel-core start|stop <module>
mantel-core quit

Exit code: 0 done, 1 not done, 2 wrong use, 3 Core does not run.";

enum Trouble {
    Usage(String),
    NotRunning,
    Other(String),
}

fn other(e: impl std::fmt::Display) -> Trouble {
    Trouble::Other(e.to_string())
}

/// Whoever reads us may stop early, and `println!` would panic then.
fn say(text: impl std::fmt::Display) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let trouble = match run(&words) {
        Ok(true) => return ExitCode::SUCCESS,
        Ok(false) => return ExitCode::from(1),
        Err(t) => t,
    };
    let (text, code) = match trouble {
        Trouble::Usage(t) => (format!("{t}\n\n{HELP}"), 2),
        Trouble::NotRunning => ("Core does not run.".into(), 3),
        Trouble::Other(t) => (t, 1),
    };
    let _ = writeln!(std::io::stderr(), "{text}");
    ExitCode::from(code)
}

fn run(words: &[&str]) -> Result<bool, Trouble> {
    match words {
        [] => {
            // The same word as for the bar: an automatic check leaves the keys of the person alone.
            let keyboard: Box<dyn Keyboard> = if std::env::var_os("MANTEL_TEST").is_some() { Box::new(NoKeyboard) } else { Box::new(HotKeys::default()) };
            let core = Core::with(Home::current().map_err(other)?, &PipeName::current().map_err(other)?, Times::default(), keyboard).map_err(|e| match e {
                StartError::Running => other("Core runs already."),
                StartError::Io(e) => other(format!("Core cannot start: {e}")),
            })?;
            core.wait();
            Ok(true)
        }
        ["help" | "--help" | "-h" | "/?"] => {
            say(HELP);
            Ok(true)
        }
        ["status"] => {
            let (conn, modules) = ask_modules()?;
            say(format!("Core {}, protocol {}", conn.peer().version, conn.peer().protocol));
            table(&modules);
            Ok(modules.values().all(|m| !matches!(m.state, ModuleState::Failed | ModuleState::Held)))
        }
        ["list"] => list(),
        ["call", what, rest @ ..] => {
            let (to, command) = names::split_topic(what).ok_or_else(|| Trouble::Usage("A command is written <module>/<command>.".into()))?;
            let mut call = Call::new(to, command, Value::Null);
            let mut input = None;
            for word in rest {
                match *word {
                    "--confirmed" => call.confirmed = true,
                    text if input.is_none() => input = Some(text.to_owned()),
                    _ => return Err(Trouble::Usage("There is more than one input.".into())),
                }
            }
            if input.as_deref() == Some("-") {
                let mut text = String::new();
                std::io::stdin().take(line::MAX_LINE as u64).read_to_string(&mut text).map_err(other)?;
                input = Some(text);
            }
            if let Some(text) = input {
                call.input = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| Trouble::Usage(format!("The input is not JSON: {e}")))?;
            }
            finish(open(Arc::new(()))?.call(call), true)
        }
        ["start", id] => finish(core_call(names::MODULE_ON, json!({ "module": id }))?, false),
        ["stop", id] => finish(core_call(names::MODULE_OFF, json!({ "module": id }))?, false),
        ["quit"] => finish(core_call(names::QUIT, Value::Null)?, false),
        _ => Err(Trouble::Usage("That is not a command.".into())),
    }
}

fn open(handler: Arc<dyn Handler>) -> Result<Connection, Trouble> {
    let stream = connect(&PipeName::current().map_err(other)?, SHORT).map_err(|e| if e.kind() == ErrorKind::NotFound { Trouble::NotRunning } else { other(e) })?;
    let hello = Hello::new("Command line", env!("CARGO_PKG_VERSION"), Role::Tool);
    Connection::open(stream.ends().map_err(other)?, &hello, handler, SHORT).map_err(other)
}

fn core_call(command: &str, input: Value) -> Result<Pending, Trouble> {
    Ok(open(Arc::new(()))?.call(Call::new(names::CORE, command, input)))
}

/// The answer goes to standard output, everything else beside it, so that another program can read the answer.
fn finish(pending: Pending, value: bool) -> Result<bool, Trouble> {
    while let Some(update) = pending.next() {
        let text = match update {
            Update::Progress(p) => {
                let share = p.share.map(|s| format!("{:.0} %", s * 100.0));
                let _ = writeln!(std::io::stderr(), "{}", [share, p.text].into_iter().flatten().collect::<Vec<_>>().join("  "));
                continue;
            }
            Update::Done(Outcome::Ok { value: v }) => {
                if value {
                    say(serde_json::to_string_pretty(&v).map_err(other)?);
                }
                return Ok(true);
            }
            Update::Done(Outcome::Denied { message }) => format!("Denied: {message}"),
            Update::Done(Outcome::Failed { code, message }) => format!("Failed ({code}): {message}"),
            Update::Done(Outcome::Cancelled) => "Cancelled.".into(),
            Update::Done(Outcome::Unavailable { message }) => format!("Not available: {message}"),
            Update::Done(Outcome::Uncertain { message }) => format!("Uncertain, look before you repeat it: {message}"),
        };
        return Err(other(text));
    }
    Ok(false)
}

/// Waits for the first state of a topic.
struct First(Mutex<Sender<Arc<Value>>>);
impl Handler for First {
    fn changed(&self, _: &Connection, _: &str, _: u64, data: &Arc<Value>) {
        let _ = crate::lock(&self.0).send(data.clone());
    }
}

fn ask_modules() -> Result<(Connection, Modules), Trouble> {
    let (tell, told) = channel();
    let conn = open(Arc::new(First(Mutex::new(tell))))?;
    conn.subscribe(names::MODULES);
    let data = told.recv_timeout(SHORT).map_err(|_| other("Core does not answer."))?;
    let modules = serde_json::from_value((*data).clone()).map_err(other)?;
    Ok((conn, modules))
}

fn word(state: ModuleState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(Into::into)).unwrap_or_default()
}

fn table(modules: &Modules) {
    let width = modules.keys().map(String::len).max().unwrap_or(0);
    for (id, m) in modules {
        say(format!("{id:width$}  {:8}  {:7}  {}", word(m.state), m.version, m.why.as_deref().unwrap_or("")).trim_end());
    }
}

fn list() -> Result<bool, Trouble> {
    let (conn, modules) = ask_modules()?;
    for (id, m) in &modules {
        say(format!("{id}  {} {}, {}", m.name, m.version, word(m.state)));
        let answer = conn.call(Call::new(names::CORE, names::MODULE_MANIFEST, json!({ "module": id }))).wait_for(SHORT);
        let Some(Outcome::Ok { value }) = answer else { continue };
        let manifest: Manifest = serde_json::from_value(value).map_err(other)?;
        for c in &manifest.commands {
            say(format!("  {id}/{}  {}{}", c.name, c.about, if c.destructive { "  (needs --confirmed)" } else { "" }));
        }
    }
    Ok(true)
}
