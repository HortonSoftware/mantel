//! The window as a module of Core: it opens where it is told to, and Start finds folders by name or path.
use crate::disk;
use crate::out;
use crate::path::{typed, variable, whole};
use crate::pictures;
use crate::places;
use crate::seen::{Place, Shortcut, Sign, Told};
use crate::window::{Parts, Shared};
use crate::words::{plain, steady};
use crate::work::{Job, State, Task, Work};
use crate::{lock, page::Hands};
use mantel_protocol::item::*;
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::names::{self, SearchInput};
use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "files/items";
const FOUND: usize = 6;

/// What the windows are made of. The one place that names the real parts.
fn parts(told: Told) -> Parts {
    Parts { disk: Arc::new(disk::Real::new()), places: Arc::new(places::Real::new(told)), pictures: Box::new(|told| Arc::new(pictures::Real::new(told))), work: Arc::new(NoWork) }
}
/// Until the real one is here, which is made beside this: every job says that it is not.
struct NoWork;
impl Work for NoWork {
    fn begin(&self, _: Job, _: isize, _: Told) -> Box<dyn Task> {
        struct Not;
        impl Task for Not {
            fn state(&self) -> State {
                State::Failed("This cannot be done yet.".into())
            }
            fn stop(&self) {}
        }
        Box::new(Not)
    }
    fn last(&self) -> Option<String> {
        None
    }
    fn undo(&self, _: isize, _: Told) -> Option<Box<dyn Task>> {
        None
    }
}

fn glyph(s: Sign) -> &'static str {
    match s {
        Sign::Home => "home",
        Sign::Desktop => "screen",
        Sign::Documents => "file",
        Sign::Downloads => "download",
        Sign::Pictures => "picture",
        Sign::Music => "sound",
        Sign::Videos => "video",
        Sign::Cloud | Sign::Drive | Sign::Removable | Sign::Network => "folder",
    }
}
fn row(title: String, icon: &str, to: Option<&Path>) -> Option<Row> {
    // One that is no text cannot be said in a message.
    let path = match to {
        Some(p) => Some(p.to_str()?),
        None => None,
    };
    let action = path.map_or_else(|| Action::new("open"), |p| Action::with("open", json!({ "folder": p })));
    let id = to.map_or_else(|| "files".into(), |p| format!("at-{:x}", steady(p.as_os_str())));
    Some(Row { id, title, detail: path.map(|p| plain(p.as_ref())), icon: Some(Mark::Glyph(icon.into())), parts: vec![], action: Some(action) })
}
/// The window itself, folders and drives by the beginning of a word in their name, or the path that somebody types.
pub fn find(query: &str, known: &[Shortcut], var: &dyn Fn(&str) -> Option<OsString>, there: &dyn Fn(&Path) -> Option<bool>) -> Results {
    let q = query.trim().to_lowercase();
    let mut out = vec![];
    if q.is_empty() {
        return Results { results: out };
    }
    if q.contains(['\\', '/', ':', '%', '~']) {
        if let Some(p) = typed(query, None, var) {
            // A file is shown in its folder.
            // A computer that sleeps would keep everybody waiting, so what is on one is offered without asking for it.
            let folder = if disk::is_far(&p) { Some(true) } else { there(&p) };
            let name = p.file_name().unwrap_or(p.as_os_str());
            out.extend(folder.and_then(|f| row(plain(name), if f { "folder" } else { "file" }, Some(&p))));
        }
    }
    if "files".starts_with(&q) {
        out.extend(row("Files".into(), "folder", None));
    }
    let begins = |s: &&Shortcut| {
        let name = s.name.to_lowercase();
        name.char_indices().any(|(i, _)| (i == 0 || !name[..i].ends_with(char::is_alphanumeric)) && name[i..].starts_with(&q))
    };
    let rest = FOUND - out.len();
    out.extend(known.iter().filter(begins).filter_map(|s| row(s.name.clone(), glyph(s.sign), Some(&s.path))).take(rest));
    out.dedup_by(|a, b| a.id == b.id);
    Results { results: out }
}
fn there(p: &Path) -> Option<bool> {
    disk::prepare_thread();
    std::fs::metadata(p).ok().map(|m| m.is_dir())
}

/// Not more at once than this. A disk that has to wake up would otherwise gather a thread for every letter that is typed.
const AT_ONCE: usize = 2;
/// Who searches now, and the newest of those that have to wait. An older one nobody waits for any more.
struct Turns<T> {
    busy: usize,
    next: Option<T>,
}
impl<T> Turns<T> {
    /// What to begin with now, and what will never be.
    fn come(&mut self, new: T) -> (Option<T>, Option<T>) {
        if self.busy < AT_ONCE {
            self.busy += 1;
            return (Some(new), None);
        }
        (None, self.next.replace(new))
    }
    /// One is done. Whoever was takes this.
    fn done(&mut self) -> Option<T> {
        let next = self.next.take();
        if next.is_none() {
            self.busy -= 1;
        }
        next
    }
}

/// Everything there is besides the windows.
pub struct Side {
    pub shared: Arc<Shared>,
    hands: Arc<dyn Hands>,
    hub: Hub,
    over: Mutex<Sender<()>>,
    turns: Mutex<Turns<(String, Reply)>>,
    me: Weak<Side>,
}
impl Side {
    pub fn new(shared: Arc<Shared>, hands: Arc<dyn Hands>, over: Sender<()>) -> Arc<Side> {
        let side = Arc::new_cyclic(|me| Side { shared, hands, hub: Hub::new(), over: Mutex::new(over), turns: Mutex::new(Turns { busy: 0, next: None }), me: me.clone() });
        // Nothing in the bar.
        let _ = side.hub.set(ITEMS, json!({}));
        side
    }
    fn open(&self, input: &Value) -> Outcome {
        let place = match &input["folder"] {
            Value::Null => Place::Start,
            Value::String(s) => match typed(s, None, &|_| None).filter(|p| whole(p)) {
                Some(p) => Place::Folder(p),
                None => return Outcome::failed("bad_input", "This is not the full path of a folder."),
            },
            _ => return Outcome::failed("bad_input", "The folder has to be a text."),
        };
        self.hands.window(place);
        Outcome::ok(Value::Null)
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.shared.look(Look::read(data));
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        match call.command.as_str() {
            "open" => reply.finish(self.open(&call.input)),
            "find" => {
                let text = serde_json::from_value::<SearchInput>(call.input).map(|s| s.query).unwrap_or_default();
                let Some(me) = self.me.upgrade() else { return reply.finish(Outcome::Cancelled) };
                let (now, never) = lock(&self.turns).come((text, reply));
                if let Some((_, reply)) = never {
                    reply.finish(Outcome::Cancelled);
                }
                // A disk that has to wake up first would hold up everything else.
                if now.is_some() {
                    std::thread::spawn(move || {
                        let mut next = now;
                        while let Some((text, reply)) = next {
                            if reply.is_cancelled() {
                                reply.finish(Outcome::Cancelled);
                            } else {
                                let results = find(&text, &me.shared.parts.places.all(), &variable, &there);
                                reply.finish(Outcome::ok(serde_json::to_value(results).unwrap_or_default()));
                            }
                            next = lock(&me.turns).done();
                        }
                    });
                }
            }
            _ => reply.finish(Outcome::failed(code::UNKNOWN_COMMAND, "There is no such command here.")),
        }
    }
    fn subscribe(&self, conn: &Connection, topic: &str) {
        if self.hub.subscribe(topic, conn).is_none() {
            conn.closed_topic(topic, code::UNKNOWN_TOPIC, "There is no such topic here.");
        }
    }
    fn unsubscribe(&self, conn: &Connection, topic: &str) {
        self.hub.unsubscribe(topic, conn);
    }
    fn visible(&self, _: &Connection, _: Vec<ItemRef>) {}
    fn stop(&self, _: &Connection, _: Stop) {
        let _ = lock(&self.over).send(());
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// Started by Core: who we are is on standard input.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let (over, wait) = channel();
    let shared = Shared::new(Some(PathBuf::from(&launch.data).join("window.json")), parts);
    let side = Side::new(shared.clone(), out::Real::new(shared), over);
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    let conn = Connection::open(stream.ends()?, &Hello::new("Files", env!("CARGO_PKG_VERSION"), role), side, SHORT)?;
    let _ = wait.recv();
    conn.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made;
    use crate::seen::Places;

    fn var(name: &str) -> Option<OsString> {
        (name == "USERPROFILE").then(|| r"C:\Users\someone".into())
    }
    fn titles(r: &Results) -> Vec<&str> {
        r.results.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn start_finds_folders_by_name_and_path() {
        let (m, found) = Manifest::read(include_str!("../module.json")).unwrap();
        assert!(found.is_empty(), "{found:?}");
        let known = made::Fixed::some().all();
        let there = |p: &Path| match p.to_str()? {
            r"C:\Harbour" => Some(true),
            r"C:\Harbour\boat.txt" => Some(false),
            _ => None,
        };
        let f = |q: &str| {
            let r = find(q, &known, &var, &there);
            let found = check_results(&r, &m);
            assert!(found.is_empty(), "{q}: {found:?}");
            r
        };
        for (q, want) in [
            ("fil", &["Files"][..]),
            ("Do", &["Documents", "Downloads"]),
            ("c:", &["Windows (C:)"]),
            ("work", &["Work (D:)"]),
            ("ownloads", &[]),
            ("", &[]),
            ("C:/Harbour", &["Harbour"]),
            (r#""C:\Harbour\boat.txt""#, &["boat.txt"]),
            (r"C:\nowhere", &[]),
            (r"\\server\share\x", &["x"]),
            ("https://example.com", &[]),
        ] {
            assert_eq!(titles(&f(q)), want, "{q}");
        }
        let r = f("C:/Harbour");
        assert_eq!(serde_json::to_value(&r.results[0].action).unwrap()["input"]["folder"], r"C:\Harbour");
    }
    #[test]
    fn only_the_newest_search_waits() {
        let mut t = Turns { busy: 0, next: None };
        assert_eq!((t.come(1), t.come(2)), ((Some(1), None), (Some(2), None)));
        assert_eq!((t.come(3), t.come(4)), ((None, None), (None, Some(3))));
        assert_eq!((t.done(), t.done(), t.done()), (Some(4), None, None));
        assert_eq!(t.come(5), (Some(5), None));
    }
    #[test]
    fn it_opens_whole_paths_only() {
        let told = Arc::new(out::Told::default());
        let shared = Shared::new(None, |_| Parts {
            disk: Arc::new(made::Folders::default()),
            places: Arc::new(made::Fixed::some()),
            pictures: Box::new(|_| Arc::new(made::Blind)),
            work: Arc::new(made::Works::default()),
        });
        let side = Side::new(shared, told.clone(), channel().0);
        for ok in [json!({}), json!({ "folder": r"C:\Harbour\" }), json!({ "folder": r"C:\100%\%TEMP%" })] {
            assert!(matches!(side.open(&ok), Outcome::Ok { .. }), "{ok}");
        }
        assert_eq!(told.all(), ["window start", r"window C:\Harbour", r"window C:\100%\%TEMP%"]);
        for no in [json!({ "folder": "Harbour" }), json!({ "folder": "" }), json!({ "folder": 3 }), json!({ "folder": "shell:startup" }), json!({ "folder": r"\Windows" })] {
            assert!(matches!(side.open(&no), Outcome::Failed { .. }), "{no}");
        }
        assert_eq!(told.all(), [] as [String; 0]);
    }
}
