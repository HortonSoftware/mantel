//! Paints the window for files into PNG files, without a window and with made-up folders: `cargo run -p mantel-files --example files-pics -- <folder>`.
//! With `--real <folder>` the window is on folders of this PC and one with made pictures, with the icons and thumbnails of Windows.
//! With `--measure` it scrolls through a hundred thousand files and says what that takes.
use mantel_files::made::{item, Fixed, Folders, Works};
use mantel_files::out::Told as Hands;
use mantel_files::page::{Do, Page, SEARCH};
use mantel_files::path::ending;
use mantel_files::seen::*;
use mantel_files::window::{Parts, Shared};
use mantel_files::words::{key, now, sort, steady, Sort};
use mantel_files::{disk, keep, pictures, work};
use mantel_kit::compose::{Gfx, Painter};
use mantel_kit::shapes::color::{rgb, Color};
use mantel_kit::shapes::{rect, Rect};
use mantel_kit::stage::Stage;
use mantel_kit::window::{title_area, App, Handle, Options};
use mantel_kit::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};

const HOME: &str = r"C:\Users\someone";
const DAY: u64 = 864_000_000_000;

/// Icons as Windows has them, and thumbnails that are painted here.
struct Album {
    icons: pictures::Real,
    photos: Vec<Arc<Pixels>>,
}
impl Album {
    fn has_photo(w: &Want) -> bool {
        w.thumb && !w.folder && matches!(sort(&ending(w.path.as_os_str())), Sort::Picture | Sort::Video)
    }
    /// Until all icons are there.
    fn wait(&self) {
        let end = Instant::now() + Duration::from_secs(30);
        while !self.icons.quiet() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Pictures for Album {
    fn want(&self, all: Vec<Want>) {
        self.icons.want(all.into_iter().filter(|w| !Album::has_photo(w)).collect());
    }
    fn get(&self, w: &Want) -> Option<Arc<Pixels>> {
        if Album::has_photo(w) {
            return Some(self.photos[steady(w.path.as_os_str()) as usize % self.photos.len()].clone());
        }
        self.icons.get(w)
    }
}
const ENDINGS: [&str; 12] = ["txt", "pdf", "zip", "mp3", "exe", "docx", "xlsx", "html", "json", "png", "mp4", "xyz"];
fn album(gfx: &Gfx) -> Result<Album> {
    let tints = [0x3f6fd8, 0xe0874a, 0x2f9e7a, 0xb0517f, 0x7a62d9, 0x4b93a8];
    let shapes = [(256, 170), (170, 256), (256, 144), (256, 256), (256, 70)];
    let photos = (0..15).map(|i| {
        let ((w, h), tint) = (shapes[i % shapes.len()], rgb(tints[i % tints.len()]));
        let bytes = gfx.offscreen(w, h, 1.0, |p| photo(p, w as f32, h as f32, i, tint))?;
        Ok(Arc::new(Pixels { width: w, height: h, bytes, thumb: true }))
    });
    Ok(Album { photos: photos.collect::<Result<_>>()?, icons: pictures::Real::new(Arc::new(|| {})) })
}
fn photo(p: &mut Painter, w: f32, h: f32, i: usize, tint: Color) {
    let pale = if i % 4 == 3 { rgb(0xffffff) } else { rgb(0xeef0f4) };
    p.fill_gradient(rect(0.0, 0.0, w, h), 0.0, &[(0.0, if i % 4 == 3 { pale } else { tint }), (1.0, pale)], false);
    p.circle(w * 0.72, h * 0.3, w.min(h) * 0.13, Color::WHITE.alpha(0.85));
    p.circle(w * 0.2, h * 1.1, w.max(h) * 0.42, tint.alpha(0.55));
    p.circle(w * 0.8, h * 1.25, w.max(h) * 0.5, tint.alpha(0.7));
}

fn folders() -> Folders {
    let (all, n) = (Folders::default(), now());
    let back = |days: f64| n - (days * DAY as f64) as u64;
    let mut home: Vec<Item> = ["Drawings\\", "Harbour plans\\", "Invoices\\", "Letters\\", "Old\\"].iter().enumerate().map(|(i, f)| item(f, 0, back(i as f64 * 9.3 + 0.1))).collect();
    let files = [
        ("Annual report of the harbour with all figures and the appendix, corrected 2026.docx", 2_480_000, 0.02),
        ("Boat with a red sail.png", 1_830_000, 0.9),
        ("Budget.xlsx", 88_200, 3.0),
        ("Crew at the pier.png", 3_140_000, 12.0),
        ("Evening song.mp3", 7_340_000, 40.0),
        ("Fog in the morning.png", 940_000, 71.0),
        ("Harbour tour.mp4", 734_000_000, 200.0),
        ("Index.html", 12_300, 210.0),
        ("IMG_20260311_173012_very_long_name_without_any_gap_in_it_HDR.png", 5_120_000, 230.0),
        ("Notes.txt", 812, 0.3),
        ("Old charts.zip", 48_200_000, 400.0),
        ("Rope calculator.exe", 6_020_000, 430.0),
        ("Settings.json", 2_048, 1.2),
        ("Tide table.pdf", 612_000, 5.0),
        ("Zoning.pdf", 4_612_000, 900.0),
    ];
    home.extend(files.iter().map(|(name, size, days)| item(name, *size, back(*days))));
    home.push(Item { hidden: true, ..item("desktop.ini", 282, back(700.0)) });
    for i in home.iter_mut().filter(|i| matches!(i.name.to_str(), Some("Tide table.pdf" | "Old charts.zip"))) {
        i.away = true;
    }
    home.push(Item { link: true, ..item("Shared with the crew\\", 0, back(33.0)) });
    all.put(&format!(r"{HOME}\Documents"), home);
    all.put(&format!(r"{HOME}\Music"), vec![]);
    all.put(&format!(r"{HOME}\Videos"), vec![item(".cache\\", 0, back(3.0)), Item { hidden: true, ..item("desktop.ini", 282, back(700.0)) }]);
    all.put(r"C:\Harbour office\Plans and drawings\2026\Third quarter\Eastern pier\Corrections", (0..40).map(|i| item(&format!("Sheet {i:02}.pdf"), 90_000 * (i + 1), back(i as f64))).collect());
    all.say(r"C:\System", None, How::Failed(Why::Denied));
    all.say(r"N:\", None, How::Failed(Why::Away));
    all
}

fn main() -> Result<()> {
    // The real icons come from this program once more.
    if pictures::helper::asked() {
        pictures::helper::run();
    }
    let arg = std::env::args().nth(1);
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    if arg.as_deref() == Some("--real") {
        let to = std::env::args().nth(2).map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
        std::fs::create_dir_all(&to).expect("the folder can be made");
        let scratch = std::env::temp_dir().join(format!("mantel-files-pics-{}", std::process::id()));
        let done = real(&gfx, &scratch, &to);
        let _ = std::fs::remove_dir_all(&scratch);
        return done;
    }
    let album = Arc::new(album(&gfx)?);
    if arg.as_deref() == Some("--measure") {
        drop(gfx);
        measure(&album)
    } else {
        let to = arg.map_or_else(|| PathBuf::from("target/pics"), PathBuf::from);
        std::fs::create_dir_all(&to).expect("the folder can be made");
        all(&gfx, &album, &to)?;
        deeds(&gfx, &album, &to)
    }
}

fn page(disk: Folders, album: &Arc<Album>, at: &str, grid: bool) -> Page {
    page_with(disk, album, at, grid, Works::default(), Arc::default())
}
fn page_with(disk: Folders, album: &Arc<Album>, at: &str, grid: bool, work: Works, hands: Arc<Hands>) -> Page {
    let album = album.clone();
    let shared = Shared::new(None, |_| Parts { disk: Arc::new(disk), places: Arc::new(Fixed::some()), pictures: Box::new(move |_| album.clone()), work: Arc::new(work) });
    shared.keep(|k| k.grid = grid);
    Page::new(shared, Arc::default(), hands, if at.is_empty() { Place::Start } else { Place::Folder(at.into()) })
}
type Work<'a> = &'a dyn Fn(&mut Page, &mut State);

fn all(gfx: &Rc<Gfx>, album: &Arc<Album>, to: &Path) -> Result<()> {
    let disk = folders();
    let docs = format!(r"{HOME}\Documents");
    let act = |p: &mut Page, st: &mut State, d: Do| p.act(Act { id: "x".into(), action: d, value: None }, st, Handle::default());
    let of = |name: &str| Do::Item(key(name.as_ref()));
    let keys = |p: &mut Page, st: &mut State, k: Key, m: Mods| {
        let _ = p.key(k, m, st, Handle::default());
    };
    let (ctrl, none) = (Mods { ctrl: true, ..Mods::default() }, Mods::default());
    // Through the menu, which chooses what it is for.
    let choose: Work = &|p, st| {
        p.menu("x".into(), of("Budget.xlsx"), 0.0, 0.0);
        act(p, st, Do::Dismiss);
        p.act(Act { id: "x".into(), action: Do::List, value: Some(Value::Span(7, 8)) }, st, Handle::default());
        keys(p, st, Key::Space, ctrl);
    };
    let menu: Work = &|p, _| p.menu("x".into(), of("Drawings"), 420.0, 170.0);
    let beside: Work = &|p, _| p.menu("x".into(), Do::List, 620.0, 380.0);
    let path: Work = &|p, st| {
        keys(p, st, Key::Char('l'), ctrl);
        st.away = false;
    };
    let search: Work = &|p, st| {
        st.set_focus(SEARCH, true);
        for c in "har".chars() {
            keys(p, st, Key::Char(c), none);
        }
        st.away = false;
    };
    let gone: Work = &|p, st| {
        keys(p, st, Key::Char('l'), ctrl);
        for c in r"C:\Nothing\Here".chars() {
            keys(p, st, Key::Char(c), none);
        }
        keys(p, st, Key::Enter, none);
    };
    let many: Work = &|p, st| {
        keys(p, st, Key::Char('a'), ctrl);
        p.menu("x".into(), of("Budget.xlsx"), 0.0, 0.0);
        act(p, st, Do::Line(0));
    };
    let hidden: Work = &|p, st| keys(p, st, Key::Char('h'), ctrl);
    let nothing: Work = &|_, _| {};
    let deep = r"C:\Harbour office\Plans and drawings\2026\Third quarter\Eastern pier\Corrections";
    let (wide, narrow) = (keep::SIZE, (440.0, 520.0));
    let shots: &[(&str, &str, bool, (f32, f32), &[f32], Work)] = &[
        ("start", "", false, wide, &[1.0, 1.5], nothing),
        ("list", &docs, false, wide, &[1.0, 1.5, 2.0], choose),
        ("grid", &docs, true, wide, &[1.0, 1.5], choose),
        ("hidden", &docs, false, wide, &[1.0], hidden),
        ("menu", &docs, false, wide, &[1.5], menu),
        ("beside", &docs, true, wide, &[1.0], beside),
        ("path", &docs, false, wide, &[1.0], path),
        ("search", &docs, false, wide, &[1.0], search),
        ("gone", &docs, false, wide, &[1.0], gone),
        ("many", &docs, false, wide, &[1.0], many),
        ("empty", &format!(r"{HOME}\Music"), false, wide, &[1.0], nothing),
        ("only-hidden", &format!(r"{HOME}\Videos"), false, wide, &[1.0], nothing),
        ("denied", r"C:\System", false, wide, &[1.0], nothing),
        ("away", r"N:\", false, wide, &[1.0], nothing),
        ("deep", deep, false, wide, &[1.0], nothing),
        ("narrow", &docs, false, narrow, &[1.5], nothing),
        ("narrow-grid", deep, true, narrow, &[1.0], nothing),
    ];
    for dark in [true, false] {
        for (what, at, grid, size, scales, work) in shots {
            for scale in *scales {
                let mut page = page(disk.clone(), album, at, *grid);
                let mut st = State::default();
                let t = Tokens::new(dark, rgb(0x8b7cff));
                paint(gfx, &t, &mut page, &mut st, *size, *scale)?;
                work(&mut page, &mut st);
                paint(gfx, &t, &mut page, &mut st, *size, *scale)?;
                album.wait();
                let px = paint(gfx, &t, &mut page, &mut st, *size, *scale)?;
                let name = format!("files-{what}-{}-{:.0}.png", if dark { "dark" } else { "light" }, scale * 100.0);
                png(&to.join(name), (size.0 * scale).ceil() as u32, (size.1 * scale).ceil() as u32, &px)?;
            }
        }
    }
    // Larger letters, and a contrast theme.
    let c = Contrast::sample();
    let plain = Tokens::new(true, rgb(0x8b7cff));
    for (what, grid, t) in [("text-200", false, Tokens { text_scale: 2.0, ..plain }), ("contrast", false, plain.with_contrast(c)), ("contrast-grid", true, plain.with_contrast(c))] {
        let (mut page, mut st) = (page(disk.clone(), album, &docs, grid), State::default());
        paint(gfx, &t, &mut page, &mut st, wide, 1.0)?;
        choose(&mut page, &mut st);
        paint(gfx, &t, &mut page, &mut st, wide, 1.0)?;
        album.wait();
        let px = paint(gfx, &t, &mut page, &mut st, wide, 1.0)?;
        png(&to.join(format!("files-{what}.png")), wide.0 as u32, wide.1 as u32, &px)?;
    }
    Ok(())
}
/// A window in which something is done to files.
struct Scene<'a> {
    gfx: &'a Rc<Gfx>,
    t: Tokens,
    size: (f32, f32),
    scale: f32,
    page: Page,
    st: State,
    work: Works,
    hands: Arc<Hands>,
    disk: Folders,
}
const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, repeat: false };
const CTRL: Mods = Mods { ctrl: true, ..NONE };
impl Scene<'_> {
    fn paint(&mut self) -> Record<Do> {
        self.page.before(&mut self.st, Handle::default());
        let (page, size, dark) = (&mut self.page, self.size, self.t.palette.dark);
        offscreen::picture(self.gfx, &self.t, &mut self.st, size, self.scale, ms(), &|p| wall(p, dark), &mut |ui| view(page, ui, size)).expect("it can be painted").1
    }
    fn key(&mut self, k: Key, m: Mods) {
        let rec = self.paint();
        let s = self.st.key(&rec, k, m);
        match s.act {
            Some(a) => self.page.act(a, &mut self.st, Handle::default()),
            None if !s.used => drop(self.page.key(k, m, &mut self.st, Handle::default())),
            None => {}
        }
        self.st.away = false;
        self.paint();
    }
    fn types(&mut self, s: &str) {
        s.chars().for_each(|c| self.key(Key::Char(c), NONE));
    }
    fn choose(&mut self, names: &[&str]) {
        for (i, n) in names.iter().enumerate() {
            let how = if i == 0 { Choose::Only } else { Choose::Add };
            self.page.act(Act { id: "x".into(), action: Do::Item(key(n.as_ref())), value: Some(Value::Choose(how)) }, &mut self.st, Handle::default());
        }
        self.paint();
    }
    fn place(&mut self, name: &str) -> Rect {
        let rec = self.paint();
        let s = rec.spots.iter().find(|s| s.name == name).expect("it is there");
        rec.place(s, &self.st)
    }
    fn later(&mut self) {
        self.paint();
        std::thread::sleep(Duration::from_millis(450));
        self.paint();
    }
    fn hold(&mut self, files: &[&str], name: &str) {
        let r = self.place(name);
        let rec = self.paint();
        let over = rec.hit(r.x + 30.0, r.cy(), &self.st).and_then(|s| s.action.clone());
        let held =
            mantel_kit::dropped::Held { files: Rc::new(files.iter().map(PathBuf::from).collect()), at: (r.x + 30.0, r.cy()), mods: NONE, may: mantel_kit::dropped::May { copy: true, moves: true } };
        self.page.held(&held, over, &mut self.st);
    }
}
fn deeds(gfx: &Rc<Gfx>, album: &Arc<Album>, to: &Path) -> Result<()> {
    type Work<'a> = &'a dyn Fn(&mut Scene);
    let docs = format!(r"{HOME}\Documents");
    let rename: Work = &|s| {
        s.choose(&["Boat with a red sail.png"]);
        s.key(Key::F(2), NONE);
    };
    let wrong: Work = &|s| {
        s.choose(&["Budget.xlsx"]);
        s.key(Key::F(2), NONE);
        s.types("Budget 1/2");
        s.key(Key::Enter, NONE);
    };
    let ending: Work = &|s| {
        s.choose(&["Notes.txt"]);
        s.key(Key::F(2), NONE);
        s.key(Key::Char('a'), CTRL);
        s.types("Notes.md");
        s.key(Key::Enter, NONE);
    };
    let new: Work = &|s| {
        s.key(Key::Char('n'), Mods { shift: true, ..CTRL });
        s.disk.change(&format!(r"{HOME}\Documents"), |a| a.push(item("New folder\\", 0, now())));
        s.work.done(&[&format!(r"{HOME}\Documents\New folder")]);
        s.paint();
    };
    let cut: Work = &|s| {
        s.choose(&["Boat with a red sail.png", "Budget.xlsx", "Crew at the pier.png"]);
        s.key(Key::Char('x'), CTRL);
        s.choose(&["Fog in the morning.png"]);
    };
    let deleted: Work = &|s| {
        s.choose(&["Budget.xlsx", "Evening song.mp3"]);
        s.key(Key::Delete, NONE);
        s.disk.change(&format!(r"{HOME}\Documents"), |a| a.retain(|i| i.name != "Budget.xlsx" && i.name != "Evening song.mp3"));
        s.work.done(&[]);
        s.paint();
    };
    let erase: Work = &|s| {
        s.choose(&["Harbour tour.mp4"]);
        s.key(Key::Delete, Mods { shift: true, ..NONE });
    };
    let job: Work = &|s| {
        s.hands.board(&[r"D:\Film\Pier.mp4", r"D:\Film\Boats.mp4", r"D:\Film\Crew.mp4"], false);
        s.key(Key::Char('v'), CTRL);
        s.work.say(work::State::Going(Some(420)));
        s.later();
    };
    let failed: Work = &|s| {
        s.choose(&["Budget.xlsx"]);
        s.key(Key::Delete, NONE);
        s.work.say(work::State::Failed("\u{201c}Budget.xlsx\u{201d} is open in another program.".into()));
        s.paint();
    };
    let frame: Work = &|s| {
        let (a, b) = (s.place("Drawings"), s.place("Budget.xlsx"));
        let rec = s.paint();
        // In the list from beside a name, in the grid from between two.
        let from = if b.w > 300.0 { (b.x + b.w * 0.42, b.cy() + 6.0) } else { (b.right() + 3.0, b.bottom() - 24.0) };
        let to = if b.w > 300.0 { (a.x + 60.0, a.bottom() + 40.0) } else { (a.cx(), a.cy()) };
        s.st.pointer_down(&rec, from.0, from.1, NONE);
        for p in [from, to] {
            if let Some(a) = s.st.pointer_move(&rec, p.0, p.1).act {
                s.page.act(a, &mut s.st, Handle::default());
            }
        }
        s.paint();
    };
    let over: Work = &|s| s.hold(&[r"C:\Else\Chart.pdf"], "Harbour plans");
    let over_place: Work = &|s| s.hold(&[r"C:\Else\Chart.pdf"], "Work (D:)");
    let over_here: Work = &|s| s.hold(&[r"C:\Else\Chart.pdf"], "Budget.xlsx");
    let menu: Work = &|s| {
        s.hands.board(&[r"D:\a.txt"], false);
        s.page.menu("x".into(), Do::Item(key("Drawings".as_ref())), 420.0, 150.0);
    };
    let menu_file: Work = &|s| s.page.menu("x".into(), Do::Item(key("Budget.xlsx".as_ref())), 420.0, 150.0);
    let beside: Work = &|s| {
        deleted(s);
        s.hands.board(&[r"D:\a.txt"], false);
        s.page.menu("x".into(), Do::List, 560.0, 180.0);
    };
    let (wide, narrow) = (keep::SIZE, (440.0, 520.0));
    let shots: &[(&str, bool, (f32, f32), &[f32], Work)] = &[
        ("rename", false, wide, &[1.0, 1.5], rename),
        ("rename-grid", true, wide, &[1.5], rename),
        ("rename-wrong", false, wide, &[1.5], wrong),
        ("rename-ending", false, wide, &[1.5], ending),
        ("new-folder", false, wide, &[1.5], new),
        ("cut", false, wide, &[1.5], cut),
        ("cut-grid", true, wide, &[1.5], cut),
        ("deleted", false, wide, &[1.0, 1.5], deleted),
        ("deleted-narrow", false, narrow, &[1.5], deleted),
        ("erase", false, wide, &[1.5], erase),
        ("job", false, wide, &[1.0, 1.5], job),
        ("job-narrow", false, narrow, &[1.0], job),
        ("failed", false, wide, &[1.5], failed),
        ("frame", false, wide, &[1.5], frame),
        ("frame-grid", true, wide, &[1.5], frame),
        ("over-folder", false, wide, &[1.5], over),
        ("over-place", true, wide, &[1.5], over_place),
        ("over-here", false, wide, &[1.0], over_here),
        ("menu-folder", false, wide, &[1.5], menu),
        ("menu-file", false, wide, &[1.0], menu_file),
        ("menu-beside", false, wide, &[1.5], beside),
    ];
    let plain = |dark| Tokens::new(dark, rgb(0x8b7cff));
    for (theme, t) in [("dark", plain(true)), ("light", plain(false)), ("contrast", plain(true).with_contrast(Contrast::sample()))] {
        for (what, grid, size, scales, work) in shots {
            for scale in *scales {
                if theme == "contrast" && (*scale == 1.0 || !["rename", "rename-grid", "cut", "cut-grid", "frame", "over-folder", "failed"].contains(what)) {
                    continue;
                }
                let (disk, works, hands) = (folders(), Works::default(), Arc::<Hands>::default());
                let page = page_with(disk.clone(), album, &docs, *grid, works.clone(), hands.clone());
                let mut s = Scene { gfx, t, size: *size, scale: *scale, page, st: State::default(), work: works, hands, disk };
                s.paint();
                work(&mut s);
                s.paint();
                album.wait();
                let px = paint(gfx, &s.t, &mut s.page, &mut s.st, *size, *scale)?;
                let name = format!("files-{what}-{theme}-{:.0}.png", scale * 100.0);
                png(&to.join(name), (size.0 * scale).ceil() as u32, (size.1 * scale).ceil() as u32, &px)?;
            }
        }
    }
    Ok(())
}
/// Folders that every PC has, and one that is made here.
fn real(gfx: &Rc<Gfx>, scratch: &Path, to: &Path) -> Result<()> {
    let own = scratch.join("Harbour");
    std::fs::create_dir_all(own.join("Drawings")).expect("the folder can be made");
    let tints = [0x3f6fd8, 0xe0874a, 0x2f9e7a, 0xb0517f, 0x7a62d9, 0x4b93a8];
    for (i, name) in ["Boat with a red sail", "Crew at the pier", "Fog in the morning", "Lighthouse", "Old crane", "Rope", "Sunset 2", "Sunset 10"].iter().enumerate() {
        let (w, h) = [(1600, 1060), (1060, 1600), (1920, 1080), (800, 800), (2400, 600), (90, 60)][i % 6];
        let bytes = gfx.offscreen(w, h, 1.0, |p| photo(p, w as f32, h as f32, i, rgb(tints[i % tints.len()])))?;
        png(&own.join(format!("{name}.png")), w, h, &bytes)?;
    }
    for (name, text) in [("Notes.txt", "Tide at noon."), ("Old charts.zip", ""), ("Tide table.pdf", ""), ("Broken.jpg", "no picture"), ("Index.html", "<p>Harbour</p>"), ("Something.xyz", "")] {
        std::fs::write(own.join(name), text).expect("the file can be written");
    }
    std::fs::copy(r"C:\Windows\System32\charmap.exe", own.join("Characters.exe")).expect("the file can be written");
    let own = own.to_str().expect("a plain path").to_owned();
    for (what, at, grid, dark, scale) in [
        ("windows-list", r"C:\Windows", false, true, 1.0),
        ("windows-list-150", r"C:\Windows", false, false, 1.5),
        ("windows-grid", r"C:\Windows", true, true, 1.5),
        ("system32-list", r"C:\Windows\System32", false, false, 1.0),
        ("system32-end", r"C:\Windows\System32", false, true, 1.5),
        ("system32-grid", r"C:\Windows\System32", true, false, 1.0),
        ("pictures-list", &own, false, true, 1.5),
        ("pictures-grid", &own, true, true, 1.0),
        ("pictures-grid-150", &own, true, false, 1.5),
    ] {
        let icons = Arc::new(pictures::Real::new(Arc::new(|| {})));
        let from = icons.clone();
        let shared = Shared::new(None, |_| Parts { disk: Arc::new(disk::Real::new()), places: Arc::new(Fixed::some()), pictures: Box::new(move |_| from.clone()), work: Arc::new(Works::default()) });
        shared.keep(|k| k.grid = grid);
        let mut page = Page::new(shared, Arc::default(), Arc::new(Hands::default()), Place::Folder(at.into()));
        let (mut st, t, size) = (State::default(), Tokens::new(dark, rgb(0x8b7cff)), keep::SIZE);
        let end = Instant::now() + Duration::from_secs(60);
        let mut calm = 0;
        let mut px = vec![];
        // Until the folder is there, and then all icons near the view.
        while calm < 3 && Instant::now() < end {
            px = paint(gfx, &t, &mut page, &mut st, size, scale)?;
            if what == "system32-end" && calm == 0 {
                st.scroll_to(page.list(), 60_000.0);
            }
            calm = if page.on_view().how == How::Ready && icons.quiet() { calm + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(20));
        }
        if calm < 3 {
            println!("{what}: not everything came");
        }
        println!("{what}: {} items, pictures {} KB, the process {} MB", page.on_view().count(), icons.bytes() >> 10, memory());
        png(&to.join(format!("real-{what}.png")), (size.0 * scale).ceil() as u32, (size.1 * scale).ceil() as u32, &px)?;
    }
    Ok(())
}
fn view(page: &mut Page, ui: &mut Ui<Do>, size: (f32, f32)) {
    let title = page.title().unwrap_or_default();
    let area = title_area(ui, size, &title, &Options::default().words, false, true);
    page.view(ui, area)
}
fn ms() -> u64 {
    now() / 10_000
}
fn paint(gfx: &Rc<Gfx>, t: &Tokens, page: &mut Page, st: &mut State, size: (f32, f32), scale: f32) -> Result<Vec<u8>> {
    page.before(st, Handle::default());
    let dark = t.palette.dark;
    offscreen::picture(gfx, t, st, size, scale, ms(), &|p| wall(p, dark), &mut |ui| view(page, ui, size)).map(|p| p.0)
}
fn wall(p: &mut Painter, dark: bool) {
    let a: Rect = p.area();
    let (one, two) = if dark { (rgb(0x23304f), rgb(0x5a3a63)) } else { (rgb(0xcfe0f4), rgb(0xf1dccb)) };
    p.fill_gradient(a, 0.0, &[(0.0, one), (1.0, two)], false);
}

fn png(to: &Path, w: u32, h: u32, bgra: &[u8]) -> Result<()> {
    // SAFETY: the pixels are as many as is said, and everything lives through the calls.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s.cast::<windows::Win32::System::Com::IStream>()?, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat32bppBGRA.clone())?;
        frame.WritePixels(h, w * 4, bgra)?;
        frame.Commit()?;
        e.Commit()?;
    }
    println!("{}", to.display());
    Ok(())
}

/// Bytes that belong to this program alone, in MB.
fn memory() -> usize {
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    // SAFETY: the room is as large as is said.
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, size_of_val(&m) as u32);
    }
    m.PrivateUsage >> 20
}
fn rest_for(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        // SAFETY: the messages of this thread.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// The same as in the window, down to the compositor, but nothing is on a screen.
fn measure(album: &Arc<Album>) -> Result<()> {
    let t = Tokens::new(true, rgb(0x8b7cff));
    let disk = Folders::default();
    let n = now();
    disk.put(r"C:\Large", (0..100_000).map(|i| item(&format!("Picture of the harbour {i:06}.{}", ENDINGS[i as usize % ENDINGS.len()]), i * 977, n - i * 10_000_000_000)).collect());
    let ms_of = |d: Duration| d.as_secs_f32() * 1000.0;
    for (grid, step) in [(false, 60.0), (false, 700.0), (false, 40_000.0), (true, 60.0), (true, 700.0), (true, 40_000.0)] {
        let before = memory();
        let gfx = Gfx::new()?;
        let mut page = page(disk.clone(), album, r"C:\Large", grid);
        let (mut stage, mut st) = (Stage::new(&gfx)?, State::default());
        stage.resize(keep::SIZE, 1.5, 8.0)?;
        let paint = |page: &mut Page, st: &mut State, stage: &mut Stage| -> Result<Duration> {
            let start = Instant::now();
            page.before(st, Handle::default());
            stage.paint(&t, false, st, ms(), &mut |ui| view(page, ui, keep::SIZE))?;
            Ok(start.elapsed())
        };
        let first = paint(&mut page, &mut st, &mut stage)?;
        let list = page.list();
        let mut took = vec![];
        for i in 0..150 {
            st.scroll_to(list, i as f32 * step);
            took.push(paint(&mut page, &mut st, &mut stage)?);
            rest_for(Duration::from_millis(8));
        }
        took.sort();
        let sum: Duration = took.iter().sum();
        println!(
            "{} by {step} units: the first in {:.0} ms, then {:.1} ms each, {:.1} ms for 95 of 100, {:.1} ms at worst; {before} -> {} MB",
            if grid { "grid" } else { "list" },
            ms_of(first),
            ms_of(sum) / took.len() as f32,
            ms_of(took[took.len() * 95 / 100]),
            ms_of(took[took.len() - 1]),
            memory()
        );
        // One that is new, while the window is in the middle of it.
        disk.change(r"C:\Large", |a| a.push(item("New.txt", 1, n)));
        println!("   one more file: {:.0} ms", ms_of(paint(&mut page, &mut st, &mut stage)?));
        drop((stage, st, page, gfx));
        rest_for(Duration::from_millis(200));
    }
    Ok(())
}
