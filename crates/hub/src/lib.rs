//! Core. It starts the modules, passes calls, topics and what is visible between them and the bar, and keeps the
//! settings. `docs/CORE.md` describes it from outside.
//!
//! - [`home`]: the folder with everything in it. [`log`]: a small log that never has contents.
//! - [`store`]: settings and what Core remembers, written so that a crash loses nothing.
//! - [`process`]: starting a program that ends with us. [`supervisor`]: which modules run; one thread decides.
//! - [`shortcuts`]: which module has which keys. [`keyboard`]: taking them from Windows. [`hook`]: the one pair that Windows
//!   does not give away.
//! - [`relay`]: the conversations, each on threads of its own.
//! - [`client`]: the command line.

pub mod client;
pub mod home;
pub mod hook;
pub mod keyboard;
pub mod log;
pub mod process;
mod relay;
mod shortcuts;
pub mod store;
mod supervisor;

pub use home::Home;
pub use relay::CHANGES_PER_SECOND;
pub use supervisor::Times;

use keyboard::{Keyboard, NoKeyboard};
use mantel_protocol::pipe::{Listener, PipeName};
use mantel_protocol::{Hello, Role, Server};
use relay::Shared;
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

/// A lock that a panic elsewhere does not turn into a second panic here.
pub(crate) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Core {
    shared: Arc<Shared>,
    server: Server,
    supervisor: std::thread::JoinHandle<()>,
    /// Closed last: whoever comes next has to find everything written.
    _only: std::fs::File,
}

#[derive(Debug)]
pub enum StartError {
    /// Another Core has the folder or the pipe.
    Running,
    Io(std::io::Error),
}

impl From<std::io::Error> for StartError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::AddrInUse => Self::Running,
            _ => Self::Io(e),
        }
    }
}

impl Core {
    /// Without a keyboard, so that no test takes keys from the person.
    pub fn start(home: Home, pipe: &PipeName, times: Times) -> Result<Core, StartError> {
        Self::with(home, pipe, times, Box::new(NoKeyboard))
    }

    /// Listens first and starts the modules then, because they connect.
    pub fn with(home: Home, pipe: &PipeName, times: Times, mut keyboard: Box<dyn Keyboard>) -> Result<Core, StartError> {
        let only = home.claim()?;
        let listener = Listener::bind(pipe)?;
        let (tell, told) = mpsc::channel();
        let shared = Arc::new(Shared::new(home, tell)?);
        shared.log.line(&format!("Core {} starts", env!("CARGO_PKG_VERSION")));
        // Before anybody can ask, so that nobody hears that a module is unknown only because it was not looked for yet.
        keyboard.listen(shared.pressed())?;
        let supervisor = supervisor::start(shared.clone(), told, keyboard, pipe.as_str().to_owned(), times)?;
        let admit = {
            let shared = shared.clone();
            move |hello: &Hello, _process: u32| relay::admit(&shared, hello)
        };
        let server = Server::start(listener, Hello::new("Core", env!("CARGO_PKG_VERSION"), Role::Core), Arc::new(admit))?;
        shared.begin();
        Ok(Core { shared, server, supervisor, _only: only })
    }

    /// The same as the command `quit`.
    pub fn quit(&self) {
        self.shared.quit(None);
    }

    /// Until somebody asks Core to end. Every module has ended by then, and every answer is out.
    pub fn wait(self) {
        let well = self.supervisor.join().is_ok();
        drop(self.server);
        self.shared.close_all();
        self.shared.log.line(if well { "Core ends" } else { "Core ends because of a mistake in it" });
    }
}
