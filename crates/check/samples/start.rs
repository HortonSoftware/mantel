//! What every module does first.

use mantel_protocol::pipe::{connect, PipeName};
use mantel_protocol::*;
use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

const SHORT: Duration = Duration::from_secs(5);

/// Reads who we are from standard input. Started by hand there is nothing, and this fails.
pub fn launched() -> Result<Launch, Box<dyn Error>> {
    Ok(Launch::read(std::io::stdin())?)
}

/// Connects and says hello. Call it when everything is ready: from then on the module counts as on.
pub fn hello(launch: &Launch, name: &str, handler: Arc<dyn Handler>, ends: impl FnOnce(Ends) -> Ends) -> Result<Connection, Box<dyn Error>> {
    let stream = connect(&PipeName::named(&launch.pipe)?, SHORT)?;
    let role = Role::Module { module: launch.module.clone(), token: launch.token.clone() };
    Ok(Connection::open(ends(stream.ends()?), &Hello::new(name, env!("CARGO_PKG_VERSION"), role), handler, SHORT)?)
}
