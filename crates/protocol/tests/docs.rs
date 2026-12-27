//! The examples in docs/PROTOCOL.md are what the code reads and writes.

use mantel_protocol::item::{self, Items};
use mantel_protocol::message::KINDS;
use mantel_protocol::{Launch, Look, Manifest, Message, Value};

fn blocks(kind: &str) -> Vec<String> {
    let doc = include_str!("../../../docs/PROTOCOL.md").replace("\r\n", "\n");
    let fence = format!("```json{kind}\n");
    doc.split(&fence).skip(1).map(|b| b.split("```").next().unwrap().to_owned()).collect()
}

#[test]
fn docs_have_an_example_of_every_message() {
    let mut seen = Vec::new();
    for line in blocks("").iter().flat_map(|b| b.lines()) {
        let message = Message::decode(line.as_bytes()).unwrap_or_else(|e| panic!("{e:?}: {line}"));
        let (there, back): (Value, Value) = (serde_json::from_str(line).unwrap(), serde_json::to_value(&message).unwrap());
        assert_eq!(there, back);
        seen.push(there["kind"].as_str().unwrap().to_owned());
    }
    for kind in KINDS {
        assert!(seen.iter().any(|s| s == kind), "no example of {kind}");
    }
}

#[test]
fn docs_show_a_manifest_and_items_that_pass_the_checks() {
    let (manifest, found) = Manifest::read(&blocks(" manifest")[0]).unwrap();
    assert_eq!(found, []);
    let text = &blocks(" items")[0];
    let items: Items = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_value(&items).unwrap(), serde_json::from_str::<Value>(text).unwrap());
    assert_eq!(item::check(&items, &manifest), []);
    assert!(Look::read(&serde_json::from_str(&blocks(" look")[0]).unwrap()).is_some());
    Launch::read(blocks(" launch")[0].as_bytes()).unwrap();
}
