//! Files, small pictures and presses, with a made-up phone on 127.0.0.1, made-up modules, and a PC on which nothing is locked, played or
//! saved for real.

mod common;

use common::{until, Folder, Line, Phone};
use mantel_phone::engine::{Core, Engine, Tools};
use mantel_phone::pair::Found;
use mantel_phone::parcels::Way;
use mantel_phone::play::{Player, Press, Told};
use mantel_phone::power::Power;
use mantel_phone::remote::{Heard, Track};
use mantel_phone::talk::{For, Lane, Say, Why, MAX_THUMB, PIECE};
use mantel_phone::{module, show, tls};
use mantel_protocol::item::{Item, Mark, Notice};
use mantel_protocol::{json, Call, Outcome, Value};
use ring::digest::{digest, SHA256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NEW: [&str; 7] = ["answer", "ring", "clip", "media", "do", "shots", "files"];

/// What happened on the PC, in order.
type Log = Arc<Mutex<Vec<String>>>;
struct Fake {
    log: Log,
    told: Arc<Mutex<Option<Told>>>,
}
impl Player for Fake {
    fn watch(&self, told: Option<Told>) {
        self.log.lock().unwrap().push(format!("player {}", told.is_some()));
        *self.told.lock().unwrap() = told;
    }
    fn press(&self, what: Press) {
        self.log.lock().unwrap().push(format!("{what:?}"));
    }
}
struct Bed(Log);
impl Power for Bed {
    fn sleeps(&self) -> bool {
        true
    }
    fn lock(&self) -> bool {
        self.0.lock().unwrap().push("lock".into());
        true
    }
    fn sleep(&self) -> bool {
        self.0.lock().unwrap().push("sleep".into());
        true
    }
}
type Answers = Box<dyn Fn(&Call) -> Outcome + Send + Sync>;
struct Modules(Log, Answers);
impl Core for Modules {
    fn call(&self, call: Call, done: Box<dyn FnOnce(Outcome) + Send>) {
        self.0.lock().unwrap().push(format!("{} {} {} {}", call.to, call.command, call.input, call.confirmed));
        done((self.1)(&call));
    }
    fn listen(&self, topics: &[&str], on: bool) {
        self.0.lock().unwrap().push(format!("listen {} {on}", topics.len()));
    }
}

struct Pc {
    folder: Folder,
    phone: Phone,
    engine: Arc<Engine>,
    line: Line,
    log: Log,
    told: Arc<Mutex<Option<Told>>>,
}
impl Pc {
    fn new(name: &str, can: &[&str], answers: impl Fn(&Call) -> Outcome + Send + Sync + 'static) -> Pc {
        let folder = Folder::new(name);
        let phone = Phone::new();
        let (log, told) = (Log::default(), Arc::default());
        let tools = Tools { player: Box::new(Fake { log: log.clone(), told: Arc::clone(&told) }), power: Box::new(Bed(log.clone())), ..Tools::made_up(&folder.0) };
        let engine = Arc::new(Engine::with_tools(folder.0.clone(), "PC".into(), tools).unwrap());
        module::run_by(&engine);
        engine.meets(Arc::new(Modules(log.clone(), Box::new(answers))));
        engine.paired(Found { print: tls::print(&phone.us.certificate), name: "Made-up phone".into(), address: phone.address() }).unwrap();
        let mut line = phone.answer();
        line.greet_as(can);
        until("the phone is there", || engine.with(|s| s.desk.up));
        Pc { folder, phone, engine, line, log, told }
    }
    fn plain(name: &str) -> Pc {
        Pc::new(name, &NEW, |_| Outcome::unavailable("off"))
    }
    fn offer(&mut self, i: u64, name: &str, size: Option<u64>) {
        self.line.say(&Say::Offer { id: id(i), name: name.into(), mime: String::new(), size });
    }
    /// The next lane, let in.
    fn lane(&self, what: For) -> (Line, Lane) {
        let mut l = self.phone.answer();
        let Some(Say::Lane(lane)) = l.hear() else { panic!() };
        assert_eq!((lane.version, lane.life.as_str(), lane.what), (1, "one", what));
        l.say(&Say::Go);
        (l, lane)
    }
    /// All that lies in Downloads.
    fn files(&self) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.folder.0.join("downloads")).into_iter().flatten().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }
    fn idle(&self) {
        until("no lane is open", || self.engine.lanes.count() == 0);
    }
    fn cards(&self) -> Vec<Notice> {
        let all = self.engine.with(|s| show::items(s, 1));
        all.into_values().filter_map(|i| if let Item::Notice(n) = i { Some(n) } else { None }).collect()
    }
    fn texts(&self) -> Vec<(String, String)> {
        self.cards().into_iter().map(|n| (n.title, n.text.unwrap_or_default())).collect()
    }
    fn send(&self, paths: &[&Path]) -> Result<(), &'static str> {
        let (tell, told) = channel();
        self.engine.send_files(paths.iter().map(|p| p.to_path_buf()).collect(), Box::new(move |r| tell.send(r).unwrap()));
        told.recv_timeout(Duration::from_secs(5)).unwrap()
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.folder.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }
    fn logged(&self, what: &str) {
        until(what, || self.log.lock().unwrap().iter().any(|l| l == what));
    }
}

fn id(i: u64) -> String {
    format!("{i:024x}")
}
fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}
fn put(l: &mut Line, all: &[u8]) {
    let to = l.0.get_mut();
    to.write_all(all).and_then(|()| to.flush()).unwrap();
}
fn piece(l: &mut Line, of: &[u8]) {
    put(l, &[&(of.len() as u32).to_be_bytes()[..], of].concat());
}
fn end(l: &mut Line, of: &[u8]) {
    put(l, &[&[0; 4], digest(&SHA256, of).as_ref()].concat());
}
/// All of a file from the PC, if its sum is right.
fn get(l: &mut Line) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    loop {
        let mut head = [0; 4];
        l.0.read_exact(&mut head).unwrap();
        let n = match u32::from_be_bytes(head) {
            0 => break,
            u32::MAX => return None,
            n => n as usize,
        };
        assert!(n <= PIECE);
        let at = all.len();
        all.resize(at + n, 0);
        l.0.read_exact(&mut all[at..]).unwrap();
    }
    let mut sum = [0; 32];
    l.0.read_exact(&mut sum).unwrap();
    assert_eq!(sum, digest(&SHA256, &all).as_ref());
    Some(all)
}

#[test]
fn a_file_from_the_phone_lands_beside_what_is_there() {
    let mut pc = Pc::plain("take");
    let photo = bytes(PIECE * 2 + 5);
    pc.offer(1, "photo.jpg", Some(photo.len() as u64));
    pc.offer(2, r"..\..\photo.jpg", None);
    let (mut l, lane) = pc.lane(For::Take);
    assert_eq!(lane.id, Some(id(1)));
    piece(&mut l, &photo[..PIECE]);
    // Half of it is there, under a name of ours, and the line is as quick as ever.
    until("a piece", || pc.files().iter().any(|f| f.ends_with(".part")));
    pc.line.say(&Say::Clip { n: 1, text: "Second pier".into(), secret: false });
    assert!(matches!(pc.line.hear(), Some(Say::Taken { n: 1, ok: true })));
    piece(&mut l, &photo[PIECE..PIECE * 2]);
    piece(&mut l, &photo[PIECE * 2..]);
    end(&mut l, &photo);
    assert_eq!(l.hear(), Some(Say::Done));
    drop(l);
    // The second one waited, and its name is no path.
    let (mut l, lane) = pc.lane(For::Take);
    assert_eq!(lane.id, Some(id(2)));
    piece(&mut l, b"other");
    end(&mut l, b"other");
    assert_eq!(l.hear(), Some(Say::Done));
    drop(l);
    pc.idle();
    assert_eq!(pc.files(), ["photo (2).jpg", "photo.jpg"]);
    let at = pc.folder.0.join("downloads");
    assert!(std::fs::read(at.join("photo.jpg")).unwrap() == photo);
    assert!(std::fs::read_to_string(at.join("photo (2).jpg:Zone.Identifier")).unwrap().contains("ZoneId=3"));
    until("the card", || pc.texts().iter().any(|t| *t == ("2 files".into(), "From the phone".into())));

    // The card of one picture has it, and what can be done with it.
    let card = pc.cards().into_iter().find(|n| n.title == "2 files").unwrap();
    assert_eq!(card.buttons.iter().map(|b| b.action.command.as_str()).collect::<Vec<_>>(), ["show"]);
    let (tell, told) = channel();
    pc.engine.hide(card.dismiss.input["id"].as_str().unwrap(), Box::new(move |r| tell.send(r).unwrap()));
    assert_eq!(told.recv().unwrap(), Ok(()));
    assert!(!pc.texts().iter().any(|t| t.0 == "2 files"));
    pc.offer(3, "boat.png", Some(4));
    let (mut l, _) = pc.lane(For::Take);
    piece(&mut l, b"boat");
    end(&mut l, b"boat");
    assert_eq!(l.hear(), Some(Say::Done));
    drop(l);
    until("the card", || pc.texts().iter().any(|t| t.0 == "boat.png"));
    let card = pc.cards().into_iter().find(|n| n.title == "boat.png").unwrap();
    assert_eq!(card.icon, Some(Mark::Picture(at.join("boat.png").display().to_string())));
    assert_eq!(card.buttons.iter().map(|b| b.label.as_str()).collect::<Vec<_>>(), ["Open", "Show in folder"]);
    // Whatever is left lying is on this list, and nothing is.
    assert!(!pc.folder.0.join("unfinished.txt").exists());
}

#[test]
fn nothing_is_kept_of_a_file_that_is_not_whole() {
    let mut pc = Pc::plain("halves");
    let mut go = |i: u64, size: Option<u64>, how: &dyn Fn(&mut Line), want: Option<Say>| {
        pc.offer(i, "photo.jpg", size);
        let (mut l, _) = pc.lane(For::Take);
        how(&mut l);
        assert_eq!(l.hear(), want, "{i}");
        drop(l);
        pc.idle();
        assert!(pc.files().is_empty(), "{i}: {:?}", pc.files());
    };
    let no = |why| Some(Say::No { id: None, why });
    let wrong = |l: &mut Line| {
        piece(l, b"abc");
        end(l, b"abd");
    };
    go(1, Some(3), &wrong, no(Why::Failed));
    go(2, Some(3), &|l| piece(l, b"abcd"), no(Why::Failed));
    go(3, None, &|l| put(l, &(PIECE as u32 + 1).to_be_bytes()), no(Why::Failed));
    // It gives up, or its line breaks in the middle of a piece.
    go(4, Some(9), &|l| [&b"\0\0\0\x03abc"[..], &[0xff; 4]].iter().for_each(|b| put(l, b)), None);
    let breaks = |l: &mut Line| {
        put(l, b"\0\0\0\x09abc");
        l.0.get_ref().sock.shutdown(std::net::Shutdown::Both).unwrap();
    };
    go(5, None, &breaks, None);
    until("the card", || pc.texts() == [("5 files".to_string(), "Not received. It did not work.".to_string())]);
}

#[test]
fn either_side_can_stop_a_file() {
    let mut pc = Pc::plain("stop");
    pc.offer(1, "long.mp4", None);
    let (mut l, _) = pc.lane(For::Take);
    piece(&mut l, b"abc");
    pc.line.say(&Say::Withdraw { id: id(1) });
    assert_eq!(l.hear(), None);
    pc.idle();

    pc.offer(2, "long.mp4", None);
    let (mut l, _) = pc.lane(For::Take);
    piece(&mut l, b"abc");
    pc.engine.stop_files(Way::In);
    assert_eq!((pc.line.hear(), l.hear()), (Some(Say::Withdraw { id: id(2) }), None));
    pc.idle();

    // The line to the phone breaks, and the lane goes with it.
    pc.offer(3, "long.mp4", None);
    let (mut l, _) = pc.lane(For::Take);
    piece(&mut l, b"abc");
    pc.line = {
        pc.line.0.get_ref().sock.shutdown(std::net::Shutdown::Both).unwrap();
        assert_eq!(l.hear(), None);
        pc.phone.answer()
    };
    pc.idle();
    assert!(pc.files().is_empty());
}

#[test]
fn files_go_to_the_phone() {
    let pc = Pc::plain("give");
    let ready = || pc.engine.hub.get("phone/ready").unwrap().1["files"].clone();
    assert_eq!(ready(), Value::Bool(true));
    let long = bytes(PIECE * 3 + 1);
    let (one, two) = (pc.write("harbour.jpg", &long), pc.write("empty.txt", b""));
    assert_eq!(pc.send(&[&one, &two]), Ok(()));
    let (mut l, lane) = pc.lane(For::Give);
    assert_eq!((lane.name.as_deref(), lane.mime.as_deref(), lane.size, lane.n), (Some("harbour.jpg"), Some("image/jpeg"), Some(long.len() as u64), None));
    assert!(get(&mut l).unwrap() == long);
    l.say(&Say::Done);
    drop(l);
    let (mut l, lane) = pc.lane(For::Give);
    assert_eq!((lane.name.as_deref(), get(&mut l)), (Some("empty.txt"), Some(vec![])));
    l.say(&Say::Done);
    drop(l);
    until("the card", || pc.texts() == [("2 files".to_string(), "Sent to the phone".to_string())]);

    // It has no room, and says so at the door or in the middle.
    pc.send(&[&two]).unwrap();
    let mut l = pc.phone.answer();
    assert!(matches!(l.hear(), Some(Say::Lane(_))));
    l.say(&Say::No { id: None, why: Why::Full });
    drop(l);
    until("the reason", || pc.texts() == [("2 files".to_string(), "Sent to the phone: 2 of 3. There is no room.".to_string())]);

    let missing = pc.folder.0.join("gone.txt");
    for (paths, why) in [
        (vec![pc.folder.0.as_path()], "Folders cannot be sent."),
        (vec![two.as_path(), missing.as_path()], "The file is not there any more."),
        (vec![Path::new("harbour.jpg")], "Only a file with its full path can be sent."),
        (vec![Path::new(r"\\.\NUL")], "Only a file with its full path can be sent."),
        (vec![], "From 1 to 200 files can be sent at once."),
        (vec![two.as_path(); 201], "From 1 to 200 files can be sent at once."),
    ] {
        assert_eq!(pc.send(&paths), Err(why));
    }
    let Pc { engine, line, folder: _folder, phone: _phone, .. } = pc;
    drop(line);
    until("it is away", || engine.hub.get("phone/ready").unwrap().1["files"] == false);
}

/// The app of before 0.4.0: nothing new is said to it, and nobody is told that files could be sent.
#[test]
fn a_phone_without_the_words_is_asked_for_nothing() {
    let mut pc = Pc::new("old", &["answer", "ring", "clip"], |_| Outcome::unavailable("off"));
    let file = pc.write("a.txt", b"a");
    assert_eq!(pc.send(&[&file]), Err("The app on the phone is too old for that."));
    assert_eq!(pc.engine.hub.get("phone/ready").unwrap().1["files"], false);
    // The next word is an answer, so there was no other before it.
    pc.line.say(&Say::Clip { n: 1, text: "Second pier".into(), secret: false });
    assert!(matches!(pc.line.hear(), Some(Say::Taken { .. })));
    assert_eq!((pc.engine.lanes.count(), pc.log.lock().unwrap().len()), (0, 0));
}

/// A picture of one colour, 40 by 20.
fn bmp() -> Vec<u8> {
    let mut out = b"BM".to_vec();
    for v in [54 + 3200u32, 0, 54, 40, 40, 20, 32 << 16 | 1, 0, 3200, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0x40, 0x80, 0xc0, 0xff].repeat(800));
    out
}

#[test]
fn saved_pictures_are_seen_fetched_and_deleted() {
    let at = Arc::new(Mutex::new(PathBuf::new()));
    let where_ = at.clone();
    let mut pc = Pc::new("shots", &NEW, move |c| {
        let path = where_.lock().unwrap().display().to_string();
        match (c.to.as_str(), c.command.as_str()) {
            ("capture", "files.list") => {
                Outcome::ok(json!({ "files": [{ "id": 41, "kind": "picture", "path": path, "name": "shot", "time": 1_790_000_000_000u64, "width": 40, "height": 20, "bytes": 3254 }] }))
            }
            ("capture", "delete") if c.confirmed => Outcome::ok(Value::Null),
            _ => Outcome::unavailable("off"),
        }
    });
    *at.lock().unwrap() = pc.write("shot.bmp", &bmp());
    pc.line.say(&Say::Shots { n: 1, before: None, limit: Some(60), files: None, more: None });
    let Some(Say::Shots { n: 1, files: Some(files), more: Some(false), .. }) = pc.line.hear() else { panic!() };
    assert_eq!((files.len(), files[0].key.as_str()), (1, "capture/41"), "recording is switched off");

    pc.line.say(&Say::Browse { on: true });
    let (mut l, _) = pc.lane(For::Pictures);
    for key in ["capture/41", "capture/7", "other/1"] {
        l.say(&Say::Thumb { key: key.into(), bytes: None });
    }
    let Some(Say::Thumb { key, bytes: Some(n) }) = l.hear() else { panic!() };
    let mut jpeg = vec![0; n];
    l.0.read_exact(&mut jpeg).unwrap();
    assert!(key == "capture/41" && n <= MAX_THUMB && jpeg.starts_with(&[0xff, 0xd8]) && jpeg.ends_with(&[0xff, 0xd9]));
    for key in ["capture/7", "other/1"] {
        assert_eq!(l.hear(), Some(Say::Thumb { key: key.into(), bytes: Some(0) }));
    }

    // While the pictures are open.
    pc.line.say(&Say::Fetch { n: 2, key: "capture/41".into() });
    let (mut file, lane) = pc.lane(For::Give);
    assert_eq!((lane.n, lane.name.as_deref()), (Some(2), Some("shot.bmp")));
    assert!(get(&mut file).unwrap() == bmp());
    file.say(&Say::Done);
    drop(file);
    pc.line.say(&Say::Fetch { n: 3, key: "capture/7".into() });
    assert_eq!(pc.line.hear(), Some(Say::Did { n: 3, ok: false, why: Some(Why::Gone) }));
    assert!(pc.cards().is_empty(), "what the phone fetches is shown there");

    pc.line.say(&Say::Browse { on: false });
    assert_eq!(l.hear(), None);
    pc.line.say(&Say::Remove { n: 4, key: "capture/41".into() });
    assert_eq!(pc.line.hear(), Some(Say::Did { n: 4, ok: true, why: None }));
    pc.logged(r#"capture delete {"id":41} true"#);
    pc.line.say(&Say::Remove { n: 5, key: "recording/1".into() });
    assert_eq!(pc.line.hear(), Some(Say::Did { n: 5, ok: false, why: Some(Why::Off) }));
}

#[test]
fn nothing_is_listened_to_unless_the_phone_looks() {
    let mut pc = Pc::new("watch", &NEW, |c| if c.to == "recording" { Outcome::ok(Value::Null) } else { Outcome::unavailable("off") });
    let log = pc.log.clone();
    let took = move || std::mem::take(&mut *log.lock().unwrap());
    assert!(took().is_empty());
    pc.line.say(&Say::Watch { media: true, pc: false });
    pc.logged("player true");
    let told = pc.told.clone();
    let plays = move |title: &str| {
        let t = Track { title: title.into(), ..Track::default() };
        told.lock().unwrap().as_ref().unwrap()(Heard::Track(Some(t)));
    };
    plays("Harbour");
    assert!(matches!(pc.line.hear(), Some(Say::Playing(p)) if p.song.as_ref().is_some_and(|s| s.title == "Harbour")));
    pc.line.say(&Say::Press { n: 1, what: "volume".into(), value: Some(0.25) });
    pc.logged("Volume(0.25)");
    assert_eq!(took(), ["player true", "Volume(0.25)"]);

    pc.line.say(&Say::Watch { media: false, pc: true });
    pc.logged("listen 5 true");
    assert_eq!(took(), ["player false", "listen 5 true"]);
    pc.engine.topic("core/modules", &json!({ "recording": { "state": "on", "name": "Recording", "version": "1" } }));
    assert!(matches!(pc.line.hear(), Some(Say::Pc(p)) if p.can == ["record", "lock", "sleep"]));
    let ask = |pc: &mut Pc, n: u64, what: &str, id: Option<&str>| {
        pc.line.say(&Say::Do { n, what: what.into(), id: id.map(Into::into) });
        let Some(Say::Did { n: m, why, .. }) = pc.line.hear() else { panic!() };
        assert_eq!(n, m);
        why
    };
    assert_eq!(ask(&mut pc, 1, "record", None), None);
    assert_eq!(ask(&mut pc, 2, "workspace", Some("7")), Some(Why::Off));
    assert_eq!(ask(&mut pc, 3, "format", None), Some(Why::Failed));
    assert_eq!(ask(&mut pc, 4, "lock", None), None);
    // The answer comes before it is dark.
    assert_eq!(ask(&mut pc, 5, "sleep", None), None);
    pc.logged("sleep");
    assert_eq!(took(), [r#"recording start {"source":"screen"} false"#, r#"workspaces open {"id":7} false"#, "lock", "sleep"]);

    pc.line.0.get_ref().sock.shutdown(std::net::Shutdown::Both).unwrap();
    pc.logged("listen 5 false");
    assert_eq!(took(), ["listen 5 false"]);
}
