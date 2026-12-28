//! The windows: each has a thread of its own, and nothing of it stays when it closes.
use crate::keep::{Kept, LEAST};
use crate::lock;
use crate::page::{Hands, Page};
use crate::seen::{Disk, Pictures, Place, Places, Told};
use crate::work::Work;
use mantel_kit::compose::Gfx;
use mantel_kit::window::{prepare_process, run, Handle, Options, Window};
use mantel_kit::{system, Key};
use mantel_protocol::phone::ToPhone;
use mantel_protocol::Look;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// What a window is made of besides itself. Icons and thumbnails are its own, because what is near the view is.
pub struct Parts {
    pub disk: Arc<dyn Disk>,
    pub places: Arc<dyn Places>,
    pub pictures: Box<dyn Fn(Told) -> Arc<dyn Pictures> + Send + Sync>,
    /// What is done to files, one for all windows.
    pub work: Arc<dyn Work>,
}

/// One window, as the threads that tell it something know it.
#[derive(Default)]
pub struct Slot {
    window: Mutex<Option<Handle>>,
    asked: AtomicBool,
}
impl Slot {
    /// Many of these before the next painting are one.
    pub fn repaint(&self) {
        // Before there is a window its first painting is still to come.
        if let Some(w) = *lock(&self.window) {
            if !self.asked.swap(true, SeqCst) {
                w.repaint();
            }
        }
    }
    pub fn painting(&self) {
        self.asked.store(false, SeqCst);
    }
}
#[derive(Default)]
struct All(Mutex<Vec<Arc<Slot>>>);

/// What was cut here last. It holds for as long as nothing else has come onto the clipboard.
pub struct Cut {
    pub paths: Vec<PathBuf>,
    /// The number of the clipboard with it.
    pub turn: u32,
}

/// What all windows share.
pub struct Shared {
    pub parts: Parts,
    pub phone: ToPhone,
    look: Mutex<Option<Look>>,
    kept: Mutex<Kept>,
    /// Where that is written. Held while it is.
    file: Mutex<Option<PathBuf>>,
    cut: Mutex<Option<Arc<Cut>>>,
    /// Files are being pulled out of one of the windows.
    pub pulling: AtomicBool,
    all: Arc<All>,
}
impl Shared {
    /// `file` is where it is remembered how a window looked; without it nothing is.
    pub fn new(file: Option<PathBuf>, make: impl FnOnce(Told) -> Parts) -> Arc<Shared> {
        let all = Arc::<All>::default();
        let told = all.clone();
        let parts = make(Arc::new(move || lock(&told.0).iter().for_each(|s| s.repaint())));
        let kept = file.as_deref().map_or_else(Kept::default, Kept::read);
        Arc::new(Shared { parts, phone: ToPhone::default(), look: Mutex::new(None), kept: Mutex::new(kept), file: Mutex::new(file), cut: Mutex::default(), pulling: AtomicBool::new(false), all })
    }
    pub fn kept(&self) -> Kept {
        *lock(&self.kept)
    }
    /// For the next window, and the next time.
    pub fn keep(self: &Arc<Self>, change: impl FnOnce(&mut Kept)) {
        let mut k = lock(&self.kept);
        let was = *k;
        change(&mut k);
        if *k != was {
            drop(k);
            let me = self.clone();
            std::thread::spawn(move || {
                let file = lock(&me.file);
                // Whatever is the latest by now, so the last one to write is right.
                if let Some(e) = file.as_ref().and_then(|f| me.kept().write(f).err()) {
                    eprintln!("The settings of the window could not be written: {e}");
                }
            });
        }
    }
    pub fn cut(&self) -> Option<Arc<Cut>> {
        lock(&self.cut).clone()
    }
    pub fn set_cut(&self, cut: Option<Cut>) {
        *lock(&self.cut) = cut.map(Arc::new);
        lock(&self.all.0).iter().for_each(|s| s.repaint());
    }
    /// How the bar looks now. None: as Windows says.
    pub fn look(&self, look: Option<Look>) {
        *lock(&self.look) = look;
        for s in lock(&self.all.0).iter() {
            if let Some(w) = *lock(&s.window) {
                w.look(look);
            }
        }
    }
    pub fn windows(&self) -> usize {
        lock(&self.all.0).len()
    }
}

/// A new window on this place, in front if Windows lets us.
pub fn open(shared: &Arc<Shared>, hands: Arc<dyn Hands>, place: Place) {
    let (shared, slot) = (shared.clone(), Arc::<Slot>::default());
    lock(&shared.all.0).push(slot.clone());
    std::thread::spawn(move || {
        if let Err(e) = show(&shared, &slot, hands, place) {
            eprintln!("The window could not be opened: {}", e.message());
        }
        lock(&shared.all.0).retain(|s| !Arc::ptr_eq(s, &slot));
    });
}
fn show(shared: &Arc<Shared>, slot: &Arc<Slot>, hands: Arc<dyn Hands>, place: Place) -> windows::core::Result<()> {
    prepare_process();
    let _drawing = system::prepare_thread()?;
    let gfx = Gfx::new()?;
    // A drive may have come since the last window.
    shared.parts.places.again();
    let look = *lock(&shared.look);
    let alts = vec![Key::Left, Key::Right, Key::Up, Key::Char('d')];
    let options = Options { title: "Files".into(), size: shared.kept().size, least: LEAST, look, alts, clipboard: true, ..Options::default() };
    let window = Window::new(&gfx, options, Page::new(shared.clone(), slot.clone(), hands, place))?;
    *lock(&slot.window) = Some(window.handle());
    if let Err(e) = window.take_files() {
        eprintln!("Files cannot be let go over the window: {}", e.message());
    }
    // The look may have changed since it was read.
    window.handle().look(*lock(&shared.look));
    window.show();
    let done = run();
    *lock(&slot.window) = None;
    done
}
