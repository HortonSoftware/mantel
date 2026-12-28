//! A mail as text to read. This is only a stand-in until the real one is joined: it knows no links, and of a web page it
//! takes out nothing but the tags.

use mantel_protocol::item::ProseLink;

pub struct Text {
    pub text: String,
    /// In characters of the text, in their order.
    pub links: Vec<ProseLink>,
}

pub fn from_html(html: &str) -> Text {
    let (mut out, mut tag) = (String::new(), false);
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    from_plain(&out)
}

pub fn from_plain(text: &str) -> Text {
    Text { text: text.replace("\r\n", "\n").trim().into(), links: Vec::new() }
}
