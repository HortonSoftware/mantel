//! Whether the words of a link name another website than the one it leads to. Modules and the bar ask the same question, so they get the
//! same answer.

use crate::item::host;

/// The website of a link, as people say it: without `www.`. Empty if it may not be opened, see [`host`].
pub fn site(link: &str) -> &str {
    let h = host(link).unwrap_or("");
    h.get(..4).filter(|w| w.eq_ignore_ascii_case("www.") && h[4..].contains('.')).map_or(h, |_| &h[4..])
}

/// Whether these words look like another website than the one they lead to.
pub fn fools(words: &str, site: &str) -> bool {
    let site = site.to_ascii_lowercase();
    words.split_whitespace().filter_map(looks_like).any(|w| w != site && !site.strip_suffix(w.as_str()).is_some_and(|s| s.ends_with('.')))
}

/// Dots of other scripts, which browsers take for one.
fn wide_dot(c: char) -> bool {
    matches!(c, '。' | '．' | '｡')
}

/// The website that somebody reads in this word.
pub fn looks_like(word: &str) -> Option<String> {
    let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
    let word = word.split_once("://").map_or(word, |w| w.1);
    let word = &word[..word.find(['/', '\\', '?', '#', ':', '>', ')', ']', ',', ';', '"']).unwrap_or(word.len())];
    let word = word.rsplit('@').next().unwrap_or("");
    let name: String = word.chars().map(|c| if wide_dot(c) || c == '․' { '.' } else { c }).flat_map(char::to_lowercase).collect();
    let name = name.trim_matches(|c: char| !c.is_alphanumeric());
    let name = name.strip_prefix("www.").filter(|n| n.contains('.')).unwrap_or(name);
    let parts: Vec<&str> = name.split('.').take(130).collect();
    let good = |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '-');
    let last = parts.last()?;
    let named = last.chars().count() >= 2 && last.chars().all(char::is_alphabetic) || last.starts_with("xn--");
    let numbers = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    (parts.len() >= 2 && parts.iter().all(good) && (named || numbers)).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_name_another_site_are_known() {
        for (words, fooled) in [
            ("Follow your parcel", false),
            ("Read v2.0 now", false),
            ("BANK.EXAMPLE", false),
            ("www.bank.example/help", false),
            ("https://bank.example@evil.example", true),
            // The second letter is Cyrillic.
            ("b\u{430}nk.example", true),
            ("ola@other.example", true),
            ("10.0.0.1", true),
            ("bank。other", true),
            ("See (www.other.example), please", true),
        ] {
            assert_eq!(fools(words, "bank.example"), fooled, "{words}");
        }
        assert!(!fools("bank.example", "Mail.Bank.example"), "a part of the same website");
        assert!(fools("mail.bank.example", "bank.example") && fools("bank.example", "evilbank.example"));
        assert_eq!(looks_like("<https://WWW.Bank.example/a?b>").as_deref(), Some("bank.example"));
        for (link, name) in [("https://www.bank.example/a", "bank.example"), ("https://www.example/", "www.example"), ("http://mail.bank.example", "mail.bank.example"), ("file:///C:/a", "")] {
            assert_eq!(site(link), name, "{link}");
        }
    }
}
