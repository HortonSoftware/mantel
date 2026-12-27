//! Why a transfer ended without the files being there.

use std::io;
use windows::Win32::Foundation::{ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// By the person here.
    Stopped,
    /// By the other side, with its reason if it gave one.
    Theirs(Option<String>),
    /// The other side does not want it.
    Refused,
    /// Nobody waits with this code.
    Nobody,
    WrongCode,
    /// Somebody has tried another code on ours.
    Guessed,
    /// Two have met with this code already.
    Used,
    NoServer,
    /// What the mailbox server said.
    Server(String),
    /// Both sides agreed, but no line came about.
    NoLine,
    Lost,
    /// Something was not as the protocol wants it.
    Strange,
    /// It is a text, or something else that is not a file.
    NoFile,
    NoCode,
    Nothing,
    Read(String),
    Changed(String),
    NoFolder,
    Full,
    Save,
    /// What came is not what was sent, or a zip file with tricks.
    Damaged,
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Why::Stopped => "Cancelled.".into(),
            Why::Theirs(None) => "The other side stopped it.".into(),
            Why::Theirs(Some(why)) => format!("The other side stopped it: {why}"),
            Why::Refused => "The other side said no.".into(),
            Why::Nobody => "Nobody is sending with this code.".into(),
            Why::WrongCode => "The code is wrong. The other side needs a new one now.".into(),
            Why::Guessed => "The other side entered a wrong code. Send it again with a new one.".into(),
            Why::Used => "This code has been used already.".into(),
            Why::NoServer => "The mailbox server cannot be reached.".into(),
            Why::Server(why) => format!("The mailbox server says: {why}"),
            Why::NoLine => "The two computers could not reach each other.".into(),
            Why::Lost => "The connection was lost.".into(),
            Why::Strange => "The other side sent something unknown.".into(),
            Why::NoFile => "What the other side sends is not a file.".into(),
            Why::NoCode => "This is not a code.".into(),
            Why::Nothing => "There is no file in it.".into(),
            Why::Read(name) => format!("{name} cannot be read."),
            Why::Changed(name) => format!("{name} was changed while it was sent."),
            Why::NoFolder => "The folder for received files is not there.".into(),
            Why::Full => "There is not enough space on the disk.".into(),
            Why::Save => "It cannot be saved in this folder.".into(),
            Why::Damaged => "What arrived is damaged, so nothing was kept.".into(),
        }
    }
    /// What the other side gets to hear. None: it knows, or it would be no use to it.
    pub fn told(&self) -> Option<&'static str> {
        match self {
            Why::Stopped => Some("cancelled"),
            Why::Read(_) | Why::Changed(_) => Some("a file could not be read"),
            Why::Full => Some("not enough space on the disk"),
            Why::NoFolder | Why::Save => Some("it could not be saved"),
            Why::Damaged => Some("what arrived is damaged"),
            Why::NoLine => Some("no connection"),
            Why::NoFile | Why::Strange => Some("only files can be received here"),
            _ => None,
        }
    }
    /// While writing to the disk.
    pub fn save(e: &io::Error) -> Why {
        let full = [ERROR_DISK_FULL.0, ERROR_HANDLE_DISK_FULL.0];
        match e.raw_os_error() {
            Some(n) if full.contains(&(n as u32)) => Why::Full,
            _ if e.kind() == io::ErrorKind::StorageFull => Why::Full,
            _ => Why::Save,
        }
    }
}

/// Words of a stranger, made fit to be shown.
pub fn clean(text: &str) -> Option<String> {
    let mut out: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).take(120).collect();
    out.truncate(out.trim_end().len());
    let out = out.trim_start();
    (!out.is_empty()).then(|| out.to_string())
}
/// Characters that do not show, or turn round what stands after them: "photo[turn]gpj.exe" would look like a picture.
pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_strangers_are_cleaned() {
        assert_eq!(clean(" no\r\nroom \u{202e}left ").as_deref(), Some("no  room left"));
        assert_eq!(clean("\u{0}\u{200b} "), None);
        assert_eq!(clean(&"x".repeat(500)).unwrap().len(), 120);
    }
}
