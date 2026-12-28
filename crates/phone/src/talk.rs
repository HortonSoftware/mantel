//! What the PC and the phone say to each other: one JSON object per line, UTF-8, over TLS 1.3 with a certificate on both sides.
//! `samples/*.jsonl` are conversations that both languages play.
//!
//! The PC connects and speaks first: `hello`, or `pair` with a phone that does not know it. The phone answers with its own
//! `hello`, then `record` with what it noted since the PC last heard it, then `all`. After that both speak when they have
//! something to say. A number `n` is given by the side that starts and comes back in the answer; each side counts its own.
//! What came with 0.4.0, and the lanes, are in `docs/PHONE-LINK.md`. What a side does not know it passes over. What came later is only said to a side whose `hello` names it in `can`; the first app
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
/// What plays on the PC, and its volume.
pub const MEDIA: &str = "media";
/// Pressing something on the PC.
pub const DO: &str = "do";
/// The saved pictures and recordings of the PC.
pub const SHOTS: &str = "shots";
/// Files, both ways, over lanes.
pub const FILES: &str = "files";
/// Pictures and recordings in one answer.
pub const PAGE: usize = 100;
/// A cover in bytes, before Base64, and how wide or high any small picture is.
pub const MAX_COVER: usize = 60_000;
pub const MAX_THUMB: usize = 200_000;
pub const SMALL: u32 = 512;
/// The bytes of one piece of a file, and of all of it if nobody has said how many.
pub const PIECE: usize = 262_144;
pub const MAX_FILE: u64 = 20_000_000_000;
/// So many files wait at most, in each direction.
pub const LINE_UP: usize = 200;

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

    /// From the phone: what it wants to be told, from now on.
    Watch {
        #[serde(default)]
        media: bool,
        #[serde(default)]
        pc: bool,
    },
    Press {
        #[serde(default)]
        n: u64,
        what: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<f64>,
    },
    /// The phone asks for the cover of a song, and the PC sends it.
    Cover {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        jpeg: Option<String>,
    },
    Do {
        n: u64,
        what: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Asks with `before` and `limit`, and is answered with `files` and `more`.
    Shots {
        n: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        files: Option<Vec<Shot>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more: Option<bool>,
    },
    Remove {
        n: u64,
        key: String,
    },
    /// Opens or closes the lane for small pictures.
    Browse {
        on: bool,
    },
    /// A file for the PC, which calls for it with a lane or says `no`.
    Offer {
        id: String,
        name: String,
        #[serde(default, rename = "type")]
        mime: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u64>,
    },
    /// The phone wants this one.
    Fetch {
        n: u64,
        key: String,
    },
    /// Stops a file, whoever sends it.
    Withdraw {
        id: String,
    },

    /// From the PC. Without a song nothing is there to play.
    Playing(Playing),
    Volume {
        level: f64,
        muted: bool,
    },
    Pc(Pc),
    /// To `do`, `remove`, and a `fetch` that fails.
    Did {
        n: u64,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<Why>,
    },
    /// There is another picture or recording, or one less.
    Fresh,
    /// To an `offer` with its id, and in a lane without one.
    No {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        why: Why,
    },

    /// The first word in a lane.
    Lane(Lane),
    Go,
    /// The file is in its place.
    Done,
    /// The phone asks for a small picture. The answer has `bytes`, and so many bytes of JPEG follow it.
    Thumb {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<usize>,
    },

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

/// Why something was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Away,
    Busy,
    /// No room.
    Full,
    Gone,
    Large,
    /// That module is switched off.
    Off,
    Stopped,
    #[serde(other)]
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Playing {
    #[serde(flatten)]
    pub song: Option<Song>,
}
/// Times in milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    /// Another one for another song.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    pub position: u64,
    pub length: u64,
    pub next: bool,
    pub prev: bool,
    pub seek: bool,
    pub cover: bool,
}

/// What can be pressed on the PC.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pc {
    /// There are last seconds to save.
    pub clip: bool,
    pub recording: bool,
    pub since: u64,
    pub workspaces: Vec<Workspace>,
    /// The buttons that make sense now.
    pub can: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
}

/// A saved picture or recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// The module and its number for it, "capture/41".
    pub key: String,
    pub kind: String,
    pub name: String,
    pub time: u64,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub version: u32,
    /// Of the app, from its hello.
    pub life: String,
    #[serde(rename = "for")]
    pub what: For,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Of the `fetch` that has asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum For {
    /// A file for the phone.
    Give,
    /// One from the phone.
    Take,
    Pictures,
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
