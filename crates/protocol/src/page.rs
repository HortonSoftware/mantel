//! A text as a page of HTML, such as a mail as its sender made it. The `page` of a [`crate::item::Part::Prose`] is the command that hands it
//! out: called with a [`PageAsk`] added to its input, it answers with a [`PageText`], or with a [`PagePicture`] for a picture in the page.
//!
//! Both come in pieces, as neither has to fit on a line. The page goes over the pipe only, never as a file. Whoever shows it trusts
//! nothing in it.

use crate::item::Action;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The HTML, in bytes of UTF-8. A page with more fails as a whole, and the text is shown. A browser takes 150 to 300 times that much memory.
pub const MAX_PAGE: usize = 2 << 20;
/// The `<` in it. 2 MB of nothing but tags took 3 GB in the browser. The largest newsletters have some thousands.
pub const MAX_PAGE_TAGS: usize = 60_000;
/// All pictures of a page, decoded. One that goes over it is left out.
pub const MAX_PAGE_PICTURES: usize = 25 << 20;
/// One picture, decoded.
pub const MAX_PAGE_PICTURE: usize = 8 << 20;
/// One answer, in bytes of JSON: letters that need a `\` there are longer than in the text.
pub const MAX_PAGE_PIECE: usize = 900 << 10;

/// What is added to the input of the action.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct PageAsk {
    /// A picture of the page, as the page names it. None: the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Where to go on, as the last answer said.
    #[serde(default)]
    pub from: u64,
}

impl PageAsk {
    /// The input of the call. None if that of the action is no object, or has one of these fields already.
    pub fn input(&self, action: &Action) -> Option<Value> {
        let mut input = action.input.as_object().filter(|i| !i.contains_key("part") && !i.contains_key("from"))?.clone();
        if let Some(part) = &self.part {
            input.insert("part".into(), part.as_str().into());
        }
        input.insert("from".into(), self.from.into());
        Some(Value::Object(input))
    }
}

/// A piece of the page. It ends between two characters.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PageText {
    pub html: String,
    /// The `from` of the next piece, larger than the last one. None: this was the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

/// A piece of a picture.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct PagePicture {
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`. Both sides look at the first bytes as well.
    #[serde(rename = "type")]
    pub kind: String,
    /// Base64.
    pub data: String,
    /// As in [`PageText`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{check, Items, Part};
    use crate::line::MAX_LINE;
    use crate::message::{Answer, Message, Outcome};
    use crate::Manifest;
    use serde_json::json;

    #[test]
    fn pages_keep_their_shape_on_the_line() {
        let docs = include_str!("../../../docs/PROTOCOL.md").replace("\r\n", "\n");
        let sample = docs.split("```json page\n").nth(1).and_then(|s| s.split("```").next()).expect("the document has an example");
        let lines: Vec<Value> = sample.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        let [prose, first, piece, second, end, logo, picture] = &lines[..] else { panic!("{sample}") };

        let part: Part = serde_json::from_value(prose.clone()).unwrap();
        assert_eq!(serde_json::to_value(&part).unwrap(), *prose);
        let Part::Prose { page: Some(page), .. } = &part else { panic!("{part:?}") };
        let text = |v: &Value| serde_json::from_value::<PageText>(v.clone()).unwrap();
        assert_eq!(PageAsk::default().input(page).as_ref(), Some(first));
        let go_on = PageAsk { part: None, from: text(piece).next.unwrap() };
        assert_eq!(go_on.input(page).as_ref(), Some(second));
        assert_eq!(text(end).next, None);
        let of_logo = PageAsk { part: Some("cid:logo".into()), from: 0 };
        assert_eq!(of_logo.input(page).as_ref(), Some(logo));
        let read: PagePicture = serde_json::from_value(picture.clone()).unwrap();
        assert_eq!(read.kind, "image/png");
        assert_eq!([json!(text(piece)), json!(text(end)), json!(read)], [piece.clone(), end.clone(), picture.clone()]);
        // The module reads its own fields and these from the same input.
        assert_eq!(serde_json::from_value::<PageAsk>(logo.clone()).unwrap(), of_logo);
        assert_eq!(serde_json::from_value::<PageAsk>(json!({ "id": "m1" })).unwrap(), PageAsk::default());

        // The largest piece still fits on a line with what stands around it. Each of these letters is two in JSON.
        let mut most = PageText { html: String::new(), next: Some(u64::MAX) };
        most.html = "\"".repeat((MAX_PAGE_PIECE - serde_json::to_vec(&most).unwrap().len()) / 2);
        assert!(serde_json::to_vec(&most).unwrap().len() <= MAX_PAGE_PIECE);
        let answer = Message::Result(Answer { id: u64::MAX, outcome: Outcome::ok(json!(most)) });
        assert!(serde_json::to_vec(&answer).unwrap().len() < MAX_LINE);
    }

    #[test]
    fn a_page_is_checked_like_every_other_action() {
        let manifest: Manifest = serde_json::from_value(json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "protocol": { "major": 1, "minor": 3 }, "program": "demo.exe", "data_version": 1,
            "commands": [
                { "name": "read_page", "about": "Reads.", "input": { "type": "object", "required": ["id"], "additionalProperties": false,
                    "properties": { "id": { "type": "string" }, "part": { "type": "string" }, "from": { "type": "integer", "minimum": 0 } } } },
                { "name": "read_text", "about": "Reads.", "input": { "type": "object", "additionalProperties": false, "properties": { "id": { "type": "string" }, "from": { "type": "integer" } } } }
            ],
            "events": [{ "name": "items", "about": "What it shows." }]
        }))
        .unwrap();
        let found = |page: Value| {
            let items: Items = serde_json::from_value(json!({ "p": { "item": "panel", "title": "P", "parts": [{ "part": "prose", "text": "Harbour plan", "page": page }] } })).unwrap();
            check(&items, &manifest).into_iter().map(|f| f.text).collect::<Vec<_>>()
        };
        assert!(found(json!({ "command": "read_page", "input": { "id": "m1" } })).is_empty());
        for (page, why) in [
            (json!({ "command": "fly", "input": {} }), "\"fly\""),
            (json!({ "command": "read_page", "input": {} }), "does not fit"),
            // It takes no `part`, so no picture could be asked for.
            (json!({ "command": "read_text", "input": { "id": "m1" } }), "does not fit"),
            (json!({ "command": "read_page" }), "an object without"),
            (json!({ "command": "read_page", "input": "m1" }), "an object without"),
            (json!({ "command": "read_page", "input": { "id": "m1", "from": 0 } }), "an object without"),
            (json!({ "command": "read_page", "input": { "id": "m1", "part": "cid:logo" } }), "an object without"),
        ] {
            let f = found(page.clone());
            assert!(f.len() == 1 && f[0].contains(why), "{page}: {f:?}");
        }
    }
}
