//! A made-up Discord: a named pipe of our own that follows the documentation, and its server for tokens, without a network.

use mantel_discord::engine::{Do, Engine, World};
use mantel_discord::rpc::{read_frame, write_frame, CLOSE, FRAME, HANDSHAKE, PING, PONG};
use mantel_discord::sign::{Client, Places, Why};
use mantel_google::http::{read_query, Method, NetError, Request, Response, Web};
use mantel_protocol::item::{check, Item, Items, Part, Press};
use mantel_protocol::manifest::Manifest;
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::{json, Hub, Value};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const CLIENT: &str = "100000000000000001";
pub const SECRET: &str = "made-up-secret";
pub const ME: &str = "1";
/// Longer than anything here takes. Nothing waits for it when all is well.
const PATIENCE: Duration = Duration::from_secs(15);

type Writer = Arc<Mutex<Box<dyn Write + Send>>>;

/// How the person answers when Discord asks, or what goes wrong.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    Yes,
    /// An error with this number and text.
    No(u32, &'static str),
    /// Nobody clicks.
    Nothing,
}

pub struct Discord {
    pub reply: Reply,
    pub redirect: bool,
    pub scopes: Vec<&'static str>,
    /// Tokens that are good.
    pub access: BTreeSet<String>,
    pub refresh: BTreeSet<String>,
    given: u32,
    pub online: bool,
    pub lifetime: u64,
    pub channel: Value,
    pub voice: Value,
    /// Event and channel of what is listened to now.
    pub heard: BTreeSet<(String, String)>,
    /// "SELECT_VOICE_CHANNEL {…}" of everything that was asked over the pipe, and "token refresh_token" of the server.
    pub log: Vec<String>,
    out: Option<Writer>,
    pub guests: u32,
}

pub fn person(id: &str, name: &str) -> Value {
    json!({
        "voice_state": { "mute": false, "deaf": false, "self_mute": false, "self_deaf": false, "suppress": false },
        "user": { "id": id, "username": name.to_lowercase(), "discriminator": "0", "avatar": null, "bot": false },
        "nick": name, "volume": 100, "mute": false, "pan": { "left": 1.0, "right": 1.0 }
    })
}
pub fn channel(id: &str, name: &str, people: &[Value]) -> Value {
    json!({ "id": id, "name": name, "type": 2, "bitrate": 64000, "user_limit": 0, "guild_id": "7", "position": 0, "voice_states": people })
}

impl Discord {
    fn say(&self, v: &Value) {
        if let Some(out) = &self.out {
            let _ = write_frame(&mut **out.lock().unwrap(), FRAME, v.to_string().as_bytes());
        }
    }
    /// To whoever listens, as Discord does.
    pub fn event(&self, evt: &str, channel: &str, data: Value) {
        if self.heard.contains(&(evt.into(), channel.into())) {
            self.say(&json!({ "cmd": "DISPATCH", "evt": evt, "data": data }));
        }
    }
    pub fn go(&mut self, to: Value) {
        self.channel = to;
        let id = self.channel["id"].clone();
        self.event("VOICE_CHANNEL_SELECT", "", json!({ "channel_id": id, "guild_id": self.channel["guild_id"] }));
    }
    pub fn close(&mut self, code: u32) {
        if let Some(out) = self.out.take() {
            let _ = write_frame(&mut **out.lock().unwrap(), CLOSE, json!({ "code": code, "message": "made up" }).to_string().as_bytes());
        }
        self.heard.clear();
    }
    pub fn count(&self, start: &str) -> usize {
        self.log.iter().filter(|l| l.starts_with(start)).count()
    }

    fn answer(&mut self, v: &Value, known: &mut bool) -> Option<Result<Value, (u32, &'static str)>> {
        let (cmd, args) = (v["cmd"].as_str().unwrap(), &v["args"]);
        // Never the token.
        self.log.push(if cmd == "AUTHENTICATE" { cmd.into() } else { format!("{cmd} {}{args}", v["evt"].as_str().map(|e| format!("{e} ")).unwrap_or_default()) });
        let of = |v: &Value| (v["evt"].as_str().unwrap().to_string(), v["args"]["channel_id"].as_str().unwrap_or("").to_string());
        Some(Ok(match cmd {
            "AUTHORIZE" => {
                assert_eq!(args["client_id"], CLIENT);
                match self.reply {
                    Reply::Yes => json!({ "code": "made-up-code" }),
                    Reply::No(code, text) => return Some(Err((code, text))),
                    Reply::Nothing => return None,
                }
            }
            "AUTHENTICATE" => {
                if !self.access.contains(args["access_token"].as_str().unwrap()) {
                    return Some(Err((4009, "Invalid token")));
                }
                *known = true;
                json!({ "user": { "id": ME, "username": "me" }, "scopes": self.scopes, "expires": "2027-01-01T00:00:00+00:00", "application": { "id": CLIENT } })
            }
            _ if !*known => return Some(Err((4006, "Not authenticated or invalid scope"))),
            "SUBSCRIBE" => {
                self.heard.insert(of(v));
                json!({ "evt": v["evt"] })
            }
            "UNSUBSCRIBE" => {
                assert!(self.heard.remove(&of(v)), "nobody listened to that");
                json!({ "evt": v["evt"] })
            }
            "GET_VOICE_SETTINGS" => self.voice.clone(),
            "GET_SELECTED_VOICE_CHANNEL" => self.channel.clone(),
            "SET_VOICE_SETTINGS" => {
                mantel_protocol::events::apply(&mut self.voice, args);
                self.event("VOICE_SETTINGS_UPDATE", "", self.voice.clone());
                self.voice.clone()
            }
            "SET_USER_VOICE_SETTINGS" => {
                let of = self.channel["voice_states"].as_array_mut().unwrap().iter_mut().find(|p| p["user"]["id"] == args["user_id"]).unwrap();
                ["volume", "mute"].iter().for_each(|k| {
                    if let Some(v) = args.get(k) {
                        of[k] = v.clone();
                    }
                });
                json!({ "user_id": args["user_id"], "volume": of["volume"], "mute": of["mute"] })
            }
            "SELECT_VOICE_CHANNEL" => {
                assert!(args.get("channel_id").is_some_and(Value::is_null), "it only ever leaves");
                self.go(Value::Null);
                Value::Null
            }
            _ => return Some(Err((4002, "Invalid command"))),
        }))
    }
}

fn listen(shared: Arc<Mutex<Discord>>, name: PipeName) -> mantel_protocol::pipe::Stopper {
    let mut l = Listener::bind(&name).unwrap();
    let stop = l.stopper();
    std::thread::spawn(move || {
        while let Ok(stream) = l.accept() {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let mut ends = stream.ends().unwrap();
                let out: Writer = Arc::new(Mutex::new(ends.write));
                let mut known = false;
                while let Ok((what, body)) = read_frame(&mut *ends.read) {
                    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let mut d = shared.lock().unwrap();
                    match what {
                        HANDSHAKE if v["client_id"] != CLIENT => {
                            let _ = write_frame(&mut **out.lock().unwrap(), CLOSE, br#"{"code":4000,"message":"Invalid Client ID"}"#);
                            return;
                        }
                        HANDSHAKE => {
                            assert_eq!(v["v"], 1);
                            d.out = Some(out.clone());
                            d.guests += 1;
                            d.heard.clear();
                            d.say(&json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1, "config": {}, "user": { "id": ME } } }));
                            let _ = write_frame(&mut **out.lock().unwrap(), PING, b"{}");
                        }
                        PONG => d.log.push("PONG".into()),
                        FRAME => match d.answer(&v, &mut known) {
                            Some(Ok(data)) => d.say(&json!({ "cmd": v["cmd"], "data": data, "evt": null, "nonce": v["nonce"] })),
                            Some(Err((code, text))) => d.say(&json!({ "cmd": v["cmd"], "data": { "code": code, "message": text }, "evt": "ERROR", "nonce": v["nonce"] })),
                            None => {}
                        },
                        _ => return,
                    }
                }
            });
        }
    });
    stop
}

struct Server(Arc<Mutex<Discord>>);
impl Web for Server {
    fn send(&self, r: &Request) -> Result<Response, NetError> {
        let mut d = self.0.lock().unwrap();
        if !d.online {
            return Err(NetError::Unreachable);
        }
        assert!(r.method == Method::Post);
        let q = read_query(std::str::from_utf8(&r.body).unwrap());
        let of = |k: &str| q.iter().find(|p| p.0 == k).map_or("", |p| p.1.as_str());
        let say = |status, v: Value| Ok(Response { status, body: v.to_string().into_bytes(), ..Response::default() });
        if (of("client_id"), of("client_secret")) != (CLIENT, SECRET) {
            return say(401, json!({ "error": "invalid_client" }));
        }
        if r.url == "revoke" {
            d.log.push("revoke".into());
            d.access.clear();
            d.refresh.clear();
            return say(200, json!({}));
        }
        assert_eq!(r.url, "token");
        d.log.push(format!("token {}", of("grant_type")));
        let good = match of("grant_type") {
            "authorization_code" if !d.redirect || of("redirect_uri") != "http://127.0.0.1" => {
                return say(400, json!({ "error": "invalid_request", "error_description": "Invalid \"redirect_uri\" in request." }))
            }
            "authorization_code" => of("code") == "made-up-code",
            _ => d.refresh.remove(of("refresh_token")),
        };
        if !good {
            return say(400, json!({ "error": "invalid_grant" }));
        }
        d.given += 1;
        let (access, refresh) = (format!("access-{}", d.given), format!("refresh-{}", d.given));
        d.access = [access.clone()].into();
        d.refresh.insert(refresh.clone());
        say(200, json!({ "access_token": access, "token_type": "Bearer", "expires_in": d.lifetime, "refresh_token": refresh, "scope": d.scopes.join(" ") }))
    }
}

pub struct Bench {
    pub discord: Arc<Mutex<Discord>>,
    pub engine: Engine,
    pub folder: PathBuf,
    pipe: PipeName,
    up: Option<mantel_protocol::pipe::Stopper>,
}

fn engine(discord: &Arc<Mutex<Discord>>, pipe: &PipeName, folder: &std::path::Path) -> Engine {
    Engine::start(World {
        web: Box::new(Server(discord.clone())),
        places: Places { token: "token".into(), revoke: "revoke".into() },
        // The first name is free, as when an earlier Discord has left it.
        pipes: vec![PipeName::for_test("no-discord"), pipe.clone()],
        folder: folder.into(),
        hub: Hub::new(),
        now: mantel_google::when::now,
        look_every: Duration::from_millis(100),
    })
}

impl Bench {
    pub fn new(what: &str) -> Bench {
        let folder = std::env::temp_dir().join(format!("mantel-discord-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let discord = Arc::new(Mutex::new(Discord {
            reply: Reply::Yes,
            redirect: true,
            scopes: vec!["rpc", "rpc.voice.read", "rpc.voice.write"],
            access: BTreeSet::new(),
            refresh: BTreeSet::new(),
            given: 0,
            online: true,
            lifetime: 604_800,
            channel: Value::Null,
            voice: json!({
                "input": { "device_id": "default", "volume": 50.0, "available_devices": [{ "id": "default", "name": "Default" }, { "id": "desk", "name": "Desk microphone" }] },
                "output": { "device_id": "default", "volume": 93.0, "available_devices": [{ "id": "default", "name": "Default" }, { "id": "head", "name": "Headset" }] },
                "mute": false, "deaf": false
            }),
            heard: BTreeSet::new(),
            log: Vec::new(),
            out: None,
            guests: 0,
        }));
        let pipe = PipeName::for_test("discord");
        let up = Some(listen(discord.clone(), pipe.clone()));
        Bench { engine: engine(&discord, &pipe, &folder), discord, folder, pipe, up }
    }
    /// The same, signed in.
    pub fn signed_in(what: &str) -> Bench {
        let b = Bench::new(what);
        b.set_client(SECRET);
        b.engine.ask_and_wait(Do::SignIn).unwrap();
        b
    }
    pub fn set_client(&self, secret: &str) {
        self.engine.ask_and_wait(Do::SetClient(Client::new(CLIENT, secret).unwrap())).unwrap();
    }
    pub fn pipe(&self) -> PipeName {
        self.pipe.clone()
    }
    pub fn d(&self) -> MutexGuard<'_, Discord> {
        self.discord.lock().unwrap()
    }
    /// Our program ends and starts again.
    pub fn restart(&mut self) {
        self.engine = engine(&self.discord, &self.pipe, &self.folder);
    }
    pub fn quit_discord(&mut self) {
        self.up.take().unwrap().stop();
        let mut d = self.d();
        d.channel = Value::Null;
        d.close(1000);
    }
    pub fn start_discord(&mut self) {
        // The old listener needs a moment to let go of the name.
        let end = Instant::now() + PATIENCE;
        while Listener::bind(&self.pipe).is_err() {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.up = Some(listen(self.discord.clone(), self.pipe.clone()));
    }

    /// What the bar has now. Every time it is looked at, it has to be right by the rules of the protocol.
    pub fn items(&self) -> Items {
        let v = self.engine.hub.get("discord/items").unwrap().1;
        let items: Items = serde_json::from_value((*v).clone()).unwrap();
        let found = check(&items, &Manifest::read(mantel_discord::module::MANIFEST).unwrap().0);
        assert!(found.is_empty(), "{found:?}");
        items
    }
    pub fn until(&self, what: &str, is: impl Fn(&Items) -> bool) -> Items {
        let end = Instant::now() + PATIENCE;
        loop {
            let i = self.items();
            if is(&i) {
                return i;
            }
            assert!(Instant::now() < end, "never: {what}\n{i:#?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub fn until_said(&self, what: &str) {
        let end = Instant::now() + PATIENCE;
        while self.d().count(what) == 0 {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    /// Presses a button of the pill as the bar does.
    pub fn press(&self, label: &str) -> Result<Value, Why> {
        let i = self.items();
        let Item::Activity(a) = &i["call"] else { panic!() };
        let action = a.parts.iter().find_map(|p| match p {
            Part::Button { label: l, press: Press::Action(a), .. } if l == label => Some(a.clone()),
            _ => None,
        });
        let action = action.unwrap_or_else(|| panic!("no button {label}"));
        self.engine.ask_and_wait(mantel_discord::module::read(&action.command, &action.input).unwrap().ok().unwrap())
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.up.iter().for_each(|u| u.stop());
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// All words of the pill, one after the other.
pub fn pill(i: &Items) -> String {
    let Some(Item::Activity(a)) = i.get("call") else { return String::new() };
    a.parts.iter().map(word).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("|")
}
pub fn rows(i: &Items) -> Vec<String> {
    let Some(Item::Panel(p)) = i.get("panel") else { return vec![] };
    let row = |p: &Part| match p {
        Part::Row(r) => Some([vec![r.title.clone()], r.parts.iter().map(word).collect()].concat().join("|")),
        _ => None,
    };
    p.parts.iter().filter_map(row).collect()
}
fn word(p: &Part) -> String {
    match p {
        Part::Text { text, .. } => text.clone(),
        Part::Button { label, .. } | Part::Dot { label, .. } => label.clone(),
        Part::Time { .. } => "time".into(),
        _ => String::new(),
    }
}
pub fn menu(i: &Items) -> &str {
    match &i["menu"] {
        Item::MenuLine(m) => &m.title,
        _ => panic!(),
    }
}
