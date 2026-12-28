//! Draws any view into a file, without touching the screen: `mantel --render home out.png`.
//! Used to look at the interface while working on it, and for the pictures in the docs.
use crate::state::*;
use crate::ui::*;
use crate::{layout, views};
use smooth_compose::{Bitmap, Gfx, Painter};
use smooth_core::agents::{Agent, Phase};
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Agents, Config, Edge, Island};
use smooth_core::date::Date;
use smooth_core::edit::TextBox;
use smooth_core::feeds::{Sky, Town, Weather};
use smooth_core::ics::Event;
use smooth_core::removal::{Entry, Remove};
use smooth_core::stash::{Picture, Sort, StashKind};
use smooth_core::store::{OwnEvent, Todo};
use smooth_core::tasks::Task;
use smooth_core::usage::{Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform as os;
use smooth_platform::image::Pixels;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::System::WinRT::*;

/// `what out.png [light] [en|pl|ru|…] [scale=1.5] [wall=picture.jpg] [accent=#rrggbb] [12h] [screen=1280x720]`
/// `cards` is the whole screen with a stack: `[cards=long,notice,,own] [with=settings-look] [solid] [open] [edge=top]`.
/// With `items=<file>` the views `module`, `module-grown`, `modules` and `modules-low` show what a module would send, from a file with its
/// `id`, `name` and `items`; the panel is the one called `panel`.
/// `[w=1366] [h=768]` is the size of the screen. `home`, `home-week`, `home-more` and `home-failed` have a module that knows of days.
/// With an accent the picture is used as it is, so that several views can be put back into one scene.
pub fn run(args: &[String]) -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_SINGLETHREADED)?;
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA })?;
        let has = |f: &str| args.iter().any(|a| a == f);
        let val = |f: &str| args.iter().find_map(|a| a.strip_prefix(f)?.strip_prefix('='));
        smooth_core::i18n::set_language(args.iter().find(|a| smooth_core::i18n::find(a).is_some()).map_or("en", |a| a.as_str()));
        let gfx = Gfx::new()?;
        gfx.shared.set_locale(smooth_core::i18n::tag());
        let scale: f32 = val("scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let mut st = demo(!has("light"), val("wall"), val("accent").and_then(Color::parse));
        if has("12h") {
            st.cfg.general.clock = smooth_core::config::Clock::H12;
        }
        let name = args.first().map_or("bar", |s| s.as_str());
        if name == "layers" {
            let dir = std::path::PathBuf::from(args.get(1).map_or(".", |s| s.as_str()));
            let names: Vec<_> = args[2.min(args.len())..].iter().filter(|a| *a != "light" && smooth_core::i18n::find(a).is_none() && !a.contains('=')).collect();
            // Sharp enough to be seen from up close.
            crate::icons::SIZE.store(256, std::sync::atomic::Ordering::Relaxed);
            let picture = |f: &str| val(f).and_then(|p| os::image::load(p, 512).ok()).map(|p| Bitmap::new(p.w, p.h, p.bgra));
            let mut icons = std::collections::HashMap::from([("Notes".to_string(), picture("icon"))]);
            icons.insert(format!("{}{}", crate::icons::FACE, val("face").unwrap_or("")), picture("face"));
            let staged = || {
                let mut st = demo(!has("light"), None, val("accent").and_then(Color::parse));
                st.notes[0].face = val("face").map(|f| smooth_core::toast::Face { path: f.into(), round: true });
                if let Some(p) = val("cover").and_then(|p| os::image::load(p, 640).ok()) {
                    let tint = smooth_core::color::accent(&p.rgba());
                    st.cover = Some((Arc::new(p.clone()), Bitmap::new(p.w, p.h, p.bgra), tint));
                }
                st
            };
            return layers(&gfx, staged, icons, &dir, &names, scale);
        }
        if name == "cards" {
            let which: Vec<_> = val("cards").unwrap_or("long,notice,,own").split(',').collect();
            for w in &which {
                card(&mut st, w);
            }
            (st.code, st.track) = (None, None);
            if val("edge") == Some("top") {
                st.cfg.bar.edge = Edge::Top;
            }
            let beside = val("with").and_then(|w| pick(&mut st, w)).and_then(|w| w.into_iter().next());
            for _ in 0..2 {
                gfx.shared.cut();
                let px = scene(&gfx, &st, beside.as_ref(), scale, has("solid"), has("open"))?;
                for k in st.wanted.borrow_mut().drain() {
                    let i = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                    st.icons.borrow_mut().insert(k, i);
                }
                os::image::save_png(std::path::Path::new(args.get(1).map_or("out.png", |s| s.as_str())), &px)?;
            }
            for s in gfx.shared.cut() {
                eprintln!("does not fit: {s}");
            }
            return Ok(());
        }
        let Some(mut list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            std::process::exit(2);
        };
        let sent = val("items").and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        if let Some(v) = sent {
            use smooth_core::ext::{at, read, News};
            let id = v["id"].as_str().unwrap_or_default().to_string();
            st.ext = Default::default();
            st.ext.hear(News::On([(id.clone(), v["name"].as_str().unwrap_or_default().to_string())].into()));
            st.ext.hear(News::Items(id.clone(), read(&v["items"])));
            st.gather();
            if name == "module" {
                list = vec![What::Module(at(&id, "panel"))];
            }
        }
        let out = args.get(1).cloned().unwrap_or("out.png".into());
        let screen = val("screen").and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((1920.0, 1080.0));
        // The first pass finds out which pictures are needed.
        for _ in 0..2 {
            gfx.shared.cut();
            let side = |f: &str, usual| val(f).and_then(|v| v.parse().ok()).unwrap_or(usual);
            let (w, h, px) = paint(&gfx, &st, &list, scale, (side("w", screen.0), side("h", screen.1)))?;
            let wanted: Vec<String> = st.wanted.borrow_mut().drain().collect();
            for k in wanted {
                let i = crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra));
                st.icons.borrow_mut().insert(k, i);
            }
            os::image::save_png(std::path::Path::new(&out), &Pixels { w, h, bgra: px })?;
        }
        for s in gfx.shared.cut() {
            eprintln!("does not fit: {s}");
        }
        Ok(())
    }
}

fn pick(st: &mut State, name: &str) -> Option<Vec<What>> {
    // Two above each other and one beside them, which has no bar.
    let screen = |id, model: &str, x, y, w, h, bar| Screen { id, key: model.into(), model: model.into(), main: id == 1, bar, at: smooth_core::rect(x, y, w, h) };
    st.desk = vec![screen(1, "Harbour 34", 0.0, 0.0, 3440.0, 1440.0, true), screen(2, "Laptop", 760.0, 1440.0, 1920.0, 1200.0, true), screen(3, "Pier 27", 3440.0, 0.0, 2560.0, 1440.0, false)];
    let page = |s: &str| Page::ALL.into_iter().find(|p| format!("{p:?}").to_lowercase() == s);
    let island = |s: &str| Island::ALL.iter().copied().find(|i| format!("{i:?}").to_lowercase() == s);
    Some(vec![match name {
        "bar" => return Some(vec![]),
        "bar-volume" | "bar-silent" => {
            st.app_level = Some(("MSEdge".into(), if name == "bar-volume" { 0.45 } else { 0.0 }, Instant::now()));
            What::Island(Island::Apps)
        }
        "home" | "home-week" | "home-more" | "home-failed" => {
            planned(st);
            match name {
                "home-week" => st.cfg.home.month = false,
                "home-more" => (st.day, st.further) = (st.day.add(6), 4),
                "home-failed" => {
                    st.drafts.insert(Field::Agenda, TextBox::new("lunch 13:00"));
                    if let Some(a) = st.send_event() {
                        st.event_sent(&a, &mantel_protocol::Outcome::unavailable("There is no internet."));
                    }
                }
                _ => {}
            }
            What::Home
        }
        "month" => {
            planned(st);
            st.tab = Tab::Todo;
            What::Home
        }
        "notes" => {
            st.tab = Tab::Notes;
            What::Home
        }
        "notices" | "notices-more" | "notices-reply" | "notices-kept" | "notices-whole" => {
            notices(st);
            st.tab = Tab::Notes;
            if name == "notices-whole" {
                st.history.drain(..3);
                st.whole = st.history.first().cloned();
            }
            if name == "notices-more" {
                // What the list has further down.
                st.history.drain(..5);
            }
            if let Some(f) = Some(name).filter(|n| n.ends_with("reply") || n.ends_with("kept")).and_then(|_| {
                let at = smooth_core::ext::at("phone", "p3");
                st.notice(&at).and_then(|n| Some(typed(&at, n.buttons[0].field.as_ref()?)))
            }) {
                // Where the list scrolls to.
                st.history.drain(..1);
                st.drafts.insert(f, TextBox::new("I am on my way"));
                st.field = Some(f);
                if name.ends_with("kept") {
                    st.sent.insert(f, Sent { ask: None, why: Some("The phone is not there.".into()) });
                }
            }
            What::Home
        }
        "card" | "card-leads" | "card-nowhere" | "card-notice" | "card-plain" | "card-long" | "card-own" | "card-new" => What::Card(card(st, name.strip_prefix("card-").unwrap_or(""))?),
        "card-clear" => What::ClearCards,
        "start" => What::Start,
        "search" => {
            st.drafts.insert(Field::Search, TextBox::new("no"));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, "no");
            What::Start
        }
        "code" => What::Code,
        "clips" | "clips-pictures" | "clips-search" | "clips-empty" | "shot" | "pill-shot" => {
            copy(st);
            if name.ends_with("pictures") {
                st.sort = Sort::Pictures;
            }
            if name.ends_with("search") {
                st.drafts.insert(Field::Clips, TextBox::new("the"));
            }
            if name.ends_with("empty") {
                st.stash = Default::default();
            }
            st.field = Some(Field::Clips);
            st.clips = st.stash.find(st.draft(Field::Clips), st.sort);
            st.selected = st.newest();
            match name {
                "shot" => What::Shot,
                "pill-shot" => {
                    (st.track, st.code) = (None, None);
                    What::Island(Island::Pill)
                }
                _ => What::Clips,
            }
        }
        "modules" | "modules-low" | "module" | "module-choices" | "module-grown" | "module-tab" | "module-menu" | "module-search" | "module-sure" => {
            modules(st);
            let at = |i: &str| smooth_core::ext::at("capture", i);
            match name {
                "modules" => {
                    st.cfg.bar.order.retain(|i| !matches!(i, Island::Github | Island::Ai | Island::Disk));
                    return Some(vec![]);
                }
                // Low urgency waits behind what the bar itself has going on.
                "modules-low" => What::Island(Island::Modules),
                "module" => What::Module(at("recent")),
                "module-choices" => What::Module(at("options")),
                "module-grown" => What::Grown,
                "module-tab" => {
                    st.tab = Tab::Module(at("tab"));
                    What::Home
                }
                "module-menu" => What::Menu(Menu::Bar),
                "module-sure" => {
                    let delete = smooth_core::ext::item::Action::new("delete");
                    What::Menu(Menu::Sure(smooth_core::ext::Ask::new("capture", "Delete: Harbour", &delete)))
                }
                _ => {
                    st.drafts.insert(Field::Search, TextBox::new("harbour"));
                    st.field = Some(Field::Search);
                    crate::search::typed(st);
                    let found = serde_json::json!({ "results": [
                        { "id": "1", "title": "Harbour at dusk", "detail": "Yesterday, 4:00 PM", "icon": { "glyph": "picture" }, "action": { "command": "open" } },
                        { "id": "2", "title": "Harbour plan", "icon": { "glyph": "file" }, "action": { "command": "open" } }
                    ] });
                    crate::search::found(st, "capture", smooth_core::ext::found(&found));
                    What::Start
                }
            }
        }
        "module-inbox" | "module-mail" | "module-edit" => {
            let panel = mail(st, name == "module-mail");
            // The first row is as it is under the pointer.
            st.over[0] = row_key(&panel, "inbox", "m2");
            // And the first task as it is with the keyboard on it.
            st.over[1] = row_key(&panel, "day", "t1");
            if name == "module-edit" {
                let f = part_field(&panel, true, "t2");
                st.write(f);
                st.field = Some(f);
                let due = smooth_core::ext::item::Action::with("due", serde_json::json!({ "id": "t2" }));
                st.picking = Some(Picking { day: day_key(&panel.module, &due), month: st.today() });
            }
            What::Module(panel)
        }
        "settings-modules" | "settings-modules-off" | "settings-modules-menu" | "settings-modules-hear" => {
            if !name.ends_with("off") {
                installed(st, name.ends_with("hear"));
            }
            st.core_beside = true;
            let at = ("capture".to_string(), "shoot".to_string());
            if name.ends_with("hear") {
                st.hearing = Some(Hearing { module: at.0.clone(), id: at.1.clone(), unfit: true });
                st.editing = Some(("capture".into(), "folder".into()));
                st.drafts.insert(Field::Module, TextBox::new("C:\\Pictures\\Harbour"));
                st.field = Some(Field::Module);
            }
            if name.ends_with("menu") {
                What::Menu(Menu::Shortcut(at.0, at.1))
            } else {
                What::Settings(Page::Modules)
            }
        }
        // `settings-search-dark`: what the settings find for these words.
        _ if name.starts_with("settings-search-") => {
            found(st);
            st.drafts.insert(Field::Settings, TextBox::new(&name["settings-search-".len()..].replace('-', " ")));
            st.field = Some(Field::Settings);
            What::Settings(Page::General)
        }
        "settings-found" => {
            found(st);
            st.at = Some(("menu".into(), Some("on".into())));
            What::Settings(Page::Modules)
        }
        "home-setup" => {
            found(st);
            if let Some(t) = &mut st.track {
                t.app = "Chrome".into();
            }
            What::Home
        }
        _ if name.starts_with("found-") => {
            found(st);
            let q = name["found-".len()..].replace('-', " ");
            st.drafts.insert(Field::Search, TextBox::new(&q));
            st.field = Some(Field::Search);
            st.results = crate::search::results(st, &q);
            st.selected = 0;
            What::Start
        }
        // `look-harbour`: with what is found; `look-harbour+` while it is looked for, `+off` and `+building` without the help of the index.
        _ if name.starts_with("look-") => {
            found(st);
            let (q, how) = name["look-".len()..].split_once('+').map_or((&name["look-".len()..], None), |(q, how)| (q, Some(how)));
            looked(st, &q.replace('-', " "), how);
            What::Start
        }
        "about" => What::Settings(Page::About),
        "about-check" | "about-checking" | "about-newest" | "about-failed" => {
            use crate::versions::Answer;
            st.installed = true;
            st.looking_for_newer.answer = match name {
                "about-checking" => Answer::Looking,
                "about-newest" => Answer::Newest,
                "about-failed" => Answer::Failed("GitHub does not answer, or has no version for you.".into()),
                _ => Answer::Unasked,
            };
            What::Settings(Page::About)
        }
        "about-newer" | "bar-menu-newer" => {
            (st.installed, st.newer) = (true, Some("9.9.9".into()));
            if name == "about-newer" {
                What::Settings(Page::About)
            } else {
                What::Menu(Menu::Bar)
            }
        }
        "switcher" => What::Switcher,
        "windows" => What::Windows("Notes".into()),
        "media-preview" | "media-paused" => {
            let id = "MSEdge";
            st.players.push(os::media::Player { key: 1, app: id.into(), playing: name == "media-preview", can_play_pause: true, can_prev: true, can_next: true });
            st.owner.insert(401, id.into());
            st.wins.push(os::wins::Win { hwnd: 401, title: "Northern Lights – The Quiet Hours".into(), aumid: id.into(), exe: String::new(), pid: 1, minimized: true, monitor: 1 });
            What::Windows(id.into())
        }
        "carried" => What::Carried(61),
        "quick" => What::Quick(Quick::Main),
        "tray-quick" | "tray-pins" | "tray-bar" => {
            for (id, label) in [
                ("Microsoft.Windows.Explorer", "Explorer"),
                (r"C:\Windows\System32\notepad.exe", "Notepad"),
                (r"C:\Windows\System32\Taskmgr.exe", "Task Manager"),
                ("MSEdge", "Microsoft Edge"),
                (r"C:\Windows\System32\SnippingTool.exe", "Snipping Tool"),
                (r"C:\Windows\System32\mstsc.exe", "Remote Desktop"),
            ] {
                let Some(p) = crate::icons::load(id, None) else { continue };
                let i = st.tray.len();
                st.icons.borrow_mut().insert(format!("tray:{i}"), Some(Bitmap::new(p.w, p.h, p.bgra.clone())));
                let mut icon = os::tray::Icon::default();
                icon.tip = label.into();
                icon.pin_key = id.into();
                icon.image = Some(Arc::new(p));
                st.tray.push(icon);
                if matches!(i, 0 | 2 | 3) {
                    st.cfg.bar.toggle_tray_pin(id);
                }
            }
            match name {
                "tray-bar" => {
                    st.cfg.bar.order.retain(|i| !matches!(i, Island::Wallpaper | Island::Github | Island::Ai));
                    st.tasks.retain(|t| matches!(t.id.as_str(), "Microsoft.Windows.Explorer" | "MSEdge" | "Notes"));
                    st.code = None;
                    return Some(vec![]);
                }
                "tray-quick" => What::Quick(Quick::Main),
                _ => What::Quick(Quick::Tray),
            }
        }
        "wifi" | "wifi-refreshing" => {
            st.net.scanning = name == "wifi-refreshing";
            What::Quick(Quick::Wifi)
        }
        "bluetooth" => What::Quick(Quick::Bluetooth),
        "mixer" | "mixer-empty" => {
            st.mixer = true;
            if name == "mixer-empty" {
                st.sound.sessions.clear();
            }
            What::Quick(Quick::Main)
        }
        "sound" => What::Quick(Quick::Sound),
        "power" => What::Quick(Quick::Power),
        "weather" => What::Weather,
        "menu" => What::Menu(Menu::App("Notes".into())),
        "menu-start" => What::Menu(Menu::StartApp("Notes".into())),
        "menu-bar" => {
            found(st);
            What::Menu(Menu::Bar)
        }
        "menu-language" => What::Menu(Menu::Language),
        "menu-uninstall" => What::Menu(Menu::Uninstall("Notes".into())),
        "tip" => What::Tip("Visual Studio Code".into()),
        "welcome0" => What::Welcome(0),
        "welcome1" => What::Welcome(1),
        "welcome2" => What::Welcome(2),
        _ => match name.split_once('-') {
            Some(("settings", p)) => What::Settings(page(p)?),
            Some(("widget", i)) => What::Widget(island(i)?),
            Some(("pill", mode)) => {
                if mode != "music" {
                    st.track = None;
                }
                let soon = Instant::now() + Duration::from_secs(60);
                match mode {
                    "agent" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Question)]),
                    "agents" => st.agents = Some(vec![agent("Dark theme for the settings", Phase::Working), agent("Release notes", Phase::Working)]),
                    "code" => {}
                    "volume" => st.volume_until = Some(soon),
                    "timer" => st.timer = Some(Timer { total: 1500, ends: Instant::now() + Duration::from_secs(1112), paused: None, focus: true }),
                    _ => {}
                }
                st.cfg.alerts.agents = Agents::All;
                if mode != "code" {
                    st.code = None;
                }
                if mode == "next" {
                    st.events[0].start = st.now + 720;
                }
                What::Island(Island::Pill)
            }
            _ => return None,
        },
    }])
}

/// Let a made-up card come out. Returns its number.
fn card(st: &mut State, which: &str) -> Option<u64> {
    let module = |st: &mut State, m: &str, id: &str| {
        if st.notices.get(&st.ext, &smooth_core::ext::at(m, id)).is_none() {
            notices(st);
        }
        let at = smooth_core::ext::at(m, id);
        let note = as_note(st.notice(&at)?);
        Some(st.show_card(note, To::Notice(at)))
    };
    match which {
        "notice" => module(st, "mail", "m1"),
        "plain" => module(st, "mail", "m2"),
        "long" => module(st, "phone", "p2"),
        "leads" => module(st, "phone", "p3"),
        "nowhere" => module(st, "phone", "p4"),
        "own" => {
            let n = os::notify::Note { id: 0, app: smooth_core::APP.into(), aumid: String::new(), title: "Time is up".into(), body: "25:00".into(), at: 0, face: None, link: None };
            Some(st.show_card(n, To::Sender))
        }
        "new" => {
            found(st);
            st.meet("menu")
        }
        "" => st.notes.first().cloned().map(|n| st.show_card(n, To::Sender)),
        _ => None,
    }
}

/// The whole screen with the bar, the stack of cards and something open beside it, laid out as `toast` does it.
fn scene(gfx: &Rc<Gfx>, st: &State, beside: Option<&What>, scale: f32, solid: bool, open: bool) -> Result<Pixels> {
    use toast::layout::{arrange, StackSpec};
    let sh = &gfx.shared;
    let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0 / scale, h: 1080.0 / scale };
    let grown = beside.and_then(|w| Some((crate::overlay::grows_from(st, w)?, views::size(st, sh, ctx, w))));
    let bar = layout::islands(st, sh, &mut ctx, grown);
    let mut list: Vec<(What, Rect)> = vec![];
    let mut panels = vec![];
    for (i, r) in bar {
        match beside {
            Some(w) if grown.is_some_and(|g| g.0 == i) => {
                panels.push(r);
                list.push((w.clone(), r));
            }
            _ => list.push((What::Island(i), r)),
        }
    }
    if let (Some(w), None) = (beside, grown) {
        let s = views::size(st, sh, ctx, w);
        let r = if crate::overlay::in_the_middle(w) { layout::middle(ctx, s) } else { layout::popover(st, ctx, rect(ctx.w - 300.0, ctx.h - 50.0, 200.0, 40.0), s) };
        panels.push(r);
        list.push((w.clone(), r));
    }
    let area = layout::cards(st.cfg.bar.edge, ctx, &panels);
    let clear = views::cards::clear_size(sh);
    let corner = if st.cfg.bar.edge == Edge::Top { toast::CORNER_TOP_RIGHT } else { toast::CORNER_BOTTOM_RIGHT };
    let m = toast::Motion::default();
    let spec = StackSpec {
        corner,
        work: toast::layout::Rect { l: area.x as i32, t: area.y as i32, r: area.right() as i32, b: area.bottom() as i32 },
        w: views::cards::W as i32,
        margin: layout::MARGIN as i32,
        gap: layout::GAP as i32,
        shown: m.shown,
        peek: m.peek as i32,
        depth: m.peek_depth,
        shrink: m.peek_shrink,
        fade: m.peek_fade,
        clear: if open { clear.1 as i32 } else { 0 },
    };
    let heights: Vec<i32> = st.cards.iter().map(|c| views::cards::face(sh, c).h as i32).collect();
    let all = arrange(&spec, &heights, open, None);
    let mut order: Vec<_> = st.cards.iter().zip(&all.slots).collect();
    order.sort_by_key(|o| o.1.z);
    let px = gfx.offscreen(1920, 1080, scale, |p| {
        match &st.wallpaper {
            Some(b) => p.image(b, p.area(), 0.0, 1.0),
            None => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x3a4a7a)), (1.0, rgb(0xb0688c))], true),
        }
        let piece = |p: &mut Painter, w: &What, r: Rect, folded: bool| {
            if solid {
                p.fill(r, views::radius(w, r.h), st.pal.solid);
            }
            glass(p, st, r, views::radius(w, r.h));
            if !folded {
                view(p, st, ctx, w, r);
            }
        };
        for (w, r) in &list {
            piece(p, w, *r, false);
        }
        for (c, s) in &order {
            let o = &s.pose;
            if o.o > 0.0 {
                piece(p, &What::Card(c.no), rect(o.x as f32, o.y as f32, o.w as f32, o.h as f32), s.folded);
            }
        }
        if let Some(r) = all.clear {
            piece(p, &What::ClearCards, rect(r.r as f32 - clear.0, r.t as f32, clear.0, clear.1), false);
        }
    })?;
    Ok(Pixels { w: 1920, h: 1080, bgra: px })
}

/// Somebody has been copying for a while; the pictures are the ones Windows comes with.
fn copy(st: &mut State) {
    let utc = os::util::now();
    let mut put = |k, ago, p| {
        st.stash.push(k, utc - ago, p);
    };
    let mut at = 86400 * 3;
    for (i, name) in [
        "Screen\\img105",
        "Wallpaper\\ThemeB\\img25",
        "Wallpaper\\ThemeC\\img30",
        "Screen\\img104",
        "Wallpaper\\ThemeD\\img33",
        "Wallpaper\\ThemeA\\img21",
        "Wallpaper\\Windows\\img19",
        "Screen\\img101",
    ]
    .into_iter()
    .enumerate()
    {
        let path = format!("C:\\Windows\\Web\\{name}.jpg");
        if let Ok(Pixels { w, h, .. }) = os::image::load(&path, 4096) {
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            put(StashKind::Image(path), at, Some(Picture { w, h, bytes, shot: i % 2 == 1 }));
            at /= 3;
        }
    }
    put(StashKind::Text("#2f7cf6".into()), 400, None);
    put(
        StashKind::Text("The harbour office opens at eight. Bring the blue folder and both sets of keys, and ask for the tide table at the desk.\n\nThe boat leaves from the second pier.".into()),
        200,
        None,
    );
    put(StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), r"C:\Windows\win.ini".into()]), 120, None);
    put(StashKind::Text("https://www.rust-lang.org/learn".into()), 50, None);
    if let Some(i) = st.stash.items.iter().find(|i| i.shot()) {
        st.shot = Some(Shot { id: i.id, until: Instant::now() + Duration::from_secs(60), away: false });
    }
}

/// Two made-up modules, read the way real ones are.
/// What a module with a calendar would tell.
fn planned(st: &mut State) {
    use smooth_core::ext::News;
    let day = |n: i64| st.day.add(n).key();
    let mut n = 0;
    let mut event = |title: &str, start: String, end: String, calendar: &str| {
        n += 1;
        serde_json::json!({ "id": n.to_string(), "title": title, "start": start, "end": end, "calendar": calendar, "action": { "command": "open" }, "delete": { "command": "delete" } })
    };
    let mut all = vec![
        event("Harbour days", day(-1), day(2), "Town"),
        event("Dinner with Ola", format!("{}T19:00", day(0)), format!("{}T20:30", day(0)), "Family"),
        event("Night train to the coast", format!("{}T22:40", day(8)), format!("{}T06:15", day(9)), "Trips"),
        event("Sailing", day(9), day(12), "Trips"),
        event("Rent", day(-15), day(-14), ""),
        event("Rent", day(18), day(19), ""),
        event("Regatta", day(20), day(22), "Town"),
        event("Harbour plan", format!("{}T10:00", day(-10)), format!("{}T11:00", day(-10)), "Work"),
        event("Harbour plan", format!("{}T10:00", day(-3)), format!("{}T11:00", day(-3)), "Work"),
        event("Harbour plan", format!("{}T10:00", day(4)), format!("{}T11:00", day(4)), "Work"),
        event("Lunch with Per", format!("{}T12:30", day(-7)), format!("{}T13:30", day(-7)), "Family"),
    ];
    for (h, title) in ["Breakfast", "Harbour plan", "Call with Per", "Lunch", "Tide tables for the whole of next season, first draft", "Tea", "Choir"].iter().enumerate().map(|(i, t)| (8 + 2 * i, t)) {
        all.push(event(title, format!("{}T{h:02}:00", day(6)), format!("{}T{h:02}:45", day(6)), "Work"));
    }
    let days = serde_json::json!({ "from": day(-60), "until": day(100), "events": all, "add": { "command": "add" } });
    st.ext.hear(News::On([("diary".to_string(), "Diary".to_string())].into()));
    st.ext.hear(News::Days("diary".into(), smooth_core::days::read(&days)));
}

fn modules(st: &mut State) {
    use smooth_core::ext::{read, News};
    let now = views::module::now();
    let delete = |id: u32| serde_json::json!({ "part": "button", "label": "Delete", "icon": { "glyph": "trash" }, "role": "danger", "action": { "command": "delete", "input": { "id": id } } });
    let capture = serde_json::json!({
        "island": { "item": "island", "label": "Capture", "open": "recent", "parts": [{ "part": "icon", "glyph": "camera" }, { "part": "text", "text": "12", "role": "number" }] },
        "rec": {
            "item": "activity", "label": "Recording", "urgency": "high", "action": { "command": "stop" },
            "parts": [
                { "part": "dot", "label": "Recording", "role": "bad" }, { "part": "text", "text": "Recording", "role": "heading" }, { "part": "time", "since": now - 83_000, "role": "number" },
                { "part": "button", "label": "Stop", "icon": { "glyph": "stop" }, "role": "danger", "action": { "command": "stop" } }
            ],
            "more": [
                { "part": "note", "text": "The disk is nearly full. There is room for about nine more minutes.", "role": "warning" },
                { "part": "progress", "label": "Saving", "level": 0.4 }, { "part": "switch", "label": "Microphone", "on": true, "action": { "command": "mic" } },
                { "part": "button", "label": "Pause", "icon": { "glyph": "pause" }, "action": { "command": "pause" } }, { "part": "button", "label": "Stop", "icon": { "glyph": "stop" }, "role": "danger", "action": { "command": "stop" } }
            ]
        },
        "recent": { "item": "panel", "title": "Recent", "parts": [
            { "part": "row", "id": "1", "title": "Harbour", "detail": "4:00 PM", "icon": { "picture": "C:\\Windows\\Web\\Screen\\img100.jpg" }, "action": { "command": "open" }, "parts": [delete(1)] },
            { "part": "row", "id": "2", "title": "A title that is far too long to fit beside what stands at its end", "detail": "Yesterday", "icon": { "glyph": "video" }, "action": { "command": "open" }, "parts": [{ "part": "text", "text": "1:12", "role": "caption" }, delete(2)] },
            { "part": "row", "id": "3", "title": "Still being saved", "icon": { "glyph": "a name from later" }, "parts": [{ "part": "progress", "label": "Saving", "level": { "from": now - 6_000, "until": now + 4_000 } }] },
            { "part": "chart", "label": "Space used", "points": [2, 3, 3, 4, 6, 5, 7, 9, 9, 12, 11, 14] },
            { "part": "button", "label": "Take a picture", "icon": { "glyph": "camera" }, "role": "primary", "action": { "command": "shoot" } },
            { "part": "button", "label": "Options", "icon": { "glyph": "settings" }, "open": "options" }
        ] },
        "options": { "item": "panel", "title": "Options", "parts": [
            { "part": "text", "text": "Picture", "role": "title" },
            { "part": "text", "text": "What is saved when a picture of the screen is taken, and where it goes afterwards.", "role": "caption" },
            { "part": "choice", "label": "Format", "chosen": "png", "options": [{ "id": "png", "label": "PNG" }, { "id": "jpg", "label": "JPEG" }, { "id": "webp", "label": "WebP" }], "action": { "command": "format" } },
            { "part": "choice", "label": "Monitor", "chosen": "b", "options": [{ "id": "a", "label": "The one with the pointer" }, { "id": "b", "label": "The one with the active window" }, { "id": "c", "label": "All of them" }], "action": { "command": "monitor" } },
            { "part": "switch", "label": "Pointer in the picture", "on": false, "action": { "command": "pointer" } },
            { "part": "icon", "glyph": "timer" }, { "part": "text", "text": "Next one in" }, { "part": "time", "until": now + 65_000, "role": "number" },
            { "part": "ring", "label": "Memory", "level": 0.7 }, { "part": "text", "text": "Memory" },
            { "part": "progress", "label": "Looking for old pictures" },
            { "part": "note", "text": "All pictures are copied.", "role": "good" }, { "part": "note", "text": "The folder is not there any more.", "role": "bad" }
        ] },
        "tab": { "item": "tab", "title": "Capture", "glyph": "camera", "parts": [
            { "part": "row", "id": "1", "title": "Harbour", "detail": "4:00 PM", "icon": { "glyph": "picture" }, "action": { "command": "open" }, "parts": [delete(1)] },
            { "part": "row", "id": "2", "title": "Garden plan", "detail": "Yesterday", "icon": { "glyph": "picture" }, "action": { "command": "open" }, "parts": [delete(2)] },
            { "part": "switch", "label": "Keep all", "on": true, "action": { "command": "keep" } }
        ] },
        "menu": { "item": "menu_line", "title": "Take a picture", "icon": { "glyph": "camera" }, "action": { "command": "shoot" } }
    });
    let sync = serde_json::json!({
        "i": { "item": "island", "label": "Sync", "action": { "command": "now" }, "parts": [
            { "part": "ring", "label": "Copied", "level": 0.62 }, { "part": "text", "text": "Copying" }, { "part": "text", "text": "3 left", "role": "caption" },
            { "part": "chart", "label": "Speed", "points": [1, 2, 4, 3, 5, 6, 4, 7] }
        ] },
        "s": { "item": "island", "label": "Backup", "parts": [{ "part": "dot", "label": "Fine", "role": "good" }, { "part": "text", "text": "Backup", "role": "caption" }, { "part": "switch", "label": "Backup", "on": true, "action": { "command": "backup" } }] }
    });
    st.ext.hear(News::On([("capture", "Capture"), ("sync", "Sync")].map(|(i, n)| (i.to_string(), n.to_string())).into()));
    st.ext.hear(News::Items("capture".into(), read(&capture)));
    st.ext.hear(News::Items("sync".into(), read(&sync)));
    // They stand before what the day has made up.
    (st.code, st.timer) = (None, None);
}

/// A made-up module with mail beside a day and its tasks. `open`: one of the mails is being read.
fn mail(st: &mut State, open: bool) -> mantel_protocol::message::ItemRef {
    use serde_json::json;
    use smooth_core::ext::{at, read, News};
    let act = |command: &str, id: &str| json!({ "command": command, "input": { "id": id } });
    let button = |label: &str, glyph: &str, command: &str, id: &str| json!({ "part": "button", "label": label, "icon": { "glyph": glyph }, "action": act(command, id) });
    let list = [
        ("Ola", "Harbour plan", "Here is the plan for the new pier. Could you look at the second page before Friday?", "4:12 PM", true),
        ("Per", "Keys for the boat house", "I left both sets with the harbour office. They close at five today.", "3:40 PM", true),
        ("Tide tables", "Your tables for June", "High water on the first is at 6:20 AM. The whole month is in the file.", "1:05 PM", false),
        ("The committee of the harbour association", "Minutes of the meeting in April and what was decided about the crane", "Thank you all for coming.", "11:30 AM", true),
        ("Ola", "Re: Paint for the hull", "Blue it is. I will order four cans.", "9:02 AM", false),
        ("Lighthouse Library", "A book you asked for is here", "We keep it for you until the end of next week.", "8:15 AM", false),
        ("Per", "Photos from Sunday", "The one with the gulls is the best of them.", "Wed", false),
        ("Rowing club", "Boats for the summer", "Please say which weekends you would like to have.", "Wed", false),
        ("Ola", "Lunch on Thursday?", "The place at the second pier has opened again.", "Tue", false),
        ("Tide tables", "Your tables for May", "High water on the first is at 5:48 AM.", "Mon", false),
        ("Harbour office", "Your berth is paid", "Thank you. It is yours until the end of September.", "Mon", false),
        ("Per", "Rope", "Twelve metres should do.", "May 8", false),
    ];
    let mails = list.iter().enumerate().map(|(i, (from, about, text, time, new))| {
        let id = format!("m{}", i + 1);
        json!({ "part": "row", "id": id, "title": from, "detail": about, "text": text, "aside": time, "strong": new, "action": act("read", &id),
            "parts": [button("Archive", "archive", "archive", &id), button("Delete", "trash", "delete", &id)] })
    });
    let inbox = json!({ "part": "section", "id": "inbox", "title": "Inbox", "main": true, "parts": mails.collect::<Vec<_>>() });
    let text = "Hello,\n\nhere is the plan for the new pier: harbour.example/plan. The second page has the part about the crane, and that is the one I am not sure about. If we move it ten metres to the west there is room for two more boats, but the path to the office gets longer.\n\nCould you look at it before Friday? Per has the old drawings, and there are photos of how it looked before the storm on the page of the association.\n\nThe rules for building near the water are long, but the short version is here: water.example/rules\n\nThank you, and see you on Friday\nOla";
    let link = |words: &str, to: &str| {
        let from = text.find(words).map_or(0, |i| text[..i].chars().count());
        json!({ "from": from, "to": from + words.chars().count(), "link": to })
    };
    let links = [
        link("harbour.example/plan", "https://harbour.example/plan"),
        link("photos of how it looked before the storm on the page of the association", "https://association.example/photos"),
        link("water.example/rules", "https://water.example/rules"),
    ];
    let one = json!({ "part": "section", "id": "mail:m1", "title": "Harbour plan", "main": true, "back": { "command": "inbox" }, "parts": [
        { "part": "row", "id": "c1", "title": "Per", "detail": "per@harbour.example", "text": "The old drawings are in the boat house.", "aside": "Mon, 9:30 AM", "action": act("unfold", "c1") },
        { "part": "row", "id": "c2", "title": "Per", "detail": "per@harbour.example", "aside": "Tue, 8:05 AM", "action": act("unfold", "c2") },
        { "part": "prose", "text": "Does anybody know who has the new plan?\n\nPer" },
        { "part": "row", "id": "c3", "title": "Ola", "detail": "ola@harbour.example", "aside": "4:12 PM", "action": act("unfold", "c3") },
        { "part": "prose", "text": text, "links": links },
        { "part": "field", "id": "reply:m1", "label": "Reply to Ola", "action": act("reply", "m1") },
        button("Archive", "archive", "archive", "m1"), button("Delete", "trash", "delete", "m1")
    ] });
    let task = |id: &str, title: &str, day: Option<&str>, detail: Option<&str>, on: bool| {
        json!({ "part": "row", "id": id, "title": title, "aside": detail, "check": { "on": on, "action": act("tick", id) }, "edit": {
            "id": id, "label": "Title", "text": title, "action": act("rename", id),
            "parts": [{ "part": "day", "label": "Due", "day": day, "action": act("due", id) }, { "part": "button", "label": "Delete", "role": "danger", "action": act("remove", id) }] } })
    };
    let day = json!({ "part": "section", "id": "day", "title": "Today and tasks", "parts": [
        { "part": "row", "id": "e1", "title": "Meeting on the pier", "detail": "5:00 PM to 6:00 PM", "action": act("event", "e1") },
        { "part": "field", "id": "new", "label": "Add a task", "action": { "command": "add" } },
        task("t1", "Look at the harbour plan", Some("2026-05-14"), Some("Today"), false),
        task("t2", "Call Per about the keys", Some("2026-05-15"), Some("Tomorrow"), false),
        task("t3", "Ask at the harbour office whether the berth can be longer", None, None, false),
        task("t4", "Order paint", None, None, true)
    ] });
    let panel = json!({ "item": "panel", "title": "Mail and tasks", "parts": [if open { one } else { inbox }, day] });
    st.ext.hear(News::On([("mail".to_string(), "Mail".to_string())].into()));
    st.ext.hear(News::Items("mail".into(), read(&json!({ "panel": panel }))));
    at("mail", "panel")
}

/// Made-up modules in every state that the settings can show. `few`: only so much that the shortcuts are in the picture.
fn installed(st: &mut State, few: bool) {
    use serde_json::json;
    use smooth_core::ext::{self, News};
    let read = |v| ext::installed(&v);
    let mut all = json!({
        "capture": { "state": "on", "name": "Capture", "version": "1.0.0" },
        "google": { "state": "off", "name": "Google", "version": "1.0.0" },
        "library": { "state": "starting", "name": "Library", "version": "1.0.0" },
        "sync": { "state": "held", "name": "Sync", "version": "1.0.0", "why": "it ended by itself with 1" }
    });
    let mut settings = json!([
        { "key": "format", "title": "Format", "value": { "type": "string", "enum": ["PNG", "JPEG", "WebP"] }, "default": "PNG" },
        { "key": "pointer", "title": "Pointer in the picture", "about": "Also in recordings", "value": { "type": "boolean" }, "default": true },
        { "key": "wait", "title": "Seconds before the picture", "value": { "type": "integer", "minimum": 0 }, "default": 3 },
        { "key": "folder", "title": "Folder", "value": { "type": "string" }, "default": "C:\\Pictures\\Harbour and everything around it" },
        { "key": "monitor", "title": "Monitor", "value": { "type": "string", "enum": ["The one with the pointer", "The one with the active window", "All of them"] }, "default": "All of them" }
    ]);
    if let (true, Some(m), Some(s)) = (few, all.as_object_mut(), settings.as_array_mut()) {
        m.retain(|id, _| id == "capture");
        s.drain(..3);
    }
    st.ext.hear(News::Installed(read(all)));
    st.ext.hear(News::Settings("capture".into(), serde_json::from_value(settings).unwrap_or_default()));
    let shortcuts = json!({ "capture": {
        "record": { "title": "Record the screen", "keys": "Ctrl+Shift+R", "state": "on" },
        "shoot": { "title": "Take a picture", "keys": "Win+Shift+S", "state": "taken", "own": true },
        "text": { "title": "Read the text in a picture", "state": "none" },
        "window": { "title": "Take a picture of a window", "keys": "Ctrl+Alt+W", "state": "taken", "by": "Library" }
    } });
    st.ext.hear(News::Shortcuts(serde_json::from_value(shortcuts).unwrap_or_default()));
}

/// Some of the modules as they are when somebody meets them.
fn found(st: &mut State) {
    use mantel_protocol::json;
    use smooth_core::ext::{installed as read, Listed, News};
    let texts = [
        include_str!("../../files/module.json"),
        include_str!("../../menu/module.json"),
        include_str!("../../miniplayer/module.json"),
        include_str!("../../pointers/module.json"),
        include_str!("../../recording/module.json"),
        include_str!("../../tiling/module.json"),
    ];
    let all: Vec<_> = texts.iter().filter_map(|t| mantel_protocol::Manifest::read(t).ok()).map(|m| m.0).collect();
    st.ext.hear(News::On(all.iter().map(|m| (m.id.clone(), m.name.clone())).collect()));
    let states: serde_json::Map<_, _> = all.iter().map(|m| (m.id.clone(), json!({ "state": "on", "name": m.name, "version": m.version }))).collect();
    st.ext.hear(News::Installed(read(&states.into())));
    for m in all {
        // Beside this one, where it is built to.
        let program = std::env::current_exe().ok().map(|p| p.with_file_name(&m.program).to_string_lossy().into_owned());
        st.ext.hear(News::Listed(m.id.clone(), Listed { program, ..Listed::of(&m) }));
        st.ext.hear(News::Settings(m.id.clone(), m.settings));
        st.ext.hear(News::Values(m.id, json!({})));
    }
    st.join_modules();
    let pointers = json!({ "menu": { "item": "menu_line", "title": "Mouse pointers", "icon": { "glyph": "cursor" }, "action": { "command": "open" } } });
    st.ext.hear(News::Items("pointers".into(), smooth_core::ext::read(&pointers)));
    let line = json!({ "setup": { "item": "menu_line", "title": "Set up the mini player", "icon": { "glyph": "video" }, "action": { "command": "open" }, "setup": true } });
    st.ext.hear(News::Items("miniplayer".into(), smooth_core::ext::read(&line)));
}

/// A search with made-up files.
fn looked(st: &mut State, q: &str, how: Option<&str>) {
    use smooth_core::looking::{begins, Index};
    use smooth_platform::files::{Answer, Hit};
    st.drafts.insert(Field::Search, TextBox::new(q));
    st.field = Some(Field::Search);
    crate::search::typed(st);
    st.looking.begin(true, []);
    if how == Some("") {
        return;
    }
    let all = [
        (r"projects\boat\src\folder", true),
        (r"projects\garden\src\folder", true),
        (r"Documents\old-folder", true),
        (r"projects\boat\files", true),
        (r"projects\garden\files", true),
        (r"projects\boat\ui\explorer", true),
        (r"Pictures\explorer.png", false),
        (r"Documents\Harbour plan.docx", false),
        (r"Pictures\harbour at dusk.jpg", false),
        (r"Documents\Harbour", true),
    ];
    let hits = all.map(|(p, folder)| Hit { name: p.rsplit('\\').next().unwrap_or(p).into(), path: format!(r"C:\Users\Public\{p}"), folder });
    let hits = hits.into_iter().filter(|h| begins(q, &h.name)).collect();
    let index = match how {
        Some("off") => Index::Off,
        Some("building") => Index::Building,
        _ => Index::Good,
    };
    crate::search::files(st, Answer { query: q.into(), hits, within: false, last: true, index });
    st.looking.settle();
}

/// Made-up notices of two modules among those of Windows. One of them Windows has as well.
fn notices(st: &mut State) {
    use smooth_core::ext::{read, News};
    let now = views::module::now();
    let hide = serde_json::json!({ "command": "hide" });
    let button = |label: &str, icon: &str, role: &str| serde_json::json!({ "label": label, "icon": { "glyph": icon }, "role": role, "action": { "command": "do" } });
    let mail = serde_json::json!({
        "m1": {
            "item": "notice", "source": "Mail", "title": "Harbour plan", "text": "The boat leaves from the second pier.\nBring the blue folder and both sets of keys.",
            "icon": { "glyph": "mail" }, "time": now - 20_000, "show": "card", "dismiss": hide, "action": { "command": "open" },
            "buttons": [button("Mark read", "mail-open", "normal"), button("Reply", "reply", "normal")]
        },
        "m2": { "item": "notice", "source": "Mail", "title": "Tide table for the week", "icon": { "glyph": "mail" }, "time": now - 400_000, "dismiss": hide, "action": { "command": "open" } },
        "m3": { "item": "notice", "source": "Mail", "title": "Olek Kowal", "text": "Are we still on for tomorrow? I can bring the prints.", "icon": { "glyph": "mail" }, "time": now - 240_000, "dismiss": hide }
    });
    let phone = serde_json::json!({
        "p1": { "item": "notice", "source": "Messages", "title": "Ola", "text": "I am at the north entrance", "time": now - 120_000, "group": "ola", "dismiss": hide, "leads": { "to": [{ "link": "https://chat.example/" }] } },
        "p2": {
            "item": "notice", "source": "A messenger with a long name", "title": "A title that is far too long to fit beside the time and the name of the app",
            "text": "Words that go on and on, so that they need more than the two lines there are for them in a row of the list, whatever else is in it.",
            "icon": { "picture": "C:\\Windows\\Web\\Screen\\img100.jpg" }, "time": now - 7_300_000, "dismiss": hide,
            "buttons": [button("Open the conversation on this computer", "open", "primary"), button("Mark read", "check", "normal"), button("Delete for good", "trash", "danger")]
        },
        "p3": { "item": "notice", "source": "Messages", "title": "Ola", "text": "Where are you?\nWe start at 4:00 PM", "time": now - 60_000, "group": "ola", "dismiss": hide, "buttons": [
            { "label": "Reply", "icon": { "glyph": "reply" }, "action": { "command": "do" }, "field": { "id": "ola", "label": "Reply to Ola", "lines": ["The boat leaves from the second pier, not from the first one as I told you.", "You: Fine, I have the keys", "Where are you?", "We start at 4:00 PM"] } },
            button("Mark as read", "check", "normal"), button("harbour.example", "link", "normal")
        ], "leads": { "to": [{ "link": "https://chat.example/" }] } },
        "p4": {
            "item": "notice", "source": "Weather", "title": "Wind from the north-west", "time": now - 90_000, "dismiss": hide,
            "text": "Strong gusts are expected along the coast from the late afternoon on.\nBoats that are not needed should stay in the harbour, and everything loose on the piers should be tied down or brought inside before 4:00 PM.\nThe next report comes in the evening."
        }
    });
    st.ext.hear(News::On([("mail", "Mail"), ("phone", "Phone")].map(|(i, n)| (i.to_string(), n.to_string())).into()));
    st.ext.hear(News::Items("mail".into(), read(&mail)));
    st.ext.hear(News::Items("phone".into(), read(&phone)));
    st.gather();
}

/// The parts of views, each in a file of its own and without the glass, for putting them together elsewhere.
/// `layers.json` says where everything goes. A view can have a value: `pill-volume:0.4`, `search:timer 10`.
fn layers(gfx: &Rc<Gfx>, demo: impl Fn() -> State, mut icons: std::collections::HashMap<String, Option<Rc<Bitmap>>>, dir: &std::path::Path, names: &[&String], scale: f32) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let sh = &gfx.shared;
    let four = |r: Rect| serde_json::json!([r.x, r.y, r.w, r.h]);
    let hex = |c: Color| serde_json::json!([c.r, c.g, c.b, c.a]);
    let mut all = serde_json::Map::new();
    for (n, full) in names.iter().enumerate() {
        let (name, value) = full.split_once(':').unwrap_or((full, ""));
        let mut st = demo();
        let Some(list) = pick(&mut st, name) else {
            eprintln!("unknown view: {name}");
            continue;
        };
        let number = value.parse::<f32>().ok();
        match (name, number) {
            ("pill-volume", Some(v)) => st.sound.volume = v,
            ("pill-timer", Some(v)) => st.timer = Some(Timer { total: 600, ends: Instant::now(), paused: None, focus: false }).map(|t| Timer { ends: t.ends + Duration::from_secs_f32(v), ..t }),
            ("switcher", Some(v)) => {
                st.selected = v as usize;
                st.switch.truncate(6);
            }
            ("search", _) if !value.is_empty() => {
                st.drafts.insert(Field::Search, TextBox::new(value));
                st.results = crate::search::results(&st, value);
                st.selected = 0;
            }
            _ => {}
        }
        let mut ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let whole = list.is_empty();
        let parts: Vec<(What, Rect)> = if whole {
            layout::islands(&st, sh, &mut ctx, None).into_iter().map(|(i, r)| (What::Island(i), r)).collect()
        } else {
            let s = views::size(&st, sh, ctx, &list[0]);
            vec![(list[0].clone(), rect(0.0, 0.0, s.0, s.1))]
        };
        for (what, r) in parts {
            let key = match &what {
                What::Island(i) if whole => format!("{full}/{}", format!("{i:?}").to_lowercase()),
                _ => full.to_string(),
            };
            let file = |k: &str| format!("{n}{}{k}.png", if whole { key.rsplit('/').next().unwrap_or("") } else { "" });
            let mut out = Out::default();
            // Twice: the first time finds out which pictures are needed.
            for _ in 0..2 {
                st.icons.borrow_mut().extend(icons.clone());
                let (w, h) = ((r.w * scale).ceil() as u32, (r.h * scale).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale, |p| {
                    p.inner(rect(0.0, 0.0, r.w, r.h), |p| {
                        let mut ui = Ui::new(p, &st, ctx);
                        views::draw(&mut ui, &what);
                        out = ui.out;
                    });
                    for (i, a) in out.scrolled().into_iter().enumerate() {
                        p.clip(a.area);
                        p.inner(rect(a.area.x, a.area.y, a.area.w, a.total), |p| {
                            let mut ui = Ui::new(p, &st, ctx);
                            ui.pane = i;
                            views::body(&mut ui, &what)
                        });
                        p.unclip();
                    }
                })?;
                os::image::save_png(&dir.join(file("")), &Pixels { w, h, bgra })?;
                for k in st.wanted.borrow_mut().drain() {
                    icons.entry(k.clone()).or_insert_with(|| crate::icons::load(&k, None).map(|p| Bitmap::new(p.w, p.h, p.bgra)));
                }
            }
            let mut sprites = vec![];
            for (i, s) in out.sprites.iter().enumerate() {
                let (w, h) = ((s.r.w * scale * 1.5).ceil() as u32, (s.r.h * scale * 1.5).ceil() as u32);
                let bgra = gfx.offscreen(w, h, scale * 1.5, |p| draw_sprite(p, &st.pal, &s.draw, p.area()))?;
                let name = file(&format!("-{i}"));
                os::image::save_png(&dir.join(&name), &Pixels { w, h, bgra })?;
                sprites.push(serde_json::json!({ "key": s.key, "at": four(s.r), "file": name }));
            }
            let view = serde_json::json!({
                "file": file(""), "at": four(r), "radius": views::radius(&what, r.h), "sprites": sprites,
                "ring": out.ring.map(|(r, q)| serde_json::json!([r.x, r.y, r.w, r.h, q])),
                "wave": out.wave.map(|(r, c)| serde_json::json!({ "at": four(r), "colour": hex(c) })),
                "caret": out.caret.map(four),
                "windows": out.thumbs.iter().map(|(h, r)| serde_json::json!({ "id": h, "at": four(*r) })).collect::<Vec<_>>(),
                "spots": out.spots.iter().map(|s| serde_json::json!({ "name": s.label, "at": four(s.r) })).collect::<Vec<_>>(),
            });
            all.insert(key, view);
        }
        let p = &st.pal;
        all.insert("palette".into(), serde_json::json!({ "accent": hex(p.accent), "text": hex(p.text), "dim": hex(p.dim), "rim": hex(p.rim), "top": hex(p.tint.0), "bottom": hex(p.tint.1) }));
    }
    let _ = std::fs::write(dir.join("layers.json"), serde_json::Value::Object(all).to_string());
    Ok(())
}

fn agent(title: &str, phase: Phase) -> Agent {
    Agent { id: title.into(), title: title.into(), project: "Notes".into(), run: String::new(), phase }
}

fn glass(p: &mut Painter, st: &State, r: Rect, radius: f32) {
    for i in (1..=14).rev() {
        let g = i as f32 * 1.6;
        p.fill(rect(r.x - g, r.y - g + 5.0, r.w + 2.0 * g, r.h + 2.0 * g), radius + g, Color::BLACK.alpha(if st.pal.dark { 0.018 } else { 0.007 }));
    }
    p.fill_gradient(r, radius, &[(0.0, st.pal.tint.0), (1.0, st.pal.tint.1)], false);
    p.stroke(r, radius, 1.0, st.pal.rim);
}

/// One view the way the compositor would show it.
pub fn view(p: &mut Painter, st: &State, ctx: Ctx, w: &What, r: Rect) -> Out {
    let mut out = Out::default();
    p.inner(r, |p| {
        let mut ui = Ui::new(p, st, ctx);
        views::draw(&mut ui, w);
        out = ui.out;
        if let Some((r, q)) = out.ring {
            p.stroke(r, q, 2.0, st.pal.accent);
        }
        for s in &out.sprites {
            draw_sprite(p, &st.pal, &s.draw, s.r);
        }
        if let Some((r, c)) = out.wave {
            for i in 0..5 {
                let h = r.h * [0.45, 0.8, 1.0, 0.6, 0.3][i];
                p.fill(rect(r.x + i as f32 * 5.6, r.cy() - h / 2.0, 3.4, h), 1.7, c);
            }
        }
        if let Some((r, t, s)) = &out.marquee {
            p.text(t, *r, *s);
        }
        if let Some(r) = out.caret {
            p.fill(r, 0.8, st.pal.accent);
        }
        for (_, r) in &out.thumbs {
            p.fill_gradient(*r, 9.0, &[(0.0, rgb(0x2b3350)), (1.0, rgb(0x10131f))], false);
        }
        for (i, a) in out.scrolled().into_iter().enumerate() {
            p.clip(a.area);
            p.inner(rect(a.area.x, a.area.y, a.area.w, a.total), |p| {
                let mut ui = Ui::new(p, st, ctx);
                ui.pane = i;
                views::body(&mut ui, w);
                let o = ui.out;
                if let Some((r, q)) = o.ring {
                    p.stroke(r, q, 2.0, st.pal.accent);
                }
                if let Some(c) = o.caret {
                    p.fill(c, 0.8, st.pal.accent);
                }
            });
            p.unclip();
        }
    });
    out
}
fn paint(gfx: &Rc<Gfx>, st: &State, list: &[What], scale: f32, screen: (f32, f32)) -> Result<(u32, u32, Vec<u8>)> {
    let sh = &gfx.shared;
    let mut ctx = Ctx { apps: 10, monitor: 1, w: screen.0, h: screen.1 };
    let (w, h) = match list.first() {
        None => (screen.0, 130.0),
        Some(x) => {
            let s = views::size(st, sh, ctx, x);
            (s.0 + 80.0, s.1 + 80.0)
        }
    };
    let (pw, ph) = ((w * scale) as u32, (h * scale) as u32);
    let px = gfx.offscreen(pw, ph, scale, |p| {
        match &st.wallpaper {
            Some(b) => p.image(b, p.area(), 0.0, 1.0),
            None => p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x3a4a7a)), (1.0, rgb(0xb0688c))], true),
        }
        match list.first() {
            None => {
                let all = layout::islands(st, sh, &mut ctx, None);
                for (i, r) in all {
                    let r = r.offset(0.0, h - ctx.h);
                    let what = What::Island(i);
                    glass(p, st, r, views::radius(&what, r.h));
                    view(p, st, ctx, &what, r);
                }
            }
            Some(x) => {
                let r = rect(40.0, 40.0, w - 80.0, h - 80.0);
                glass(p, st, r, views::radius(x, r.h));
                view(p, st, ctx, x, r);
            }
        }
    })?;
    Ok((pw, ph, px))
}

/// A made-up day, so that every view has something to show.
fn demo(dark: bool, wall: Option<&str>, accent: Option<Color>) -> State {
    let mut cfg = Config::default();
    cfg.general.name = "Ada".into();
    cfg.bar.order = vec![Island::Wallpaper, Island::Github, Island::Cpu, Island::Memory, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::Disk, Island::ShowDesktop];
    cfg.weather.town = Some(Town { name: "Kraków".into(), region: "Małopolskie, Polska".into(), lat: 50.0, lon: 20.0 });
    cfg.feeds.github = "ada".into();
    cfg.bar.hidden_apps = vec!["Hidden".into()];
    let mut st = State::new(cfg, os::util::SystemLook { dark, transparency: true, animations: true, h24: true, language: "en", accent: None });
    let day = Date::new(2026, 5, 14);
    (st.now, st.day) = (day.at(16 * 60 + 29), day);
    st.user = "Ada Nowak".into();
    let picture = match wall {
        Some(f) => os::image::load(f, if accent.is_some() { 4096 } else { 480 }).ok(),
        None => None,
    };
    if let (None, Some(a)) = (&picture, accent) {
        st.accent = a;
        st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
    }
    if let Some(mut p) = picture {
        match accent {
            Some(a) => {
                st.accent = a;
                st.cfg.bar.order.retain(|i| *i != Island::Wallpaper);
            }
            None => {
                st.accent = smooth_core::color::accent(&p.rgba()).unwrap_or(st.accent);
                p.blur(9);
            }
        }
        st.wallpaper = Some(Bitmap::new(p.w, p.h, p.bgra));
    }
    st.pal = Palette::new(dark, st.accent, st.cfg.look.tint);
    let app = |id: &str, name: &str, t: &str| os::apps::App { id: id.into(), name: name.into(), target: t.into(), ..Default::default() };
    st.apps = vec![
        app("Microsoft.Windows.Explorer", "Explorer", ""),
        app("Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Notepad", ""),
        app("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", "Calculator", ""),
        app("Microsoft.Paint_8wekyb3d8bbwe!App", "Paint", ""),
        app("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", "Terminal", ""),
        app("MSEdge", "Microsoft Edge", ""),
        app("Notes", "Notes", ""),
        app("windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", "Settings", ""),
    ];
    let notes = &mut st.apps[6];
    (notes.target, notes.remove) = (r"C:\Program Files\Notes\notes.exe".into(), Remove::Entry(Entry { name: "Notes".into(), ..Default::default() }));
    let ids: Vec<String> = st.apps.iter().map(|a| a.id.clone()).collect();
    st.taskbar_pins = ids[..5].to_vec();
    st.tasks = ids
        .iter()
        .enumerate()
        .map(|(i, id)| Task { id: id.clone(), windows: if i % 2 == 0 { (0..1 + i as isize / 3).map(|k| (i * 10) as isize + k + 1).collect() } else { vec![] }, pinned: i < 5 })
        .collect();
    for t in &st.tasks {
        for w in &t.windows {
            st.owner.insert(*w, t.id.clone());
            let title = match w {
                1 => "Pictures",
                21 => "Calculator",
                41 => "cargo build",
                42 => "~/projects",
                61 => "Packing list",
                62 => "Recipes",
                _ => "Ideas for the garden",
            };
            st.wins.push(os::wins::Win { hwnd: *w, title: title.into(), aumid: t.id.clone(), exe: String::new(), pid: 1, minimized: w % 4 == 3, monitor: 1 });
        }
    }
    st.active = 21;
    st.attention.insert(61);
    st.switch = st.wins.iter().map(|w| w.hwnd).collect();
    st.selected = 1;
    let mut cover = vec![];
    for y in 0..96u32 {
        for x in 0..96u32 {
            let d = ((x as f32 - 60.0).hypot(y as f32 - 38.0) / 26.0).min(1.0);
            cover.extend_from_slice(&[(150.0 - 70.0 * d) as u8, (120.0 + 60.0 * (1.0 - d)) as u8, (240.0 - 60.0 * d - y as f32 * 0.6) as u8, 255]);
        }
    }
    let cover = Arc::new(Pixels { w: 96, h: 96, bgra: cover });
    let tint = smooth_core::color::accent(&cover.rgba());
    st.cover = Some((cover.clone(), Bitmap::new(96, 96, cover.bgra.clone()), tint));
    st.track = Some(os::media::Track {
        app: "MSEdge".into(),
        title: "Northern Lights".into(),
        artist: "The Quiet Hours".into(),
        cover: Some(cover),
        playing: true,
        position: 83.0,
        duration: 214.0,
        at: Instant::now(),
        can_next: true,
        can_prev: true,
        can_seek: true,
        sources: 2,
    });
    let dev = |id: &str, name: &str, h| os::audio::Device { id: id.into(), name: name.into(), headphones: h };
    let ses = |exe: &str, volume, muted| os::audio::Session { exe: exe.into(), volume, muted, playing: true };
    st.sound = os::audio::Sound {
        volume: 0.62,
        muted: false,
        device: "a".into(),
        devices: vec![dev("a", "Headphones", true), dev("b", "Desk speakers", false)],
        sessions: vec![ses(r"C:\Windows\explorer.exe", 0.8, false), ses(r"C:\Windows\notepad.exe", 0.4, true), ses("", 0.5, false)],
        turned: None,
    };
    let wifi = |s: &str, signal, secure, known, connected| os::net::Wifi { ssid: s.into(), signal, secure, known, connected, profile: String::new() };
    let bt = |n: &str, connected, battery| os::net::Bluetooth { name: n.into(), connected, battery };
    st.net = os::net::Net {
        online: true,
        name: "Lighthouse".into(),
        wireless: true,
        bars: 3,
        wifi: Some(true),
        scanning: false,
        bluetooth: Some(true),
        networks: vec![wifi("Lighthouse", 90, true, true, true), wifi("Harbour Guest", 70, false, false, false), wifi("Library", 40, true, false, false)],
        blocked: false,
        failed: Some("Harbour Guest".into()),
        devices: vec![bt("Headphones", true, Some(80)), bt("Keyboard", false, None)],
    };
    st.wifi_ask = Some("Library".into());
    st.battery = Some(os::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: Some(312) });
    st.screens = vec![os::power::Screen { monitor: 1, level: 0.7 }];
    st.mode = Some(os::power::Mode::Balanced);
    st.plans = vec![os::power::Plan { id: 1, name: "Balanced".into(), active: true }, os::power::Plan { id: 2, name: "High performance".into(), active: false }];
    const GB: u64 = 1 << 30;
    let disk = |letter, label: &str, free, total, busy| os::stats::Disk { letter, label: label.into(), free: free * GB, total: total * GB, busy };
    st.stats = os::stats::Stats { cpu: 0.41, mem_used: 27 * GB, mem_total: 32 * GB, disks: vec![disk('C', "", 296, 953, 0.23), disk('D', "Games", 120, 1862, 0.04)], down: 1.4e6, up: 9.2e4 };
    st.cpu = (0..60).map(|i| 0.25 + 0.2 * (i as f32 * 0.35).sin().abs() + if i % 13 == 0 { 0.25 } else { 0.0 }).collect();
    st.traffic = (0..60).map(|i| (6e5 + 5e5 * (i as f32 * 0.3).sin(), 1e5 + 8e4 * (i as f32 * 0.5).cos())).collect();
    st.top = [("explorer", 0.12, 900), ("notepad", 0.06, 420), ("regedit", 0.02, 300), ("write", 0.01, 210), ("hh", 0.01, 120), ("splwow64", 0.0, 80)]
        .iter()
        .map(|p| os::stats::Process { exe: format!(r"C:\Windows\{}.exe", p.0), cpu: p.1, memory: p.2 << 20 })
        .collect();
    let utc = os::util::now();
    let note = |id, app: &str, aumid: &str, title: &str, body: &str, ago| os::notify::Note {
        id,
        app: app.into(),
        aumid: aumid.into(),
        title: title.into(),
        body: body.into(),
        at: utc - ago,
        face: None,
        link: None,
    };
    st.notes = vec![
        note(1, "Mail", "MSEdge", "Olek Kowal", "Are we still on for tomorrow? I can bring the prints.", 240),
        note(2, "Calendar", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Design review", "Starts in 15 minutes in the small room", 3000),
    ];
    st.gather();
    st.code = Some(Code { digits: "482913".into(), from: "Messages".into(), copied: false, until: Instant::now() + Duration::from_secs(60) });
    for (t, k) in [
        (500, StashKind::Text("https://www.rust-lang.org/learn".into())),
        (90, StashKind::Files(vec![r"C:\Windows\notepad.exe".into(), "b".into()])),
        (40, StashKind::Text("Meet at the north entrance, 13:00".into())),
        (5, StashKind::Code { code: "482913".into(), from: "Messages".into() }),
    ] {
        st.stash.push(k, utc - t, None);
    }
    st.stash.items[1].pinned = true;
    st.todos = [("Send the invoice", false), ("Water the plants", false), ("Book train tickets", true)].iter().map(|t| Todo { text: t.0.into(), done: t.1, day }).collect();
    let ev = |t: &str, place: &str, d: i64, m: i64, len: i64| Event { title: t.into(), place: place.into(), start: day.add(d).at(m), end: day.add(d).at(m + len), all_day: false };
    st.events = vec![ev("Design review", "Small room", 0, 990, 45), ev("Dinner with Ola", "", 0, 1140, 90), ev("Dentist", "", 2, 600, 30), ev("Release day", "", 4, 540, 60)];
    st.own = vec![OwnEvent { title: "Call the bank".into(), start: day.at(17 * 60 + 30) }];
    st.weather = Some(Weather {
        temp: 17.0,
        feels: 15.4,
        wind: 14.0,
        humidity: 62.0,
        sky: Sky::Partly,
        day: true,
        hours: (0..24).map(|i| (((16 + i) % 24) as u8, 17.0 - i as f32 * 0.4, if i % 5 == 3 { Sky::Rain } else { Sky::Partly }, i as f32 * 7.0 % 60.0)).collect(),
        days: (0..7).map(|i| (day.add(i), 6.0 + i as f32, 15.0 + (i % 3) as f32 * 2.0, [Sky::Partly, Sky::Rain, Sky::Clear][i as usize % 3])).collect(),
    });
    let win = |label: &str, used, left, length| Window { label: label.into(), used, resets_at: utc + left, length };
    let plan = |id: &str, name: &str, maker: &str, windows, ago| Plan { id: id.into(), name: name.into(), maker: maker.into(), windows, seen: utc - ago, spare: 0 };
    st.accounts = vec![
        plan("claude", "Claude", "Claude", vec![win("", 58.0, 7200, 18000), win("", 34.0, 4 * 86400, 7 * 86400)], 0),
        plan("codex", "Codex", "Codex", vec![win("", 81.0, 9000, 18000), win("", 61.0, 2 * 86400, 7 * 86400)], 4000),
    ];
    st.found = crate::jobs::Found { t3: Some(2), claude: true, ..Default::default() };
    st.github = (0..200).map(|i| (day.add(i - 199), [0, 2, 1, 3, 4, 0, 1][(i * i) as usize % 7], (i * i) as u32 % 7 * 2)).map(|(d, l, n)| (d, l, if l == 0 { 0 } else { n.max(1) })).collect();
    for d in 0..7 {
        for (i, a) in ids.iter().enumerate().take(5) {
            st.screen.add(day.add(-d), a, 900 * (5 - i as i64) + d * 700);
        }
    }
    st.recent = vec![("notepad.exe".into(), r"C:\Windows\notepad.exe".into()), ("win.ini".into(), r"C:\Windows\win.ini".into())];
    st.wallpapers = os::wallpaper::choices(12);
    st.towns = vec![];
    st
}
