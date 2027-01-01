//! The whole way with a real browser: extension, native host, module, window. The browser is one of its own (Chrome for Testing, silent,
//! with a scratch profile), and everything runs on a desktop that nobody sees, in a job that ends with the test. The pointer is made up.
//!
//! MANTEL_TEST_CHROME=<chrome.exe of Chrome for Testing> cargo test -p mantel-miniplayer --test browser -- --ignored
//!
//! ffmpeg has to be in the path, for a small video. Pictures go to `target/pics`. A hidden desktop has no foreground window, taskbar or
//! Alt+Tab, so for these only the styles are looked at. And a silent browser says of no tab that it is heard, so here every tab is.
mod lab;

use lab::*;
use mantel_browser::native;
use mantel_miniplayer::dress::{left_over, screen_at, windows_of, Edges, Small};
use mantel_miniplayer::place::Rect;
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::*;

const DRESSED: u32 = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0;
/// What the page knows about itself. `born` is made up when it loads.
const STATE: &str = "({born, ev: ev.splice(0), paused: v.paused, t: v.currentTime, inner: [innerWidth, innerHeight], shown: [v.clientWidth, v.clientHeight], style: v.getAttribute('style'), pop: v.getAttribute('popover'), scroll: scrollY, extra: document.documentElement.children.length})";

#[test]
#[ignore = "needs Chrome for Testing"]
fn a_tab_goes_out_and_home_without_loading_again() {
    if !hidden("a_tab_goes_out_and_home_without_loading_again") {
        return;
    }
    let mut l = Lab::new("home", "play.html");
    let (player, hand) = l.player();
    wait("the video is offered", || player.face().can);
    l.browser
        .eval(&l.worker.clone(), &format!("chrome.tabs.group({{tabIds:[{}, {}, {}]}}).then(g => chrome.tabGroups.update(g, {{title: 'Watch', color: 'green'}}))", l.tabs[1], l.tabs[2], l.tabs[3]));
    let (before, old) = (l.order(), l.page_state(STATE));
    let (front, loads) = (l.active_window(), l.hits());
    let main = l.windows();

    toggle(&player).unwrap();
    let small = l.new_window(&main);
    settle(400);
    let s = screen_at((0, 0));
    let page = l.shown_part(small);
    println!("out: {page:?} on {s:?}, styles {:x}", l.styles(small));
    assert_eq!(l.styles(small) & DRESSED, DRESSED);
    let whole = small.area();
    assert_eq!(
        (l.is_at(small, page.x + 200, page.y + 100), l.is_at(small, page.x + 200, whole.y + 10), l.is_at(small, whole.x + 3, page.y + 100), l.is_at(small, page.x, page.y)),
        (true, false, false, false),
        "title, edges and corners are cut away"
    );
    assert!((page.w - (480.0 * s.scale) as i32).abs() <= 1 && (page.w * 9 / 16 - page.h).abs() <= 1, "the shape of the video");
    assert!((s.free.right() - page.right() - (16.0 * s.scale) as i32).abs() <= 1 && (s.free.bottom() - page.bottom() - (16.0 * s.scale) as i32).abs() <= 1, "in the corner");
    assert_eq!(l.active_window(), front, "the focus stays where it was");
    let out = l.page_state(STATE);
    assert_eq!((&out["born"], &out["paused"]), (&old["born"], &json!(false)));
    assert_eq!(out["inner"], out["shown"], "the picture fills the window");
    assert!(player.face().out);

    // The controls, as somebody sees them who points at it.
    let mid = (page.w / 2, page.h / 2);
    l.mouse("mouseMoved", mid.0 - 30, mid.1 - 60, 0);
    l.mouse("mouseMoved", mid.0 - 20, mid.1 - 62, 0);
    settle(350);
    l.shot("miniplayer-controls");
    l.capture(small, "miniplayer-window");
    l.click(mid.0, mid.1);
    settle(200);
    assert_eq!(l.page_state(STATE)["paused"], true, "the button in the middle");
    l.shot("miniplayer-paused");
    let t = l.page_state(STATE)["t"].as_f64().unwrap();
    l.click(mid.0 + 26 + 18 + 20, mid.1);
    settle(200);
    let on = l.page_state(STATE)["t"].as_f64().unwrap();
    assert!((on - t - 10.0).abs() < 0.3, "ten seconds on: {t} {on}");
    l.click(mid.0 - 26 - 18 - 20, mid.1);
    l.click(mid.0, mid.1);
    settle(200);
    assert_eq!(l.page_state(STATE)["paused"], false);

    // Pulled by the picture to near another corner: it goes there, and a click that ends the pull does nothing.
    let to = |x: i32, y: i32| (s.free.x + x, s.free.y + y);
    hand.press(to(3000, 1300));
    l.drag(100, 60);
    hand.taken();
    hand.go((3000 + s.free.x + 40 - page.x, 1300 + s.free.y + 30 - page.y));
    wait("it follows the hand", || {
        let held = l.shown_part(small);
        (held.x - s.free.x - 40).abs() <= 1 && (held.y - s.free.y - 30).abs() <= 1
    });
    hand.release();
    l.mouse("mouseReleased", 120, 70, 1);
    settle(500);
    let rest = l.shown_part(small);
    assert_eq!((rest.x - s.free.x, rest.y - s.free.y, rest.w), (16, 16, page.w), "it snaps");
    assert_eq!(l.page_state(STATE)["paused"], false, "that was no click");
    // Pulled at its corner.
    hand.press(to(500, 300));
    l.mouse("mousePressed", rest.w - 4, rest.h - 4, 1);
    hand.taken();
    hand.go(to(500 + 320, 300 + 180));
    wait("it grows with the hand", || l.shown_part(small).w == 800);
    hand.release();
    l.mouse("mouseReleased", rest.w - 4, rest.h - 4, 1);
    settle(500);
    let large = l.shown_part(small);
    assert_eq!((large.x, large.y, large.w, large.h), (rest.x, rest.y, 800, 450));
    assert_eq!(l.page_state(STATE)["inner"], json!([800, 450]));
    l.mouse("mouseMoved", 400, 100, 0);
    settle(300);
    l.shot("miniplayer-large");
    l.capture(small, "miniplayer-window-large");

    toggle(&player).unwrap();
    settle(600);
    assert!(!small.there() && !player.face().out);
    let end = l.page_state(STATE);
    println!("events on the way: {} / {}", out["ev"], end["ev"]);
    for k in ["born", "style", "pop", "scroll", "extra", "shown"] {
        assert_eq!(end[k], old[k], "{k}");
    }
    assert_eq!(l.order(), before, "the same place, group and all");
    assert!(l.hits() - loads <= 1, "nothing was loaded again: {loads} {}", l.hits());
    assert_eq!(end["paused"], false);
    // It is remembered.
    toggle(&player).unwrap();
    settle(600);
    let again = l.new_window(&main);
    assert_eq!(l.shown_part(again), large);
    player.end();
    settle(300);
    assert_eq!(l.order(), before, "the end of the module brings it home too");
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn a_tab_whose_window_is_gone_gets_a_new_one() {
    if !hidden("a_tab_whose_window_is_gone_gets_a_new_one") {
        return;
    }
    // The video is in a frame of another site, the harder case.
    let mut l = Lab::new("gone", "outer.html");
    let (player, _) = l.player();
    wait("the video is offered", || player.face().can);
    let main = l.windows();
    toggle(&player).unwrap();
    let small = l.new_window(&main);
    settle(500);
    let outer = l.page_state("({born, inner: [innerWidth, innerHeight], frame: [f.clientWidth, f.clientHeight]})");
    assert_eq!(outer["inner"], outer["frame"], "the frame fills the window, and the video the frame");
    l.shot("miniplayer-frame");
    let w = l.worker.clone();
    l.browser.eval(&w, &format!("chrome.windows.remove({})", l.window));
    settle(500);
    assert!(small.there(), "the video does not care");
    toggle(&player).unwrap();
    settle(700);
    let all = l.browser.eval(&w, "chrome.windows.getAll({populate: true}).then(a => a.map(w => [w.type, w.tabs.map(t => t.id)]))");
    assert_eq!(all, json!([["normal", [l.tabs[2]]]]));
    let end = l.page_state("({born, frame: [f.clientWidth, f.clientHeight], style: f.getAttribute('style')})");
    assert_eq!((&end["born"], &end["frame"], end["style"].as_str().unwrap_or_default()), (&outer["born"], &json!([640, 360]), ""));
    // An ordinary window, and nothing on top.
    assert!(windows_of(l.browser.pid()).iter().filter(|w| w.there()).all(|w| l.styles(*w) & DRESSED == 0));
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn whoever_dies_the_tab_goes_home_and_nothing_stays_on_top() {
    if !hidden("whoever_dies_the_tab_goes_home_and_nothing_stays_on_top") {
        return;
    }
    let mut l = Lab::new("dies", "play.html");
    let before = l.order();
    let born = l.page_state(STATE)["born"].clone();
    let clear = |l: &Lab| windows_of(l.browser.pid()).iter().filter(|w| w.there()).all(|w| l.styles(*w) & DRESSED == 0);

    // The module itself, as a program of Core, killed in the middle.
    let core = l.core();
    wait("the video is offered", || core.items().to_string().contains("Mini player"));
    let main = l.windows();
    assert_eq!(core.toggle(), json!("ok"));
    l.new_window(&main);
    settle(300);
    core.kill();
    settle(1500);
    println!("after the module: {:?}", l.order());
    assert_eq!(l.order(), before);
    assert!(clear(&l));

    // The program between the two. The browser starts another one by itself.
    let (player, _) = l.player();
    wait("the video is offered again", || player.face().can);
    toggle(&player).unwrap();
    l.new_window(&main);
    settle(300);
    l.kill_relays();
    settle(1500);
    assert_eq!(l.order(), before);
    assert!(clear(&l) && !player.face().out);

    // The extension, removed for good: its page undoes itself, and the window is an ordinary one.
    l.dial();
    wait("the video is offered once more", || player.face().can);
    toggle(&player).unwrap();
    let small = l.new_window(&main);
    settle(300);
    // Before that, the page puts its player elsewhere, as YouTube does while it is being built.
    l.page_state("(document.body.prepend(v.parentNode), v.play())");
    settle(700);
    let moved = l.page_state(STATE);
    assert_eq!(moved["inner"], moved["shown"], "it still fills the window");
    l.shot("miniplayer-moved");
    let w = l.worker.clone();
    l.browser.eval(&w, "void setTimeout(() => chrome.management.uninstallSelf(), 50)");
    settle(2500);
    assert!(small.there() && clear(&l), "it is not on top");
    assert!(left_over().is_empty() && l.shown_part(small).w == 0 && titled(&l, small), "its frame is back");
    let end = l.page_state(STATE);
    assert_eq!((&end["born"], &end["paused"], &end["pop"]), (&born, &json!(false), &Value::Null));
    l.capture(small, "miniplayer-left-alone");
}

/// Nothing is painted outside the page, neither by the browser nor by Windows, and all of the page is there.
fn bare(l: &Lab, w: Small) -> bool {
    let (page, all) = (l.shown_part(w), w.area());
    let page = Rect { x: page.x - all.x, y: page.y - all.y, ..page };
    page.y > 0 && page.w < all.w && l.picture(w).around(page) == 0
}

/// An ordinary window, with something in its upper edge.
fn titled(l: &Lab, w: Small) -> bool {
    let a = w.area();
    l.picture(w).around(Rect { x: 0, y: 20, ..a }) > 0
}

#[test]
#[ignore = "needs Chrome for Testing"]
fn a_title_bar_never_stays() {
    if !hidden("a_title_bar_never_stays") {
        return;
    }
    let mut l = Lab::new("bar", "play.html");
    let main = l.windows();
    // Dressed by a module that died together with its extension. The next one gives it back.
    let whole = main[0].area();
    main[0].raise();
    main[0].place(&Rect { x: 200, y: 200, w: 480, h: 270 }, &Edges::guess(1.0), 1.0, 100, true);
    assert_eq!((left_over().len(), l.styles(main[0]) & WS_EX_TOOLWINDOW.0), (1, WS_EX_TOOLWINDOW.0));
    let (player, hand) = l.player();
    wait("the frame of the one before is back", || left_over().is_empty());
    settle(200);
    assert_eq!((l.styles(main[0]) & DRESSED, l.shown_part(main[0]).w), (0, 0));
    assert!(whole.w > 480 && titled(&l, main[0]));
    wait("the video is offered", || player.face().can);

    // How long the new window can be seen with a frame.
    let (pid, before) = (l.browser.pid(), main.clone());
    let start = std::thread::spawn(move || {
        // Each time that Windows drew one, and each time that what the browser draws was not cut away.
        let (mut since, mut all) = ([None; 2], [vec![], vec![]]);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            let Some(w) = windows_of(pid).into_iter().find(|w| !before.contains(w) && w.there()) else { continue };
            let a = w.area();
            let cut = w.is_cut(&Rect { x: 0, y: 0, w: a.w - 16, h: a.h - 39 }, &Edges { left: 8, top: 31, right: 8, bottom: 8 });
            for (i, bad) in [w.framed(), !cut].into_iter().enumerate() {
                if bad {
                    since[i].get_or_insert_with(Instant::now);
                } else {
                    all[i].extend(since[i].take().map(|s| s.elapsed()));
                }
            }
        }
        all
    });
    toggle(&player).unwrap();
    let small = l.new_window(&main);
    let framed = start.join().unwrap();
    println!("a frame at the start: {framed:?}");
    // Until the browser has painted for the first time, the second is not to be seen either.
    let sum = |i: usize| framed[i].iter().sum::<Duration>();
    assert!(sum(0) < Duration::from_millis(30) && sum(1) < Duration::from_millis(150), "{framed:?}");
    let s = screen_at((0, 0));
    let page = l.shown_part(small);
    assert!((page.w - (480.0 * s.scale) as i32).abs() <= 1 && bare(&l, small));
    l.capture(small, "miniplayer-bare");

    let window = |l: &mut Lab, what: &str| {
        let w = l.worker.clone();
        l.browser.eval(&w, &format!("chrome.storage.local.get('home').then(h => chrome.windows.update(h.home.small, {what})).then(() => 1)"));
    };
    for what in ["shape", "frame", "both", "size", "largest", "smallest", "full screen", "full screen of the page", "theme", "shape after all"] {
        match what {
            "shape" | "shape after all" => l.unshape(small),
            "frame" => l.frame(small),
            "both" => {
                l.frame(small);
                l.unshape(small);
            }
            "size" => window(&mut l, "{ width: 900, height: 500 }"),
            "largest" => l.post(small, WM_SYSCOMMAND, SC_MAXIMIZE as usize),
            "smallest" => l.post(small, WM_SYSCOMMAND, SC_MINIMIZE as usize),
            "full screen" => {
                window(&mut l, "{ state: 'fullscreen' }");
                settle(1500);
                assert!(small.full() && small.area().w > 1000, "the browser may fill the screen");
                assert_eq!(l.shown_part(small).w % small.area().w, 0, "and all of it is seen");
                // Pulled there, it stays, and so does the place that it goes back to.
                let kept = l.kept();
                hand.press((500, 400));
                l.mouse("mousePressed", 500, 400, 1);
                settle(200);
                hand.go((700, 300));
                l.mouse("mouseMoved", 700, 300, 1);
                settle(200);
                hand.release();
                l.mouse("mouseReleased", 700, 300, 1);
                settle(200);
                assert!(small.full());
                assert_eq!(l.kept(), kept);
                window(&mut l, "{ state: 'normal' }");
            }
            "full screen of the page" => {
                window(&mut l, "{ focused: true }");
                let p = l.page.clone();
                let s = l.browser.session(&p);
                let r = l.browser.call(
                    "Runtime.evaluate",
                    Some(&s),
                    json!({ "expression": "document.documentElement.requestFullscreen().then(() => true)", "awaitPromise": true, "returnByValue": true, "userGesture": true }),
                );
                assert_eq!(r["result"]["value"], true);
                settle(500);
                assert!(small.full());
                l.page_state("document.exitFullscreen().then(() => true)");
            }
            _ => {
                for m in [WM_THEMECHANGED, WM_DWMCOMPOSITIONCHANGED, WM_SYSCOLORCHANGE] {
                    l.post(small, m, 0);
                }
            }
        }
        let since = Instant::now();
        // The browser may first have to come to it.
        settle(20);
        wait(what, || l.shown_part(small) == page && small.area().w < 600 && bare(&l, small));
        let took = since.elapsed();
        println!("{what}: bare again after {took:?}");
        assert!(took < Duration::from_millis(1500), "{what}: {took:?}");
        settle(1100);
        assert!(l.shown_part(small) == page && bare(&l, small), "{what}: and it stays so");
        assert_eq!(l.styles(small) & DRESSED, DRESSED, "{what}");
    }
    assert_eq!((l.is_at(small, page.x + 200, page.y + 100), l.is_at(small, page.x + 200, page.y - 10)), (true, false));
    l.capture(small, "miniplayer-bare-after");
    // Pulled larger and smaller: the upper edge of the window is never to be seen meanwhile.
    hand.press((page.right(), page.bottom()));
    l.mouse("mousePressed", page.w - 4, page.h - 4, 1);
    hand.taken();
    let (mut looks, mut bad, mut sizes) = (0, 0, std::collections::BTreeSet::new());
    let (mut none, mut gap) = (None::<Instant>, Duration::ZERO);
    for i in 0..80 {
        let by = if i < 40 { -4 * i } else { -4 * (80 - i) };
        hand.go((page.right() + by, page.bottom() + by * 9 / 16));
        let until = Instant::now() + Duration::from_millis(10);
        while Instant::now() < until {
            let shown = l.shape_now(small);
            looks += 1;
            // Between two shapes there is none for a moment. That may not last.
            if shown.w == 0 {
                bad += usize::from(small.framed());
                none.get_or_insert_with(Instant::now);
                continue;
            }
            gap = gap.max(none.take().map_or(Duration::ZERO, |t| t.elapsed()));
            bad += usize::from(small.framed() || shown.y != page.y);
            sizes.insert(shown.w);
        }
    }
    hand.release();
    l.mouse("mouseReleased", page.w - 4, page.h - 4, 1);
    settle(500);
    println!("while it is pulled: {bad} of {looks} looks saw a frame, in {} sizes; longest without a shape {gap:?}", sizes.len());
    assert!(none.is_none() && gap < Duration::from_millis(2), "{gap:?}");
    assert!(bad == 0 && sizes.len() > 20 && bare(&l, small));
    // The clicks still arrive where they should.
    let page = l.shown_part(small);
    let mid = (page.w / 2, page.h / 2);
    l.mouse("mouseMoved", mid.0 - 30, mid.1 - 60, 0);
    settle(300);
    l.click(mid.0, mid.1);
    settle(200);
    assert_eq!(l.page_state(STATE)["paused"], true);
    toggle(&player).unwrap();
    settle(600);
    assert!(!small.there());
}

/// By hand, for a look at a real page: MANTEL_TEST_PAGE=<address>. It is opened once.
#[test]
#[ignore = "opens a public page, by hand"]
fn a_public_page_by_hand() {
    if std::env::var("MANTEL_TEST_PAGE").is_err() || !hidden("a_public_page_by_hand") {
        return;
    }
    let mut l = Lab::new("public", &std::env::var("MANTEL_TEST_PAGE").unwrap());
    let (player, _) = l.player();
    wait("the video is offered", || player.face().can);
    let main = l.windows();
    const YT: &str = "({title: !!document.title, ad: movie_player.classList.contains('ad-showing'), box: [movie_player.clientWidth, movie_player.clientHeight], style: movie_player.getAttribute('style'), inner: [innerWidth, innerHeight], paused: movie_player.querySelector('video').paused, t: movie_player.querySelector('video').currentTime})";
    println!("home: {}", l.page_state(YT));
    // The controls are not there during an advertisement.
    for _ in 0..90 {
        if l.page_state(YT)["ad"] != true {
            break;
        }
        settle(1000);
    }
    toggle(&player).unwrap();
    let small = l.new_window(&main);
    settle(1500);
    println!("out: {} {:?}", l.page_state(YT), l.shown_part(small));
    l.shot("miniplayer-youtube-still");
    l.mouse("mouseMoved", 200, 60, 0);
    l.mouse("mouseMoved", 210, 62, 0);
    settle(400);
    l.shot("miniplayer-youtube");
    l.capture(small, "miniplayer-youtube-window");
    // A live stream: where its player is after ours was used. Its bar is at the bottom of the window.
    const AT: &str = "(s => ({behind: s.seekableEnd - s.current, back: s.seekableEnd - s.seekableStart, can: s.allowSeeking, head: s.isAtLiveHead}))(movie_player.getProgressState())";
    if l.page_state("!!movie_player.querySelector('.ytp-time-display.ytp-live')") == true {
        for (name, x, y) in [("live", 0, 0), ("bar", 240, 252), ("back", 170, 135), ("go-live", 40, 230), ("pause", 240, 135), ("play", 240, 135), ("go-live-again", 40, 230)] {
            if x > 0 {
                l.click(x, y);
            }
            settle(if name == "pause" { 9000 } else { 2000 });
            l.mouse("mouseMoved", 205, 61, 0);
            settle(700);
            println!("{name}: {}", l.page_state(AT));
            l.shot(&format!("miniplayer-youtube-{name}"));
        }
    }
    toggle(&player).unwrap();
    settle(1500);
    println!("back: {}", l.page_state(YT));
    l.shot("miniplayer-youtube-home");
}

/// The same with Chromium's own rule: only this extension may start the program.
#[test]
fn the_program_answers_only_to_its_extension() {
    let run = |arg: &str| {
        Command::new(env!("CARGO_BIN_EXE_mantel-miniplayer"))
            .arg(arg)
            .env(native::VARIABLE, "test.mantel.nobody")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(run("chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"), Some(2));
    assert_eq!(run(&native::origin()), Some(1), "nobody listens, so it ends at once");
}

fn settle(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
