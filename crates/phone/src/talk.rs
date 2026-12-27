//! What the PC and the phone say to each other: one JSON object per line, UTF-8, over TLS 1.3 with a certificate on both sides.
//! `samples/*.jsonl` are conversations that both languages play.
//!
//! The PC connects and speaks first: `hello`, or `pair` with a phone that does not know it. The phone answers with its own
//! `hello`, then `record` with what it noted since the PC last heard it, then `all`. After that both speak when they have
//! something to say. A number `n` is given by the side that starts and comes back in the answer; each side counts its own.
//! What a side does not know it passes over. What came later is only said to a side whose `hello` names it in `can`; the first app
//! names nothing there.

use serde::{Deserialize, Serialize};

/// Another number is another language, and is refused.
pub const VERSION: u32 = 1;
/// Where the phone listens, unless the person says otherwise.
pub const PORT: u16 = 28417;
/// In bytes. All notifications of a phone fit well into it.
pub const MAX_LINE: usize = 1024 * 1024;

/// What a side can do beyond the first version. Answers and other buttons of notifications, with the lines of a conversation.
pub const ANSWER: &str = "answer";
/// Ringing the phone.
pub const RING: &str = "ring";
/// Text that somebody has copied, both ways.
pub const CLIP: &str = "clip";
/// Letters in such a text. In JSON it still fits into a line.
pub const MAX_CLIP: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Say {
    /// First from both sides.
    Hello {
        version: u32,
        name: String,
        /// From the PC: the number of the last line of the phone's record that it has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<u64>,
        /// From the phone: where else it can be found. Only a hint; who it is shows by its certificate.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        addresses: Vec<String>,
        /// From the phone: whether it may see notifications.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<bool>,
        /// From the phone: whether Android lets it work while the phone is idle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unrestricted: Option<bool>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        can: Vec<String>,
        /// From the phone: another one each time the app starts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        life: Option<String>,
    },
    /// The phone does not want this conversation: `version`, `unknown` or `closed`.
    Refused {
        why: String,
    },

    /// All that the phone shows now.
    All {
        notices: Vec<Notice>,
    },
    /// One that is new or different.
    Posted {
        n: u64,
        notice: Notice,
    },
    Removed {
        n: u64,
        id: String,
    },
    /// The PC has dealt with a `posted` or a `removed`.
    Got {
        n: u64,
    },
    /// The phone may see notifications now, or not any more.
    Access {
        on: bool,
    },

    /// The PC wants this one gone, if it still is the one with this stamp.
    Dismiss {
        n: u64,
        id: String,
        stamp: u64,
    },
    Dismissed {
        n: u64,
        how: How,
        state: State,
    },

    /// Presses a button of a notification, with the text it asks for. A reply only needs the same conversation, anything else
    /// also the same stamp. `once` is random, and the phone does the same one only once.
    Answer {
        n: u64,
        id: String,
        stamp: u64,
        act: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        once: String,
    },
    /// What became of an `answer`, after the line broke? `life`: of the app when it was said.
    Asked {
        n: u64,
        once: String,
        life: String,
    },
    /// To both of them.
    Answered {
        n: u64,
        how: Went,
    },

    /// Ring, or stop it.
    Ring {
        n: u64,
        on: bool,
    },
    /// After every `ring`, and when it has stopped. `may`: false if the phone is not allowed to.
    Ringing {
        on: bool,
        #[serde(default = "yes", skip_serializing_if = "is_yes")]
        may: bool,
    },

    /// Text for the clipboard of the other side. Somebody has pressed for each one.
    Clip {
        n: u64,
        text: String,
        /// It should not be seen.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        secret: bool,
    },
    Taken {
        n: u64,
        ok: bool,
    },

    Ping {
        n: u64,
    },
    Pong {
        n: u64,
        state: State,
    },

    /// Asks the phone for two test notifications: the PC dismisses one, then the phone the other.
    Try {
        n: u64,
    },
    /// False: the phone may not post any.
    Tried {
        n: u64,
        ok: bool,
    },

    /// From the PC with `seen`: send what came later. From the phone with `lines`.
    Record {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<Vec<Line>>,
    },
    /// The person has ended the pairing on this side.
    Forget,

    /// Pairing. See [`crate::pair`].
    Pair {
        version: u32,
        name: String,
    },
    Commit {
        name: String,
        hash: String,
    },
    Nonce {
        value: String,
    },
    Same,
    Different,

    /// From a newer version.
    #[serde(other)]
    Unknown,
}

fn yes() -> bool {
    true
}
fn is_yes(b: &bool) -> bool {
    *b
}

/// A notification of the phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    /// Says nothing about its content: the phone makes it from its own key with SHA-256.
    pub id: String,
    /// The name of the app, for people.
    pub app: String,
    pub package: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// When it last wanted to be noticed, in milliseconds since 1970.
    pub time: u64,
    /// When it was last posted. Another one is another version of it.
    pub stamp: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub dismissable: bool,
    /// The phone made no sound for it, or would not have.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// One for a test, not to be shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trial: Option<Trial>,
    /// Its buttons that can be pressed from here, the most useful first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<Act>,
    /// The last lines of a conversation, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The website that it is from, if a browser of the phone shows it for one. Since 0.3.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// A tap on the phone would leave it there. Since 0.3.0; before, nobody said so, and it goes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stays: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Act {
    /// Another conversation has another one, also in the same notification.
    pub id: String,
    pub label: String,
    /// It asks for text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text: bool,
}

/// How an `answer` went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Went {
    /// The app on the phone has it. What it does with it nobody says.
    Done,
    /// The notification has gone.
    Missing,
    /// It is about something else now.
    Newer,
    /// The app does not take it any more.
    Refused,
    /// It never got here.
    Never,
    /// Nobody knows.
    #[serde(other)]
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    /// The PC dismisses it.
    Here,
    /// The phone takes it away itself.
    #[serde(other)]
    There,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Done,
    /// It was gone already.
    Missing,
    /// It has changed since. The new version stays.
    Newer,
    /// Android did not take it away.
    #[serde(other)]
    Kept,
}

/// How deep the phone slept when it heard something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Awake,
    ScreenOff,
    LightIdle,
    DeepIdle,
    #[serde(other)]
    Unknown,
}

/// One line of the record of either side. No contents, no names, no addresses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Counted by the phone. Lines of the PC have 0.
    #[serde(default, skip_serializing_if = "none")]
    pub n: u64,
    /// By the clock of the side that wrote it.
    pub at: u64,
    pub what: What,
    /// How long it took until the other side had confirmed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    /// It was about a test notification.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trial: bool,
}
fn none(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The program has started.
    Start,
    /// The link.
    Up,
    Down,
    /// Dismissed on the PC, and gone on the phone. Without `ms` nobody confirmed it.
    Dismissed,
    /// Removed on the phone, and gone on the PC.
    Removed,
    /// New on the phone, and there on the PC.
    Posted,
    /// The phone went into `state`.
    Idle,
    /// A test was begun.
    Test,
    /// A test notification could not be asked for, because the link was down.
    Missed,
    #[serde(other)]
    Unknown,
}
