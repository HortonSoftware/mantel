//! Sends or receives without Core, to try it against another wormhole program:
//!
//! by-hand <mailbox> <relay> send <path>...
//! by-hand <mailbox> <relay> receive <code> <folder>
//!
//! The addresses have to be given, so nothing goes to a public server by accident.

use mantel_send::engine::{receive, send, Servers, Step};
use mantel_send::parcel::Parcel;
use mantel_send::place::Unfinished;
use mantel_send::stop::Stop;
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stop = Stop::default();
    let tell = |s: Step| match s {
        Step::Code(c) => println!("code {c}"),
        Step::Offer(o, yes) => {
            println!("offer {} {} {:?}", o.name, o.bytes, o.files);
            yes.say(true);
        }
        _ => {}
    };
    let servers = |a: &[String]| Servers::new(&a[0], &a[1]).expect("an address");
    let unfinished = Unfinished::new(std::env::temp_dir().join("mantel-send-by-hand"));
    unfinished.clear();
    let r = match args.get(2).map(String::as_str) {
        Some("send") if args.len() > 3 => {
            let paths: Vec<PathBuf> = args[3..].iter().map(PathBuf::from).collect();
            Parcel::of(&paths, &stop).and_then(|p| send(&p, &servers(&args), &stop, &tell)).map(|()| None)
        }
        Some("receive") if args.len() == 5 => receive(&args[3], Path::new(&args[4]), &unfinished, &servers(&args), &stop, &tell),
        _ => return eprintln!("by-hand <mailbox> <relay> send <path>... | receive <code> <folder>"),
    };
    match r {
        Ok(at) => println!("done {}", at.map(|p| p.display().to_string()).unwrap_or_default()),
        Err(why) => {
            println!("failed {}", why.text());
            std::process::exit(1);
        }
    }
}
