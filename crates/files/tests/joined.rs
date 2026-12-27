//! The window on folders of the disk, with everything as in the program but the window itself. Nothing is shown.
use mantel_files::made::Fixed;
use mantel_files::out::Told as Hands;
use mantel_files::page::{Do, Page};
use mantel_files::pictures::{Limits, Real};
use mantel_files::seen::*;
use mantel_files::window::{Parts, Shared};
use mantel_files::{disk, places};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::window::{App, Handle};
use mantel_kit::*;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("mantel-files-joined-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Desk {
    gfx: Rc<Gfx>,
    st: State,
    page: Page,
    pictures: Arc<Real>,
    _drawing: system::Drawing,
}
impl Desk {
    fn new(at: &Path) -> Desk {
        let drawing = system::prepare_thread().unwrap();
        let pictures = Arc::new(Real::with(env!("CARGO_BIN_EXE_mantel-files").into(), vec![], Limits::default(), Arc::new(|| {})));
        let p = pictures.clone();
        let shared = Shared::new(None, |_| Parts {
            disk: Arc::new(disk::Real::new()),
            places: Arc::new(Fixed::some()),
            pictures: Box::new(move |_| p.clone()),
            work: Arc::new(mantel_files::made::Works::default()),
        });
        let page = Page::new(shared, Arc::default(), Arc::new(Hands::default()), Place::Folder(at.into()));
        Desk { gfx: Gfx::new().unwrap(), st: State::default(), page, pictures, _drawing: drawing }
    }
    fn paint(&mut self) {
        self.page.before(&mut self.st, Handle::default());
        let (t, page) = (Tokens::new(true, rgb(0x8b7cff)), &mut self.page);
        offscreen::record(&self.gfx, &t, &mut self.st, 0, &mut |ui| page.view(ui, rect(0.0, 40.0, 900.0, 520.0))).unwrap();
    }
    fn until(&mut self, what: &str, is: impl Fn(&Page) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.paint();
            if is(&self.page) {
                return;
            }
            assert!(Instant::now() < end, "{what}: {:?}, {} items, {:?}", self.page.on_view().how, self.page.on_view().count(), self.page.title());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn go(&mut self, to: &Path) {
        let value = Some(Value::Text(to.to_str().unwrap().into()));
        self.page.act(Act { id: "path".into(), action: Do::Path, value }, &mut self.st, Handle::default());
    }
}
fn is(p: &Page, folder: &Path, count: usize) -> bool {
    let v = p.on_view();
    v.how == How::Ready && v.folder() == Some(folder) && v.count() == count
}

#[test]
fn a_window_follows_what_happens_on_the_disk() {
    let s = Scratch::new("follows");
    let (top, sub) = (&s.0, s.0.join("Harbour"));
    std::fs::create_dir(&sub).unwrap();
    for i in [10, 9, 1] {
        std::fs::write(sub.join(format!("boat {i}.txt")), "x").unwrap();
    }
    let mut d = Desk::new(&sub);
    d.until("the folder", |p| is(p, &sub, 3));
    let names: Vec<_> = (0..3).map(|i| d.page.on_view().item(i).name.to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["boat 1.txt", "boat 9.txt", "boat 10.txt"]);
    std::fs::write(sub.join("crew.txt"), "x").unwrap();
    d.until("one more", |p| is(p, &sub, 4));
    d.page.act(Act { id: "sort".into(), action: Do::Sort(By::Name), value: None }, &mut d.st, Handle::default());
    d.until("the other way round", |p| p.on_view().item(0).name == "crew.txt");
    // It goes while it is open.
    std::fs::remove_dir_all(&sub).unwrap();
    d.until("the one above", |p| is(p, top, 0));
    // A path that is a file, and one that is nothing at all.
    let one = top.join("one.txt");
    std::fs::write(&one, "x").unwrap();
    d.until("the file", |p| is(p, top, 1));
    d.go(Path::new(r"C:\Windows\System32\drivers\etc\hosts"));
    d.until("the folder of the file", |p| p.on_view().how == How::Ready && p.on_view().folder() == Some(Path::new(r"C:\Windows\System32\drivers\etc")));
    d.go(&top.join("nothing"));
    d.until("back again", |p| p.on_view().how == How::Ready && p.on_view().folder() == Some(Path::new(r"C:\Windows\System32\drivers\etc")) && p.title().as_deref() == Some("etc"));
}
#[test]
fn icons_of_windows_come_into_the_window() {
    let s = Scratch::new("icons");
    std::fs::create_dir(s.0.join("Drawings")).unwrap();
    std::fs::write(s.0.join("a.zip"), "x").unwrap();
    let mut d = Desk::new(&s.0);
    d.until("the folder", |p| is(p, &s.0, 2));
    let end = Instant::now() + Duration::from_secs(30);
    while d.pictures.bytes() == 0 || !d.pictures.quiet() {
        assert!(Instant::now() < end, "no icons");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(d.pictures.bytes() > 2 * 16 * 16 * 4, "{}", d.pictures.bytes());
}
#[test]
fn the_places_of_this_pc_are_a_start_page() {
    let drawing = system::prepare_thread().unwrap();
    let shared = Shared::new(None, |told| Parts {
        disk: Arc::new(disk::Real::new()),
        places: Arc::new(places::Real::new(told)),
        pictures: Box::new(|_| Arc::new(mantel_files::made::Blind)),
        work: Arc::new(mantel_files::made::Works::default()),
    });
    let page = Page::new(shared.clone(), Arc::default(), Arc::new(Hands::default()), Place::Start);
    let mut d = Desk { gfx: Gfx::new().unwrap(), st: State::default(), page, pictures: Arc::new(Real::new(Arc::new(|| {}))), _drawing: drawing };
    let end = Instant::now() + Duration::from_secs(20);
    while !shared.parts.places.all().iter().any(|s| s.path == Path::new(r"C:\")) {
        assert!(Instant::now() < end, "no drive C");
        std::thread::sleep(Duration::from_millis(5));
    }
    d.until("the start page", |p| p.on_view().place == Place::Start);
}
