//! What Core writes to the standard input of a module it starts: one line of JSON, then the end of it.
//! Not on the command line, which every program can read.

use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};

/// Good for one hello of one module. It prevents mix-ups, such as an old copy still registering. It does not keep out a program of the same user.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Token(String);

impl Token {
    pub fn random() -> io::Result<Token> {
        let mut bytes = [0u8; 16];
        // SAFETY: the buffer is ours and outlives the call.
        unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
        Ok(Token(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }
    pub fn from_text(text: &str) -> Token {
        Token(text.into())
    }
}

/// So that a log of messages never has one in it.
impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Token(…)")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub module: String,
    pub token: Token,
    /// The full name of the pipe to connect to.
    pub pipe: String,
    /// The folder where the module may keep its data. It exists.
    pub data: String,
}

impl Launch {
    pub fn write(&self, mut to: impl Write) -> io::Result<()> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        to.write_all(line.as_bytes())?;
        to.flush()
    }

    /// Reads the one line. A module started by hand gets an error here, and should say that only Core starts modules.
    pub fn read(from: impl Read) -> io::Result<Launch> {
        let mut line = String::new();
        io::BufReader::new(from).take(64 * 1024).read_line(&mut line)?;
        // Not serde's own words: they could quote the token.
        serde_json::from_str(&line).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "standard input has no launch line; only Core starts modules"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_goes_through_standard_input() {
        let l = Launch { module: "capture".into(), token: Token::random().unwrap(), pipe: r"\\.\pipe\x".into(), data: r"C:\data".into() };
        let mut bytes = Vec::new();
        l.write(&mut bytes).unwrap();
        assert_eq!(Launch::read(&bytes[..]).unwrap(), l);
        assert!(Launch::read(&b""[..]).is_err());
    }

    #[test]
    fn tokens_differ_and_are_not_printed() {
        let (a, b) = (Token::random().unwrap(), Token::random().unwrap());
        assert_ne!(a, b);
        assert_eq!(a.0.len(), 32);
        assert!(!format!("{a:?}").contains(&a.0));
    }
}
