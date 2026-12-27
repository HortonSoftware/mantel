//! Where a notification of the phone leads on the PC. The target of a tap cannot be read from Android, so nearly always this is the
//! same service and not the same conversation.
//!
//! To add one: the names of its packages on Android, what the program is called in the Start menu of Windows, and its website. A program
//! may also be named by the package or the id that Windows knows it by, which is surer than its name. Only what was looked up belongs
//! here; without a program and a website a line is of no use.
//!
//! `Chrome._crx_…` is a website that was installed as an app from the main profile of Chrome. From another profile it has another id, and
//! then the website opens in the browser.

use mantel_protocol::item::{host, Place};

struct Service {
    packages: &'static [&'static str],
    apps: &'static [&'static str],
    site: &'static str,
}
const fn of(packages: &'static [&'static str], apps: &'static [&'static str], site: &'static str) -> Service {
    Service { packages, apps, site }
}

#[rustfmt::skip]
const SERVICES: &[Service] = &[
    // Mail.
    of(&["com.google.android.gm"], &[], "https://mail.google.com/"),
    of(&["com.microsoft.office.outlook"], &["Microsoft.OutlookForWindows_8wekyb3d8bbwe", "Outlook"], "https://outlook.live.com/mail/"),
    of(&["ch.protonmail.android"], &["Proton Mail"], "https://mail.proton.me/"),
    of(&["com.yahoo.mobile.client.android.mail"], &[], "https://mail.yahoo.com/"),
    of(&["net.thunderbird.android", "com.fsck.k9"], &["Thunderbird", "Mozilla Thunderbird"], ""),
    // Messages and chats.
    of(&["com.google.android.apps.messaging"], &["Chrome._crx_hpfldicfbfkngkocigghgafkph"], "https://messages.google.com/web/"),
    of(&["com.whatsapp", "com.whatsapp.w4b"], &["5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "WhatsApp"], "https://web.whatsapp.com/"),
    of(&["org.telegram.messenger"], &["Telegram.TelegramDesktop", "TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm", "Telegram", "Telegram Desktop"], "https://web.telegram.org/"),
    of(&["org.thoughtcrime.securesms"], &["org.whispersystems.signal-desktop", "Signal"], ""),
    of(&["com.discord"], &["com.squirrel.Discord.Discord", "Discord"], "https://discord.com/app"),
    of(&["com.Slack"], &["com.tinyspeck.slackdesktop_8yrtsj140pw4g", "91750D7E.Slack_8she8kybcnzg4", "Slack"], "https://app.slack.com/client"),
    of(&["com.microsoft.teams"], &["MSTeams_8wekyb3d8bbwe"], "https://teams.microsoft.com/"),
    // Its own website and its program for Windows were given up in 2026 and 2025.
    of(&["com.facebook.orca"], &[], "https://www.facebook.com/messages/"),
    of(&["com.google.android.apps.dynamite"], &[], "https://chat.google.com/"),
    of(&["com.google.android.apps.googlevoice"], &[], "https://voice.google.com/"),
    of(&["com.google.android.apps.tachyon"], &[], "https://meet.google.com/"),
    of(&["us.zoom.videomeetings"], &["Zoom Workplace"], "https://app.zoom.us/wc"),
    of(&["im.vector.app", "io.element.android.x"], &["Element"], "https://app.element.io/"),
    of(&["ch.threema.app"], &[], "https://web.threema.com/"),
    // Social.
    of(&["com.instagram.android"], &[], "https://www.instagram.com/"),
    of(&["com.facebook.katana"], &[], "https://www.facebook.com/notifications"),
    of(&["com.twitter.android"], &[], "https://x.com/notifications"),
    of(&["com.instagram.barcelona"], &[], "https://www.threads.com/"),
    of(&["xyz.blueskyweb.app"], &[], "https://bsky.app/notifications"),
    of(&["com.reddit.frontpage"], &[], "https://www.reddit.com/notifications"),
    of(&["com.linkedin.android"], &[], "https://www.linkedin.com/notifications/"),
    of(&["com.zhiliaoapp.musically"], &[], "https://www.tiktok.com/"),
    of(&["com.snapchat.android"], &[], "https://www.snapchat.com/web"),
    of(&["com.pinterest"], &[], "https://www.pinterest.com/"),
    // Video and music.
    of(&["com.google.android.youtube"], &["Chrome._crx_agimnkijcamfeangaknmldooml"], "https://www.youtube.com/"),
    of(&["tv.twitch.android.app"], &[], "https://www.twitch.tv/"),
    of(&["com.netflix.mediaclient"], &["4DF9E0F8.Netflix_mcm4njqhnhss8", "Netflix"], "https://www.netflix.com/"),
    of(&["com.amazon.avod.thirdpartyclient"], &[], "https://www.primevideo.com/"),
    of(&["com.disney.disneyplus"], &[], "https://www.disneyplus.com/"),
    of(&["com.spotify.music"], &["SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "Spotify"], "https://open.spotify.com/"),
    of(&["com.google.android.apps.youtube.music"], &["Chrome._crx_cinhimbnkkghhklpknlkffjgod"], "https://music.youtube.com/"),
    of(&["com.soundcloud.android"], &[], "https://soundcloud.com/"),
    // The day, notes and files.
    of(&["com.google.android.calendar"], &[], "https://calendar.google.com/"),
    of(&["com.google.android.apps.tasks"], &[], "https://tasks.google.com/"),
    of(&["com.google.android.keep"], &[], "https://keep.google.com/"),
    of(&["com.google.android.apps.docs"], &[], "https://drive.google.com/"),
    of(&["com.google.android.apps.photos"], &[], "https://photos.google.com/"),
    of(&["com.todoist"], &["Todoist"], "https://app.todoist.com/"),
    of(&["com.trello"], &[], "https://trello.com/"),
    of(&["notion.id"], &["com.notion.app.desktop.notion_87smfmv0eebam", "Notion"], "https://app.notion.com/"),
    of(&["com.github.android"], &[], "https://github.com/notifications"),
    of(&["com.anthropic.claude"], &["Claude_pzs8sxrjxfjjc", "Claude"], "https://claude.ai/"),
    of(&["com.openai.chatgpt"], &["OpenAI.Codex_2p2nqsd0c76g0"], "https://chatgpt.com/"),
    // Maps.
    of(&["com.google.android.apps.maps"], &[], "https://www.google.com/maps"),
    of(&["com.waze"], &[], "https://www.waze.com/live-map/"),
    // Shopping and paying: only the front door, because everything beyond it depends on the country and the account.
    of(&["com.amazon.mShop.android.shopping"], &[], "https://www.amazon.com/"),
    of(&["com.ebay.mobile"], &[], "https://www.ebay.com/"),
    of(&["com.etsy.android"], &[], "https://www.etsy.com/"),
    of(&["com.paypal.android.p2pmobile"], &[], "https://www.paypal.com/"),
    of(&["com.valvesoftware.android.steam.community"], &["Steam"], "https://store.steampowered.com/"),
];

/// Those whose word about a website counts. Any other app could write one there, too. The app has the same list.
const BROWSERS: &[&str] = &[
    "com.android.chrome",
    "com.chrome.beta",
    "com.chrome.dev",
    "com.chrome.canary",
    "org.chromium.chrome",
    "com.microsoft.emmx",
    "com.brave.browser",
    "com.sec.android.app.sbrowser",
    "com.vivaldi.browser",
    "com.opera.browser",
];

/// Where a click may lead, the best first; the bar takes the first that is there. `site`: the page that a browser of the phone says
/// it is from. It is the one exact place that is certain.
pub fn of_app(package: &str, site: Option<&str>) -> Vec<Place> {
    let link = |l: &str| Place { link: Some(l.into()), app: None };
    let mut all: Vec<Place> = site.filter(|s| BROWSERS.contains(&package) && s.starts_with("https://") && host(s).is_some()).map(link).into_iter().collect();
    if let Some(s) = SERVICES.iter().find(|s| s.packages.contains(&package)) {
        all.extend(s.apps.iter().map(|a| Place { app: Some((*a).into()), link: None }));
        all.extend(Some(s.site).filter(|s| !s.is_empty()).map(link));
    }
    all
}

/// Longer texts may have been cut by the phone, in the middle of an address. It counts as Java does, where an emoji is two.
const WHOLE: usize = 990;

/// The first address in a text, if it is one that can be shown for what it is. The text comes from strangers, so it is never where a
/// click on the notification leads: it gets a button of its own that says whose it is.
pub fn link_in(text: &str) -> Option<&str> {
    let low = text.to_ascii_lowercase();
    let from = low.match_indices("http").map(|(i, _)| i).find(|i| ["http://", "https://"].iter().any(|s| low[*i..].starts_with(s)))?;
    let rest = &text[from..];
    if text[..from].chars().next_back().is_some_and(char::is_alphanumeric) {
        return None;
    }
    let end = rest.find(|c: char| c.is_whitespace() || !c.is_ascii() || matches!(c, '<' | '>' | '"' | '|' | '\\' | '^' | '`' | '{' | '}')).unwrap_or(rest.len());
    let next = rest[end..].chars().next();
    // It goes on in letters that cannot be told from others or that browsers read in ways of their own, or was shortened by the app.
    if next.is_some_and(|c| c.is_alphanumeric() || matches!(c, '\u{2026}' | '\\' | '^' | '`' | '{' | '}' | '|')) || next.is_none() && text.encode_utf16().count() >= WHOLE {
        return None;
    }
    let mut link = &rest[..end];
    if link.ends_with("...") {
        return None;
    }
    loop {
        let shorter = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', ']']);
        let shorter = if shorter.ends_with(')') && !shorter.contains('(') { &shorter[..shorter.len() - 1] } else { shorter };
        if shorter.len() == link.len() {
            break;
        }
        link = shorter;
    }
    host(link).map(|_| link)
}

/// Whose address it is, all of it. How much of that fits on a button only the bar knows.
pub fn whose(link: &str) -> Option<String> {
    let name = host(link)?.to_ascii_lowercase();
    Some(name.strip_prefix("www.").unwrap_or(&name).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_line_of_the_table_leads_somewhere_and_once() {
        let mut seen = HashSet::new();
        for s in SERVICES {
            assert!(!s.packages.is_empty() && (!s.apps.is_empty() || !s.site.is_empty()), "{:?}", s.packages);
            for p in s.packages {
                assert!(seen.insert(p) && p.contains('.') && !p.contains(' '), "{p}");
            }
            assert!(s.site.is_empty() || s.site.starts_with("https://") && host(s.site).is_some(), "{}", s.site);
            assert!(s.apps.iter().all(|a| !a.trim().is_empty() && !a.contains(['\\', '/', ':'])), "{:?}", s.apps);
        }
    }

    #[test]
    fn the_page_comes_first_then_the_program_then_the_website() {
        let says = |package, site| of_app(package, site).into_iter().map(|p| p.app.or(p.link).unwrap()).collect::<Vec<_>>().join(" ");
        assert_eq!(says("com.discord", None), "com.squirrel.Discord.Discord Discord https://discord.com/app");
        assert_eq!(says("com.twitter.android", None), "https://x.com/notifications");
        assert_eq!(says("org.thoughtcrime.securesms", None), "org.whispersystems.signal-desktop Signal");
        assert_eq!(says("com.android.chrome", Some("https://harbour.example/")), "https://harbour.example/");
        assert_eq!(says("com.discord", Some("https://harbour.example/")), says("com.discord", None), "only a browser knows where it is from");
        assert_eq!(says("com.google.android.apps.messaging", None), "Chrome._crx_hpfldicfbfkngkocigghgafkph https://messages.google.com/web/");
        for site in ["http://harbour.example/", "file:///C:/a", "https://192.0.2.7/", "https://a@b.example/", ""] {
            assert_eq!(says("com.android.chrome", Some(site)), "", "{site}");
        }
        assert_eq!(says("example.unknown", None), "");
    }

    #[test]
    fn only_a_whole_and_honest_address_is_offered() {
        for (text, link) in [
            ("The plan: https://harbour.example/plan?day=4. See you!", Some("https://harbour.example/plan?day=4")),
            ("(https://harbour.example/a)", Some("https://harbour.example/a")),
            ("https://harbour.example/a_(b)", Some("https://harbour.example/a_(b)")),
            ("\u{201c}http://harbour.example\u{201d}", Some("http://harbour.example")),
            ("Https://Harbour.example/x", Some("Https://Harbour.example/x")),
            ("One\nhttps://one.example\nhttps://two.example", Some("https://one.example")),
            ("https://harbour.example/pla\u{2026}", None),
            ("https://harbour.example/pla...", None),
            ("https://harb\u{f6}ur.example/", None),
            ("https://bank.example@harbour.example/", None),
            ("https://bank.example\\@harbour.example/", None),
            ("https://192.168.1.1/reboot", None),
            ("https://[::1]/", None),
            ("https://localhost/", None),
            ("https://printer.local/", None),
            ("https://harbour.example:8443/", None),
            ("file:///C:/Windows/notepad.exe ms-settings:privacy javascript:alert(1)", None),
            ("xhttps://harbour.example/", None),
            ("https and http are words", None),
            ("http is a word, https://harbour.example/ is not", Some("https://harbour.example/")),
            ("", None),
        ] {
            assert_eq!(link_in(text), link, "{text}");
        }
        let long = format!("{}https://harbour.example/cut", "x ".repeat(490));
        assert_eq!(link_in(&long), None, "the phone may have cut it");
        assert!(link_in(&format!("{long} off")).is_some());
        let sea = format!("{}https://harbour.example/invite/abcdefghi", "\u{1f6a2}".repeat(480));
        assert_eq!((link_in(&sea), sea.chars().count() < WHOLE), (None, true), "signs that count twice on the phone");
    }

    #[test]
    fn the_button_gets_the_whole_name() {
        assert_eq!(whose("https://www.harbour.example/x").as_deref(), Some("harbour.example"));
        assert_eq!(whose("https://www.bank.example.com.sign-in.and-more.harbour.example/").as_deref(), Some("bank.example.com.sign-in.and-more.harbour.example"));
    }
}
