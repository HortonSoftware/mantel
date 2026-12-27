//! `mantel-recording` alone is the module and is started by Core. With `--try` it records without Core, and with `--trim` it opens the
//! window for trimming; neither changes any settings.
use mantel_recording::app::{here, App, Ask as Window};
use mantel_recording::live::{lock, Ask, Live, Pick, Real, Settings};
use mantel_recording::store::Store;
use mantel_recording::module;
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

const USAGE: &str = "mantel-recording --try [area | window | screen] [--microphone] [--to <folder>]\nmantel-recording --trim [--to <folder>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        None => module::run(),
        Some(what @ ("--try" | "--trim")) => match options(&args[1..]) {
            Some(o) => by_hand(what == "--trim", o),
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

struct Options {
    pick: Pick,
    microphone: bool,
    to: PathBuf,
}
fn options(args: &[String]) -> Option<Options> {
    let mut o = Options { pick: Pick::Screen, microphone: false, to: std::env::temp_dir().join("mantel-recording-try") };
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => o.to = args.next()?.into(),
            "--microphone" => o.microphone = true,
            p => o.pick = Pick::read(p)?,
        }
    }
    Some(o)
}

/// Records until Enter is pressed, or trims the last recording in the folder.
fn by_hand(trim: bool, o: Options) -> Result<(), Box<dyn Error>> {
    let store = Arc::new(Mutex::new(Store::open(&o.to)?));
    let shown = store.clone();
    let last = Mutex::new(None);
    let (live, to) = Live::new(
        Box::new(Real),
        store.clone(),
        Box::new(move |f| {
            let mut last = lock(&last);
            if last.as_ref() != Some(f) {
                if let Some(t) = &f.trouble {
                    eprintln!("{t}");
                }
                let s = lock(&shown);
                if let Some(e) = f.saved.and_then(|id| s.get(id)) {
                    println!("Saved {}", s.path(e).display());
                }
                *last = Some(f.clone());
            }
        }),
    );
    let app = App::new(store.clone(), to.clone())?;
    let door = app.door();
    let end = door.clone();
    std::thread::spawn(move || {
        live.run();
        end.ask(Window::Quit);
    });
    if trim {
        let id = lock(&store).newest().next().map(|e| e.id).ok_or("There is no recording in this folder.")?;
        door.ask(Window::Trim(id, Box::new(|r| r.unwrap_or_else(|e| eprintln!("{e}")))));
    } else {
        let hear = mantel_recording::tape::Hear { microphone: o.microphone, ..Settings::default().hear };
        match o.pick {
            Pick::Screen => to.send(Ask::Start(here().ok_or("There is no screen.")?, hear, Box::new(|_| {})))?,
            p => door.ask(Window::Choose(p, hear, Box::new(|_| {}))),
        }
    }
    println!("Enter ends it.");
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = to.send(Ask::Quit);
    });
    Ok(app.run()?)
}
