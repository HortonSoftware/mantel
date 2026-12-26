//! Plays recorded conversations of the protocol to the module. They were recorded between other programs, so
//! names are put right, and of an answer only what every module has in common is compared.

use crate::session::{Go, Over, Session};
use crate::{Module, Report};
use mantel_protocol::*;
use std::time::Duration;

const AFTER: Duration = Duration::from_secs(3);

/// The others need a certain command or something that we make happen; the scripted Core has the like of them.
const PLAYED: [(&str, &str); 5] = [
    ("newer-minor", include_str!("../../protocol/samples/newer-minor.jsonl")),
    ("wrong-major", include_str!("../../protocol/samples/wrong-major.jsonl")),
    ("refused", include_str!("../../protocol/samples/refused.jsonl")),
    ("broken-json", include_str!("../../protocol/samples/broken-json.jsonl")),
    ("too-long-line", include_str!("../../protocol/samples/too-long-line.jsonl")),
];

pub fn check(module: &Module, report: &mut Report) {
    for (name, text) in PLAYED {
        let _ = play(module, report, name, text);
    }
}

fn play(module: &Module, report: &mut Report, name: &str, text: &str) -> Go<()> {
    let mut s = Session::start(module, report)?;
    let mut errors = 0;
    let mut waiting: Vec<u64> = Vec::new();
    for line in text.lines().skip(1) {
        let step: Value = serde_json::from_str(line).unwrap_or_default();
        let Some((what, v)) = step.as_object().and_then(|o| o.iter().next()) else { continue };
        let kind = v["kind"].as_str().unwrap_or_default();
        match (what.as_str(), kind) {
            ("they", "hello") => {
                let mut hello = v.clone();
                (hello["name"], hello["role"]) = (json!("Core"), json!("core"));
                s.say_raw(hello.to_string());
                if hello["protocol"]["major"] != PROTOCOL.major {
                    return s.ends_within(AFTER, &format!("the conversation {name}"));
                }
            }
            ("they", "refused") => {
                s.say_raw(v.to_string());
                return s.ends_within(AFTER, &format!("the conversation {name}"));
            }
            ("they", _) => {
                let mut said = v.clone();
                if kind == "call" {
                    said["to"] = json!(module.manifest.id);
                    // One without a command is answered with an error.
                    if let (Some(id), true) = (v["id"].as_u64(), v["command"].is_string()) {
                        s.answers.insert(id, None);
                        waiting.push(id);
                    }
                }
                s.say_raw(said.to_string());
            }
            ("they_raw", _) => s.say_raw(v.as_str().unwrap_or_default().into()),
            ("they_long", _) => s.say_raw("x".repeat(v.as_u64().unwrap_or(0) as usize)),
            ("they_leave", _) => {
                s.hang_up();
                return s.ends_within(AFTER, &format!("the conversation {name}"));
            }
            ("we", "error") => {
                errors += 1;
                let came = s.until(module.options.limit, |s| s.errors.len() >= errors)?;
                let got = s.errors.get(errors - 1);
                if !came || got.is_none_or(|e| json!(e.code) != v["code"] || json!(e.id) != v["id"]) {
                    let got = got.map_or("nothing".into(), |e| e.code.clone());
                    s.report.error("conversation", format!("{name}: the answer to a bad line should be an error with the code {} and its id, and was {got}", v["code"]));
                    return Err(Over);
                }
            }
            ("we", "result") => {
                let Some(id) = v["id"].as_u64().filter(|id| waiting.contains(id)) else { continue };
                if !s.until(module.options.limit, |s| s.answer(id).is_some())? {
                    s.report.error("conversation", format!("{name}: a call with a field that it does not know is not answered"));
                    return Err(Over);
                }
            }
            ("we_leave", _) => return s.ends_within(AFTER, &format!("the conversation {name}")),
            _ => {}
        }
    }
    Ok(())
}
