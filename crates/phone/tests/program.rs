//! The program as Core would meet it, what the bar gets, and pictures of the window. No phone is paired, so nothing leaves the
//! computer.

use mantel_check::{check, Options};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::{offscreen, system, Line, State, Tokens};
use mantel_phone::engine::Engine;
use mantel_phone::keep::Paired;
use mantel_phone::pair::No;
use mantel_phone::parcels::{not, End, Parcel, Way};
use mantel_phone::talk::{Say, Why};
use mantel_phone::window::{size, Form, Step};
use mantel_phone::{module, show, tls};
use mantel_protocol::item::{self, Item, Show};
use mantel_protocol::{json, Manifest};
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("mantel-phone-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&f).unwrap();
    f
}

#[test]
fn the_checker_of_mantel_is_content() {
    let folder = folder("check");
    let to = folder.join("modules").join("phone");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-phone"), to.join("mantel-phone.exe")).unwrap();
    std::fs::write(to.join("module.json"), module::MANIFEST).unwrap();
    // Not `pair`, which opens the window.
    let calls = vec![("forget".into(), json!({})), ("hide".into(), json!({ "id": "a" })), ("stop_test".into(), json!({})), ("record".into(), json!({ "hours": 1 }))];
    let r = check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    println!("skipped: {:?}", r.skipped);
    assert!(r.passed() && r.faults.is_empty(), "{:#?}", r.faults);
}

#[test]
fn only_the_person_speaks_for_the_person() {
    for command in ["answer", "send_clip", "ring", "follow"] {
        assert!(module::may(command, "bar") && module::may(command, "core"));
        assert!(["tool", "capture", ""].iter().all(|from| !module::may(command, from)), "{command}");
    }
    for command in ["open", "show", "stop_files"] {
        assert!(module::may(command, "bar") && !module::may(command, "library"), "{command}");
    }
    assert!(["bar", "core", "library", "capture", "recording", "menu", "files"].iter().all(|from| module::may("send_file", from)));
    assert!(["tool", "downloads", ""].iter().all(|from| !module::may("send_file", from)));
    assert!(module::may("stop_ring", "tool") && module::may("record", "tool"));
}

#[test]
fn a_click_leads_to_the_same_service_and_a_link_has_its_own_button() {
    let (manifest, _) = Manifest::read(module::MANIFEST).unwrap();
    let folder = folder("leads");
    let engine = Engine::open(folder.clone(), "PC".into()).unwrap();
    let at = Default::default();
    let one = |id: &str, package: &str, more: serde_json::Value| {
        let mut n = json!({ "id": id, "app": "App", "package": package, "title": "Ola", "text": "Look: https://harbour.example/plan.", "time": 1_790_000_000_000u64, "stamp": 1, "dismissable": true });
        n.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        n
    };
    let act = |id: &str| json!({ "id": id, "label": id });
    engine.change(|s| {
        // As an app of version 0.2.0 says it: without `site` and `stays`.
        s.desk.hear(serde_json::from_value(json!({ "kind": "hello", "version": 1, "name": "Phone", "can": ["answer", "ring", "clip"] })).unwrap(), at);
        let all = [
            one("old", "com.discord", json!({ "acts": [{ "id": "r", "label": "Reply", "text": true }, act("a")] })),
            one("full", "com.discord", json!({ "acts": [act("a"), act("b"), { "id": "r", "label": "Reply", "text": true }] })),
            one("stays", "com.discord", json!({ "stays": true })),
            one("fixed", "com.discord", json!({ "dismissable": false })),
            one("site", "com.android.chrome", json!({ "site": "https://tide.example/" })),
            one("bad", "com.android.chrome", json!({ "site": "https://a@tide.example/" })),
            one("nowhere", "example.app", json!({ "text": "word ".repeat(180) })),
        ];
        s.desk.hear(serde_json::from_value(json!({ "kind": "all", "notices": all })).unwrap(), at);
        s.desk.copied(1, true, "https://harbour.example/".into(), at);
    });
    let all = engine.with(|s| show::items(s, 1));
    assert!(item::check(&all, &manifest).is_empty());
    let of = |id: &str| if let Item::Notice(n) = &all[&format!("n-{id}")] { n } else { panic!() };
    let leads = |id: &str| of(id).leads.as_ref().map(|l| (l.to.last().unwrap().link.as_deref().unwrap(), l.settles));
    assert_eq!(leads("old"), Some(("https://discord.com/app", true)));
    assert_eq!((leads("stays").unwrap().1, leads("fixed").unwrap().1), (false, false), "as after a tap on the phone");
    assert_eq!(leads("site"), Some(("https://tide.example/", true)));
    // The address in the text is never where the click leads.
    assert!(["bad", "nowhere", "own-copied"].iter().all(|id| of(id).leads.is_none() && of(id).action.is_none()));
    let labels = |id: &str| of(id).buttons.iter().map(|b| b.label.clone()).collect::<Vec<_>>();
    assert_eq!(labels("full"), ["a", "b", "Reply"], "a link takes no place away");
    assert_eq!(labels("old"), ["Reply", "a", "harbour.example"]);
    let link = &of("old").buttons[2];
    assert_eq!((link.action.command.as_str(), &link.action.input), ("follow", &json!({ "link": "https://harbour.example/plan" })));
    assert_eq!(of("nowhere").text.as_ref().unwrap().len(), 899, "all of it, for when it is opened up");
    std::fs::remove_dir_all(folder).unwrap();
}

/// What the bar shows of a phone with everything. With MANTEL_PICTURES it is kept there, for `mantel --render notes out.png items=…`.
#[test]
fn a_phone_with_everything_is_shown() {
    let (manifest, _) = Manifest::read(module::MANIFEST).unwrap();
    let folder = folder("shown");
    let engine = Engine::open(folder.clone(), "PC".into()).unwrap();
    let now = mantel_phone::when::now();
    let at = mantel_phone::desk::At { clock: now, run: 0 };
    engine.change(|s| {
        s.kept.phone = Some(Paired { print: "00".repeat(32), name: "My phone".into(), addresses: vec![] });
        s.desk.hear(serde_json::from_value(json!({ "kind": "hello", "version": 1, "name": "My phone", "access": true, "unrestricted": true, "can": ["answer", "ring", "clip"] })).unwrap(), at);
        let acts = json!([{ "id": "r", "label": "Reply", "text": true }, { "id": "m", "label": "Mark as read" }]);
        s.desk.hear(
            serde_json::from_value(json!({ "kind": "all", "notices": [
                { "id": "a", "app": "Chat", "package": "example.chat", "title": "Robin", "text": "Or coffee?", "lines": ["You: At the pier", "Tea?", "Or coffee?"], "acts": acts, "time": now - 60_000, "stamp": 1, "dismissable": true },
                { "id": "b", "app": "Chat", "package": "example.chat", "title": "Harbour", "text": "The boat leaves at 4:00 PM", "lines": ["Olek: The boat leaves at 4:00 PM"], "acts": acts, "time": now - 600_000, "stamp": 1, "dismissable": true }
            ] })).unwrap(),
            at,
        );
        s.desk.hear(Say::Ringing { on: true, may: true }, at);
        s.desk.copied(1, true, "Second pier".into(), at);
    });
    let all = engine.with(|s| show::items(s, now));
    assert!(item::check(&all, &manifest).is_empty());
    let panel = serde_json::to_string(&all["panel"]).unwrap();
    assert!(panel.contains("The phone rings") && panel.contains("stop_ring") && !panel.contains("\"Ring\""));
    let Item::Notice(copied) = &all["n-own-copied"] else { panic!() };
    assert_eq!((copied.show, copied.text.as_deref()), (Show::Card, Some("Second pier")));
    if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
        std::fs::write(Path::new(&to).join("phone-items.json"), json!({ "id": "phone", "name": "Phone", "items": all }).to_string()).unwrap();
    }
    engine.change(|s| drop(s.desk.hear(Say::Ringing { on: false, may: true }, at)));
    if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
        let all = engine.with(|s| show::items(s, now));
        std::fs::write(Path::new(&to).join("phone-quiet.json"), json!({ "id": "phone", "name": "Phone", "items": all }).to_string()).unwrap();
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Files on their way and those that are over. With MANTEL_PICTURES they are kept there.
#[test]
fn files_have_a_pill_and_then_a_card() {
    let (manifest, _) = Manifest::read(module::MANIFEST).unwrap();
    let folder = folder("files");
    let engine = Engine::open(folder.clone(), "PC".into()).unwrap();
    let now = mantel_phone::when::now();
    let at = |ms: u64| mantel_phone::desk::At { clock: now + ms, run: ms };
    let of = |i: u64, name: &str, size: Option<u64>| Parcel { id: format!("{i:024x}"), name: name.into(), size, ..Parcel::default() };
    let look = |name: &str| {
        let all = engine.with(|s| show::items(s, now));
        assert!(item::check(&all, &manifest).is_empty(), "{:?}", item::check(&all, &manifest));
        if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
            std::fs::write(Path::new(&to).join(format!("phone-{name}.json")), json!({ "id": "phone", "name": "Phone", "items": all }).to_string()).unwrap();
        }
        all
    };
    engine.change(|s| {
        s.desk.hear(serde_json::from_value(json!({ "kind": "hello", "version": 1, "name": "Phone", "can": ["files"] })).unwrap(), at(0));
        s.desk.parcels.offer(of(1, "harbour.jpg", Some(1000)), at(0));
        s.desk.parcels.offer(of(2, &"long name ".repeat(30), Some(1000)), at(0));
        s.desk.parcels.add(Way::Out, of(3, "plan.pdf", None), at(0));
    });
    assert!(!look("soon").contains_key("files-in"), "what is over at once does not flash");
    engine.change(|s| {
        s.desk.tick(at(600));
        s.desk.parcels.moved(Way::In, &of(1, "", None).id, 500);
    });
    let all = look("going");
    let pill = serde_json::to_string(&all["files-in"]).unwrap();
    assert!(pill.contains("0.25") && pill.contains("1 of 2 files") && pill.contains(r#"{"way":"in"}"#), "{pill}");
    assert!(serde_json::to_string(&all["files-out"]).unwrap().contains("plan.pdf"));
    engine.change(|s| {
        s.desk.ended(Way::In, &of(1, "", None).id, End::Done(r"C:\Downloads\harbour.jpg".into()), at(700));
        s.desk.ended(Way::In, &of(2, "", None).id, not(Why::Full), at(800));
        s.desk.ended(Way::Out, &of(3, "", None).id, not(Why::Stopped), at(900));
    });
    let all = look("over");
    let notes: Vec<_> = all.values().filter_map(|i| if let Item::Notice(n) = i { Some((n.title.as_str(), n.text.as_deref().unwrap(), n.buttons.len(), n.show)) } else { None }).collect();
    // Whoever has stopped a file knows it.
    assert_eq!(notes, [("harbour.jpg", "From the phone: 1 of 2. There is no room.", 2, Show::Card)]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_items_fit_the_manifest_and_the_line() {
    let (manifest, found) = Manifest::read(module::MANIFEST).unwrap();
    assert!(found.is_empty(), "{found:?}");
    let folder = folder("items");
    let engine = Engine::open(folder.clone(), "PC".into()).unwrap();
    let fits = |now: u64| {
        engine.with(|s| {
            let all = show::items(s, now);
            let found = item::check(&all, &manifest);
            assert!(found.is_empty(), "{found:?}");
            all
        })
    };
    assert!(serde_json::to_string(&fits(0)).unwrap().contains("\"Pair\""));
    engine.change(|s| s.kept.phone = Some(Paired { print: "00".repeat(32), name: " ".into(), addresses: vec![] }));
    for trouble in [None, Some(tls::Fail::Refused), Some(tls::Fail::Stranger)] {
        engine.change(|s| (s.trouble, s.last) = (trouble, Some(1_790_000_000_000)));
        assert!(serde_json::to_string(&fits(0)).unwrap().contains("Last seen "));
    }

    // More than fits, in letters that take the most room.
    let long = "\u{1F6A2}".repeat(1000);
    let notices: Vec<_> = (0..300u64)
        .map(|i| {
            let package = if i < 5 { "com.google.android.gm" } else { "example.mail" };
            json!({ "id": format!("{i:024}"), "app": "Mail", "package": package, "title": long[..800], "text": long, "lines": vec![long.clone(); 9], "acts": [{ "id": "r", "label": "Reply", "text": true }, { "id": "m", "label": "Mark as read" }, { "id": "x", "label": long[..400] }, { "id": "y", "label": "Mute" }], "time": 1_790_000_000_000 - i, "stamp": 1, "dismissable": true })
        })
        .collect();
    let at = Default::default();
    engine.change(|s| {
        s.desk.hear(serde_json::from_value(json!({ "kind": "hello", "version": 1, "name": "Phone", "access": false, "unrestricted": false, "can": ["answer", "ring", "clip"] })).unwrap(), at);
        s.desk.hear(serde_json::from_value(json!({ "kind": "all", "notices": notices })).unwrap(), at);
        let quiet = json!({ "id": "q", "app": "", "package": "example.shop", "title": "", "time": 1_790_000_000_001u64, "stamp": 1, "dismissable": true, "quiet": true });
        s.desk.hear(Say::Posted { n: 1, notice: serde_json::from_value(quiet).unwrap() }, at);
        let loud = json!({ "id": "l", "app": "Mail", "package": "example.mail", "title": "Boat", "text": "Noon?", "lines": ["Hello", "Noon?"], "acts": [{ "id": "to-robin", "label": "Reply", "text": true }], "time": 1_790_000_000_002u64, "stamp": 1, "dismissable": true });
        s.desk.hear(Say::Posted { n: 2, notice: serde_json::from_value(loud).unwrap() }, at);
        s.desk.start_test(at);
    });
    let all = fits(1);
    let shows = |id: &str| if let Some(Item::Notice(n)) = all.get(id) { Some((n.show, n.title.clone())) } else { None };
    assert_eq!(shows("n-l"), Some((Show::Card, "Boat".into())));
    assert_eq!(shows("n-q"), Some((Show::History, "Phone".into())));
    let gmail = format!("n-{:024}", 0);
    assert_eq!(shows(&gmail).unwrap().0, Show::History);
    assert!(serde_json::to_string(&all).unwrap().contains("Test until "));
    let Some(Item::Notice(boat)) = all.get("n-l") else { panic!() };
    let reply = &boat.buttons[0];
    let field = reply.field.as_ref().unwrap();
    assert_eq!((boat.text.as_deref(), field.id.as_str(), &field.lines[..]), (Some("Hello\nNoon?"), "to-robin", &["Hello".to_string(), "Noon?".into()][..]));
    assert_eq!(reply.action.input, json!({ "id": "l", "act": "to-robin" }));
    // The newest have everything, and the last ones still can be read and dismissed.
    let rich = all.values().filter(|i| matches!(i, Item::Notice(n) if n.buttons.len() == 3)).count();
    assert!(rich > 5 && rich < 100, "{rich}");
    let panel = serde_json::to_string(&all["panel"]).unwrap();
    assert!(panel.contains("\"Ring\"") && panel.contains("Copy to phone"));
    engine.no_gmail(true);
    assert!(!fits(1).contains_key(&gmail));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Everything has its place, in every state and with large text. With MANTEL_PICTURES the pictures are kept there.
#[test]
fn the_window_holds_what_is_in_it() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let states: [(&str, &str, Step, &[&str]); 5] = [
        ("empty", "", Step::Writing, &["address", "go"]),
        ("looking", "192.0.2.7", Step::Looking, &["address", "go"]),
        ("wrong", "192.0.2.7", Step::Wrong(No::Away.text()), &["address", "go"]),
        ("compare", "192.0.2.7", Step::Compare("048213".into()), &["same", "different"]),
        ("said", "192.0.2.7", Step::Said("048213".into()), &["different"]),
    ];
    for (dark, scale) in [(true, 1.0f32), (false, 1.0), (true, 2.0)] {
        let mut t = Tokens::new(dark, rgb(0x8b7cff));
        t.text_scale = scale;
        for (name, address, step, spots) in &states {
            let form = Form { address: Line::new(address), step: step.clone() };
            let (w, h) = size(scale);
            let area = rect(0.0, 0.0, w, h);
            let back = if dark { rgb(0x202024) } else { rgb(0xf4f4f6) };
            let (px, record) = offscreen::picture(&gfx, &t, &mut State::default(), (w, h), 1.0, 0, &|p| p.fill(area, 0.0, back), &mut |ui| form.view(ui, area)).unwrap();
            for spot in *spots {
                let a = record.spot((*spot).into()).unwrap_or_else(|| panic!("{name}: {spot} is missing")).area;
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= w && a.y + a.h <= h, "{name}: {spot} is cut off");
            }
            if let Some(to) = std::env::var_os("MANTEL_PICTURES") {
                bitmap(&Path::new(&to).join(format!("phone-{name}-{}-{scale}.bmp", if dark { "dark" } else { "light" })), w.ceil() as i32, h.ceil() as i32, &px);
            }
        }
    }
}

fn bitmap(to: &Path, w: i32, h: i32, px: &[u8]) {
    let mut out = b"BM".to_vec();
    out.extend((54 + px.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    // A negative height: the first line is the top.
    out.extend(w.to_le_bytes());
    out.extend((-h).to_le_bytes());
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    out.extend(px);
    std::fs::write(to, out).unwrap();
}
