//! How long the entries take, with everything that is installed here: `cargo run --release -p mantel-menu --example menu-measure`.
//! Only for things in a folder of its own, and nothing is shown or carried out. It prints no names of entries. Build the program first.
use mantel_menu::entry::{Ask, Say};
use mantel_menu::keeper::Keeper;
use mantel_menu::pidl::{Pidl, What};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn main() {
    // SAFETY: for the names of the files, which the shell knows.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let dir = std::env::temp_dir().join(format!("mantel-menu-measure-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Harbour")).expect("a scratch folder");
    for n in ["sail.txt", "boat.png", "anchor.zip"] {
        std::fs::write(dir.join(n), "x").expect("a scratch folder");
    }
    let program = std::env::current_exe().expect("it runs").parent().and_then(|p| p.parent()).expect("target").join("mantel-menu.exe");
    let (to, heard) = channel();
    let to = Mutex::new(to);
    let at = |n: &str| Pidl::parse(&dir.join(n).to_string_lossy()).expect("it is there");
    let one = |n: &str| What::items(&[at(n)]).expect("one is in one folder");
    let warm = vec![one("sail.txt"), one("Harbour"), What::background(Pidl::parse(&dir.to_string_lossy()).expect("it is there"))];
    let mut k = Keeper::new(program, vec![], warm.clone(), Arc::new(move |id, s| drop(to.lock().expect("one at a time").send((id, s)))));
    let start = Instant::now();
    assert!(k.need(), "build mantel-menu first");
    let next = |k: &mut Keeper| loop {
        let (id, s) = heard.recv_timeout(Duration::from_secs(30)).expect("an answer");
        k.heard(id, &s);
        if let Some(s) = s {
            return s;
        }
    };
    next(&mut k);
    println!("a new helper is warm after {:?}", start.elapsed());
    for (name, what) in [("text", warm[0].clone()), ("picture", one("boat.png")), ("zip", one("anchor.zip")), ("folder", warm[1].clone()), ("background", warm[2].clone())] {
        let mut all: Vec<Duration> = vec![];
        let mut n = 0;
        for menu in 0..8 {
            let t = Instant::now();
            k.ask(Ask::Load { menu, what: what.clone(), extended: false, view: None });
            if let Say::Menu { entries, .. } = next(&mut k) {
                n = entries.len();
            }
            all.push(t.elapsed());
            // A person does not click as fast as this program does.
            std::thread::sleep(Duration::from_millis(400));
        }
        let first = all[0];
        all.sort();
        println!("{name}: {n} entries, first {first:?}, middle {:?}, slowest {:?}", all[all.len() / 2], all[all.len() - 1]);
    }
    println!("process {}", k.process().unwrap_or_default());
    k.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
