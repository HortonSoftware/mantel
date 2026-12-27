//! What the bar gets, made up, for its own painter. Nothing is shown.
//!
//! cargo run -p mantel-downloads --example downloads-pics [folder]
//! mantel --render module out.png items=<folder>/items-downloads.json
use mantel_downloads::book::{Book, News, Source, State};
use mantel_downloads::show::items;
use mantel_protocol::json;
use std::path::PathBuf;

fn main() {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let mut b = Book::new(0);
    let news = |source, name: &str, got, all: u64, state| News { source, name: name.into(), path: None, got, all: (all > 0).then_some(all), state, more: true };
    let web = |i| Source::Browser(1, i);
    for (t, k) in [(0u64, 0u64), (2000, 1)] {
        b.one(news(web(1), "Harbour plan, second version, with all the drawings.pdf", 4_100_000, 4_100_000, State::Done), t);
        b.one(news(web(2), "Tide tables.zip", 12_000_000, 40_000_000, State::Failed), t);
        b.one(news(Source::Steam(7), "Lighthouse Keeper", 9_000_000_000 + k * 74_000_000, 31_000_000_000, State::Running), t);
        b.one(news(web(3), "Garden plan.mov", 310_000_000, 0, State::Running), t);
        b.one(news(web(4), "Charts of the coast.iso", 800_000_000, 1_250_000_000, State::Paused), t);
        b.one(news(web(5), "Photographs of the whole summer at the northern shore.zip", 220_000_000 + k * 17_000_000, 900_000_000, State::Running), t);
    }
    let write = |name: &str, b: &Book, offer| std::fs::write(to.join(name), json!({ "id": "downloads", "name": "Downloads", "items": items(b, offer) }).to_string()).expect("the file can be written");
    write("items-downloads.json", &b, true);
    b.all.retain(|l| l.news.source == web(5));
    write("items-downloads-one.json", &b, false);
}
