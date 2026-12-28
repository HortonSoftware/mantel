//! Asks the modules for their pictures and recordings, for [`crate::shots`]. Only from threads that may wait.

use crate::engine::Core;
use crate::lock;
use crate::pc::MAKERS;
use crate::shots::{key, Missing, Shelf};
use crate::talk::{Shot, Why};
use mantel_protocol::files::{self, File, Files, OfFile};
use mantel_protocol::message::code;
use mantel_protocol::{json, Call, Outcome};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);
/// No list needs as many answers. A module that says the same again and again ends here.
const ROUNDS: usize = 500;

#[derive(Default)]
pub struct Saved(Mutex<Shelf>);

/// How a call went, for the phone.
pub fn went(o: &Outcome) -> Result<(), Why> {
    match o {
        Outcome::Ok { .. } => Ok(()),
        Outcome::Unavailable { .. } => Err(Why::Off),
        Outcome::Failed { code: c, .. } if c == code::GONE => Err(Why::Gone),
        _ => Err(Why::Failed),
    }
}

/// The phone waits no longer than this either.
fn ask(core: &Arc<dyn Core>, call: Call) -> Outcome {
    let (tell, told) = channel();
    core.call(call, Box::new(move |o| drop(tell.send(o))));
    told.recv_timeout(PATIENCE).unwrap_or_else(|_| Outcome::failed(code::INTERNAL, "No answer."))
}

impl Saved {
    fn fill(core: &Arc<dyn Core>, shelf: &mut Shelf, m: &Missing) {
        match ask(core, Call::new(MAKERS[m.module], files::LIST, json!(m.input))) {
            Outcome::Ok { value } => shelf.add(m, Some(Files::read(&value).files)),
            Outcome::Failed { code: c, .. } if c == code::GONE && m.input.before.is_some() => shelf.anew(m.module),
            // It is off, or cannot say.
            _ => shelf.add(m, None),
        }
    }
    pub fn page(&self, core: &Arc<dyn Core>, before: Option<&str>, limit: usize) -> (Vec<Shot>, bool) {
        let mut shelf = lock(&self.0);
        if before.is_none() {
            shelf.rest();
        }
        for _ in 0..ROUNDS {
            match shelf.page(before, limit) {
                Ok(page) => return page,
                Err(m) => Self::fill(core, &mut shelf, &m),
            }
        }
        (Vec::new(), false)
    }
    pub fn find(&self, core: &Arc<dyn Core>, text: &str) -> Option<File> {
        let mut shelf = lock(&self.0);
        for _ in 0..ROUNDS {
            match shelf.find(text) {
                Ok(f) => return f,
                Err(m) => Self::fill(core, &mut shelf, &m),
            }
        }
        None
    }
    /// Nobody looks at them now, so the lists are fetched again when somebody does.
    pub fn rest(&self) {
        lock(&self.0).rest();
    }
    /// The phone has gone, and starts from the newest when it is back.
    pub fn clear(&self) {
        *lock(&self.0) = Shelf::default();
    }
    /// The person has said yes on the phone.
    pub fn remove(&self, core: &Arc<dyn Core>, text: &str) -> Result<(), Why> {
        let (m, id) = key(text).ok_or(Why::Gone)?;
        went(&ask(core, Call::new(MAKERS[m], files::DELETE, json!(OfFile { id })).confirmed()))?;
        lock(&self.0).forget(text);
        Ok(())
    }
}
