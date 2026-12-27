//! Pictures in memory: only those near the view, read away from the drawing thread, and never more than a limit. The window says in
//! every pass which ones it wants, the nearest first. What nobody wants any more is not even begun.
use crate::lock;
use mantel_kit::compose::Bitmap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, GENERIC_READ};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

/// What all pictures may take together, the copy that the drawing makes of each included.
pub const LIMIT: usize = 96 << 20;
/// Two, so that one large file does not hold up all the small ones.
const THREADS: usize = 2;

/// One picture for one place.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub key: u64,
    /// Alone in the window, and not one of many.
    pub large: bool,
    pub path: PathBuf,
    /// A small picture of it that will do.
    pub thumb: Option<PathBuf>,
    /// It should fill this many pixels, or fit into them.
    pub w: u32,
    pub h: u32,
    pub fill: bool,
}
type Place = (u64, bool);
impl Want {
    fn place(&self) -> Place {
        (self.key, self.large)
    }
    /// What is read for this one will also do for a place of that size.
    fn does_for(&self, other: &Want) -> bool {
        self.place() == other.place() && self.w >= other.w && self.h >= other.h
    }
    /// Pixels that are at most needed for a picture of this size.
    pub fn size(&self, w: u32, h: u32) -> (u32, u32) {
        let (kw, kh) = (self.w as f64 / w.max(1) as f64, self.h as f64 / h.max(1) as f64);
        // A long strip that should fill a place would be many times as large as that, so there is an end to it.
        let k = if self.fill { kw.max(kh).min(kw.min(kh) * 2.0) } else { kw.min(kh) }.min(1.0);
        (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
    }
}

/// Premultiplied BGRA.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Got {
    Picture(Pixels),
    /// The file is not there any more.
    Gone,
    /// It is there, but no picture this can read.
    Unreadable,
}
pub type Read = dyn Fn(&Want) -> Got + Send + Sync;

#[derive(Default)]
struct Desk {
    /// The next one is the last.
    todo: Vec<Want>,
    /// Being read, never two for the same place: the smaller one could otherwise come last and stay.
    busy: Vec<Want>,
    done: Vec<(Want, Got)>,
    over: bool,
}
struct Shared {
    desk: Mutex<Desk>,
    more: Condvar,
    /// The window knows that something is done, and has not looked yet.
    told: AtomicBool,
}

struct Kept {
    /// `None`: it cannot be read, and is not tried again.
    picture: Option<Rc<Bitmap>>,
    w: u32,
    h: u32,
    /// When it was last wanted.
    turn: u64,
}
impl Kept {
    fn bytes(&self) -> usize {
        self.picture.as_ref().map_or(0, |b| cost(b.w, b.h))
    }
}
fn cost(w: u32, h: u32) -> usize {
    w as usize * h as usize * 8
}

pub struct Loader {
    shared: Arc<Shared>,
    kept: HashMap<Place, Kept>,
    turn: u64,
    limit: usize,
}

impl Loader {
    /// `tell` is called from another thread when there is something for [`Loader::take`], and only once until that has been called.
    pub fn new(limit: usize, read: Arc<Read>, tell: Arc<dyn Fn() + Send + Sync>) -> Loader {
        let shared = Arc::new(Shared { desk: Default::default(), more: Condvar::new(), told: AtomicBool::new(false) });
        for _ in 0..THREADS {
            let (shared, read, tell) = (shared.clone(), read.clone(), tell.clone());
            std::thread::spawn(move || work(&shared, &*read, &*tell));
        }
        Loader { shared, kept: HashMap::new(), turn: 0, limit }
    }
    /// How large pictures may be when this many are wanted at once, as a part of what one would like.
    pub fn share(&self, many: usize, w: u32, h: u32) -> f32 {
        // A little more than one place, because hardly any picture has just its shape.
        let all = many as f32 * cost(w, h) as f32 * 1.4;
        (self.limit as f32 * 0.8 / all.max(1.0)).sqrt().min(1.0)
    }
    /// All that is near the view now, the nearest first. Everything else may be forgotten.
    pub fn want(&mut self, all: Vec<Want>) {
        self.turn += 1;
        let mut new = vec![];
        for w in all {
            match self.kept.get_mut(&w.place()) {
                Some(k) => {
                    k.turn = self.turn;
                    // One for a smaller place is shown until the right one is there.
                    if (k.w, k.h) != (w.w, w.h) && (k.w < w.w || k.h < w.h) && k.picture.is_some() {
                        new.push(w);
                    }
                }
                None => new.push(w),
            }
        }
        let mut d = lock(&self.shared.desk);
        // A place that has grown since its reading began is read again after that. The window does not ask a second time.
        new.retain(|w| !d.busy.iter().chain(d.done.iter().map(|(x, _)| x)).any(|x| x.does_for(w)));
        new.reverse();
        d.todo = new;
        if !d.todo.is_empty() {
            self.shared.more.notify_all();
        }
    }
    /// Take in what has been read. Returns the files that are gone.
    pub fn take(&mut self) -> Vec<u64> {
        self.shared.told.store(false, Ordering::Release);
        let done = std::mem::take(&mut lock(&self.shared.desk).done);
        let mut gone = vec![];
        for (w, got) in done {
            let picture = match got {
                Got::Picture(p) => Some(Bitmap::new(p.w, p.h, p.bgra)),
                Got::Unreadable => None,
                Got::Gone => {
                    gone.push(w.key);
                    continue;
                }
            };
            self.kept.insert(w.place(), Kept { picture, w: w.w, h: w.h, turn: self.turn });
        }
        self.trim();
        gone
    }
    fn trim(&mut self) {
        let mut all = self.bytes();
        if all <= self.limit {
            return;
        }
        let mut old: Vec<(u64, Place)> = self.kept.iter().map(|(p, k)| (k.turn, *p)).collect();
        old.sort_unstable();
        for (_, p) in old {
            if all <= self.limit {
                break;
            }
            all -= self.kept.remove(&p).map_or(0, |k| k.bytes());
        }
    }
    pub fn bytes(&self) -> usize {
        self.kept.values().map(Kept::bytes).sum()
    }
    pub fn picture(&self, key: u64, large: bool) -> Option<Rc<Bitmap>> {
        self.kept.get(&(key, large))?.picture.clone()
    }
    /// It was tried, and there is no picture in it.
    pub fn unreadable(&self, key: u64, large: bool) -> bool {
        self.kept.get(&(key, large)).is_some_and(|k| k.picture.is_none())
    }
    /// Nothing is being read or waits for it.
    pub fn idle(&self) -> bool {
        let d = lock(&self.shared.desk);
        d.todo.is_empty() && d.busy.is_empty() && d.done.is_empty()
    }
}
impl Drop for Loader {
    fn drop(&mut self) {
        let mut d = lock(&self.shared.desk);
        d.todo.clear();
        d.over = true;
        self.shared.more.notify_all();
    }
}

fn work(s: &Shared, read: &Read, tell: &(dyn Fn() + Send + Sync)) {
    // SAFETY: matched below, on the same thread. Everything that uses it is gone by then.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let mut d = lock(&s.desk);
    while !d.over {
        let next = d.todo.iter().rposition(|w| d.busy.iter().all(|b| b.place() != w.place()));
        let Some(w) = next.map(|i| d.todo.remove(i)) else {
            d = s.more.wait(d).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        d.busy.push(w.clone());
        drop(d);
        // A file that brings the reading down must not take the thread along.
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&w))).unwrap_or(Got::Unreadable);
        d = lock(&s.desk);
        d.busy.retain(|b| b.place() != w.place());
        if !matches!(got, Got::Picture(_)) {
            // In a larger size it would be no better.
            d.todo.retain(|t| t.place() != w.place());
        }
        d.done.push((w, got));
        if !d.over && !s.told.swap(true, Ordering::AcqRel) {
            drop(d);
            tell();
            d = lock(&s.desk);
        }
    }
    drop(d);
    if com {
        unsafe { CoUninitialize() };
    }
}

/// From the disk: the small picture if that will do, or else the file itself.
pub fn read(w: &Want) -> Got {
    // Only this says for certain that it is gone. A drive that does not answer says something else.
    if let Err(e) = std::fs::metadata(&w.path) {
        let no = |c: windows::Win32::Foundation::WIN32_ERROR| e.raw_os_error() == Some(c.0 as i32);
        return if no(ERROR_FILE_NOT_FOUND) || no(ERROR_PATH_NOT_FOUND) { Got::Gone } else { Got::Unreadable };
    }
    let small = w.thumb.as_deref().and_then(|t| decode(t, w).ok());
    match small.map_or_else(|| decode(&w.path, w), Ok) {
        Ok(p) => Got::Picture(p),
        Err(_) => Got::Unreadable,
    }
}
fn decode(path: &Path, want: &Want) -> Result<Pixels> {
    // SAFETY: the buffer is as large as said.
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = d.GetFrame(0)?;
        let (mut sw, mut sh) = (0, 0);
        frame.GetSize(&mut sw, &mut sh)?;
        let (w, h) = want.size(sw, sh);
        let c = f.CreateFormatConverter()?;
        // Scaled first, so that a large file is never in memory as a whole if its format allows that.
        if (w, h) == (sw, sh) {
            c.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        } else {
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            c.Initialize(&s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        }
        let mut bgra = vec![0; w as usize * 4 * h as usize];
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Pixels { w, h, bgra })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    const LONG: Duration = Duration::from_secs(10);

    fn want(key: u64) -> Want {
        Want { key, large: false, path: format!("{key}").into(), thumb: None, w: 100, h: 100, fill: true }
    }
    fn picture() -> Got {
        Got::Picture(Pixels { w: 100, h: 100, bgra: vec![0; 40_000] })
    }
    fn loader(limit: usize, read: impl Fn(&Want) -> Got + Send + Sync + 'static) -> (Loader, Receiver<()>) {
        let (to, from) = channel();
        let to = Mutex::new(to);
        (
            Loader::new(
                limit,
                Arc::new(read),
                Arc::new(move || {
                    let _ = lock(&to).send(());
                }),
            ),
            from,
        )
    }
    fn all(l: &mut Loader, told: &Receiver<()>) -> Vec<u64> {
        let mut gone = vec![];
        while !l.idle() {
            let _ = told.recv_timeout(Duration::from_millis(20));
            gone.extend(l.take());
        }
        gone
    }

    #[test]
    fn what_is_no_longer_near_the_view_is_not_read() {
        let read = Arc::new(Mutex::new(vec![]));
        let (go, gate) = channel::<()>();
        let (seen, gate) = (read.clone(), Mutex::new(gate));
        let (mut l, told) = loader(LIMIT, move |w| {
            lock(&seen).push(w.key);
            let _ = lock(&gate).recv_timeout(LONG);
            picture()
        });
        l.want((0..1000).map(want).collect());
        while lock(&read).len() < 2 {
            std::thread::yield_now();
        }
        // Scrolled far away while the first two are being read.
        l.want((5000..5010).map(want).collect());
        (0..12).for_each(|_| go.send(()).unwrap());
        all(&mut l, &told);
        let mut read = lock(&read).clone();
        read.sort();
        assert_eq!(read, [0, 1].into_iter().chain(5000..5010).collect::<Vec<_>>(), "the nearest first, and nothing in vain");
        assert!(l.picture(5009, false).is_some() && l.picture(700, false).is_none());
    }
    #[test]
    fn pictures_stay_within_the_limit_and_the_nearest_stay_longest() {
        // Room for twenty.
        let (mut l, told) = loader(20 * 80_000, |_| picture());
        for from in (0..200).step_by(5) {
            l.want((from..from + 10).map(want).collect());
            all(&mut l, &told);
            assert!(l.bytes() <= 20 * 80_000);
            assert!((from..from + 10).all(|k| l.picture(k, false).is_some()), "all that is near");
        }
        assert!(l.picture(190, false).is_some() && l.picture(0, false).is_none());
        // So many that they do not fit are made smaller instead.
        let k = l.share(500, 100, 100);
        assert!(500.0 * 80_000.0 * k * k <= 20.0 * 80_000.0 && l.share(5, 100, 100) == 1.0);
    }
    #[test]
    fn a_file_that_has_gone_is_told_and_one_that_cannot_be_read_is_not_tried_again() {
        let folder = std::env::temp_dir().join(format!("mantel-library-test-loader-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (bad, pic) = (folder.join("bad.png"), folder.join("small.bmp"));
        std::fs::write(&bad, "no picture").unwrap();
        // Two by one: red and blue.
        let mut bmp = b"BM".to_vec();
        for v in [62u32, 0, 54, 40, 2, 1, 24 << 16 | 1, 0, 8, 0, 0, 0, 0] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        std::fs::write(&pic, bmp).unwrap();
        let count = Arc::new(Mutex::new(0));
        let n = count.clone();
        let (mut l, told) = loader(LIMIT, move |w| {
            *lock(&n) += 1;
            read(w)
        });
        // A thumbnail that is missing or broken does no harm.
        let all_of = || vec![Want { path: folder.join("gone.png"), ..want(1) }, Want { path: bad.clone(), ..want(2) }, Want { path: pic.clone(), thumb: Some(folder.join("none.jpg")), ..want(3) }];
        l.want(all_of());
        assert_eq!(all(&mut l, &told), [1]);
        assert!(l.unreadable(2, false) && !l.unreadable(3, false));
        assert_eq!(l.picture(3, false).unwrap().bgra, [0, 0, 255, 255, 255, 0, 0, 255]);
        l.want(all_of().split_off(1));
        all(&mut l, &told);
        assert_eq!(*lock(&count), 3);
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn a_place_that_grows_while_its_file_is_read_gets_the_larger_picture() {
        let read = Arc::new(Mutex::new(vec![]));
        let (go, gate) = channel::<()>();
        let (seen, gate) = (read.clone(), Mutex::new(gate));
        let (mut l, told) = loader(LIMIT, move |w| {
            lock(&seen).push((w.key, w.w));
            let _ = lock(&gate).recv_timeout(LONG);
            if w.key == 2 {
                return Got::Unreadable;
            }
            Got::Picture(Pixels { w: w.w, h: w.h, bgra: vec![0; w.w as usize * w.h as usize * 4] })
        });
        let sized = |key, s| Want { w: s, h: s, ..want(key) };
        l.want(vec![sized(1, 100), sized(2, 100)]);
        while lock(&read).len() < 2 {
            std::thread::yield_now();
        }
        // Said once, as the window does.
        l.want(vec![sized(1, 800), sized(2, 800)]);
        (0..4).for_each(|_| go.send(()).unwrap());
        all(&mut l, &told);
        assert_eq!(l.picture(1, false).unwrap().w, 800);
        assert!(l.unreadable(2, false));
        let mut seen = lock(&read).clone();
        seen.sort();
        assert_eq!(seen, [(1, 100), (1, 800), (2, 100)], "what cannot be read is not tried again");
        // A smaller place needs nothing new.
        l.want(vec![sized(1, 300)]);
        assert!(l.idle());
    }
    #[test]
    fn a_picture_is_read_no_larger_than_its_place() {
        let w = Want { w: 300, h: 200, ..want(1) };
        assert_eq!(w.size(3000, 2000), (300, 200));
        assert_eq!(w.size(4000, 2000), (400, 200), "fills it");
        assert_eq!(w.size(100, 50), (100, 50), "never larger than it is");
        let (sw, sh) = w.size(800, 12_000);
        assert!(sw * sh <= 4 * 300 * 200, "{sw} x {sh}");
        assert_eq!(Want { fill: false, ..w }.size(4000, 2000), (300, 150));
    }
}
