//! The commands, and the conversation with Core.

use crate::post::{No, Post, Settings, Which};
use crate::{clip, lock, show, window};
use mantel_protocol::message::{code, ItemRef, Stop};
use mantel_protocol::*;
use std::error::Error;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);
const ITEMS: &str = "send/items";
/// The manifest, for the checks.
pub const MANIFEST: &str = include_str!("../module.json");

pub struct Side {
    post: Arc<Post>,
    hub: Hub,
    window: Arc<window::Door>,
    /// How Core calls us.
    module: String,
    over: Mutex<Sender<()>>,
}

fn answer(r: Result<Value, No>) -> Outcome {
    match r {
        Ok(v) => Outcome::ok(v),
        Err(No(code, text)) => Outcome::failed(code, text),
    }
}
/// Whether the person has agreed to a call that sends something away or lets something in. Core asks for it with `send`, which the
/// manifest calls destructive. `accept` cannot be that, or the bar would ask a second time after its button, so it is looked at here.
fn agreed(call: &Call) -> bool {
    !["send", "accept"].contains(&call.command.as_str()) || call.confirmed || (call.command == "accept" && call.from == names::BAR)
}
fn which(call: &Call) -> Which {
    if call.input["what"] == "receive" {
        Which::Receive
    } else {
        Which::Send
    }
}

impl Handler for Side {
    fn started(&self, conn: &Connection) {
        conn.subscribe(names::LOOK);
        conn.subscribe(&names::settings_topic(&self.module));
    }
    fn changed(&self, _: &Connection, topic: &str, _: u64, data: &Arc<Value>) {
        if topic == names::LOOK {
            self.window.look(Look::read(data));
        } else {
            self.post.set(Settings::read(data));
        }
    }
    fn call(&self, _: &Connection, call: Call, reply: Reply) {
        if !agreed(&call) {
            return reply.finish(Outcome::denied("The person has to agree first."));
        }
        let done = |r: Result<(), No>| answer(r.map(|()| Value::Null));
        let told = |reply: Reply| Box::new(move |r| reply.finish(answer(r)));
        let outcome = match call.command.as_str() {
            "open" => {
                self.window.open(if call.input["page"] == "receive" { Which::Receive } else { Which::Send });
                Outcome::ok(Value::Null)
            }
            "send" => {
                let paths = call.input["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect();
                return self.post.send(paths, told(reply));
            }
            "receive" => return self.post.receive(call.input["code"].as_str().unwrap_or_default(), told(reply)),
            "accept" => done(self.post.answer(true)),
            "refuse" => done(self.post.answer(false)),
            "cancel" => {
                self.post.cancel(which(&call));
                Outcome::ok(Value::Null)
            }
            "copy_code" => done(match self.post.code() {
                Some(c) => clip::copy(&c).map_err(|_| No("clipboard", "Another program has the clipboard.".into())),
                None => Err(No("nothing", "There is no code.".into())),
            }),
            "show" => done(match call.input["id"].as_u64().and_then(|id| self.post.place(id)) {
                Some(p) => clip::show(&p).map_err(|_| No("gone", "It is not there any more.".into())),
                None => Err(No("gone", "It is not there any more.".into())),
            }),
            "hide" => {
                self.post.forget(call.input["id"].as_u64());
                Outcome::ok(Value::Null)
            }
            _ => Outcome::failed(code::UNKNOWN_COMMAND, "Send Files has no such command."),
        };
        reply.finish(outcome);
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
    /// The other sides hear of it, and nothing half is left.
    fn stop(&self, conn: &Connection, _: Stop) {
        let (post, conn) = (self.post.clone(), conn.clone());
        std::thread::spawn(move || {
            post.quit();
            conn.close();
        });
    }
    fn ended(&self, _: &Connection, _: Ended) {
        let _ = lock(&self.over).send(());
    }
}

/// The program.
pub fn run() -> Result<(), Box<dyn Error>> {
    let launch = Launch::read(std::io::stdin())?;
    let post = Post::new(launch.data.clone().into());
    let window = Arc::new(window::Door::new(post.clone()));
    let hub = Hub::new();
    let _ = hub.set(ITEMS, show::value(&post.face()));
    // Two threads may have something new at once, and the older must not come last.
    let (to, face, door, turn) = (hub.clone(), Arc::downgrade(&post), window.clone(), Mutex::new(()));
    post.on_change(move || {
        let _turn = lock(&turn);
        if let Some(p) = face.upgrade() {
            let _ = to.set(ITEMS, show::value(&p.face()));
        }
        door.repaint();
    });

    let (over, wait) = channel();
    let side = Side { post: post.clone(), hub, window, module: launch.module.clone(), over: Mutex::new(over) };
    let stream = pipe::connect(&pipe::PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    Connection::open(stream.ends()?, &Hello::new("Send Files", env!("CARGO_PKG_VERSION"), role), Arc::new(side), SHORT)?;
    let _ = wait.recv();
    // Core has died: nobody could stop it any more, so it stops by itself.
    post.quit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_goes_out_or_comes_in_without_the_person() {
        let (manifest, _) = Manifest::read(MANIFEST).unwrap();
        // Core holds back the first by itself. The second would be asked about twice in the bar.
        assert!(manifest.command("send").unwrap().destructive && !manifest.command("accept").unwrap().destructive);
        let call = |command: &str, from: &str| Call { from: from.into(), ..Call::new("send", command, Value::Null) };
        for from in ["tool", "capture", "core", ""] {
            for command in ["send", "accept"] {
                assert!(!agreed(&call(command, from)), "{command} from {from}");
                assert!(agreed(&call(command, from).confirmed()), "{command} from {from}");
            }
            for command in ["receive", "refuse", "cancel"] {
                assert!(agreed(&call(command, from)), "{command} from {from}");
            }
        }
        assert!(agreed(&call("accept", "bar")) && !agreed(&call("send", "bar")));
    }
}
