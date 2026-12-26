//! What Core does with a module on an ordinary day, and what it expects.

use crate::session::{Go, Over, Session};
use crate::{Module, Report};
use mantel_protocol::item::{self, Results};
use mantel_protocol::message::*;
use mantel_protocol::names;
use mantel_protocol::schema::{Schema, Type};
use mantel_protocol::*;
use std::time::{Duration, Instant};

/// Long enough to see somebody who measures every second.
const LOOK: Duration = Duration::from_millis(2500);
/// What takes longer should let others in between, and stop when asked.
const SLOW: Duration = Duration::from_millis(250);
/// Nobody has it, and Core would never let it through.
const NOBODYS: &str = "mantel.check";

pub fn check(module: &Module, report: &mut Report) {
    // Why it is over is in the report.
    let _ = run(module, report);
}

fn run(module: &Module, report: &mut Report) -> Go<()> {
    let mut s = Session::start(module, report)?;
    s.say(&Message::Hello(Hello::new("Core", "0.1.0", Role::Core)));
    topics(&mut s)?;
    ping(&mut s, "hangs", "it does not answer a call")?;
    looking(&mut s)?;
    settings(&mut s)?;
    for (command, input) in &module.options.calls {
        call(&mut s, command, input)?;
    }
    search(&mut s)?;
    if !s.errors.is_empty() {
        let codes = s.errors.iter().map(|e| e.code.as_str()).collect::<Vec<_>>().join(", ");
        s.report.error("complains", format!("it cannot use lines that are right: {codes}"));
    }
    let limit = Duration::from_secs(5);
    s.say(&Message::Stop(Stop { reason: StopReason::Off, within_ms: limit.as_millis() as u64 }));
    s.ends_within(limit, "stop")
}

/// Core has died: the pipe is gone without a word.
pub fn check_alone(module: &Module, report: &mut Report) {
    let mut run = || -> Go<()> {
        let mut s = Session::start(module, report)?;
        s.say(&Message::Hello(Hello::new("Core", "0.1.0", Role::Core)));
        ping(&mut s, "hangs", "it does not answer a call")?;
        s.hang_up();
        s.ends_within(Duration::from_secs(3), "the end of the connection")
    };
    let _ = run();
}

/// A call that every module can answer at once.
fn ping(s: &mut Session, fault: &'static str, text: &str) -> Go<()> {
    let id = s.call(NOBODYS, json!({}));
    if !s.until(s.module.options.limit, |s| s.answer(id).is_some())? {
        s.report.error(fault, format!("{text} within {:.1} seconds", s.module.options.limit.as_secs_f32()));
        return Err(Over);
    }
    if !matches!(s.answer(id), Some(Outcome::Failed { code, .. }) if code == code::UNKNOWN_COMMAND) {
        s.report.error("unknown_command", "a command that it does not have has to fail with the code unknown_command");
    }
    Ok(())
}

fn topics(s: &mut Session) -> Go<()> {
    let limit = s.module.options.limit;
    let topics: Vec<String> = s.module.manifest.events.iter().map(|e| names::topic(&s.module.manifest.id, &e.name)).collect();
    // Asked twice, it answers twice.
    for round in 1..=2 {
        for t in &topics {
            s.say(&Message::Subscribe { topic: t.clone() });
        }
        for t in &topics {
            if !s.until(limit, |s| s.snapshots(t) >= round)? {
                s.report.error("silent", format!("{t}: no snapshot after a subscribe within {:.1} seconds", limit.as_secs_f32()));
            }
        }
    }
    let nothing = names::topic(&s.module.manifest.id, NOBODYS);
    s.say(&Message::Subscribe { topic: nothing.clone() });
    if !s.until(limit, |s| s.closed.contains(&nothing))? {
        s.report.error("silent", "a topic that it does not have has to be closed");
    }
    Ok(())
}

/// Shows everything, then nothing. After that it should be still.
fn looking(s: &mut Session) -> Go<()> {
    let module = s.module.manifest.id.clone();
    let items = s.items().unwrap_or_default().into_keys().map(|item| ItemRef { module: module.clone(), item }).collect();
    s.say(&Message::Visible { items });
    s.listen_for(LOOK)?;
    s.say(&Message::Visible { items: Vec::new() });
    s.listen_for(Duration::from_millis(300))?;
    let (changes, busy) = (s.changes(), s.busy());
    s.listen_for(LOOK)?;
    let (changes, busy) = (s.changes() - changes, s.busy() - busy);
    if changes > 1 {
        s.report.warning("measures", format!("nothing of it is visible, and it still changed {changes} times in {:.1} seconds", LOOK.as_secs_f32()));
    }
    if busy > LOOK / 20 {
        s.report.warning("busy", format!("nothing of it is visible, and it used the processor for {} ms in {:.1} seconds", busy.as_millis(), LOOK.as_secs_f32()));
    }
    Ok(())
}

/// Another value that fits, if one can be made up.
fn another(schema: &Schema, now: &Value) -> Option<Value> {
    let tries = match (&schema.options, schema.kind) {
        (Some(options), _) => options.clone(),
        (None, Some(Type::Boolean)) => vec![json!(true), json!(false)],
        (None, Some(Type::Integer | Type::Number)) => {
            let n = now.as_i64().unwrap_or(0);
            let ends = [schema.minimum, schema.maximum].into_iter().flatten().map(|m| m.round() as i64);
            [n + 1, n - 1].into_iter().chain(ends).map(|n| json!(n)).collect()
        }
        (None, Some(Type::String)) => vec![json!("other"), json!("a")],
        (None, Some(Type::Array)) => vec![json!([])],
        _ => Vec::new(),
    };
    tries.into_iter().find(|v| v != now && schema.check(v).is_ok())
}

fn settings(s: &mut Session) -> Go<()> {
    for setting in &s.module.manifest.settings {
        let Some(value) = another(&setting.value, &setting.default) else { continue };
        if !s.change_setting(&setting.key, value) {
            s.report.warning("settings", "it has settings and does not listen to their topic");
            return Ok(());
        }
        ping(s, "hangs", &format!("after a change of the setting {} it does not answer", setting.key))?;
    }
    Ok(())
}

/// Waits for the answer as long as something moves.
fn answered(s: &mut Session, id: u64) -> Go<bool> {
    loop {
        let before = s.progress.get(&id).copied().unwrap_or(0);
        let moved = |s: &Session| s.answer(id).is_some() || s.progress.get(&id).copied().unwrap_or(0) > before;
        if !s.until(s.module.options.limit, moved)? {
            return Ok(false);
        }
        if s.answer(id).is_some() {
            return Ok(true);
        }
    }
}

fn call(s: &mut Session, command: &str, input: &Value) -> Go<()> {
    let start = Instant::now();
    let id = s.call(command, input.clone());
    let blocks = format!("while it does {command} it answers nothing else");
    ping(s, "blocks", &blocks)?;
    if s.answer(id).is_some() && start.elapsed() > SLOW {
        s.report.error("blocks", blocks);
        return Ok(());
    }
    if !answered(s, id)? {
        // Late is another mistake than never.
        let came = s.until(s.module.options.limit * 3, |s| s.answer(id).is_some())?;
        if came {
            s.report.error("late_reply", format!("{command}: the answer took {:.1} seconds, and there was no progress meanwhile", start.elapsed().as_secs_f32()));
        } else {
            s.report.error("no_reply", format!("{command}: no answer after {:.1} seconds", start.elapsed().as_secs_f32()));
        }
        return Ok(());
    }
    let took = start.elapsed();
    match s.answer(id) {
        Some(Outcome::Failed { code, .. }) => {
            let text = format!("{command} failed with the code {code}");
            s.report.warning("call", text);
        }
        Some(Outcome::Uncertain { .. }) => s.report.error("no_reply", format!("{command} ended without an answer")),
        _ => {}
    }
    // Time for a second answer.
    s.listen_for(Duration::from_millis(200))?;
    if took < SLOW {
        return Ok(());
    }

    let start = Instant::now();
    let id = s.call(command, input.clone());
    s.listen_for(took / 5)?;
    s.say(&Message::Cancel { id });
    if !answered(s, id)? {
        s.report.error("no_reply", format!("{command}: no answer after it was cancelled"));
    } else if matches!(s.answer(id), Some(Outcome::Ok { .. })) && start.elapsed() > took * 4 / 5 {
        s.report.error("ignores_cancel", format!("{command} goes on to its end although it was cancelled"));
    }
    Ok(())
}

fn search(s: &mut Session) -> Go<()> {
    for command in s.module.manifest.commands.iter().filter(|c| c.search) {
        let id = s.call(&command.name, json!({ "query": "a" }));
        if !answered(s, id)? {
            s.report.error("no_reply", format!("{}: no answer to a search", command.name));
            continue;
        }
        let Some(Outcome::Ok { value }) = s.answer(id) else { continue };
        match serde_json::from_value::<Results>(value.clone()) {
            Ok(r) => {
                for f in item::check_results(&r, &s.module.manifest) {
                    s.report.add(crate::Fault { name: "items", error: f.error, text: format!("{}: {}: {}", command.name, f.at, f.text) });
                }
            }
            Err(e) => s.report.error("items", format!("{}: these are no results: {e}", command.name)),
        }
    }
    Ok(())
}
