//! The checker lets a good module pass and names the mistake of a bad one.

mod common;

use common::Scratch;
use mantel_check::{check, Options, Report};
use mantel_protocol::json;
use std::time::Duration;

fn stumble(fault: &str) -> Report {
    let s = Scratch::new("stumbler");
    let options = Options { calls: vec![("work".into(), json!({ "ms": 400 }))], limit: Duration::from_millis(1500), ..Options::default() };
    check(&s.stumbler(fault), &options)
}

#[test]
fn checker_passes_the_counter() {
    let s = Scratch::new("counter");
    let calls = vec![("add".into(), json!(null)), ("count".into(), json!({ "times": 10, "pause_ms": 60 }))];
    let r = check(&s.install("counter"), &Options { calls, ..Options::default() });
    assert!(r.passed() && r.faults.is_empty() && r.skipped.is_empty(), "{r:#?}");
}

/// So that what the others are found for is their fault and nothing else.
#[test]
fn checker_passes_the_stumbler_that_does_not_stumble() {
    let r = stumble("none");
    assert!(r.faults.is_empty() && r.skipped.is_empty(), "{r:#?}");
}

macro_rules! faults {
    ($($test:ident $fault:literal finds $name:literal;)*) => {
        $(#[test] fn $test() {
            let r = stumble($fault);
            // The first is what a person reads first, so it has to be the right one.
            assert_eq!(r.faults.first().map(|f| f.name), Some($name), "{r:#?}");
        })*
    };
}

faults! {
    checker_names_a_flood "flood" finds "flood";
    checker_names_a_hang "hang" finds "hangs";
    checker_names_a_crash "crash" finds "crash";
    checker_names_bad_lines "bad_lines" finds "bad_lines";
    checker_names_a_late_reply "late_reply 2500" finds "late_reply";
    checker_names_a_lost_reply "late_reply 60000" finds "no_reply";
    checker_names_a_second_reply "two_replies" finds "two_replies";
    checker_names_a_blocked_reader "blocks" finds "blocks";
    checker_names_a_cancel_that_is_ignored "ignores_cancel" finds "ignores_cancel";
    checker_names_bad_items "bad_items" finds "items";
    checker_names_who_measures_unseen "measures" finds "measures";
    checker_names_a_missing_hello "no_hello" finds "no_hello";
    checker_names_a_wrong_token "wrong_hello" finds "wrong_hello";
    checker_names_who_does_not_end "stays" finds "stays";
}

#[test]
fn checker_reads_the_manifest_first() {
    let s = Scratch::new("manifest");
    let folder = s.install("counter");
    let text = std::fs::read_to_string(folder.join("module.json")).unwrap();
    std::fs::write(folder.join("module.json"), text.replace("\"destructive\"", "\"destuctive\"").replace("\"default\": 1 ", "\"default\": 0 ")).unwrap();
    let r = check(&folder, &Options::default());
    let said: Vec<String> = r.faults.iter().map(|f| f.to_string()).collect();
    assert!(said.iter().any(|s| s.starts_with("error: manifest: settings[0].default")), "{said:?}");
    assert!(said.iter().any(|s| s.starts_with("warning: manifest: commands[1]: \"destuctive\"")), "{said:?}");
    // Another folder than the id is one that Core would not take.
    let other = s.0.join("modules").join("count");
    std::fs::rename(s.install("counter"), &other).unwrap();
    assert!(!check(&other, &Options::default()).passed());
}
