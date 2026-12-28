//! A page of HTML from a module, such as a mail, shown by the browser that is part of Windows (WebView2) as a picture among the bar's own.
//!
//! The page is hostile. It runs no script, gets no input and reaches nobody: whatever it asks for is answered here or refused. What it looks
//! like, and what its answers are worth, is decided in [`smooth_core::page`].
//!
//! # For the bar
//!
//! One [`Web`] for as long as the bar runs. Nothing is started before the first [`Web::show`]. All calls and all answers are on the thread of
//! the interface, which needs a message loop, an apartment (`OleInitialize`) and a dispatcher queue, as the bar has them.
//!
//! 1. [`Web::new`] with a folder of its own and a `wake` that makes the message loop turn once more.
//! 2. [`Web::show`] with the HTML and a [`Place`]. The answer comes later. When the person wants pictures from the web, the same again.
//! 3. In every turn of the loop: [`Web::tell`] until it is `None`. Wake up at [`Web::due`] as well.
//! 4. [`Told::Look`] says how high the page is and where its links are. From then on it can be seen in the place. It may come again when
//!    pictures have come: where the links are has changed then too. [`Told::Picture`] wants an [`Web::answer`], in any order and however late,
//!    also when there is none. [`Told::Failed`]: show the text.
//! 5. [`Web::seen`] when the panel closes or opens again. [`Web::close`] before the window of the place goes. [`Web::end`] when the bar ends.
//!
//! Every callback of the browser only puts something in a list, so nothing here ever calls back into the bar but `wake`.
use crate::util::{hwnd, take};
use smooth_core::page::{self, Album, Look, LOW, MAX_ASKS, MAX_HIGH, SITE};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::Result;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector2;

/// The browser cannot find a single computer: no names, no proxy. Everything it needs comes from here. It also keeps Edge from calling home.
/// Without it nothing is loaded either (the tests run that way too), but the browser gets a connection ready before it asks us whether it may
/// go somewhere: for the name of our own pages, and for whoever a link leads to, should a click ever get through to one.
/// Microsoft does not promise that these words will always work. A click is kept away by the page being inert and never getting any input.
#[doc(hidden)]
pub const NOBODY: &str = "--host-resolver-rules=\"MAP * ~NOTFOUND\" --no-proxy-server";
/// A browser that starts, and a page that loads, may take this long.
const START: Duration = Duration::from_secs(8);
const LOAD: Duration = Duration::from_secs(5);
/// Out of sight for this long, and the browser ends.
const IDLE: Duration = Duration::from_secs(30);
/// After a picture was given to a page that is seen, it is measured again. All that come within this time count as one.
const SETTLE: Duration = Duration::from_millis(100);
/// A page of nothing but pictures without a size is looked at again and again until one is there, for so long. The module gives up sooner.
const LOOK_AGAIN: Duration = Duration::from_millis(250);
const WAIT: Duration = Duration::from_secs(12);
/// A browser that has failed twice in a row is left alone for so long.
const PAUSE: Duration = Duration::from_secs(300);

/// Where a page goes.
#[derive(Clone)]
pub struct Place {
    /// The window that gets the mouse there. It has to have been shown once, or nothing is painted.
    pub window: isize,
    /// The page becomes the topmost thing in it, from its upper left corner. Whoever has it clips and moves it.
    pub visual: ContainerVisual,
    /// Dots of one unit.
    pub scale: f32,
    /// In dots.
    pub wide: i32,
}

#[derive(Debug, PartialEq)]
pub enum Told {
    /// The page can be seen, and this is how it lies there. Again when pictures have made it higher.
    Look { page: u64, look: Look },
    /// It wants a picture, by the name the page has for it, such as `cid:logo`, or with the whole address of one on the
    /// web. It is what the page wrote, so it is not to be trusted. Answer with [`Web::answer`] and this `ask`.
    Picture { page: u64, ask: u64, name: String },
    /// Show the text instead, for as long as the mail is open. Told once. `why` is for a log, and has nothing of the page in it.
    Failed { page: u64, why: &'static str },
}

/// What the callbacks put in the list. The first number tells whether it still matters: views and pages come and go in between.
enum Step {
    Browser(Result<ICoreWebView2Environment>),
    /// Edge was updated. The one we have goes on with the old version.
    Newer,
    View(u64, Result<ICoreWebView2CompositionController>),
    /// The page was told that it is light here.
    Light(u64),
    Ready(u64),
    /// With its pictures.
    Whole(u64, bool),
    Measured(u64, Option<String>),
    Painted(u64),
    Asked(u64, String, ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral),
    Died(u64),
}
struct List {
    steps: RefCell<VecDeque<Step>>,
    wake: Box<dyn Fn()>,
}
impl List {
    fn put(&self, s: Step) {
        self.steps.borrow_mut().push_back(s);
        (self.wake)();
    }
}

/// What the callbacks of a view have to know of the page.
#[derive(Default)]
struct Now {
    page: Cell<u64>,
    /// Taken when it is asked for the first time.
    html: RefCell<Vec<u8>>,
    /// We have just sent it to this page. Nobody else sends it anywhere.
    going: Cell<bool>,
    navigation: Cell<u64>,
    asks: Cell<u32>,
    /// It may ask for pictures from the web.
    web: Cell<bool>,
}

struct View {
    comp: ICoreWebView2CompositionController,
    ctrl: ICoreWebView2Controller,
    core: ICoreWebView2,
    visual: ContainerVisual,
    window: isize,
    scale: f32,
    now: Rc<Now>,
    light: bool,
    /// Its browser, to know when it is gone.
    process: Option<Process>,
    browser: u32,
}
struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: opened by us, closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The page that is shown or on its way.
struct Page {
    number: u64,
    place: Place,
    web: bool,
    /// Until it is loaded.
    html: Option<Vec<u8>>,
    loaded: bool,
    look: Option<Look>,
    /// It has been told.
    shown: bool,
    /// Whole before it could be seen, so it is measured again right after.
    whole: bool,
    /// Since when there is nothing to see but pictures on their way.
    waits: Option<Instant>,
    /// Pictures that were given to it.
    pictures: u32,
    album: Album,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    TooLong,
    Idle,
    Measure,
}

/// How often the browser itself has failed. What lies in a page does not count: anybody can send one that fails.
#[derive(Default)]
struct Trouble {
    /// This computer has none.
    none: bool,
    times: u32,
    last: Option<Instant>,
}
impl Trouble {
    fn stops(&self, now: Instant) -> bool {
        self.none || self.times >= 2 && self.recent(now)
    }
    fn recent(&self, now: Instant) -> bool {
        self.last.is_some_and(|l| now.saturating_duration_since(l) < PAUSE)
    }
    fn add(&mut self, now: Instant) {
        self.times = if self.recent(now) { self.times + 1 } else { 1 };
        self.last = Some(now);
    }
}

/// See the top of this file.
pub struct Web {
    folder: PathBuf,
    arguments: String,
    list: Rc<List>,
    browser: Option<ICoreWebView2Environment>,
    /// There is a newer version than the one it has.
    old: bool,
    /// Asked for, and not there yet: a browser, and the number of the view.
    starting: bool,
    making: Option<u64>,
    views: u64,
    view: Option<View>,
    /// The browser of the last view.
    last: Option<Process>,
    page: Option<Page>,
    pages: u64,
    asks: HashMap<u64, (ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral)>,
    asked: u64,
    told: VecDeque<Told>,
    due: Option<(Instant, What)>,
    trouble: Trouble,
}

impl Web {
    /// Starts nothing. What a bar that ended hard has left in the folder is removed. `wake` is called from inside callbacks: it only makes the
    /// message loop turn once more.
    pub fn new(folder: PathBuf, wake: impl Fn() + 'static) -> Web {
        Web::with(folder, wake, NOBODY)
    }
    /// With other words for the browser, to test the walls without this one.
    #[doc(hidden)]
    pub fn with(folder: PathBuf, wake: impl Fn() + 'static, arguments: &str) -> Web {
        remove(&folder, Duration::ZERO);
        Web {
            folder,
            arguments: arguments.into(),
            list: Rc::new(List { steps: Default::default(), wake: Box::new(wake) }),
            browser: None,
            old: false,
            starting: false,
            making: None,
            views: 0,
            view: None,
            last: None,
            page: None,
            pages: 0,
            asks: HashMap::new(),
            asked: 0,
            told: VecDeque::new(),
            due: None,
            trouble: Trouble::default(),
        }
    }

    /// Shows a page there instead of the one before, and gives its number. None: there is no browser now (see [`Web::none`]), or the page
    /// is too large (see [`page::fits`]). Nothing has to be said.
    ///
    /// With `web` the page may have pictures from the web. The browser does not fetch them either: each one is a [`Told::Picture`].
    pub fn show(&mut self, place: Place, html: &str, web: bool) -> Option<u64> {
        self.leave_page();
        if self.none() || !page::fits(html) || place.wide < 1 || !(0.5..=8.0).contains(&place.scale) {
            return None;
        }
        self.pages += 1;
        let number = self.pages;
        if self.view.as_ref().is_some_and(|v| v.window != place.window || v.scale != place.scale) {
            self.close_view();
        }
        self.page =
            Some(Page { number, place, web, html: Some(page::harmless(html).into_bytes()), loaded: false, look: None, shown: false, whole: false, waits: None, pictures: 0, album: Album::default() });
        self.due = Some((Instant::now() + START, What::TooLong));
        self.go_on();
        Some(number)
    }

    /// This computer has no browser, or it has just failed twice in a row and is left alone for some minutes. No page would be shown now.
    pub fn none(&self) -> bool {
        self.trouble.stops(Instant::now())
    }

    /// The picture that was asked for, or that there is none. It is looked at here once more; what is no picture, or too much, is left out.
    pub fn answer(&mut self, ask: u64, picture: Option<&[u8]>) {
        let Some((args, deferral)) = self.asks.remove(&ask) else { return };
        let good = self.page.as_mut().and_then(|p| {
            let kind = p.album.add(picture?)?;
            p.pictures += 1;
            Some((picture?, kind))
        });
        // SAFETY: COM calls on the thread that made everything.
        unsafe {
            if let Some(b) = &self.browser {
                let _ = match good {
                    Some((bytes, kind)) => respond(b, &args, bytes, &format!("Content-Type: {kind}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store")),
                    None => refuse(b, &args),
                };
            }
            let _ = deferral.Complete();
        }
        if good.is_some() && self.due.is_none() && self.page.as_ref().is_some_and(|p| p.shown) {
            self.due = Some((Instant::now() + SETTLE, What::Measure));
        }
    }

    /// The next thing the bar has to know. To be asked in every turn of the message loop until there is none.
    pub fn tell(&mut self) -> Option<Told> {
        loop {
            if let Some(t) = self.told.pop_front() {
                return Some(t);
            }
            let step = self.list.steps.borrow_mut().pop_front();
            match step {
                Some(s) => self.step(s),
                None => match self.due.take_if(|d| d.0 <= Instant::now())?.1 {
                    // It has the page already, so it is there and works.
                    What::TooLong if self.page.as_ref().is_some_and(|p| p.html.is_none()) => self.fail("it took too long"),
                    What::TooLong => self.broke("the browser took too long"),
                    What::Idle => self.close(),
                    What::Measure => {
                        if let Some((p, shown)) = self.page.as_ref().map(|p| (p.number, p.shown)) {
                            self.due = (!shown).then(|| (Instant::now() + LOAD, What::TooLong));
                            self.measure(p, true);
                        }
                    }
                },
            }
        }
    }
    /// When [`Web::tell`] has something to do again although nothing wakes it.
    pub fn due(&self) -> Option<Instant> {
        self.due.map(|d| d.0)
    }

    /// Whether anybody can see the page. Out of sight it costs nothing at once, and after 30 seconds the browser ends. True if it is there
    /// again; false: there is none any more, or none yet that can be seen.
    pub fn seen(&mut self, yes: bool) -> bool {
        let shown = self.page.as_ref().is_some_and(|p| p.shown);
        if yes && !shown {
            return false;
        }
        if !shown {
            // Nobody waits for it any longer.
            self.leave_page();
        }
        if let Some(v) = &self.view {
            // SAFETY: as above.
            let _ = unsafe { v.ctrl.SetIsVisible(yes) };
            self.due = (!yes).then(|| (Instant::now() + IDLE, What::Idle));
        }
        yes
    }

    /// Ends the page at once, before the window it is in goes. The next one takes half a second longer.
    pub fn close(&mut self) {
        self.leave_page();
        self.close_view();
        // One that is on its way is closed when it comes.
        self.making = None;
        self.due = None;
        if std::mem::take(&mut self.old) {
            self.browser = None;
        }
    }

    /// Ends the browser and removes its folder. Waits for it, for two seconds at the most.
    pub fn end(mut self) {
        self.close();
        self.browser = None;
        let end = Instant::now() + Duration::from_secs(2);
        if let Some(p) = &self.last {
            // SAFETY: a process we have opened. The browser says goodbye through messages to this thread.
            unsafe {
                while WaitForSingleObject(p.0, 10) == WAIT_TIMEOUT && Instant::now() < end {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
            }
        }
        // The last of its processes lets go of the files a moment later.
        remove(&self.folder, end.saturating_duration_since(Instant::now()).max(Duration::from_millis(500)));
    }

    /// For tests: the browser itself.
    #[doc(hidden)]
    pub fn inside(&self) -> Option<(ICoreWebView2Environment, ICoreWebView2Controller, ICoreWebView2)> {
        Some((self.browser.clone()?, self.view.as_ref()?.ctrl.clone(), self.view.as_ref()?.core.clone()))
    }

    /// For tests: as if Edge had just been updated.
    #[doc(hidden)]
    pub fn updated(&self) {
        self.list.put(Step::Newer);
    }

    // ------------------------------------------------------------ steps

    fn step(&mut self, s: Step) {
        match s {
            Step::Browser(r) => {
                self.starting = false;
                match r {
                    Ok(b) => {
                        let list = self.list.clone();
                        let mut token = 0;
                        // SAFETY: as above. Without it the bar only learns later that there is a newer one.
                        let _ = unsafe {
                            b.add_NewBrowserVersionAvailable(
                                &NewBrowserVersionAvailableEventHandler::create(Box::new(move |_, _| {
                                    list.put(Step::Newer);
                                    Ok(())
                                })),
                                &mut token,
                            )
                        };
                        self.browser = Some(b);
                        self.go_on();
                    }
                    Err(e) => self.no_browser(&e),
                }
            }
            // A page that is open stays as it is. The next one has the new version, with whatever was mended in it.
            Step::Newer if self.view.is_none() && self.making.is_none() => self.browser = None,
            Step::Newer => self.old = true,
            Step::View(n, r) => {
                if self.making != Some(n) {
                    if let Ok(c) = r {
                        // SAFETY: nobody wants it any more.
                        unsafe {
                            let _ = c.cast::<ICoreWebView2Controller>().and_then(|c| c.Close());
                        }
                    }
                    return;
                }
                self.making = None;
                let made = r.and_then(|c| self.furnish(n, c));
                match made {
                    Ok(v) => {
                        self.view = Some(v);
                        self.go_on();
                    }
                    Err(_) => self.broke("no view"),
                }
            }
            Step::Light(n) => {
                if let Some(v) = self.view.as_mut().filter(|_| n == self.views) {
                    v.light = true;
                    self.go_on();
                }
            }
            Step::Ready(p) => {
                if let Some(page) = self.current(p).filter(|p| !p.loaded) {
                    page.loaded = true;
                    self.clicks_through();
                    self.measure(p, false);
                }
            }
            Step::Whole(p, good) => {
                let Some(page) = self.current(p) else { return };
                match (page.loaded, page.shown) {
                    (false, _) if !good => self.fail("it did not load"),
                    (_, false) => page.whole = true,
                    (_, true) if page.pictures > 0 => self.measure(p, true),
                    _ => {}
                }
            }
            Step::Measured(p, answer) => {
                let Some(page) = self.current(p) else { return };
                let (scale, wide) = (page.place.scale, page.place.wide);
                let first = page.look.is_none();
                let waits = first && answer.as_ref().is_some_and(|a| page::waits(a, wide as f32 / scale));
                let look = answer.and_then(|a| page::look(&a, wide as f32 / scale, MAX_HIGH as f32 / scale));
                match look {
                    Some(l) if first => {
                        page.look = Some(l);
                        if self.high().is_err() {
                            return self.fail("no room");
                        }
                        // It answers once it knows its new size.
                        let list = self.list.clone();
                        self.run("0", move |_| list.put(Step::Painted(p)));
                    }
                    Some(l) if page.look.as_ref() != Some(&l) => {
                        page.look = Some(l.clone());
                        let _ = self.high();
                        self.told.push_back(Told::Look { page: p, look: l });
                    }
                    None if waits && page.waits.get_or_insert_with(Instant::now).elapsed() < WAIT => self.due = Some((Instant::now() + LOOK_AGAIN, What::Measure)),
                    None if first => self.fail("its answer is odd, or there is nothing to see"),
                    // It is there already, and stays as it was.
                    _ => {}
                }
            }
            Step::Painted(p) => {
                let Some(page) = self.current(p).filter(|p| !p.shown) else { return };
                page.shown = true;
                let again = page.whole && page.pictures > 0;
                let Some(look) = page.look.clone() else { return };
                self.due = None;
                self.trouble = Trouble::default();
                if let Some(v) = &self.view {
                    let _ = v.visual.SetIsVisible(true);
                }
                self.clicks_through();
                self.told.push_back(Told::Look { page: p, look });
                if again {
                    self.measure(p, true);
                }
            }
            Step::Asked(p, name, args, deferral) => {
                self.asked += 1;
                self.asks.insert(self.asked, (args, deferral));
                match self.current(p) {
                    Some(_) => self.told.push_back(Told::Picture { page: p, ask: self.asked, name }),
                    None => self.answer(self.asked, None),
                }
            }
            Step::Died(n) => {
                if n == self.views && self.view.is_some() {
                    match self.page {
                        Some(_) => self.fail("its process ended"),
                        None => self.close(),
                    }
                }
            }
        }
    }
    /// Once the window of the browser is there, and again when the page is seen. It may have to wait for the browser, so not on this thread.
    fn clicks_through(&self) {
        if let Some(browser) = self.view.as_ref().map(|v| v.browser) {
            std::thread::spawn(move || let_clicks_through(browser));
        }
    }
    fn current(&mut self, page: u64) -> Option<&mut Page> {
        self.page.as_mut().filter(|p| p.number == page)
    }

    /// Whatever is missing for the page is asked for: the browser, the view, the page itself.
    fn go_on(&mut self) {
        let Some(place) = self.page.as_ref().filter(|p| p.html.is_some()).map(|p| p.place.clone()) else { return };
        let done = if self.browser.is_none() {
            self.start()
        } else if self.view.is_none() {
            self.make(&place)
        } else if self.view.as_ref().is_some_and(|v| v.light) {
            self.load()
        } else {
            Ok(())
        };
        if let Err(e) = done {
            match self.browser {
                None => self.no_browser(&e),
                Some(_) => self.broke("it could not be asked for"),
            }
        }
    }
    fn start(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.starting, true) {
            return Ok(());
        }
        // SAFETY: the options live through the call; the answer comes on this thread.
        unsafe {
            let o = CoreWebView2EnvironmentOptions::default();
            o.set_additional_browser_arguments(self.arguments.clone());
            o.set_exclusive_user_data_folder_access(true);
            // Without this a crash of the page is reported to Microsoft, and the page may be in the report.
            o.set_is_custom_crash_reporting_enabled(true);
            // Pictures within a mail. Without this the browser does not even ask for them.
            let cid = CoreWebView2CustomSchemeRegistration::new("cid".into());
            cid.set_allowed_origins(vec!["*".into()]);
            o.set_scheme_registrations(vec![Some(cid.into())]);
            let o: ICoreWebView2EnvironmentOptions = o.into();
            let list = self.list.clone();
            let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, b| {
                list.put(Step::Browser(r.and_then(|_| b.ok_or(E_POINTER.into()))));
                Ok(())
            }));
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(self.folder.as_os_str()), &o, &done).inspect_err(|_| self.starting = false)
        }
    }
    fn no_browser(&mut self, e: &windows::core::Error) {
        // Not to be tried again: it is not there.
        self.trouble.none |= e.code() == ERROR_FILE_NOT_FOUND.to_hresult();
        self.broke("no browser");
    }
    fn make(&mut self, place: &Place) -> Result<()> {
        if self.making.is_some() {
            return Ok(());
        }
        let Some(b) = &self.browser else { return Err(E_POINTER.into()) };
        self.views += 1;
        let n = self.views;
        self.making = Some(n);
        // SAFETY: as above.
        unsafe {
            let b: ICoreWebView2Environment10 = b.cast()?;
            let o = b.CreateCoreWebView2ControllerOptions()?;
            o.SetIsInPrivateModeEnabled(true)?;
            let list = self.list.clone();
            let done = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |r, c| {
                list.put(Step::View(n, r.and_then(|_| c.ok_or(E_POINTER.into()))));
                Ok(())
            }));
            b.CreateCoreWebView2CompositionControllerWithOptions(hwnd(place.window), &o, &done)
        }
    }

    /// Takes everything away from a new view that a page could use, and puts the walls around it. One that cannot be put up means no view.
    fn furnish(&self, n: u64, comp: ICoreWebView2CompositionController) -> Result<View> {
        // SAFETY: COM calls on the thread that made everything; every text lives through its call.
        unsafe {
            let ctrl: ICoreWebView2Controller = comp.cast()?;
            let close = Closes(Some(ctrl.clone()));
            // Nobody may be waiting for it any more.
            let (Some(browser), Some(page)) = (&self.browser, &self.page) else { return Err(E_ABORT.into()) };
            let core = ctrl.CoreWebView2()?;
            let visual = page.place.visual.Compositor()?.CreateContainerVisual()?;
            visual.SetIsVisible(false)?;
            comp.SetRootVisualTarget(&visual)?;
            let c3: ICoreWebView2Controller3 = ctrl.cast()?;
            c3.SetBoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS)?;
            c3.SetShouldDetectMonitorScaleChanges(false)?;
            c3.SetRasterizationScale(page.place.scale as f64)?;
            // Paper.
            c3.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 255, G: 255, B: 255 })?;
            ctrl.cast::<ICoreWebView2Controller4>()?.SetAllowExternalDrop(false)?;
            core.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;

            let s: ICoreWebView2Settings9 = core.Settings()?.cast()?;
            s.SetIsScriptEnabled(false)?;
            s.SetIsWebMessageEnabled(false)?;
            s.SetAreHostObjectsAllowed(false)?;
            s.SetAreDefaultScriptDialogsEnabled(false)?;
            s.SetAreDefaultContextMenusEnabled(false)?;
            s.SetAreDevToolsEnabled(false)?;
            s.SetIsStatusBarEnabled(false)?;
            s.SetIsZoomControlEnabled(false)?;
            s.SetIsBuiltInErrorPageEnabled(false)?;
            s.SetAreBrowserAcceleratorKeysEnabled(false)?;
            s.SetIsGeneralAutofillEnabled(false)?;
            s.SetIsPasswordAutosaveEnabled(false)?;
            s.SetIsPinchZoomEnabled(false)?;
            s.SetIsSwipeNavigationEnabled(false)?;
            s.SetIsNonClientRegionSupportEnabled(false)?;
            // It would ask Microsoft about addresses.
            s.SetIsReputationCheckingRequired(false)?;

            let now = Rc::new(Now::default());
            let mut token = 0;
            // The one page we have sent it to, and nothing else, by whatever way.
            let at = now.clone();
            core.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, a| {
                    let a = a.ok_or(E_POINTER)?;
                    let uri = text(|p| a.Uri(p));
                    if at.going.replace(false) && uri == address(at.page.get()) {
                        let mut id = 0;
                        a.NavigationId(&mut id)?;
                        at.navigation.set(id);
                        return Ok(());
                    }
                    a.SetCancel(true)
                })),
                &mut token,
            )?;
            core.add_FrameNavigationStarting(&NavigationStartingEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetCancel(true))), &mut token)?;
            core.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetHandled(true))), &mut token)?;
            core.add_PermissionRequested(&PermissionRequestedEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))), &mut token)?;
            core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, a| {
                    let a = a.ok_or(E_POINTER)?;
                    a.SetCancel(true)?;
                    a.SetHandled(true)
                })),
                &mut token,
            )?;
            core.cast::<ICoreWebView2_5>()?.add_ClientCertificateRequested(
                &ClientCertificateRequestedEventHandler::create(Box::new(|_, a| {
                    let a = a.ok_or(E_POINTER)?;
                    a.SetCancel(true)?;
                    a.SetHandled(true)
                })),
                &mut token,
            )?;
            core.cast::<ICoreWebView2_10>()?.add_BasicAuthenticationRequested(&BasicAuthenticationRequestedEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetCancel(true))), &mut token)?;
            core.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(&ContextMenuRequestedEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetHandled(true))), &mut token)?;
            core.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, a| a.ok_or(E_POINTER)?.SetCancel(true))), &mut token)?;

            // Everything is asked for here, from the page, from frames and from workers. The older way to say so leaves out frames.
            core.cast::<ICoreWebView2_22>()?.AddWebResourceRequestedFilterWithRequestSourceKinds(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL)?;
            let (at, b, list) = (now.clone(), browser.clone(), self.list.clone());
            core.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, a| {
                    let a = a.ok_or(E_POINTER)?;
                    let uri = a.Request().map(|r| text(|p| r.Uri(p))).unwrap_or_default();
                    let mut kind = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                    a.ResourceContext(&mut kind)?;
                    if uri == address(at.page.get()) && kind == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
                        return respond(&b, &a, &at.html.take(), &page::headers(at.web.get()));
                    }
                    if page::may_ask(&uri, at.web.get()) && kind == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE && at.asks.get() < MAX_ASKS {
                        at.asks.set(at.asks.get() + 1);
                        if let Ok(d) = a.GetDeferral() {
                            list.put(Step::Asked(at.page.get(), uri, a, d));
                            return Ok(());
                        }
                    }
                    refuse(&b, &a)
                })),
                &mut token,
            )?;

            let (at, list) = (now.clone(), self.list.clone());
            core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, a| {
                    let mut id = 0;
                    a.ok_or(E_POINTER)?.NavigationId(&mut id)?;
                    if id == at.navigation.get() {
                        list.put(Step::Ready(at.page.get()));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let (at, list) = (now.clone(), self.list.clone());
            core.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, a| {
                    let a = a.ok_or(E_POINTER)?;
                    let (mut id, mut good) = (0, BOOL(0));
                    a.NavigationId(&mut id)?;
                    a.IsSuccess(&mut good)?;
                    if id == at.navigation.get() {
                        list.put(Step::Whole(at.page.get(), good.as_bool()));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let list = self.list.clone();
            core.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, a| {
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    a.ok_or(E_POINTER)?.ProcessFailedKind(&mut kind)?;
                    // The page stays when one of the others ends, such as the one for graphics.
                    if matches!(
                        kind,
                        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
                    ) {
                        list.put(Step::Died(n));
                    }
                    Ok(())
                })),
                &mut token,
            )?;

            // A mail is made for white paper. Without this a private page is told that everything is dark.
            let list = self.list.clone();
            core.CallDevToolsProtocolMethod(
                w!("Emulation.setEmulatedMedia"),
                w!(r#"{"features":[{"name":"prefers-color-scheme","value":"light"},{"name":"prefers-reduced-motion","value":"reduce"}]}"#),
                &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, _| {
                    list.put(Step::Light(n));
                    Ok(())
                })),
            )?;
            let mut id = 0;
            core.BrowserProcessId(&mut id)?;
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id).ok().map(Process);
            close.keep();
            Ok(View { comp, ctrl, core, visual, window: page.place.window, scale: page.place.scale, now, light: false, process, browser: id })
        }
    }

    fn load(&mut self) -> Result<()> {
        let (Some(v), Some(p)) = (&self.view, &mut self.page) else { return Ok(()) };
        let Some(html) = p.html.take() else { return Ok(()) };
        // SAFETY: as above.
        unsafe {
            v.visual.SetIsVisible(false)?;
            if let Ok(parent) = v.visual.Parent() {
                parent.Children()?.Remove(&v.visual)?;
            }
            p.place.visual.Children()?.InsertAtTop(&v.visual)?;
            size(v, p.place.wide, (LOW * p.place.scale).round() as i32)?;
            v.ctrl.SetIsVisible(true)?;
            v.now.page.set(p.number);
            v.now.asks.set(0);
            v.now.web.set(p.web);
            v.now.html.replace(html);
            v.now.going.set(true);
            self.due = Some((Instant::now() + LOAD, What::TooLong));
            v.core.Navigate(&HSTRING::from(address(p.number)))
        }
    }
    /// The view gets as high as the page.
    fn high(&self) -> Result<()> {
        let (Some(v), Some(p)) = (&self.view, &self.page) else { return Err(E_ABORT.into()) };
        let high = p.look.as_ref().map_or(LOW, |l| l.high);
        size(v, p.place.wide, ((high * p.place.scale).round() as i32).clamp(1, MAX_HIGH))
    }
    fn measure(&mut self, page: u64, again: bool) {
        let list = self.list.clone();
        self.run(&page::look_script(again), move |a| list.put(Step::Measured(page, a)));
    }
    /// One of our own scripts. They run although those of the page do not.
    fn run(&mut self, script: &str, done: impl FnOnce(Option<String>) + 'static) {
        let Some(v) = &self.view else { return };
        // SAFETY: the text lives through the call.
        let asked = unsafe {
            v.core.ExecuteScript(
                &HSTRING::from(script),
                &ExecuteScriptCompletedHandler::create(Box::new(move |r, s| {
                    done(r.is_ok().then_some(s));
                    Ok(())
                })),
            )
        };
        if asked.is_err() {
            self.fail("it takes no script");
        }
    }

    // ------------------------------------------------------------ ends

    /// The browser itself failed. The next page gets another one.
    fn broke(&mut self, why: &'static str) {
        if self.page.is_some() {
            self.trouble.add(Instant::now());
        }
        self.fail(why);
        self.browser = None;
    }
    /// The text for this one. The view goes too, since nobody knows what state it is in.
    fn fail(&mut self, why: &'static str) {
        let page = self.page.as_ref().map(|p| p.number);
        self.close();
        if let Some(page) = page {
            self.told.push_back(Told::Failed { page, why });
        }
    }
    fn leave_page(&mut self) {
        self.page = None;
        self.told.clear();
        for ask in self.asks.keys().copied().collect::<Vec<_>>() {
            self.answer(ask, None);
        }
        if let Some(v) = &self.view {
            let _ = v.visual.SetIsVisible(false);
            v.now.html.take();
        }
        self.due = None;
    }
    fn close_view(&mut self) {
        let Some(mut v) = self.view.take() else { return };
        // SAFETY: nothing is asked of it afterwards.
        unsafe {
            let _ = v.comp.SetRootVisualTarget(None);
            let _ = v.ctrl.Close();
        }
        if let Ok(c) = v.visual.Parent().and_then(|p| p.Children()) {
            let _ = c.Remove(&v.visual);
        }
        self.last = v.process.take();
    }
}

/// Closes a view that did not get everything it needs.
struct Closes(Option<ICoreWebView2Controller>);
impl Closes {
    fn keep(mut self) {
        self.0 = None;
    }
}
impl Drop for Closes {
    fn drop(&mut self) {
        if let Some(c) = &self.0 {
            // SAFETY: made by us, and used by nobody.
            let _ = unsafe { c.Close() };
        }
    }
}

/// The browser makes a window of its own for a view, as large as the page and in the place of ours. It has no picture and lies under all
/// others, but not under the desktop, and whoever asks Windows what is at a point there is told of it. So it lets everything through.
fn let_clicks_through(browser: u32) {
    unsafe extern "system" fn each(h: HWND, browser: LPARAM) -> BOOL {
        // SAFETY: the buffer lives through its call; the window belongs to our own browser.
        unsafe {
            let mut process = 0;
            GetWindowThreadProcessId(h, Some(&mut process));
            let mut b = [0u16; 32];
            let n = GetClassNameW(h, &mut b) as usize;
            let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let bare = (WS_EX_LAYERED | WS_EX_NOACTIVATE).0 as isize;
            if process == browser.0 as u32 && String::from_utf16_lossy(&b[..n]) == "Chrome_WidgetWin_1" && style & bare == bare && style & WS_EX_TRANSPARENT.0 as isize == 0 {
                SetWindowLongPtrW(h, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as isize);
            }
        }
        true.into()
    }
    // SAFETY: the number is passed on as it is.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(browser as isize));
    }
}

fn address(page: u64) -> String {
    format!("{SITE}{page}")
}
fn text(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    match get(&mut p) {
        Ok(()) => take(p),
        Err(_) => String::new(),
    }
}
fn size(v: &View, wide: i32, high: i32) -> Result<()> {
    v.visual.SetSize(Vector2 { X: wide as f32, Y: high as f32 })?;
    // SAFETY: plain values.
    unsafe { v.ctrl.SetBounds(RECT { left: 0, top: 0, right: wide, bottom: high }) }
}
fn respond(b: &ICoreWebView2Environment, a: &ICoreWebView2WebResourceRequestedEventArgs, body: &[u8], headers: &str) -> Result<()> {
    // SAFETY: the stream has a copy of the bytes.
    unsafe {
        let s = SHCreateMemStream(Some(body));
        a.SetResponse(&b.CreateWebResourceResponse(s.as_ref(), 200, w!("OK"), &HSTRING::from(headers))?)
    }
}
fn refuse(b: &ICoreWebView2Environment, a: &ICoreWebView2WebResourceRequestedEventArgs) -> Result<()> {
    // SAFETY: plain texts.
    unsafe { a.SetResponse(&b.CreateWebResourceResponse(None, 403, w!("No"), w!("Cache-Control: no-store"))?) }
}
fn remove(folder: &Path, max: Duration) {
    let end = Instant::now() + max;
    while folder.exists() && std::fs::remove_dir_all(folder).is_err() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_that_fails_is_tried_again_after_a_while() {
        let now = Instant::now();
        let later = |s: u64| now + Duration::from_secs(s);
        let mut t = Trouble::default();
        assert!(!t.stops(now));
        t.add(now);
        assert!(!t.stops(now), "once is nothing");
        t.add(later(20));
        assert!(t.stops(later(21)) && t.stops(later(319)) && !t.stops(later(320)));
        // Long after that it has a second chance again.
        t.add(later(400));
        assert!(!t.stops(later(401)));
        t.add(later(402));
        assert!(t.stops(later(403)));
        t.none = true;
        assert!(t.stops(later(90_000)), "nothing to wait for");
    }
}
