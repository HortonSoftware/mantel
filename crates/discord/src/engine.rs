//! When what is done. One thread talks to Discord and knows how things are; everybody else sends it a word.

use crate::call::{Call, Person, Voice};
use crate::rpc::{code, Cutter, Fault, Link, SOON};
use crate::sign::{self, Account, Client, Places, Why, SCOPES, WRITE};
use crate::{lock, show, ID};
use mantel_google::http::Web;
use mantel_google::keep::{File, Folder};
use mantel_protocol::pipe::PipeName;
use mantel_protocol::{json, names, Hub, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the person has to answer in Discord.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// Discord does not say when it starts, so we look. Ten names that are not there cost next to nothing.
pub const LOOK_EVERY: Duration = Duration::from_secs(20);
/// After trouble with a Discord that is there: longer each time.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// The bar hears of what is different at most this often.
const BREATH: Duration = Duration::from_millis(100);
/// Events about one channel. They do not say which, so they are only heard for the one of the call.
const PEOPLE: [&str; 3] = ["VOICE_STATE_CREATE", "VOICE_STATE_UPDATE", "VOICE_STATE_DELETE"];
const TALK: [&str; 2] = ["SPEAKING_START", "SPEAKING_STOP"];

pub struct World {
    pub web: Box<dyn Web>,
    pub places: Places,
    /// Where Discord may listen.
    pub pipes: Vec<PipeName>,
    pub folder: PathBuf,
    pub hub: Hub,
    pub now: fn() -> u64,
    pub look_every: Duration,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    NoClient,
    SignedOut,
    In,
    Expired,
    BadClient,
    /// Discord does not open its calls to this application.
    Closed,
}

/// What is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub phase: Phase,
    /// The one of the application, for the window.
    pub client_id: Option<String>,
    /// The id of the person.
    pub me: String,
    pub may_change: bool,
    pub voice: Voice,
    pub call: Option<Call>,
}

pub enum Do {
    SetClient(Client),
    SignIn,
    /// Both of the above, as one thing that can be cancelled.
    SetUp(Client),
    /// With the application, too.
    SignOut(bool),
    Mute(Option<bool>),
    Deafen(Option<bool>),
    HangUp,
    Volume {
        id: String,
        to: Option<i64>,
        by: i64,
    },
    Microphone(String),
    Speakers(String),
}

type Tell = Box<dyn FnOnce(Result<Value, Why>) + Send>;
enum Word {
    /// From the conversation with this number. Without an event: it has ended.
    Heard(u64, Option<(String, Value)>),
    /// With the number that a sign-in has.
    Do(Do, u64, Tell),
    /// Whether anybody can see who talks.
    Seen(bool),
    /// Nobody holds the engine any more.
    Over,
}

/// What others hold.
pub struct Engine {
    pub hub: Hub,
    state: Arc<Mutex<State>>,
    asking: Arc<Asking>,
    tell: Sender<Word>,
}

/// The question that waits in Discord.
#[derive(Default)]
struct Asking {
    cutter: Mutex<Option<Cutter>>,
    /// Of the newest sign-in that was asked for.
    newest: AtomicU64,
    /// This one and all before it are cancelled, also those that have not begun.
    cancelled: AtomicU64,
}
impl Asking {
    fn is_cancelled(&self, number: u64) -> bool {
        self.cancelled.load(Ordering::SeqCst) >= number
    }
}

impl Engine {
    pub fn start(world: World) -> Engine {
        let (tell, words) = channel();
        let hub = world.hub.clone();
        let folder = Folder::new(world.folder.clone());
        let client: Option<Client> = folder.read(File::Client);
        let account = client.as_ref().and_then(|_| folder.read::<Account>(File::Account));
        let phase = match (&client, &account) {
            (None, _) => Phase::NoClient,
            (_, None) => Phase::SignedOut,
            _ => Phase::In,
        };
        let state = State { phase, client_id: client.as_ref().map(|c| c.id.clone()), ..State::default() };
        let asking = Arc::<Asking>::default();
        let shown = Arc::new(Mutex::new(state.clone()));
        let engine = Engine { hub, state: shown.clone(), asking: asking.clone(), tell: tell.clone() };
        let mut w = Worker {
            world,
            folder,
            words,
            tell,
            kept: VecDeque::new(),
            asking,
            client,
            account,
            link: None,
            number: 0,
            seen: false,
            s: state,
            shown,
            next: Some(Instant::now()),
            wait: Duration::ZERO,
            told: None,
        };
        // The topic has to be there before anybody asks for it.
        w.publish();
        std::thread::spawn(move || w.run());
        engine
    }

    /// `then` is called once, on another thread.
    pub fn ask(&self, what: Do, then: impl FnOnce(Result<Value, Why>) + Send + 'static) {
        // A new sign-in, a new application or signing out ends the question that waits.
        if matches!(what, Do::SetClient(_) | Do::SignIn | Do::SetUp(_) | Do::SignOut(_)) {
            self.cancel_sign_in();
        }
        let number = if matches!(what, Do::SignIn | Do::SetUp(_)) { self.asking.newest.fetch_add(1, Ordering::SeqCst) + 1 } else { 0 };
        let _ = self.tell.send(Word::Do(what, number, Box::new(then)));
    }
    /// The same, for whoever can wait.
    pub fn ask_and_wait(&self, what: Do) -> Result<Value, Why> {
        let (tell, answer) = channel();
        self.ask(what, move |r| drop(tell.send(r)));
        answer.recv().unwrap_or(Err(Why::Failed))
    }
    pub fn cancel_sign_in(&self) {
        self.asking.cancelled.fetch_max(self.asking.newest.load(Ordering::SeqCst), Ordering::SeqCst);
        if let Some(c) = lock(&self.asking.cutter).take() {
            c.cut();
        }
    }
    pub fn seen(&self, seen: bool) {
        let _ = self.tell.send(Word::Seen(seen));
    }
    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.cancel_sign_in();
        let _ = self.tell.send(Word::Over);
    }
}

struct Worker {
    world: World,
    folder: Folder,
    words: Receiver<Word>,
    tell: Sender<Word>,
    /// Taken out of `words` already, and still to be done.
    kept: VecDeque<Word>,
    asking: Arc<Asking>,
    client: Option<Client>,
    account: Option<Account>,
    link: Option<Link>,
    /// Of the conversation, so that late words of an old one do not count.
    number: u64,
    seen: bool,
    s: State,
    shown: Arc<Mutex<State>>,
    /// When to look for Discord, while there is no conversation.
    next: Option<Instant>,
    /// How long to wait after the next trouble.
    wait: Duration,
    told: Option<Instant>,
}

impl Worker {
    fn run(mut self) {
        loop {
            let now = Instant::now();
            let mut until: Option<Instant> = None;
            let mut sooner = |t: Instant| until = Some(until.map_or(t, |u| u.min(t)));
            if self.link.is_none() && self.s.phase == Phase::In {
                match self.next {
                    Some(t) if t > now => sooner(t),
                    _ => {
                        // It can take a moment, and what is over must not be shown meanwhile.
                        self.publish();
                        self.look();
                        continue;
                    }
                }
            }
            let clock = (self.world.now)();
            if let Some(t) = self.s.call.as_mut().and_then(|c| c.settle(clock).1) {
                sooner(now + Duration::from_millis(t.saturating_sub(clock).max(1)));
            }
            if *lock(&self.shown) != self.s {
                match self.told.map(|t| t + BREATH) {
                    Some(t) if t > now => sooner(t),
                    _ => self.publish(),
                }
            }
            let word = match (self.kept.pop_front(), until) {
                (Some(w), _) => w,
                (None, None) => match self.words.recv() {
                    Ok(w) => w,
                    Err(_) => return,
                },
                (None, Some(t)) => match self.words.recv_timeout(t.saturating_duration_since(Instant::now())) {
                    Ok(w) => w,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            match word {
                Word::Over => return,
                Word::Heard(n, _) if n != self.number => {}
                Word::Heard(_, None) => {
                    // Its permission has run out or was withdrawn, so the next try begins with a new token.
                    if self.link.as_ref().map(Link::ended) == Some(Fault::Ended(Some(code::TOKEN_GONE))) {
                        self.stale();
                    }
                    self.leave_discord();
                }
                Word::Heard(_, Some((evt, data))) => {
                    let r = self.heard(&evt, &data);
                    self.stumbled(r);
                }
                Word::Seen(seen) => {
                    if std::mem::replace(&mut self.seen, seen) != seen {
                        let r = self.listen_to_talk(seen);
                        self.stumbled(r);
                    }
                }
                Word::Do(what, number, tell) => {
                    let r = self.act(what, number);
                    // Whoever asked sees the new state first.
                    self.publish();
                    tell(r);
                }
            }
        }
    }

    fn publish(&mut self) {
        *lock(&self.shown) = self.s.clone();
        self.told = Some(Instant::now());
        if let Ok(v) = serde_json::to_value(show::items(&self.s)) {
            let _ = self.world.hub.set(&names::topic(ID, names::ITEMS), v);
        }
    }

    // --- the conversation ---

    fn link(&self) -> Result<&Link, Fault> {
        self.link.as_ref().ok_or(Fault::Absent)
    }

    /// Greets the first Discord that answers.
    fn connect(&mut self) -> Result<(), Why> {
        self.leave_discord();
        let client = self.client.as_ref().ok_or(Why::NoClient)?;
        let mut why = Why::Absent;
        for at in &self.world.pipes {
            // Each has its own number, or the end of one that failed would count for the next.
            self.number += 1;
            let (tell, n) = (self.tell.clone(), self.number);
            match Link::open(at, &client.id, Box::new(move |w| drop(tell.send(Word::Heard(n, w.map(|(e, d)| (e.to_string(), d))))))) {
                Ok(l) => {
                    self.link = Some(l);
                    return Ok(());
                }
                Err(Fault::Absent) => {}
                Err(f) => why = f.into(),
            }
        }
        Err(why)
    }

    /// Forgets the conversation and all that came from it.
    fn leave_discord(&mut self) {
        self.link = None;
        self.number += 1;
        self.s.call = None;
        self.s.voice = Voice::default();
        self.next = Some(Instant::now() + self.world.look_every.max(self.wait));
    }

    fn look(&mut self) {
        match self.sign_on() {
            Ok(()) => self.wait = Duration::ZERO,
            Err(why) => self.trouble(why),
        }
    }

    fn trouble(&mut self, why: Why) {
        self.wait = if why == Why::Absent { Duration::ZERO } else { (self.wait * 2).clamp(self.world.look_every, LONGEST) };
        self.leave_discord();
        self.s.phase = match why {
            Why::Expired => Phase::Expired,
            Why::BadClient => Phase::BadClient,
            Why::Closed | Why::NotAllowed => Phase::Closed,
            _ => return,
        };
    }

    /// Something about the call did not work.
    fn stumbled(&mut self, r: Result<(), Fault>) {
        match r {
            // The word that it has ended is on its way.
            Ok(()) | Err(Fault::Ended(_)) => {}
            Err(f) => self.trouble(f.into()),
        }
    }

    fn stale(&mut self) {
        self.account.iter_mut().for_each(|a| a.until = 0);
    }

    /// From nothing to a conversation in which Discord knows who we are.
    fn sign_on(&mut self) -> Result<(), Why> {
        for first in [true, false] {
            // Before asking for a token: without Discord none is needed.
            self.connect()?;
            self.renew()?;
            match self.settle_in() {
                Err(Why::Expired) if first => self.stale(),
                r => return r,
            }
        }
        Err(Why::Expired)
    }

    fn renew(&mut self) -> Result<(), Why> {
        let (client, old) = self.client.as_ref().zip(self.account.as_ref()).ok_or(Why::SignedOut)?;
        let now = (self.world.now)();
        if !old.is_fresh(now) {
            let new = sign::renew(&*self.world.web, &self.world.places, client, old, now)?;
            // If this fails, the new one is good for as long as we run.
            let _ = self.folder.write(File::Account, &new);
            self.account = Some(new);
        }
        Ok(())
    }

    /// Says who we are, and asks how things are.
    fn settle_in(&mut self) -> Result<(), Why> {
        let token = self.account.as_ref().ok_or(Why::SignedOut)?.access.clone();
        let link = self.link()?;
        let v = link.ask("AUTHENTICATE", json!({ "access_token": token.show() }), SOON)?;
        let may = |scope: &str| v["scopes"].as_array().is_none_or(|s| s.iter().any(|x| x == scope));
        if !may(SCOPES[0]) {
            return Err(Why::Closed);
        }
        link.listen(true, "VOICE_SETTINGS_UPDATE", json!({}))?;
        link.listen(true, "VOICE_CHANNEL_SELECT", json!({}))?;
        let voice = link.ask("GET_VOICE_SETTINGS", json!({}), SOON)?;
        let call = link.ask("GET_SELECTED_VOICE_CHANNEL", json!({}), SOON)?;
        self.s.me = v["user"]["id"].as_str().unwrap_or("").into();
        self.s.may_change = may(WRITE);
        self.s.voice = Voice::default();
        self.s.voice.hear(&voice);
        if let Some(c) = Call::read(&call) {
            // It was going on already, and Discord does not say since when.
            self.join(&c.channel, None)?;
        }
        Ok(())
    }

    // --- the call ---

    fn listen_to(&self, on: bool, which: &[&str], channel: &str) -> Result<(), Fault> {
        which.iter().try_for_each(|evt| match self.link()?.listen(on, evt, json!({ "channel_id": channel })) {
            // One channel that Discord does not let us hear is shown without the people in it.
            Ok(_) | Err(Fault::No { .. }) => Ok(()),
            Err(f) => Err(f),
        })
    }
    fn listen_to_talk(&mut self, on: bool) -> Result<(), Fault> {
        let Some(channel) = self.s.call.as_ref().map(|c| c.channel.clone()) else { return Ok(()) };
        self.listen_to(on, &TALK, &channel)?;
        if !on {
            self.s.call.iter_mut().for_each(|c| c.talking.clear());
            self.unhear(&TALK);
        }
        Ok(())
    }
    /// Forgets what Discord has said of these and nobody has looked at yet.
    fn unhear(&mut self, which: &[&str]) {
        let n = self.number;
        self.kept.extend(self.words.try_iter());
        self.kept.retain(|w| !matches!(w, Word::Heard(m, Some((evt, _))) if *m == n && which.contains(&evt.as_str())));
    }

    fn join(&mut self, channel: &str, since: Option<u64>) -> Result<(), Fault> {
        // First listen, then look, so that nobody is missed in between.
        self.listen_to(true, &PEOPLE, channel)?;
        if self.seen {
            self.listen_to(true, &TALK, channel)?;
        }
        let v = self.link()?.ask("GET_SELECTED_VOICE_CHANNEL", json!({}), SOON)?;
        match Call::read(&v).filter(|c| c.channel == channel) {
            Some(c) => self.s.call = Some(Call { since, ..c }),
            // Gone on already. The event that says so is on its way.
            None => {
                self.s.call = Some(Call { channel: channel.into(), ..Call::default() });
                self.part()?;
            }
        }
        Ok(())
    }

    /// The call is over for us.
    fn part(&mut self) -> Result<(), Fault> {
        let Some(c) = self.s.call.take() else { return Ok(()) };
        self.listen_to(false, &PEOPLE, &c.channel)?;
        if self.seen {
            self.listen_to(false, &TALK, &c.channel)?;
        }
        // What was said about the old channel before Discord stopped must not count for the next one.
        self.unhear(&PEOPLE);
        self.unhear(&TALK);
        Ok(())
    }

    fn heard(&mut self, evt: &str, data: &Value) -> Result<(), Fault> {
        let now = (self.world.now)();
        match evt {
            "VOICE_SETTINGS_UPDATE" => self.s.voice.hear(data),
            "VOICE_CHANNEL_SELECT" => {
                let to = data["channel_id"].as_str();
                if to != self.s.call.as_ref().map(|c| c.channel.as_str()) {
                    self.part()?;
                    if let Some(channel) = to {
                        self.join(channel, Some(now))?;
                    }
                }
            }
            _ => {
                let Some(call) = &mut self.s.call else { return Ok(()) };
                match evt {
                    "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => Person::read(data).into_iter().for_each(|p| call.put(p)),
                    "VOICE_STATE_DELETE" => data["user"]["id"].as_str().into_iter().for_each(|id| call.gone(id)),
                    "SPEAKING_START" | "SPEAKING_STOP" if self.seen => data["user_id"].as_str().into_iter().for_each(|id| call.talks(id, evt == TALK[0], now)),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    // --- what the person wants ---

    fn act(&mut self, what: Do, number: u64) -> Result<Value, Why> {
        match what {
            Do::SetClient(c) => self.set_client(c)?,
            Do::SignIn => self.sign_in(number)?,
            Do::SetUp(c) => {
                self.set_client(c)?;
                self.sign_in(number)?
            }
            Do::SignOut(client) => return self.sign_out(client).map(|told| json!({ "withdrawn": told })),
            _ => {
                if self.link.is_none() {
                    return Err(match self.s.phase {
                        Phase::In => Why::Absent,
                        Phase::NoClient => Why::NoClient,
                        Phase::SignedOut => Why::SignedOut,
                        Phase::Expired => Why::Expired,
                        Phase::BadClient => Why::BadClient,
                        Phase::Closed => Why::Closed,
                    });
                }
                self.change(what)?
            }
        }
        Ok(Value::Null)
    }

    fn change(&mut self, what: Do) -> Result<(), Why> {
        let voice = |v: Value| ("SET_VOICE_SETTINGS", v);
        let (cmd, args) = match what {
            Do::HangUp => {
                self.s.call.as_ref().ok_or(Why::NoCall)?;
                self.link()?.ask("SELECT_VOICE_CHANNEL", json!({ "channel_id": null }), SOON)?;
                // Discord says so as well, but not before this answer for sure.
                return self.part().map_err(Into::into);
            }
            Do::Mute(to) => voice(match to.unwrap_or(!self.s.voice.is_muted()) {
                true => json!({ "mute": true }),
                false if self.s.voice.deaf => json!({ "mute": false, "deaf": false }),
                false => json!({ "mute": false }),
            }),
            Do::Deafen(to) => voice(json!({ "deaf": to.unwrap_or(!self.s.voice.deaf) })),
            Do::Microphone(id) if self.s.voice.input.all.iter().any(|d| d.0 == id) => voice(json!({ "input": { "device_id": id } })),
            Do::Speakers(id) if self.s.voice.output.all.iter().any(|d| d.0 == id) => voice(json!({ "output": { "device_id": id } })),
            Do::Volume { id, to, by } => {
                let p = self.s.call.as_ref().ok_or(Why::NoCall)?.person(&id).ok_or(Why::Missing)?;
                let from = if p.silenced { 0 } else { p.volume };
                let to = (to.unwrap_or(from) + by).clamp(0, 200);
                if p.silenced && to == 0 {
                    // As quiet as it gets. The volume stays for when they are heard again.
                    return Ok(());
                }
                let mut args = json!({ "user_id": id, "volume": to });
                if p.silenced && to > 0 {
                    args["mute"] = json!(false);
                }
                ("SET_USER_VOICE_SETTINGS", args)
            }
            _ => return Err(Why::Missing),
        };
        let v = self.link()?.ask(cmd, args, SOON)?;
        if cmd == "SET_VOICE_SETTINGS" {
            self.s.voice.hear(&v);
        } else if let Some(p) = self.s.call.as_mut().and_then(|c| c.people.iter_mut().find(|p| v["user_id"] == p.id.as_str())) {
            p.volume = v["volume"].as_f64().map_or(p.volume, |x| x.round() as i64);
            p.silenced = v["mute"].as_bool().unwrap_or(p.silenced);
        }
        Ok(())
    }

    fn set_client(&mut self, new: Client) -> Result<(), Why> {
        let same = self.client.as_ref().is_some_and(|c| c.id == new.id);
        self.folder.write(File::Client, &new).map_err(|_| Why::Disk)?;
        self.s.client_id = Some(new.id.clone());
        self.client = Some(new);
        // A permission belongs to its application.
        if !same || self.account.is_none() {
            self.forget_account()?;
        } else if self.s.phase == Phase::BadClient {
            self.s.phase = Phase::In;
            self.next = None;
        }
        Ok(())
    }
    fn forget_account(&mut self) -> Result<(), Why> {
        self.leave_discord();
        self.account = None;
        self.s.phase = Phase::SignedOut;
        self.folder.delete(File::Account).map_err(|_| Why::Disk)
    }

    fn sign_in(&mut self, number: u64) -> Result<(), Why> {
        let client = self.client.clone().ok_or(Why::NoClient)?;
        if self.asking.is_cancelled(number) {
            return Err(Why::Cancelled);
        }
        // The person may think about it for minutes. A call that nobody follows must not be shown meanwhile.
        self.leave_discord();
        self.publish();
        let r = self.permission(&client, number);
        match r {
            Ok(account) => {
                let kept = self.folder.write(File::Account, &account);
                self.account = Some(account);
                self.s.phase = Phase::In;
                if let Err(why) = self.settle_in() {
                    self.trouble(why);
                    if self.s.phase != Phase::In {
                        return Err(if self.s.phase == Phase::Closed { Why::Closed } else { why });
                    }
                }
                kept.map_err(|_| Why::Disk)
            }
            Err(why) => {
                self.leave_discord();
                // An earlier sign-in goes on.
                self.next = None;
                match why {
                    Why::BadClient => self.s.phase = Phase::BadClient,
                    Why::Closed => self.s.phase = Phase::Closed,
                    _ => {}
                }
                Err(why)
            }
        }
    }

    /// Discord asks the person, in its own window.
    fn permission(&mut self, client: &Client, number: u64) -> Result<Account, Why> {
        self.connect()?;
        let link = self.link()?;
        *lock(&self.asking.cutter) = Some(link.cutter());
        // Whoever cancels says so first and cuts then, so one of the two is always seen.
        if self.asking.is_cancelled(number) {
            lock(&self.asking.cutter).take();
            return Err(Why::Cancelled);
        }
        let answer = link.ask("AUTHORIZE", json!({ "client_id": client.id, "scopes": SCOPES }), PATIENCE);
        *lock(&self.asking.cutter) = None;
        if self.asking.is_cancelled(number) {
            return Err(Why::Cancelled);
        }
        let v = answer.map_err(sign::refused)?;
        let code = v["code"].as_str().filter(|c| !c.is_empty()).ok_or(Why::Failed)?;
        sign::exchange(&*self.world.web, &self.world.places, client, code, (self.world.now)())
    }

    /// Whether Discord has forgotten the permission as well.
    fn sign_out(&mut self, client: bool) -> Result<bool, Why> {
        let both = self.client.as_ref().zip(self.account.as_ref());
        let told = both.is_none_or(|(c, a)| sign::revoke(&*self.world.web, &self.world.places, c, a));
        let gone = if self.client.is_some() { self.forget_account() } else { Ok(()) };
        if client {
            self.client = None;
            self.s = State::default();
            self.folder.delete(File::Client).map_err(|_| Why::Disk)?;
        }
        gone.map(|()| told)
    }
}
