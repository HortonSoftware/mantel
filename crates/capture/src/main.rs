//! `mantel-capture` alone is the module and is started by Core. `mantel-capture --try` takes one picture without Core and changes
//! no settings.
use mantel_capture::app::{App, Ask, Ear};
use mantel_capture::{module, store::Store};
use mantel_protocol::look::{Accent, Look, Theme};
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

const USAGE: &str = "mantel-capture --try [--to <folder>] [--light | --dark]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        None => module::run(),
        Some("--try") => match options(&args[1..]) {
            Some((to, look)) => one(to, look),
            None => return usage(),
        },
        _ => return usage(),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn options(args: &[String]) -> Option<(PathBuf, Option<Look>)> {
    let mut to = std::env::temp_dir().join("mantel-capture-try");
    let mut look = None;
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = args.next()?.into(),
            "--light" | "--dark" => {
                let theme = if a == "--dark" { Theme::Dark } else { Theme::Light };
                look = Some(Look { theme, accent: Accent([0x4c, 0x7d, 0xff]), reduced_motion: false, transparency: true, corners: 100 });
            }
            _ => return None,
        }
    }
    Some((to, look))
}

/// Says on the console what became of the picture.
struct Console;
impl Ear for Console {
    fn saved(&self, path: Result<PathBuf, String>) {
        match path {
            Ok(p) => println!("Saved {}", p.display()),
            Err(e) => eprintln!("Not saved: {e}"),
        }
    }
    fn copied(&self, ok: bool) {
        println!("{}", if ok { "Copied" } else { "Not copied" });
    }
    fn failed(&self, why: &str) {
        eprintln!("{why}");
    }
}

fn one(to: PathBuf, look: Option<Look>) -> Result<(), Box<dyn Error>> {
    let app = App::new(Arc::new(Mutex::new(Store::open(&to)?)), Arc::new(Console), true)?;
    app.door().ask(Ask::Look(look));
    app.door().ask(Ask::Shoot(Box::new(|_| {})));
    Ok(app.run()?)
}
