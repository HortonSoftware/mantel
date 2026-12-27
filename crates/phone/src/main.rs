//! `mantel-phone` alone is the module and is started by Core. `mantel-phone record` prints what was noted about the link.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => mantel_phone::module::run(),
        ["record"] => mantel_phone::record::print(None),
        ["record", hours] if hours.parse::<u64>().is_ok() => mantel_phone::record::print(hours.parse().ok()),
        _ => {
            eprintln!("mantel-phone record [<hours>]");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
