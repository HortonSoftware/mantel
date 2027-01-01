//! How the bar looks, so that the windows of the modules can look the same.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// The data of [`crate::names::LOOK`], and the input of [`crate::names::LOOK_SET`]. It says what is really shown, after the settings of the
/// bar and those of Windows: a bar that follows Windows still says light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub theme: Theme,
    pub accent: Accent,
    /// Things jump to their place, with short fades at most.
    pub reduced_motion: bool,
    /// Without it surfaces are solid.
    pub transparency: bool,
    /// How round corners are, in per cent: 0 is square. An older bar does not say it, and has them all round.
    #[serde(default = "round", deserialize_with = "per_cent")]
    pub corners: u8,
}

fn round() -> u8 {
    100
}
fn per_cent<'a, D: Deserializer<'a>>(d: D) -> Result<u8, D::Error> {
    Ok(i64::deserialize(d)?.clamp(0, 100) as u8)
}

impl Look {
    /// None while no bar has said it, or if it cannot be read. Then the settings of Windows count.
    pub fn read(data: &Value) -> Option<Look> {
        Look::deserialize(data).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
}

/// Red, green and blue, "#4cc2ff" on the line. As the bar paints it, so nobody has to make it readable again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Accent(pub [u8; 3]);

impl From<Accent> for String {
    fn from(Accent([r, g, b]): Accent) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

impl TryFrom<String> for Accent {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Accent, Self::Error> {
        // from_str_radix would also take a sign.
        let hex = text.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let n = hex.and_then(|h| u32::from_str_radix(h, 16).ok()).ok_or("a colour is written like #4cc2ff")?;
        let [_, r, g, b] = n.to_be_bytes();
        Ok(Accent([r, g, b]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_look_keeps_its_shape_on_the_line() {
        let line = json!({ "theme": "dark", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true, "corners": 40 });
        let look = Look::read(&line).unwrap();
        assert_eq!(look, Look { theme: Theme::Dark, accent: Accent([0x4c, 0xc2, 0xff]), reduced_motion: false, transparency: true, corners: 40 });
        assert_eq!(serde_json::to_value(look).unwrap(), line);
    }

    #[test]
    fn corners_are_round_if_nobody_says_it_and_never_out_of_range() {
        let corners = |v: Option<Value>| {
            let mut line = json!({ "theme": "dark", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true });
            v.into_iter().for_each(|v| line["corners"] = v);
            Look::read(&line).map(|l| l.corners)
        };
        assert_eq!(corners(None), Some(100), "an older bar");
        for (said, want) in [(0, 0), (100, 100), (250, 100), (100_000, 100), (-5, 0)] {
            assert_eq!(corners(Some(json!(said))), Some(want), "{said}");
        }
        assert_eq!(corners(Some(json!("round"))), None);
    }

    #[test]
    fn a_look_that_nobody_said_or_can_read_is_none() {
        assert_eq!(Look::read(&json!({})), None);
        for accent in ["4cc2ff", "#4cc2f", "#+cc2ff", "#4cc2ff80", "blue", "#\u{e9}\u{e9}\u{e9}"] {
            assert_eq!(Look::read(&json!({ "theme": "dark", "accent": accent, "reduced_motion": false, "transparency": true })), None, "{accent}");
        }
        assert_eq!(Look::read(&json!({ "theme": "sepia", "accent": "#4cc2ff", "reduced_motion": false, "transparency": true })), None);
    }
}
