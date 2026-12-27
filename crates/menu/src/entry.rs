//! What Windows and other programs put into a menu, as plain data, and what is said between us and the helper that asks them.
use crate::pidl::{from_hex, to_hex, Pidl, What};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Premultiplied BGRA.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    #[serde(serialize_with = "write", deserialize_with = "read")]
    pub bgra: Vec<u8>,
}
fn write<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&to_hex(b))
}
fn read<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    from_hex(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not pixels"))
}
impl Pixels {
    /// The helper runs code of others, so what it says is checked.
    pub fn fits(&self) -> bool {
        (1..=2048).contains(&self.w) && (1..=512).contains(&self.h) && self.bgra.len() == (self.w * self.h * 4) as usize
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// How the helper finds it again.
    pub node: u32,
    pub text: String,
    /// The one that is underlined in the menu of Windows.
    pub letter: Option<char>,
    pub keys: String,
    /// The name of what it does, the same in every language. Empty if it has none.
    pub verb: String,
    pub off: bool,
    pub chosen: bool,
    /// What a double click does.
    pub main: bool,
    /// It opens another menu.
    pub opens: bool,
    /// A line is drawn above it.
    pub apart: bool,
    pub picture: Option<Pixels>,
}
impl Entry {
    /// From the text of Windows: "Cu&t\tCtrl+X".
    pub fn titled(raw: &str) -> Entry {
        let (title, keys) = raw.split_once('\t').unwrap_or((raw, ""));
        let (mut text, mut letter) = (String::new(), None);
        let mut chars = title.chars();
        while let Some(c) = chars.next() {
            if c != '&' {
                text.push(c);
            } else if let Some(n) = chars.next() {
                if n != '&' {
                    letter = letter.or(n.to_lowercase().next());
                }
                text.push(n);
            }
        }
        Entry { text: text.trim().into(), letter, keys: keys.trim().into(), ..Entry::default() }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Ask everybody once, so that it goes faster the next time.
    Warm {
        things: Vec<What>,
    },
    /// `view` is the view of the folder as written by COM, for handlers that ask for it.
    Load {
        menu: u64,
        what: What,
        extended: bool,
        view: Option<String>,
    },
    /// What is in an entry that opens.
    Under {
        menu: u64,
        node: u32,
    },
    Do {
        menu: u64,
        node: u32,
        at: (i32, i32),
        shift: bool,
        ctrl: bool,
    },
    /// Make a new folder, which lies a menu deeper.
    NewFolder {
        menu: u64,
        at: (i32, i32),
    },
    /// The menu was closed.
    Drop {
        menu: u64,
    },
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Say {
    Warm,
    Menu {
        menu: u64,
        node: Option<u32>,
        entries: Vec<Entry>,
    },
    Failed {
        menu: u64,
        node: Option<u32>,
    },
    /// `made`: this is new in the folder, and its name wants to be written.
    Done {
        menu: u64,
        made: Option<Pidl>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_lose_their_marks() {
        let e = Entry::titled("Cu&t\tCtrl+X");
        assert_eq!((e.text.as_str(), e.letter, e.keys.as_str()), ("Cut", Some('t'), "Ctrl+X"));
        let e = Entry::titled("Salt && &Pepper");
        assert_eq!((e.text.as_str(), e.letter), ("Salt & Pepper", Some('p')));
        let e = Entry::titled("End&");
        assert_eq!((e.text.as_str(), e.letter), ("End", None));
    }
    #[test]
    fn what_is_said_arrives() {
        let picture = Pixels { w: 1, h: 2, bgra: vec![0, 1, 254, 255, 9, 8, 7, 6] };
        assert!(picture.fits() && !Pixels { h: 3, ..picture.clone() }.fits() && !Pixels { w: 0, h: 0, bgra: vec![] }.fits());
        let say = Say::Menu { menu: 3, node: None, entries: vec![Entry { picture: Some(picture), node: 4, main: true, ..Entry::titled("&Open") }] };
        assert_eq!(serde_json::from_str::<Say>(&serde_json::to_string(&say).unwrap()).unwrap(), say);
        let ask = Ask::Load { menu: 1, what: What::background(Pidl::desktop()), extended: false, view: None };
        assert_eq!(serde_json::from_str::<Ask>(&serde_json::to_string(&ask).unwrap()).unwrap(), ask);
    }
}
