//! How long the index takes: `cargo run --release -p smooth-platform --example files-index-time -- word…`. Prints numbers only, no names.
use smooth_platform::files::{Finder, Index, Stop};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (done, end) = mpsc::channel::<()>();
    smooth_platform::util::thread("time", move || {
        let t = Instant::now();
        let index = Index::open().expect("an index");
        println!("connection {:?}", t.elapsed());
        for w in &words {
            let t = Instant::now();
            let n = index.begin(w).map_or(0, |v| v.len());
            let quick = t.elapsed();
            let t = Instant::now();
            let m = index.within(w, &Stop::default()).map_or(0, |v| v.len());
            println!("{w:<10} begins {quick:>9.1?} ({n})   within {:>9.1?} ({m})", t.elapsed());
            let hits = index.begin(w).unwrap_or_default();
            let t = Instant::now();
            let n = hits.iter().take(7).filter(|h| smooth_platform::apps::icon(&h.path, 64, false).is_some()).count();
            println!("{:<10} {n} icons {:.1?}", "", t.elapsed());
        }
        // Taken back after 100 ms.
        let stop = Arc::new(Stop::default());
        let s = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            s.stop();
        });
        let t = Instant::now();
        let _ = index.within("rea", &stop);
        println!("taken back after 100 ms, came back after {:.1?}", t.elapsed());
        // As Start asks: letter by letter.
        let (tx, rx) = mpsc::channel();
        let finder = Finder::new(move |a| drop(tx.send((Instant::now(), a))));
        std::thread::sleep(Duration::from_millis(200));
        for w in &words {
            let t = Instant::now();
            finder.ask(w, false);
            while let Ok((at, a)) = rx.recv_timeout(Duration::from_secs(10)) {
                if a.query == *w {
                    println!("{w:<10} {} after {:.1?} ({}) {:?}", if a.within { "within" } else { "begins" }, at - t, a.hits.len(), a.index);
                    if a.last {
                        break;
                    }
                }
            }
        }
        drop(done);
    });
    let _ = end.recv();
}
