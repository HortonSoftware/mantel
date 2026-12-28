//! The popups that Windows shows for the notifications of others. While ours come out as cards, the same thing would stand there twice.
//!
//! Windows has a switch for each app and none for all. As with the taskbar, how it was is written to a file before anything is changed, and as long
//! as that file exists the switches are ours to put back. The notifications themselves still arrive, also in the list of Windows.
use crate::util::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const SHOWS: &str = "ShowBanner";

struct Banners {
    apps: String,
    note: PathBuf,
}
static ONE: Mutex<()> = Mutex::new(());

fn real() -> Banners {
    Banners { apps: APPS.into(), note: data_dir().join("banners.txt") }
}
/// No popups of Windows any more. `senders`: who has sent something, as Windows may only have a place for them after that.
pub fn hide<'a>(senders: impl Iterator<Item = &'a str>) {
    real().hide(senders);
}
/// Everything as it was. Safe to call at any time and from any process.
pub fn restore() {
    real().restore();
}

/// What Windows itself says may want an answer in its popup, such as pairing a device, and an alarm rings until somebody stops it there.
fn stays(app: &str) -> bool {
    app.is_empty() || ["Windows.", "Microsoft.WindowsAlarms"].iter().any(|s| app.get(..s.len()).is_some_and(|a| a.eq_ignore_ascii_case(s)))
}

impl Banners {
    fn key(&self, app: &str) -> String {
        format!("{}\\{app}", self.apps)
    }
    /// How it was before us. None: Windows had nothing written down, which means yes.
    fn before(&self) -> BTreeMap<String, Option<u32>> {
        let text = std::fs::read_to_string(&self.note).unwrap_or_default();
        text.lines().filter_map(|l| l.rsplit_once('\t')).map(|(app, was)| (app.into(), was.parse().ok())).collect()
    }
    fn hide<'a>(&self, senders: impl Iterator<Item = &'a str>) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut apps = reg_keys(HKEY_CURRENT_USER, &self.apps);
        for s in senders {
            if !s.contains(['\\', '\t', '\n', '\r']) && !apps.iter().any(|a| a.eq_ignore_ascii_case(s)) {
                apps.push(s.into());
            }
        }
        apps.retain(|a| !stays(a));
        let was = |a: &String| reg_u32(HKEY_CURRENT_USER, &self.key(a), SHOWS);
        let shown: Vec<_> = apps.into_iter().map(|a| (was(&a), a)).filter(|(was, _)| *was != Some(0)).collect();
        if shown.is_empty() {
            return;
        }
        let mut before = self.before();
        for (was, app) in &shown {
            before.insert(app.clone(), *was);
        }
        let text: String = before.iter().map(|(app, was)| format!("{app}\t{}\n", was.map_or("-".into(), |w| w.to_string()))).collect();
        // Beside it and then swapped, so there is always a whole one. Without a note nothing is changed.
        let new = self.note.with_extension("tmp");
        if std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &self.note)).is_err() {
            return;
        }
        for (_, app) in &shown {
            let _ = reg_set_u32(HKEY_CURRENT_USER, &self.key(app), SHOWS, 0);
        }
    }
    fn restore(&self) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = true;
        for (app, was) in self.before() {
            let key = self.key(&app);
            // Switched on by somebody else meanwhile: that is their wish.
            if reg_u32(HKEY_CURRENT_USER, &key, SHOWS) != Some(0) {
                continue;
            }
            match was {
                Some(v) => all &= reg_set_u32(HKEY_CURRENT_USER, &key, SHOWS, v).is_ok(),
                None => {
                    reg_delete(HKEY_CURRENT_USER, &key, SHOWS);
                    all &= reg_u32(HKEY_CURRENT_USER, &key, SHOWS).is_none();
                }
            }
        }
        if all {
            let _ = std::fs::remove_file(&self.note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::RegDeleteTreeW;

    /// A place of our own in the registry. The real switches are never touched.
    struct Place(Banners, PathBuf);
    impl Place {
        fn new(name: &str) -> Self {
            let id = format!("{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(format!("mantel-banners-{id}"));
            std::fs::create_dir_all(&dir).unwrap();
            Self(Banners { apps: format!("Software\\Mantel test\\{id}"), note: dir.join("banners.txt") }, dir)
        }
        fn set(&self, app: &str, name: &str, v: u32) {
            reg_set_u32(HKEY_CURRENT_USER, &self.0.key(app), name, v).unwrap();
        }
        fn get(&self, app: &str) -> Option<u32> {
            reg_u32(HKEY_CURRENT_USER, &self.0.key(app), SHOWS)
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(self.0.apps.as_str())) };
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    #[test]
    fn popups_go_and_come_back_as_they_were() {
        let p = Place::new("whole");
        p.set("Chat", "Other", 7);
        p.set("Loud", SHOWS, 1);
        p.set("Off already", SHOWS, 0);
        p.set("Windows.SystemToast.Pairing", "Other", 7);
        p.set("Microsoft.WindowsAlarms_x!App", "Other", 7);
        p.0.hide(["chat", "New one", "", "no\\path"].into_iter());
        let now = |p: &Place| ["Chat", "Loud", "Off already", "New one", "Windows.SystemToast.Pairing", "Microsoft.WindowsAlarms_x!App"].map(|a| p.get(a));
        assert_eq!(now(&p), [Some(0), Some(0), Some(0), Some(0), None, None]);
        // Again, as after a crash: what is noted is how it was before us, not what we have made of it.
        p.0.hide(["Late"].into_iter());
        p.0.restore();
        assert_eq!(now(&p), [None, Some(1), Some(0), None, None, None]);
        assert_eq!(p.get("Late"), None);
        assert_eq!(reg_u32(HKEY_CURRENT_USER, &p.0.key("Chat"), "Other"), Some(7));
        assert!(!p.0.note.exists());
        p.0.restore();
    }

    #[test]
    fn a_switch_that_somebody_has_put_on_stays_on() {
        let p = Place::new("wish");
        p.set("Chat", SHOWS, 5);
        p.0.hide(std::iter::empty());
        p.set("Chat", SHOWS, 1);
        p.0.restore();
        assert_eq!(p.get("Chat"), Some(1));
    }

    #[test]
    fn without_a_note_nothing_is_changed() {
        let mut p = Place::new("note");
        p.set("Chat", "Other", 7);
        p.0.note = p.1.join("gone").join("banners.txt");
        p.0.hide(std::iter::empty());
        assert_eq!(p.get("Chat"), None);
    }
}
