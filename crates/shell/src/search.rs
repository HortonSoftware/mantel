//! What typing in Start finds.
use crate::state::*;
use crate::ui::g;
use smooth_core::i18n::tr;
use smooth_core::offers::{Leads, Offer};
use smooth_core::removal::Remove;
use smooth_core::{calc, quickadd, search};

/// Pages of Windows settings people look for, with words they might type.
const PAGES: &[(&str, &str, char)] = &[
    ("Display", "ms-settings:display", g::SCREEN),
    ("Sound", "ms-settings:sound", g::SPEAKER),
    ("Bluetooth and devices", "ms-settings:bluetooth", g::BLUETOOTH),
    ("Wi-Fi", "ms-settings:network-wifi", g::WIFI[4]),
    ("Network and internet", "ms-settings:network", g::NETWORK),
    ("Wallpaper", "ms-settings:personalization-background", g::PICTURE),
    ("Colours", "ms-settings:personalization-colors", g::BRUSH),
    ("Installed apps", "ms-settings:appsfeatures", g::APPS),
    ("Default apps", "ms-settings:defaultapps", g::APPS),
    ("Startup apps", "ms-settings:startupapps", g::APPS),
    ("Windows Update", "ms-settings:windowsupdate", g::RESTART),
    ("Power and sleep", "ms-settings:powersleep", g::POWER),
    ("Storage", "ms-settings:storagesense", g::DISK),
    ("Mouse", "ms-settings:mousetouchpad", g::SETTINGS),
    ("Keyboard", "ms-settings:easeofaccess-keyboard", g::KEYBOARD),
    ("Language and region", "ms-settings:regionlanguage", g::GLOBE),
    ("Date and time", "ms-settings:dateandtime", g::CLOCK),
    ("Printers and scanners", "ms-settings:printers", g::FILE),
    ("Accounts", "ms-settings:yourinfo", g::PERSON),
    ("Privacy and security", "ms-settings:privacy", g::SHIELD),
    ("Windows Security", "windowsdefender:", g::SHIELD),
    ("Night light", "ms-settings:nightlight", g::NIGHT),
    ("Taskbar", "ms-settings:taskbar", g::APPS),
    ("About this PC", "ms-settings:about", g::INFO),
];

fn hit(title: &str, sub: &str, icon: IconRef, kind: &'static str, act: Act, score: i32) -> Hit {
    Hit { title: title.into(), sub: sub.into(), icon, act, kind: kind.into(), more: vec![], score, offer: false }
}

pub fn app_hit(st: &State, id: &str, score: i32) -> Hit {
    let key = st.cfg.bar.icons.get(id).cloned().unwrap_or(id.into());
    let game = id.starts_with("steam:");
    let mut h = hit(&st.app_name(id), "", IconRef::App(key), if game { tr("Game") } else { tr("App") }, Act::Launch(id.into()), score);
    h.more = with_app(st, id).concat();
    h
}
/// Where the program of an app is.
pub fn place(st: &State, id: &str) -> Option<(char, &'static str, Act)> {
    let a = st.app(id);
    let act = match a {
        // A pinned program goes by its path.
        None if id.contains(":\\") => Act::Reveal(id.into()),
        Some(a) if a.target.contains(":\\") => Act::Reveal(a.target.clone()),
        Some(a) if !a.place.is_empty() => Act::Url(a.place.clone()),
        _ => return None,
    };
    Some((g::FOLDER, tr("Open file location"), act))
}
/// What else can be done with an app: to run it, to have it at hand, to be rid of it.
pub fn with_app(st: &State, id: &str) -> [Vec<(char, &'static str, Act)>; 3] {
    let mut run = vec![];
    if !id.starts_with("steam:") {
        run.push((g::SHIELD, tr("Run as administrator"), Act::Admin(id.into())));
    }
    run.extend(place(st, id));
    if let Some((family, _)) = id.split_once('!') {
        run.push((g::SETTINGS, tr("App settings"), Act::Url(format!("ms-settings:appsfeatures-app?{family}"))));
    }
    let mut v = vec![];
    let start = crate::views::start::pinned(st).iter().any(|p| p == id);
    v.push(if start { (g::UNPIN, tr("Unpin from Start"), Act::StartPin(id.into(), false)) } else { (g::PIN, tr("Pin to Start"), Act::StartPin(id.into(), true)) });
    let bar = st.pins().iter().any(|p| p == id);
    v.push(if bar { (g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.into())) } else { (g::PIN, tr("Pin to the bar"), Act::Pin(id.into())) });
    let gone = match st.app(id).map_or(&Remove::No, |a| &a.remove) {
        Remove::No => vec![],
        // Steam asks by itself, and the list of Windows has a button of its own.
        Remove::Steam(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Uninstall(id.into()))],
        Remove::List => vec![(g::DELETE, tr("Uninstall…"), Act::Url("ms-settings:appsfeatures".into()))],
        Remove::Package(_) | Remove::Entry(_) => vec![(g::DELETE, tr("Uninstall…"), Act::Open(What::Menu(Menu::Uninstall(id.into()))))],
    };
    [run, v, gone]
}
/// After something was pinned or unpinned, with the results still on the screen.
pub fn pins_changed(st: &mut State) {
    let more: Vec<_> = st.results.iter().map(|h| if let Act::Launch(id) = &h.act { Some(with_app(st, id).concat()) } else { None }).collect();
    for (h, more) in st.results.iter_mut().zip(more) {
        h.more = more.unwrap_or(std::mem::take(&mut h.more));
    }
}
pub fn file_hit(f: &smooth_platform::files::Hit) -> Hit {
    let dir = std::path::Path::new(&f.path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let mut h = hit(&f.name, &dir, IconRef::File(f.path.clone()), if f.folder { tr("Folder") } else { tr("File") }, Act::Url(f.path.clone()), 60);
    h.more = vec![(g::FOLDER, tr("Show in folder"), Act::Reveal(f.path.clone())), (g::COPY, tr("Copy the path"), Act::Copy(f.path.clone()))];
    h
}

/// What a module found. Its rows keep their order, below apps that fit well and above files.
pub fn module_hits(st: &State, module: &str, rows: Vec<smooth_core::ext::item::Row>) -> Vec<Hit> {
    let one = |(i, r): (usize, smooth_core::ext::item::Row)| {
        let act = Act::Ask(smooth_core::ext::Ask::new(module, &r.title, r.action.as_ref()?));
        let icon = crate::views::module::icon_of(r.icon.as_ref());
        Some(Hit { kind: st.ext.name(module).to_string().into(), ..hit(&r.title, r.detail.as_deref().unwrap_or(""), icon, "", act, 75 - i as i32) })
    };
    rows.into_iter().enumerate().filter_map(one).collect()
}
/// Put them among the results, in place of those it found for other words.
pub fn take_in(v: &mut Vec<Hit>, module: &str, hits: Vec<Hit>) {
    v.retain(|h| h.offer || !matches!(&h.act, Act::Ask(a) if a.module == module));
    v.extend(hits);
    sort(v);
}

/// Everything that can be answered at once. Files arrive later, from `file_hit`.
pub fn results(st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let mut v = vec![];
    if let Some(x) = calc::eval(q, smooth_platform::util::decimal_comma()) {
        let s = calc::show(x);
        v.push(hit(&s, q, IconRef::Glyph(g::CALC), tr("Result"), Act::Copy(s.replace(' ', "")), 1000));
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    if let Some(s) = quickadd::timer(q) {
        v.push(hit(&format!("{} {}", tr("Timer"), smooth_core::i18n::exact(s)), "", IconRef::Glyph(g::TIMER), tr("Command"), Act::Timer(s), 990));
    }
    if let Some((name, url)) = search::shortcut(q) {
        v.push(hit(&format!("{}: {}", name, words[1..].join(" ")), "", IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(url), 950));
    }
    for a in &st.apps {
        if let Some(s) = search::score(q, &a.name) {
            // Something already open or pinned is more likely to be meant.
            let known = st.tasks.iter().any(|t| t.id == a.id) as i32 * 25;
            v.push(app_hit(st, &a.id, s + known));
        }
    }
    let commands: [(&'static str, char, Act); 13] = [
        ("Settings", g::SETTINGS, Act::Open(What::Settings(Page::General))),
        ("Lock", g::LOCK, Act::Session(Session::Lock)),
        ("Sleep", g::MOON, Act::Session(Session::Sleep)),
        ("Restart", g::RESTART, Act::Session(Session::Restart)),
        ("Shut down", g::POWER, Act::Session(Session::ShutDown)),
        ("Sign out", g::SIGN_OUT, Act::Session(Session::SignOut)),
        ("Focus", g::FOCUS, Act::Focus),
        ("Quick settings", g::SETTINGS, Act::Open(What::Quick(Quick::Main))),
        ("Screenshot", g::PICTURE, Act::Url("ms-screenclip:".into())),
        ("Clipboard", g::STASH, Act::Open(What::Clips)),
        ("Colour picker", g::PICKER, Act::ColorPicker),
        ("Task Manager", g::SPEED, Act::Url("taskmgr.exe".into())),
        ("Weather", g::SUN, Act::Open(What::Weather)),
    ];
    for (name, glyph, act) in commands {
        if name == "Weather" && st.weather.is_none() {
            continue;
        }
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)) {
            v.push(hit(tr(name), smooth_core::APP, IconRef::Glyph(glyph), tr("Command"), act, s - 30));
        }
    }
    for (name, url, glyph) in PAGES {
        if let Some(s) = search::score(q, tr(name)).max(search::score(q, name)) {
            v.push(hit(tr(name), tr("Windows settings"), IconRef::Glyph(*glyph), tr("Settings"), Act::Url(url.to_string()), s - 45));
        }
    }
    for w in &st.wins {
        if q.chars().count() >= 3 {
            if let Some(s) = search::score(q, &w.title).filter(|s| *s > 100) {
                let id = st.owner.get(&w.hwnd).cloned().unwrap_or_default();
                v.push(hit(&w.title, &st.app_name(&id), IconRef::App(id), tr("Open window"), Act::Window(w.hwnd), s - 70));
            }
        }
    }
    if let Some(u) = search::as_url(q) {
        v.push(hit(q, tr("Open in the browser"), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(u), 940));
    }
    let e = st.cfg.search.engine;
    v.push(hit(q, &tr("Search with {}").replace("{}", e.name()), IconRef::Glyph(g::GLOBE), tr("Web"), Act::Url(e.url(q)), 40));
    v.extend(offers(st, q));
    sort(&mut v);
    v
}
/// What of the modules goes by these words: below files, and above the web only if it is called so. Whoever types "youtube" and Enter
/// wants to go there, and still sees that there is something for it.
fn offers(st: &State, q: &str) -> Vec<Hit> {
    let one = |(i, o): (usize, Offer)| {
        let (icon, kind, act, mut more) = match o.leads {
            Leads::Do { ask, window } => {
                let page = (g::SETTINGS, tr("Settings"), Act::Find(o.module, None));
                (crate::views::module::icon_of(o.icon.as_ref()), tr("Command"), if window { Act::Press(ask) } else { Act::Ask(ask) }, vec![page])
            }
            Leads::Setting(key) => (IconRef::Glyph(g::SETTINGS), tr("Settings"), Act::Find(o.module, key), vec![]),
        };
        more.extend(o.on.map(|a| (g::CHECK, tr("Turn on"), Act::Ask(a))));
        let score = if o.named { 58 } else { 38 } - i as i32;
        Hit { more, offer: true, ..hit(&o.title, &o.sub, icon, kind, act, score) }
    };
    st.ext.offers(q).into_iter().enumerate().map(one).collect()
}
/// Of the rows that can be seen, so many are for offers if there are any. Otherwise a few files would hide them.
const KEPT: usize = 2;
pub fn sort(v: &mut [Hit]) {
    v.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.len().cmp(&b.title.len())));
    let there: Vec<usize> = v.iter().enumerate().filter(|(_, h)| h.offer).map(|(i, _)| i).take(KEPT).collect();
    let first = crate::views::start::ROWS - there.len();
    for (k, i) in there.into_iter().enumerate().filter(|(k, i)| *i > first + k) {
        v[first + k..=i].rotate_right(1);
    }
}
/// Recompute search results after the app list changed, keeping hits that arrived earlier.
pub fn refresh(st: &State, query: &str, previous: &[Hit]) -> Vec<Hit> {
    let mut v = results(st, query);
    if !v.is_empty() {
        v.extend(previous.iter().filter(|h| matches!((&h.icon, &h.act), (IconRef::File(_), _) | (_, Act::Ask(_))) && !h.offer).cloned());
        sort(&mut v);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        st.apps = ["Notepad", "Notion", "Steam", "Calculator"].iter().map(|n| smooth_platform::apps::App { id: n.to_lowercase(), name: n.to_string(), ..Default::default() }).collect();
        st
    }
    #[test]
    fn the_obvious_answer_comes_first() {
        let st = state();
        let first = |q: &str| results(&st, q)[0].title.clone();
        assert_eq!(first("notep"), "Notepad");
        assert_eq!(first("2+2*3"), "8");
        assert_eq!(first("timer 10"), "Timer 10m");
        assert_eq!(first("таймер 10"), "Timer 10m");
        assert_eq!(first("таймер 1ч 30м"), "Timer 1h 30m");
        assert_eq!(first("yt lofi beats"), "YouTube: lofi beats");
        assert_eq!(first("rust-lang.org"), "rust-lang.org");
        assert_eq!(first("shut"), "Shut down");
        assert_eq!(first("how tall is the eiffel tower"), "how tall is the eiffel tower");
        assert!(results(&st, "  ").is_empty());
    }
    #[test]
    fn pinning_from_the_results_can_be_taken_back() {
        let mut st = state();
        st.results = results(&st, "notep");
        let can = |st: &State, on: bool| st.results[0].more.iter().any(|m| matches!(&m.2, Act::StartPin(id, x) if id == "notepad" && *x == on));
        assert!(can(&st, true) && !can(&st, false));
        st.cfg.bar.start_pins = Some(vec!["notepad".into()]);
        pins_changed(&mut st);
        assert!(can(&st, false) && !can(&st, true));
        assert!(st.results.iter().filter(|h| !matches!(h.act, Act::Launch(_))).all(|h| h.more.is_empty()));
    }
    #[test]
    fn an_app_can_be_found_and_removed() {
        let mut st = state();
        let what = |st: &State, id: &str| with_app(st, id).concat().iter().map(|m| m.1).collect::<Vec<_>>();
        let (at, off) = ("Open file location", "Uninstall…");
        assert!(![at, off].iter().any(|t| what(&st, "notepad").contains(t)));
        (st.apps[0].target, st.apps[0].remove) = (r"C:\Notes\n.exe".into(), Remove::Entry(Default::default()));
        assert!([at, off].iter().all(|t| what(&st, "notepad").contains(t)));
        // Nothing goes without a question.
        assert!(with_app(&st, "notepad")[2].iter().all(|m| matches!(&m.2, Act::Open(What::Menu(Menu::Uninstall(id))) if id == "notepad")));
        (st.apps[1].id, st.apps[1].place) = ("Notion_x!App".into(), r"C:\Apps\Notion".into());
        assert!([at, "App settings"].iter().all(|t| what(&st, "Notion_x!App").contains(t)));
        assert!(what(&st, r"D:\tool.exe").contains(&at));
    }
    /// Reads the sources, so that no text of the interface is forgotten.
    #[test]
    fn everything_has_a_translation() {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for f in std::fs::read_dir(dir).unwrap().flatten() {
                if f.path().is_dir() {
                    walk(&f.path(), out);
                } else if f.path().extension().is_some_and(|e| e == "rs") {
                    let s = std::fs::read_to_string(f.path()).unwrap();
                    out.extend(s.split("tr(\"").skip(1).filter_map(|t| Some(t[..t.find("\")")?].to_string())));
                }
            }
        }
        let mut all: Vec<String> = PAGES.iter().map(|p| p.0.to_string()).collect();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        all.retain(|t| !t.contains("\").skip"));
        assert!(all.len() > 300);
        let missing: Vec<_> = all.iter().filter(|t| !smooth_core::i18n::known(t)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
    #[test]
    fn the_web_is_always_an_option() {
        assert!(results(&state(), "zzzz").iter().any(|h| matches!(&h.act, Act::Url(u) if u.contains("zzzz"))));
    }
    #[test]
    fn what_modules_find_replaces_only_their_own() {
        let mut st = state();
        let row = |t: &str| smooth_core::ext::found(&serde_json::json!({ "results": [{ "id": "1", "title": t, "action": { "command": "open" } }] }));
        let mut v = results(&st, "notep");
        let n = v.len();
        for (module, title) in [("a", "Notepad picture"), ("b", "Notepad mail"), ("a", "Notepad drawing")] {
            let hits = module_hits(&st, module, row(title));
            take_in(&mut v, module, hits);
        }
        let theirs: Vec<_> = v.iter().filter(|h| matches!(h.act, Act::Ask(_))).map(|h| h.title.as_str()).collect();
        assert_eq!((theirs.len(), theirs.contains(&"Notepad picture"), v.len()), (2, false, n + 2));
        assert_eq!(v[0].title, "Notepad", "the app stays first");
        st.apps.clear();
        assert_eq!(refresh(&st, "notep", &v).iter().filter(|h| matches!(h.act, Act::Ask(_))).count(), 2);
    }
    #[test]
    fn a_new_module_is_met_with_its_switch() {
        use smooth_core::ext::{installed, News};
        let mut st = state();
        let (m, _) = mantel_protocol::Manifest::read(include_str!("../../pointers/module.json")).unwrap();
        st.ext.hear(News::On([(m.id.clone(), m.name.clone())].into()));
        st.ext.hear(News::Installed(installed(&serde_json::json!({ "pointers": { "state": "on", "name": m.name, "version": m.version } }))));
        st.ext.hear(News::Settings(m.id.clone(), m.settings));
        assert_eq!(st.meet("pointers"), None, "whether it is on is not known yet");
        st.ext.hear(News::Values(m.id.clone(), serde_json::json!({ "on": false })));
        let no = st.meet("pointers").unwrap();
        let c = st.card(no).unwrap().clone();
        assert_eq!((c.note.title.as_str(), c.buttons().len()), ("New: Mouse pointers", 1));
        let Some(Act::Ask(a)) = st.pressed(&c, Tap::Button(0)) else { panic!() };
        assert_eq!(a.input, serde_json::json!({ "module": "pointers", "key": "on", "value": true }));
        assert!(matches!(st.pressed(&c, Tap::Open), Some(Act::Find(m, Some(k))) if m == "pointers" && k == "on"));
        assert!(st.pressed(&c, Tap::Dismiss).is_none());
        st.gather();
        assert_eq!(st.cards.len(), 1);
        st.ext.hear(News::Values(m.id, serde_json::json!({ "on": true })));
        st.gather();
        assert!(st.cards.is_empty(), "nothing is left to say");
    }
    #[test]
    fn modules_are_found_below_programs_and_files_but_in_sight() {
        use smooth_core::ext::{installed, Listed, News};
        let mut st = state();
        let (m, _) = mantel_protocol::Manifest::read(include_str!("../../menu/module.json")).unwrap();
        st.ext.hear(News::On([(m.id.clone(), m.name.clone())].into()));
        st.ext.hear(News::Installed(installed(&serde_json::json!({ "menu": { "state": "on", "name": m.name, "version": m.version } }))));
        st.ext.hear(News::Listed(m.id.clone(), Listed::of(&m)));
        st.ext.hear(News::Settings(m.id.clone(), m.settings));
        st.ext.hear(News::Values(m.id, serde_json::json!({})));
        st.apps.push(smooth_platform::apps::App { id: "context".into(), name: "Context".into(), ..Default::default() });
        let mut v = results(&st, "context");
        assert_eq!(v.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Context", "context", "Right-click menu"]);
        assert!(matches!(&v[2].act, Act::Find(m, Some(k)) if m == "menu" && k == "on") && v[2].more.iter().any(|x| x.1 == "Turn on"));
        for i in 0..20 {
            v.push(file_hit(&smooth_platform::files::Hit { name: format!("context {i:02}.txt"), path: format!(r"C:\context {i}.txt"), folder: false }));
        }
        sort(&mut v);
        assert_eq!((v[0].title.as_str(), v.iter().position(|h| h.offer)), ("Context", Some(crate::views::start::ROWS - 1)));
        // Called so only as well, by a word of the manifest: Enter is still the web.
        let (m, _) = mantel_protocol::Manifest::read(include_str!("../../miniplayer/module.json")).unwrap();
        st.ext.hear(News::On([(m.id.clone(), m.name.clone()), ("menu".into(), "Right-click menu".into())].into()));
        st.ext.hear(News::Installed(installed(
            &serde_json::json!({ "miniplayer": { "state": "on", "name": m.name, "version": m.version }, "menu": { "state": "on", "name": "Right-click menu", "version": "0.1.0" } }),
        )));
        st.ext.hear(News::Listed(m.id.clone(), Listed::of(&m)));
        let order = |q: &str| results(&st, q).iter().map(|h| h.offer).collect::<Vec<_>>();
        assert_eq!((order("youtube"), order("mini")), (vec![false, true], vec![true, false]));
        let again = refresh(&st, "context", &v);
        assert_eq!((again.len(), again.iter().filter(|h| h.offer).count()), (v.len(), 1), "nothing twice");
    }
    #[test]
    fn refresh_drops_uninstalled_apps_and_keeps_files() {
        let mut st = state();
        let mut prev = results(&st, "notep");
        prev.push(file_hit(&smooth_platform::files::Hit { name: "notes.txt".into(), path: r"C:\notes.txt".into(), folder: false }));
        st.apps.retain(|a| a.id != "notepad");
        let after = refresh(&st, "notep", &prev);
        assert!(!after.iter().any(|h| matches!(&h.act, Act::Launch(id) if id == "notepad")));
        assert!(after.iter().any(|h| matches!(&h.icon, IconRef::File(p) if p == r"C:\notes.txt")));
    }
}
