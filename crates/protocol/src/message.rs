//! Everything that can stand on a line.

use crate::launch::Token;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The kinds this version knows. Anything else is answered with [`code::UNKNOWN_KIND`].
pub const KINDS: [&str; 14] = ["hello", "refused", "error", "call", "progress", "result", "cancel", "subscribe", "unsubscribe", "snapshot", "change", "closed", "visible", "stop"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    /// The first line of each side.
    Hello(Hello),
    /// Instead of a hello: no conversation, and why. The connection ends after it.
    Refused(Refused),
    /// A line could not be used. Never answered itself, or two programs could go on forever.
    Error(ErrorReport),
    Call(Call),
    Progress(Progress),
    Result(Answer),
    /// Please stop the call with this id. The result still comes.
    Cancel {
        id: u64,
    },
    /// Also sent again after a gap: the answer is always a snapshot.
    Subscribe {
        topic: String,
    },
    Unsubscribe {
        topic: String,
    },
    /// All of a topic. Counts even if its revision is lower than the last one: the sender may have started anew.
    Snapshot {
        topic: String,
        revision: u64,
        data: Value,
    },
    /// What is different since the revision before, as a merge patch (RFC 7396).
    Change {
        topic: String,
        revision: u64,
        data: Value,
    },
    /// No more of this topic, or none at all.
    Closed {
        topic: String,
        code: String,
        message: String,
    },
    /// All items that can be seen now, not only the new ones.
    Visible {
        items: Vec<ItemRef>,
    },
    /// Core to a module: tidy up and end.
    Stop(Stop),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protocol {
    pub major: u32,
    pub minor: u32,
}

impl std::fmt::Display for Protocol {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: Protocol,
    /// The program, for people: "Core", "Capture".
    pub name: String,
    /// The version of the program, not of the protocol.
    pub version: String,
    #[serde(flatten)]
    pub role: Role,
}

impl Hello {
    /// A hello in the version spoken here.
    pub fn new(name: &str, version: &str, role: Role) -> Self {
        Self { protocol: crate::PROTOCOL, name: name.into(), version: version.into(), role }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Role {
    Core,
    Bar,
    /// Anything else that asks Core for something: a command line, an assistant.
    Tool,
    /// Only with the token Core gave this very process.
    Module {
        module: String,
        token: Token,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refused {
    pub code: String,
    /// For people.
    pub message: String,
}

impl Refused {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorReport {
    /// The id of the line that could not be used, if it had one and it was given by its sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub code: String,
    /// Says what was wrong, never what was in it.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// Chosen by the caller, once per connection. Each side counts its own. [`crate::Connection::call`] fills it in.
    #[serde(default)]
    pub id: u64,
    /// A module, or "core".
    pub to: String,
    pub command: String,
    #[serde(default)]
    pub input: Value,
    /// The person has agreed to this very call. Core denies a destructive command without it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub confirmed: bool,
    /// Who asks: "bar", "tool" or a module. Core writes this when it hands the call on; what a caller writes is not believed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

impl Call {
    pub fn new(to: &str, command: &str, input: Value) -> Self {
        Self { id: 0, to: to.into(), command: command.into(), input, confirmed: false, from: String::new() }
    }
    pub fn confirmed(mut self) -> Self {
        self.confirmed = true;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub id: u64,
    /// From 0 to 1; missing if nobody knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Ok {
        #[serde(default)]
        value: Value,
    },
    /// Not allowed, and nothing was done.
    Denied { message: String },
    /// It was tried and did not work.
    Failed { code: String, message: String },
    /// Stopped because the caller asked for it.
    Cancelled,
    /// Whoever should do it is not there, and nothing was done.
    Unavailable { message: String },
    /// The reply was lost: it may or may not have been done. Look before asking again.
    Uncertain { message: String },
}

impl Outcome {
    pub fn ok(value: Value) -> Self {
        Self::Ok { value }
    }
    pub fn denied(message: impl Into<String>) -> Self {
        Self::Denied { message: message.into() }
    }
    pub fn failed(code: &str, message: impl Into<String>) -> Self {
        Self::Failed { code: code.into(), message: message.into() }
    }
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable { message: message.into() }
    }
    pub fn uncertain(message: impl Into<String>) -> Self {
        Self::Uncertain { message: message.into() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemRef {
    pub module: String,
    pub item: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub reason: StopReason,
    /// After this many milliseconds Core ends the process itself.
    pub within_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// Switched off.
    Off,
    Update,
    /// Core itself ends. Also what an unknown reason is taken for.
    #[serde(other)]
    Shutdown,
}

/// The codes of refusals, errors, closed topics and failed calls. A module may have codes of its own for calls that fail.
pub mod code {
    // Refused.
    pub const VERSION: &str = "version";
    pub const BAD_HELLO: &str = "bad_hello";
    /// No such token, used already, or for another module.
    pub const TOKEN: &str = "token";
    pub const NOT_WANTED: &str = "not_wanted";

    // Errors. After the first two the connection ends, because nobody can say which call was lost.
    pub const TOO_LONG: &str = "too_long";
    pub const BROKEN_JSON: &str = "broken_json";
    pub const UNKNOWN_KIND: &str = "unknown_kind";
    pub const BAD_MESSAGE: &str = "bad_message";

    // Closed topics.
    pub const UNKNOWN_TOPIC: &str = "unknown_topic";
    pub const GONE: &str = "gone";

    // Failed calls.
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const BAD_INPUT: &str = "bad_input";
    pub const INTERNAL: &str = "internal";
}

/// Why a line is no message.
#[derive(Clone, Debug, PartialEq)]
pub struct Bad {
    pub report: ErrorReport,
    /// The kind it claimed to be, if any.
    pub kind: Option<String>,
    /// The id it had, whoever gave it. `report.id` has it only where it is the sender's own.
    pub id: Option<u64>,
}

impl Message {
    /// Reads one line. What is said about a bad one never quotes it: it could hold something private.
    pub fn decode(line: &[u8]) -> Result<Message, Bad> {
        let bad = |code: &str, message: String| Bad { report: ErrorReport { id: None, code: code.into(), message }, kind: None, id: None };
        let value: Value = serde_json::from_slice(line).map_err(|e| bad(code::BROKEN_JSON, format!("The line is not JSON, from column {} on.", e.column())))?;
        if !value.is_object() {
            return Err(bad(code::BROKEN_JSON, "The line is JSON but not an object.".into()));
        }
        let id = value.get("id").and_then(Value::as_u64);
        let Some(kind) = value.get("kind").and_then(Value::as_str).map(str::to_owned) else {
            return Err(Bad { report: ErrorReport { id, ..bad(code::BAD_MESSAGE, "The line has no kind.".into()).report }, kind: None, id });
        };
        if !KINDS.contains(&kind.as_str()) {
            let report = ErrorReport { id, code: code::UNKNOWN_KIND.into(), message: format!("Protocol {} has no such kind of message.", crate::PROTOCOL) };
            return Err(Bad { report, kind: Some(kind), id });
        }
        serde_json::from_value(value).map_err(|e| {
            // Of all that serde says, only this is sure to quote nothing.
            let said = e.to_string();
            let why = if said.starts_with("missing field") { said } else { "a field has the wrong type or value".into() };
            // The id of a result or of progress was given by us, not by whoever sent the line.
            let own = if kind == "call" { id } else { None };
            Bad { report: ErrorReport { id: own, code: code::BAD_MESSAGE.into(), message: format!("Bad {kind}: {why}.") }, kind: Some(kind), id }
        })
    }

    /// The line without its end, or nothing if it is over the cap.
    pub fn encode(&self) -> Option<String> {
        let line = serde_json::to_string(self).ok()?;
        (line.len() <= crate::line::MAX_LINE).then_some(line)
    }
}

pub(crate) fn is_false(b: &bool) -> bool {
    !b
}
