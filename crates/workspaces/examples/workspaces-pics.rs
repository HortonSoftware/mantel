//! Every state as a PNG file: `cargo run -p mantel-workspaces --example workspaces-pics -- <folder>`. It opens no window and starts nothing.
//! What the bar shows is written as `items-workspaces-*.json`, and drawn by `mantel --render module out.png items=<file>`.
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::rect;
use mantel_kit::window::{title_area, Handle};
use mantel_kit::{offscreen, system, Tokens, Ui, Value};
use mantel_protocol::json;
use mantel_workspaces::art;
use mantel_workspaces::desk::World;
use mantel_workspaces::geom::{area, Area, Screen};
use mantel_workspaces::matching::{Seen, Target};
use mantel_workspaces::module::{items, Shown};
use mantel_workspaces::opening::Why;
use mantel_workspaces::page::{others, Came, Do, Page, SIZE};
use mantel_workspaces::set::{Program, Set, State, What};
use mantel_workspaces::store::{Snap, Store};
use mantel_workspaces::work::{now, Going, Work};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use windows::core::Result;

/// Somebody at work with two screens.
struct Made;
const APPS: [(&str, &str, Area, State); 6] = [
    ("Mail", "Inbox", area(0, 0, 1280, 1392), State::Normal),
    ("Notes", "Plan for the harbour", area(1280, 0, 1280, 696), State::Normal),
    ("Calendar", "October", area(1280, 696, 1280, 696), State::Normal),
    ("Browser", "Tide tables", area(2600, 100, 1200, 800), State::Max),
    ("Terminal", "~", area(200, 200, 900, 600), State::Normal),
    ("Disk tools", "Disks", area(300, 300, 700, 500), State::Normal),
];
impl World for Made {
    fn screens(&self) -> Vec<Screen> {
        vec![
            Screen { key: 1, area: area(0, 0, 2560, 1440), work: area(0, 0, 2560, 1392), scale: 100, main: true },
            Screen { key: 2, area: area(2560, 200, 1920, 1080), work: area(2560, 200, 1920, 1032), scale: 100, main: false },
        ]
    }
    fn windows(&self) -> Vec<Seen> {
        let one = |(i, (name, title, a, state)): (usize, &(&str, &str, Area, State))| Seen {
            window: i as isize + 1,
            program: Program { path: format!(r"C:\Programs\{name}.exe"), app: None, group: None },
            name: name.to_string(),
            class: "Window".into(),
            title: title.to_string(),
            folder: None,
            area: *a,
            state: *state,
            hidden: i > 3,
            bare: false,
            lofty: i == 5,
            away: false,
            held: false,
        };
        APPS.iter().enumerate().map(one).collect()
    }
    fn starts(&self, all: &[Seen]) -> Vec<Option<What>> {
        all.iter().map(|s| Some(What::Program { path: s.program.path.clone(), args: vec![], folder: None })).collect()
    }
    fn put(&self, _: isize, _: &Target) -> std::result::Result<(), ()> {
        Ok(())
    }
    fn start(&self, _: &What) -> std::result::Result<(), Why> {
        Ok(())
    }
    fn raise(&self, _: &[isize]) {}
    fn project(&self, _: &str, _: &str) -> Vec<(String, What)> {
        vec![]
    }
}

fn accent(dark: bool) -> Color {
    rgb(if dark { 0x8b7cff } else { 0x2f6fe0 })
}
fn main() -> Result<()> {
    let to = std::env::args().nth(1).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
    std::fs::create_dir_all(&to).expect("the folder can be made");
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    let dir = std::env::temp_dir().join(format!("mantel-workspaces-pics-{}", std::process::id()));
    for (look, dark) in [("dark", true), ("light", false)] {
        for (scale, text) in [(1.0, 1.0), (1.5, 1.0), (1.0, 2.0)] {
            let _ = std::fs::remove_dir_all(&dir);
            let name = format!("{look}-{:.0}{}", scale * 100.0, if text > 1.0 { "-large-text" } else { "" });
            window(&gfx, &to, &name, &dir, Tokens::new(dark, accent(dark)).with_text_scale(text), scale)?;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    bar(&to);
    Ok(())
}

/// Three sets, as they might be.
fn sets() -> Vec<Set> {
    let (screens, seen) = (Made.screens(), Made.windows());
    let of = |which: &[usize]| -> Vec<_> {
        let some: Vec<Seen> = which.iter().map(|i| seen[*i].clone()).collect();
        mantel_workspaces::work::items_of(&some, Made.starts(&some), &screens)
    };
    let mut code = of(&[1, 4, 3]);
    code[0].place.as_mut().expect("it has one").area = area(0, 0, 1700, 1392);
    let t = code[1].place.as_mut().expect("it has one");
    (t.area, t.hidden) = (area(1700, 0, 860, 1392), false);
    let mut read = of(&[3]);
    let r = read[0].place.as_mut().expect("it has one");
    (r.area, r.state, r.screen) = (area(500, 0, 1560, 1392), State::Normal, 0);
    let set = |id, name: &str, key, items| Set { id, name: name.into(), key, screens: screens.clone(), items, tiles: vec![] };
    vec![set(1, "Work", Some(1), of(&[0, 1, 2, 3, 4])), set(2, "Code", Some(2), code), set(3, "Reading", None, read)]
}

fn window(gfx: &Rc<Gfx>, to: &Path, name: &str, dir: &Path, t: Tokens, scale: f32) -> Result<()> {
    let k = 1.0 + (t.text_scale - 1.0) * 0.6;
    let words = ["Minimise", "Maximise", "Restore", "Close"].map(String::from);
    let save = |what: &str, page: &mut Page, high: f32, y: f32| -> Result<()> {
        let size = (SIZE.0 * k, high);
        let mut st = mantel_kit::State::default();
        st.scroll_to(if page.draft.is_some() { "one" } else { "all" }, y);
        let back = |p: &mut Painter| p.fill(rect(0.0, 0.0, size.0, size.1), 0.0, if t.palette.dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
        let view = &mut |ui: &mut Ui<Do>| {
            let a = title_area(ui, size, "Workspaces", &words, false, true);
            page.draw(ui, a);
        };
        let (mut px, _) = offscreen::picture(gfx, &t, &mut st, size, scale, now(), &back, view)?;
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        std::fs::write(to.join(format!("workspaces-{what}-{name}.png")), art::png(&px, (size.0 * scale).ceil() as usize)).expect("it can be written");
        println!("{what}-{name}");
        Ok(())
    };
    let mut store = Store::open(dir).expect("a scratch folder");
    store.sign_in(1);
    let fresh = |store| {
        let work = Work::start(store, Arc::new(Made));
        let mut p = Page::new(work.clone());
        let slot = p.slot.clone();
        p.fetch = Box::new(move |set| {
            let (s, i) = others(&work, &set);
            slot.lock().unwrap().push(Came::Windows(set.id, s, i));
        });
        p
    };
    save("none", &mut fresh(Store::open(dir).expect("a scratch folder")), SIZE.1, 0.0)?;
    let all = sets();
    store.today(Snap { signed: 1, time: now() - 14 * 3_600_000, set: Set { id: 0, key: None, ..all[0].clone() } });
    store.sign_in(2);
    for s in &all {
        store.save(Set { id: 0, ..s.clone() }).expect("a scratch folder");
    }
    let mut p = fresh(store);
    *p.keys.lock().unwrap() = [Some("Ctrl+Alt+Shift+1".into()), Some("Ctrl+Alt+Shift+2".into()), None, None];
    save("all", &mut p, SIZE.1, 0.0)?;
    let none = Handle::default();
    p.done(Do::Delete(2), None, none);
    save("delete", &mut p, SIZE.1, 0.0)?;
    p.done(Do::New, None, none);
    p.trouble = Some("It needs a name.".into());
    save("new", &mut p, SIZE.1, 0.0)?;
    p.done(Do::Back, None, none);
    p.done(Do::Edit(2), None, none);
    save("edit", &mut p, SIZE.1, 0.0)?;
    for (sort, text) in [(2usize, "example.com/tides"), (3, "C:\\Windows\\System32\\notepad.exe")] {
        p.done(Do::Sort, Some(Value::Pick(sort)), none);
        p.done(Do::Path, Some(Value::Text(text.into())), none);
        if sort == 2 {
            p.done(Do::Add, None, none);
        }
    }
    save("edit-end", &mut p, SIZE.1, 1e4)
}

fn bar(to: &Path) {
    let to = std::path::absolute(to).expect("it has a place");
    let all = sets();
    let pics = art::files(&to.join("workspaces-icons"), &all.iter().collect::<Vec<_>>(), rgb(0x8b7cff));
    let made: Vec<_> = all.iter().cloned().zip(pics.clone()).collect();
    let before = Some((now() - 14 * 3_600_000, Set { id: 0, ..all[0].clone() }, pics[0].clone()));
    let keys = [Some("Ctrl+Alt+Shift+1".into()), Some("Ctrl+Alt+Shift+2".into()), None, None];
    let states = [
        ("none", Shown { now: now(), ..Shown::default() }),
        ("sets", Shown { sets: made.clone(), before: before.clone(), keys: keys.clone(), now: now(), ..Shown::default() }),
        ("offer", Shown { sets: made.clone(), before, offered: Some(now()), keys: keys.clone(), now: now(), ..Shown::default() }),
        ("opening", Shown { sets: made, going: Some(Going { id: 1, name: "Work".into(), share: 0.4 }), note: Some("Did not come: Disk tools.".into()), keys, now: now(), ..Shown::default() }),
    ];
    for (name, s) in states {
        let v = json!({ "id": "workspaces", "name": "Workspaces", "items": items(&s) });
        std::fs::write(to.join(format!("items-workspaces-{name}.json")), v.to_string()).expect("it can be written");
    }
}
