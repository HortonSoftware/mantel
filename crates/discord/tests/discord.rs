//! The module against a made-up Discord. The real one is never looked for: every pipe here has a name of its own.

mod common;
use common::*;
use mantel_check::Options;
use mantel_discord::engine::{Do, Phase};
use mantel_discord::rpc::{Fault, Link, SOON};
use mantel_discord::sign::{Client, Why};
use mantel_discord::window::{size, Form, Status};
use mantel_kit::compose::Gfx;
use mantel_kit::shapes::color::rgb;
use mantel_kit::shapes::rect;
use mantel_kit::{offscreen, system, Line, State, Tokens};
use mantel_protocol::item::{Item, Items, Mark, Part};
use mantel_protocol::{json, Value};
use std::path::Path;
use std::time::Duration;

#[test]
fn a_call_from_beginning_to_end() {
    let b = Bench::signed_in("call");
    let i = b.items();
    assert_eq!((i.len(), menu(&i)), (1, "Discord"), "without a call there is only the line in the menu");
    b.engine.seen(true);

    b.d().go(channel("20", "Harbour", &[person(ME, "Me"), person("2", "Robin")]));
    let i = b.until("the pill", |i| i.contains_key("call"));
    assert_eq!(pill(&i), "Harbour|time|Mute|Deafen|Hang up");
    assert_eq!(rows(&i), ["Me", "Robin|Quieter|100%|Louder"], "nobody sets how loud they hear themselves");

    b.d().event("VOICE_STATE_CREATE", "20", person("3", "Sam"));
    b.d().event("SPEAKING_START", "20", json!({ "user_id": "3" }));
    b.d().event("SPEAKING_START", "20", json!({ "user_id": "2" }));
    let i = b.until("two who talk", |i| pill(i).starts_with("Talking|Sam, Robin|time"));
    assert_eq!(rows(&i)[2], "Sam|Talking|Quieter|100%|Louder");
    b.d().event("SPEAKING_STOP", "20", json!({ "user_id": "3" }));
    b.d().event("SPEAKING_STOP", "20", json!({ "user_id": "2" }));
    b.until("silence", |i| pill(i).starts_with("Harbour|"));

    let mut quiet = person("2", "Robin");
    quiet["voice_state"]["self_mute"] = json!(true);
    b.d().event("VOICE_STATE_UPDATE", "20", quiet);
    b.d().event("VOICE_STATE_DELETE", "20", person("3", "Sam"));
    b.until("one who is muted, and one who has left", |i| rows(i) == ["Me", "Robin|Muted|Quieter|100%|Louder"]);

    b.press("Hang up").unwrap();
    let i = b.items();
    assert_eq!((i.len(), pill(&i)), (1, String::new()));
    let heard = b.d().heard.clone();
    assert_eq!(heard.len(), 2, "nobody listens to a channel that was left: {heard:?}");
    assert_eq!(b.engine.ask_and_wait(Do::HangUp), Err(Why::NoCall));
    b.until_said("PONG");
}

#[test]
fn mute_deafen_volume_and_devices() {
    let b = Bench::signed_in("change");
    b.d().go(channel("20", "Harbour", &[person(ME, "Me"), person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));

    b.press("Mute").unwrap();
    assert!(pill(&b.items()).contains("Unmute|Deafen"));
    assert_eq!(rows(&b.items())[0], "Me|Muted");
    b.press("Deafen").unwrap();
    // Who is deaf and wants to talk wants to hear, too, as in Discord.
    b.press("Unmute").unwrap();
    assert!(pill(&b.items()).contains("|Mute|Deafen|"));
    let voice = b.d().voice.clone();
    assert_eq!((&voice["mute"], &voice["deaf"]), (&json!(false), &json!(false)));
    // By a shortcut, without a value.
    b.engine.ask_and_wait(Do::Mute(None)).unwrap();
    assert_eq!(b.d().voice["mute"], true);
    // In Discord itself.
    {
        let mut d = b.d();
        d.voice["mute"] = json!(false);
        d.event("VOICE_SETTINGS_UPDATE", "", d.voice.clone());
    }
    b.until("not muted any more", |i| pill(i).contains("|Mute|"));

    let volume = |to, by| b.engine.ask_and_wait(Do::Volume { id: "2".into(), to, by });
    volume(None, 10).unwrap();
    volume(None, 10).unwrap();
    assert_eq!(rows(&b.items())[1], "Robin|Quieter|120%|Louder");
    volume(Some(200), 10).unwrap();
    assert_eq!(rows(&b.items())[1], "Robin|Quieter|200%|Louder");
    // Quieter than not at all does not touch the volume that Discord keeps for them.
    b.d().event("VOICE_STATE_UPDATE", "20", {
        let mut p = person("2", "Robin");
        p["mute"] = json!(true);
        p
    });
    b.until("Robin is not heard", |i| rows(i)[1] == "Robin|Quieter|0%|Louder");
    let before = b.d().count("SET_USER_VOICE_SETTINGS");
    volume(None, -10).unwrap();
    assert_eq!(b.d().count("SET_USER_VOICE_SETTINGS"), before);
    assert_eq!(b.engine.ask_and_wait(Do::Volume { id: "9".into(), to: None, by: 10 }), Err(Why::Missing));

    b.engine.ask_and_wait(Do::Speakers("head".into())).unwrap();
    assert_eq!(b.d().voice["output"]["device_id"], "head");
    let i = b.items();
    let Item::Panel(p) = &i["devices"] else { panic!() };
    assert!(p.parts.iter().any(|p| matches!(p, Part::Choice { label, chosen, .. } if label == "Speakers" && chosen == "head")));
    assert_eq!(b.engine.ask_and_wait(Do::Microphone("nothing".into())), Err(Why::Missing));
}

/// What the person sees of themselves has to be so, whoever has muted them and whichever word of Discord comes first.
#[test]
fn how_i_am_is_never_shown_wrong() {
    let b = Bench::signed_in("me");
    let me = |state: Value| {
        let mut p = person(ME, "Me");
        mantel_protocol::events::apply(&mut p["voice_state"], &state);
        p
    };
    let sign = |i: &Items| match &i["call"] {
        Item::Activity(a) => match &a.parts[0] {
            Part::Icon { mark: Mark::Glyph(g), .. } => g.clone(),
            _ => panic!(),
        },
        _ => panic!(),
    };
    b.d().voice["mute"] = json!(true);
    b.d().event("VOICE_SETTINGS_UPDATE", "", json!({ "mute": true }));
    b.d().go(channel("20", "Harbour", &[me(json!({ "self_mute": true }))]));
    let i = b.until("muted", |i| rows(i) == ["Me|Muted"]);
    assert!(pill(&i).contains("|Unmute|") && sign(&i) == "sound");
    // The microphone is open from here on, although the list of people has not heard of it.
    b.press("Unmute").unwrap();
    assert_eq!(rows(&b.items()), ["Me"]);
    // By the server. Our own switch stays open, but nobody hears us.
    b.d().event("VOICE_STATE_UPDATE", "20", me(json!({ "mute": true })));
    let i = b.until("muted by the server", |i| rows(i) == ["Me|Muted"]);
    assert_eq!(sign(&i), "microphone-off");
    b.d().event("VOICE_STATE_UPDATE", "20", me(json!({ "deaf": true })));
    let i = b.until("deafened by the server", |i| rows(i) == ["Me|Deafened"]);
    assert_eq!(sign(&i), "mute");
}

#[test]
fn cancelling_counts_before_the_question_is_asked() {
    let b = Bench::signed_in("early");
    b.d().go(channel("20", "Harbour", &[person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));
    b.d().reply = Reply::Nothing;
    let asked = b.d().count("AUTHORIZE");
    let (tell, answer) = std::sync::mpsc::channel();
    for what in [Do::SignIn, Do::SetUp(Client::new(CLIENT, SECRET).unwrap())] {
        // Discord is slow, so the question is not there yet.
        let slow = b.d();
        let tell = tell.clone();
        b.engine.ask(what, move |r| drop(tell.send(r)));
        b.engine.cancel_sign_in();
        drop(slow);
        assert_eq!(answer.recv_timeout(Duration::from_secs(5)).unwrap(), Err(Why::Cancelled));
    }
    assert_eq!(b.d().count("AUTHORIZE"), asked);

    // While the person thinks about it nobody follows the call, so it is not shown.
    b.until("the pill again", |i| i.contains_key("call"));
    b.engine.ask(Do::SignIn, move |r| drop(tell.send(r)));
    b.until("no pill", |i| i.len() == 1);
    b.engine.cancel_sign_in();
    assert_eq!(answer.recv_timeout(Duration::from_secs(5)).unwrap(), Err(Why::Cancelled));
    b.until("the call that goes on", |i| i.contains_key("call"));
}

#[test]
fn nobody_talks_for_ever_after_a_short_look_away() {
    let b = Bench::signed_in("blink");
    b.engine.seen(true);
    b.d().go(channel("20", "Harbour", &[person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));
    {
        // Robin begins before Discord hears that nobody listens, and ends after.
        let d = b.d();
        b.engine.seen(false);
        b.engine.seen(true);
        d.event("SPEAKING_START", "20", json!({ "user_id": "2" }));
    }
    let i = b.until("Sam, who comes after all of that", |i| {
        if b.d().count("SUBSCRIBE SPEAKING_STOP") == 2 {
            b.d().event("VOICE_STATE_CREATE", "20", person("3", "Sam"));
        }
        rows(i).len() == 2
    });
    assert!(pill(&i).starts_with("Harbour|"), "{}", pill(&i));
}

#[test]
fn another_channel_does_not_mix_with_the_last() {
    let b = Bench::signed_in("move");
    b.engine.seen(true);
    b.d().go(channel("20", "Harbour", &[person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));
    {
        // All of it is on its way before we have heard any of it.
        let mut d = b.d();
        d.event("VOICE_STATE_UPDATE", "20", person("2", "Robin"));
        d.go(channel("30", "Lighthouse", &[person("4", "Kim")]));
        d.event("VOICE_STATE_CREATE", "20", person("5", "Late"));
        d.event("SPEAKING_START", "20", json!({ "user_id": "4" }));
    }
    let i = b.until("the other channel", |i| pill(i).starts_with("Lighthouse"));
    assert_eq!(rows(&i), ["Kim|Quieter|100%|Louder"]);
    assert!(b.d().heard.iter().all(|h| h.1 != "20"));
}

#[test]
fn who_talks_is_only_heard_while_somebody_looks() {
    let b = Bench::signed_in("seen");
    b.d().go(channel("20", "Harbour", &[person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));
    let listens = |b: &Bench| b.d().heard.contains(&("SPEAKING_START".into(), "20".into()));
    assert!(!listens(&b));
    b.engine.seen(true);
    b.until_said("SUBSCRIBE SPEAKING_STOP");
    b.d().event("SPEAKING_START", "20", json!({ "user_id": "2" }));
    b.until("Robin", |i| pill(i).starts_with("Talking|Robin"));
    b.engine.seen(false);
    b.until("nobody", |i| pill(i).starts_with("Harbour"));
    b.until_said("UNSUBSCRIBE SPEAKING_STOP");
    assert!(!listens(&b));
}

#[test]
fn discord_leaves_and_comes_back() {
    let mut b = Bench::signed_in("back");
    b.d().go(channel("20", "Harbour", &[person("2", "Robin")]));
    b.until("the pill", |i| i.contains_key("call"));
    b.quit_discord();
    b.until("no pill", |i| i.len() == 1);
    assert_eq!(b.engine.ask_and_wait(Do::Mute(None)), Err(Why::Absent));
    std::thread::sleep(Duration::from_millis(250));
    b.d().channel = channel("20", "Harbour", &[person("2", "Robin")]);
    b.start_discord();
    let i = b.until("the call that goes on", |i| i.contains_key("call"));
    assert_eq!(pill(&i), "Harbour|Mute|Deafen|Hang up", "nobody knows since when, so no time is made up");
    let d = b.d();
    assert_eq!((d.count("AUTHORIZE"), d.count("token")), (1, 1), "the person is not asked again");
}

#[test]
fn tokens_are_renewed_and_kept() {
    let mut b = Bench::signed_in("tokens");
    for f in std::fs::read_dir(&b.folder).unwrap() {
        let raw = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!["made-up-secret", "access-1", "refresh-1"].iter().any(|s| raw.windows(s.len()).any(|w| w == s.as_bytes())), "it lies there for all to read");
    }
    b.restart();
    b.d().go(channel("20", "Harbour", &[]));
    b.until("the pill", |i| i.contains_key("call"));
    assert_eq!(b.d().count("token"), 1);

    // Discord ends it, because the token is too old.
    b.d().access.clear();
    b.d().close(4003);
    b.until_said("token refresh_token");
    b.until("the pill again", |i| i.contains_key("call") && b.d().heard.len() == 5);

    // It does not take the token any more, without having said so.
    b.d().access.clear();
    b.restart();
    b.until("the pill once more", |i| i.contains_key("call"));
    assert_eq!(b.d().count("token refresh_token"), 2);

    // No way to the server, then one again.
    b.d().access.clear();
    b.d().online = false;
    b.restart();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.engine.state().phase, Phase::In);
    b.d().online = true;
    b.until("the pill after the network is back", |i| i.contains_key("call"));

    // The person has taken the permission away.
    b.d().access.clear();
    b.d().refresh.clear();
    b.d().close(4003);
    b.until("a line that says so", |i| i.len() == 1 && menu(i) == "Sign in to Discord");
    assert_eq!(b.engine.ask_and_wait(Do::Mute(None)), Err(Why::Expired));
    let guests = b.d().guests;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.d().guests, guests, "nobody knocks without a permission");
}

#[test]
fn what_can_go_wrong_when_signing_in() {
    let mut b = Bench::new("sign");
    assert_eq!(b.engine.ask_and_wait(Do::SignIn), Err(Why::NoClient));
    b.set_client("wrong");
    assert_eq!(b.engine.ask_and_wait(Do::SignIn), Err(Why::BadClient));
    b.set_client(SECRET);
    b.d().redirect = false;
    assert_eq!(b.engine.ask_and_wait(Do::SignIn), Err(Why::Redirect));
    b.d().redirect = true;
    for (code, text, why) in [(5000, "OAuth2 Error: access_denied", Why::Denied), (5000, "OAuth2 Error: invalid_scope", Why::Closed), (4006, "Not a tester", Why::Closed)] {
        b.d().reply = Reply::No(code, text);
        assert_eq!(b.engine.ask_and_wait(Do::SignIn), Err(why));
    }
    assert_eq!(menu(&b.items()), "Discord shows no calls");
    assert_eq!(b.engine.ask_and_wait(Do::HangUp), Err(Why::Closed));

    // Nobody clicks, and the person gives up.
    b.d().reply = Reply::Nothing;
    let before = b.d().count("AUTHORIZE");
    let (tell, answer) = std::sync::mpsc::channel();
    b.engine.ask(Do::SignIn, move |r| drop(tell.send(r)));
    while b.d().count("AUTHORIZE") == before {
        std::thread::sleep(Duration::from_millis(5));
    }
    b.engine.cancel_sign_in();
    assert_eq!(answer.recv_timeout(Duration::from_secs(5)).unwrap(), Err(Why::Cancelled));

    b.d().reply = Reply::Yes;
    b.quit_discord();
    assert_eq!(b.engine.ask_and_wait(Do::SignIn), Err(Why::Absent));
    b.start_discord();
    // Only hearing was allowed, so there is nothing to change with.
    b.d().scopes = vec!["rpc", "rpc.voice.read"];
    b.d().channel = channel("20", "Harbour", &[person("2", "Robin")]);
    b.engine.ask_and_wait(Do::SignIn).unwrap();
    let i = b.items();
    assert_eq!((pill(&i).as_str(), rows(&i)), ("Harbour|Hang up", vec!["Robin".to_string()]));
}

#[test]
fn signing_out_leaves_nothing() {
    let mut b = Bench::signed_in("out");
    b.d().go(channel("20", "Harbour", &[]));
    b.until("the pill", |i| i.contains_key("call"));
    assert_eq!(b.engine.ask_and_wait(Do::SignOut(false)), Ok(json!({ "withdrawn": true })));
    assert_eq!((b.items().len(), b.d().count("revoke")), (1, 1));
    assert_eq!(std::fs::read_dir(&b.folder).unwrap().count(), 1, "the application stays");
    // Later, without a way to the server.
    b.engine.ask_and_wait(Do::SignIn).unwrap();
    b.d().online = false;
    assert_eq!(b.engine.ask_and_wait(Do::SignOut(true)), Ok(json!({ "withdrawn": false })));
    assert_eq!(std::fs::read_dir(&b.folder).unwrap().count(), 0);
    b.restart();
    assert_eq!(b.engine.state().phase, Phase::NoClient);
}

#[test]
fn a_question_ends_with_the_conversation() {
    let b = Bench::new("link");
    let at = b.pipe();
    let link = Link::open(&at, CLIENT, Box::new(|_| ())).ok().unwrap();
    assert!(matches!(link.ask("GET_VOICE_SETTINGS", json!({}), SOON), Err(Fault::No { code: 4006, .. })));
    b.d().reply = Reply::Nothing;
    assert_eq!(link.ask("AUTHORIZE", json!({ "client_id": CLIENT }), Duration::from_millis(50)), Err(Fault::TimedOut));
    b.d().close(4002);
    let ended = link.ask("AUTHORIZE", json!({ "client_id": CLIENT }), SOON);
    assert_eq!(ended, Err(Fault::Ended(Some(4002))));
    assert_eq!(Link::open(&at, "100000000000000009", Box::new(|_| ())).err(), Some(Fault::Ended(Some(4000))));
}

/// The program as Core would meet it. Without a sign-in it looks for no Discord.
#[test]
fn the_checker_of_mantel_is_content() {
    let folder = std::env::temp_dir().join(format!("mantel-discord-check-{}", std::process::id()));
    let to = folder.join("modules").join("discord");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mantel-discord"), to.join("mantel-discord.exe")).unwrap();
    std::fs::write(to.join("module.json"), mantel_discord::module::MANIFEST).unwrap();
    // Only what opens neither the window nor a conversation.
    let calls = vec![("set_client".into(), json!({ "id": CLIENT, "secret": SECRET })), ("cancel_sign_in".into(), json!({})), ("sign_out".into(), json!({ "client": true }))];
    let r = mantel_check::check(&to, &Options { calls, ..Options::default() });
    for _ in 0..50 {
        if std::fs::remove_dir_all(&folder).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(r.passed() && r.faults.is_empty(), "{:#?}", r.faults);
}

/// Everything has its place, in every state and with large text. With MANTEL_PICTURES the pictures are kept there, and what
/// the bar gets, for `mantel --render`.
#[test]
fn the_window_holds_what_is_in_it() {
    let _drawing = system::prepare_thread().unwrap();
    let gfx = Gfx::new().unwrap();
    let to = std::env::var_os("MANTEL_PICTURES");
    let states = [("empty", "", "", Status::Writing), ("away", CLIENT, SECRET, Status::Away), ("wrong", CLIENT, SECRET, Status::Wrong(Why::Redirect.text())), ("in", "", "", Status::In)];
    for (dark, scale) in [(true, 1.0f32), (false, 1.0), (true, 2.0)] {
        let mut t = Tokens::new(dark, rgb(0x8b7cff));
        t.text_scale = scale;
        for (name, id, secret, status) in &states {
            let form = Form { id: Line::new(id), secret: Line::new(secret), status: *status };
            let (w, h) = size(scale, *status);
            let area = rect(0.0, 40.0, w, h - 40.0);
            let back = |p: &mut mantel_kit::compose::Painter| p.fill(rect(0.0, 0.0, w, h), 0.0, if dark { rgb(0x202024) } else { rgb(0xf4f4f6) });
            let (px, record) = offscreen::picture(&gfx, &t, &mut State::default(), (w, h), 1.0, 0, &back, &mut |ui| form.view(ui, area)).unwrap();
            let spots: &[&str] = if *status == Status::In { &["out"] } else { &["id", "secret", "go", "page", "redirect"] };
            let areas: Vec<_> = spots.iter().map(|s| record.spot((*s).into()).unwrap_or_else(|| panic!("{name}: {s} is missing")).area).collect();
            for (i, a) in areas.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= w && a.y + a.h <= h, "{name}: {} is cut off", spots[i]);
                for (j, b) in areas.iter().enumerate().skip(i + 1) {
                    assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, "{name}: {} lies on {}", spots[i], spots[j]);
                }
            }
            if let Some(to) = &to {
                bitmap(&Path::new(to).join(format!("discord-{name}-{}-{scale}.bmp", if dark { "dark" } else { "light" })), w.ceil() as i32, h.ceil() as i32, &px);
            }
        }
    }
    let Some(to) = to else { return };
    let b = Bench::signed_in("pictures");
    b.engine.seen(true);
    let (mut sam, mut kim) = (person("3", "Sam"), person("4", "Kim with a rather long name"));
    sam["voice_state"]["self_mute"] = json!(true);
    kim["voice_state"]["self_deaf"] = json!(true);
    kim["volume"] = json!(60);
    b.d().go(channel("20", "Harbour", &[person(ME, "Me"), person("2", "Robin"), sam, kim]));
    b.until("the pill", |i| i.contains_key("call"));
    let keep = |name: &str| {
        let mut items: Value = (*b.engine.hub.get("discord/items").unwrap().1).clone();
        std::fs::write(Path::new(&to).join(format!("items-{name}.json")), json!({ "id": "discord", "name": "Discord", "items": items }).to_string()).unwrap();
        // The renderer shows the panel with this name.
        items["panel"] = items["devices"].clone();
        std::fs::write(Path::new(&to).join(format!("items-{name}-devices.json")), json!({ "id": "discord", "name": "Discord", "items": items }).to_string()).unwrap();
    };
    keep("quiet");
    b.press("Mute").unwrap();
    b.d().event("SPEAKING_START", "20", json!({ "user_id": "2" }));
    b.until("Robin", |i| pill(i).starts_with("Talking"));
    keep("talking");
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
