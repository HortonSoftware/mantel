use mantel_check::{check, Options};
use mantel_protocol::Value;
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str = "\
mantel-check <folder of the module> [--program <exe>] [--call <command>[=<json>]]... [--limit <seconds>]

Runs the module and names what is wrong with it. Only a search is called unasked: name the
commands that may really be done with --call.

Exit code: 0 nothing wrong, 1 something wrong, 2 wrong use.";

fn options() -> Result<(String, Options), String> {
    let (mut folder, mut options) = (None, Options::default());
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut next = || words.next().ok_or(format!("{word} needs something after it"));
        match word.as_str() {
            "--program" => options.program = Some(next()?.into()),
            "--limit" => options.limit = next()?.parse().ok().and_then(|s| Duration::try_from_secs_f64(s).ok()).ok_or("--limit is a number of seconds")?,
            "--call" => {
                let text = next()?;
                let (command, input) = text.split_once('=').unwrap_or((&text, "null"));
                let input: Value = serde_json::from_str(input).map_err(|e| format!("the input of {command} is not JSON: {e}"))?;
                options.calls.push((command.into(), input));
            }
            w if w.starts_with('-') || folder.is_some() => return Err(format!("{w} is not known here")),
            _ => folder = Some(word),
        }
    }
    folder.map(|f| (f, options)).ok_or("Which module?".into())
}

fn main() -> ExitCode {
    let (folder, options) = match options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let report = check(folder.as_ref(), &options);
    report.faults.iter().for_each(|f| println!("{f}"));
    report.skipped.iter().for_each(|s| println!("not checked: {s}"));
    if report.passed() {
        println!("passed");
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
