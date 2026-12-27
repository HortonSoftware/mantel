//! Whole lists, as a real PC has them: hundreds of apps, all modules with their settings, folders of the same name. What comes first for
//! everyday words is written down here, so that a new rule for one word is seen to leave the others alone.
use super::*;
use crate::state::State;
use smooth_core::ext::{installed, read, Listed, News};
use smooth_platform::apps::App;
use smooth_platform::files;

const APPS: &[&str] = &[
    "File Explorer",
    "Notepad",
    "Calculator",
    "Paint",
    "Terminal",
    "Settings",
    "Microsoft Edge",
    "Google Chrome",
    "Firefox",
    "Steam",
    "Discord",
    "Spotify",
    "Slack",
    "Zoom Workplace",
    "Microsoft Teams",
    "Word",
    "Excel",
    "PowerPoint",
    "Outlook",
    "OneNote",
    "OneDrive",
    "Visual Studio Code",
    "Visual Studio 2022",
    "Git Bash",
    "Git GUI",
    "Docker Desktop",
    "Blender 5.0",
    "GIMP 3",
    "Inkscape",
    "Audacity",
    "OBS Studio",
    "VLC media player",
    "Media Player",
    "Photos",
    "Camera",
    "Clock",
    "Calendar",
    "Mail",
    "Maps",
    "Weather",
    "Microsoft Store",
    "Snipping Tool",
    "Sound Recorder",
    "Sticky Notes",
    "Task Scheduler",
    "Task Manager",
    "Registry Editor",
    "Resource Monitor",
    "Disk Cleanup",
    "Event Viewer",
    "Control Panel",
    "Command Prompt",
    "Windows PowerShell",
    "Windows Security",
    "Remote Desktop Connection",
    "Character Map",
    "Magnifier",
    "Narrator",
    "On-Screen Keyboard",
    "Phone Link",
    "Xbox",
    "Game Bar",
    "NVIDIA App",
    "7-Zip File Manager",
    "WinRAR",
    "Everything",
    "PowerToys",
    "Obsidian",
    "Notion",
    "Figma",
    "Postman",
    "FileZilla",
    "PuTTY",
    "Azure Storage Explorer",
    "Recording Studio Lite",
    "Window Spy",
    "Folder Size",
    "Mouse Tuner",
    "Adobe Acrobat",
    "Epic Games Launcher",
    "GOG Galaxy",
    "Minecraft Launcher",
];
const MODULES: &[&str] = &[
    include_str!("../../../capture/module.json"),
    include_str!("../../../clicker/module.json"),
    include_str!("../../../discord/module.json"),
    include_str!("../../../downloads/module.json"),
    include_str!("../../../files/module.json"),
    include_str!("../../../google/module.json"),
    include_str!("../../../library/module.json"),
    include_str!("../../../menu/module.json"),
    include_str!("../../../miniplayer/module.json"),
    include_str!("../../../phone/module.json"),
    include_str!("../../../pointers/module.json"),
    include_str!("../../../recording/module.json"),
    include_str!("../../../send/module.json"),
    include_str!("../../../tiling/module.json"),
    include_str!("../../../workspaces/module.json"),
];
/// Name, where, and whether it is a folder. The newest first.
const FILES: &[(&str, &str, bool)] = &[
    ("folder", r"C:\Users\someone\projects\one\memory", true),
    ("folder", r"C:\Users\someone\projects\two\memory", true),
    ("folder", r"C:\Users\someone\projects\three\memory", true),
    ("m9-folder", r"C:\Users\someone\Documents\evidence", true),
    ("m7-folder", r"C:\Users\someone\Documents\evidence", true),
    ("files", r"C:\Users\someone\projects\one\src", true),
    ("files", r"C:\Users\someone\projects\two\src", true),
    ("files.rs", r"C:\Users\someone\projects\two\src", false),
    ("explorer", r"C:\Users\someone\projects\one\ui", true),
    ("explorer", r"C:\Users\someone\projects\two\ui", true),
    ("explorer.png", r"C:\Users\someone\Pictures", false),
    ("invoice March.pdf", r"C:\Users\someone\Documents", false),
    ("invoice.xlsx", r"C:\Users\someone\Documents", false),
    ("report.docx", r"C:\Users\someone\Documents", false),
    ("settings.json", r"C:\Users\someone\projects\one", false),
    ("notes.txt", r"C:\Users\someone\Desktop", false),
    ("recording 12.mp4", r"C:\Users\someone\Videos", false),
    ("photos", r"C:\Users\someone\Pictures", true),
    ("window.rs", r"C:\Users\someone\projects\one\src", false),
    ("mouse.svg", r"C:\Users\someone\projects\one\res", false),
    ("my files", r"C:\Users\someone\Documents", true),
    ("sound.wav", r"C:\Users\someone\Music", false),
];
const PLACES: &[&str] = &["someone", "Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos", "Windows (C:)", "Work (D:)"];

pub fn pc() -> State {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: false, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let more = (0..260).map(|i| format!("{} {} {i}", ["Harbour", "Lantern", "Orchard", "Quartz", "Meadow"][i % 5], ["Tools", "Player", "Launcher", "Manual", "Editor", "Viewer", "Setup"][i % 7]));
    st.apps = APPS.iter().map(|a| a.to_string()).chain(more).map(|n| App { id: format!("id.{n}"), name: n, ..Default::default() }).collect();
    st.taskbar_pins = ["File Explorer", "Google Chrome", "Terminal"].map(|n| format!("id.{n}")).to_vec();
    st.tasks = st.taskbar_pins.iter().map(|id| smooth_core::tasks::Task { id: id.clone(), windows: vec![], pinned: true }).collect();
    let all: Vec<_> = MODULES.iter().map(|t| mantel_protocol::Manifest::read(t).unwrap().0).collect();
    st.ext.hear(News::On(all.iter().map(|m| (m.id.clone(), m.name.clone())).collect()));
    let states: serde_json::Map<_, _> = all.iter().map(|m| (m.id.clone(), serde_json::json!({ "state": "on", "name": m.name, "version": m.version }))).collect();
    st.ext.hear(News::Installed(installed(&states.into())));
    for m in all {
        st.ext.hear(News::Listed(m.id.clone(), Listed::of(&m)));
        st.ext.hear(News::Settings(m.id.clone(), m.settings));
        st.ext.hear(News::Values(m.id, serde_json::json!({})));
    }
    for (id, title, setup) in [("pointers", "Mouse pointers", false), ("miniplayer", "Set up the mini player", true), ("discord", "Set up Discord", true)] {
        let line = serde_json::json!({ "l": { "item": "menu_line", "title": title, "action": { "command": "open" }, "setup": setup } });
        st.ext.hear(News::Items(id.into(), read(&line)));
    }
    st.join_modules();
    st
}
fn of_index(q: &str) -> Vec<files::Hit> {
    let fits = |n: &str| q.to_lowercase().split_whitespace().all(|w| n.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|p| p.starts_with(w)));
    FILES.iter().filter(|f| q.len() > 1 && fits(f.0)).take(8).map(|f| files::Hit { name: f.0.into(), path: format!(r"{}\{}", f.1, f.0), folder: f.2 }).collect()
}
/// What the module for files answers.
fn of_places(q: &str) -> Vec<smooth_core::ext::item::Row> {
    let q = q.to_lowercase();
    let row = |t: &str| serde_json::json!({ "id": t, "title": t, "action": { "command": "open", "input": { "folder": t } } });
    let all: Vec<_> = PLACES.iter().filter(|p| q.len() > 1 && p.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&q))).map(|p| row(p)).collect();
    smooth_core::ext::found(&serde_json::json!({ "results": all }))
}
const USUAL: &[&str] = &[
    "files",
    "file",
    "folder",
    "folders",
    "explorer",
    "file explorer",
    "my files",
    "mantel files",
    "fi",
    "ex",
    "notepad",
    "note",
    "word",
    "chrome",
    "code",
    "calc",
    "term",
    "steam",
    "discord",
    "settings",
    "sound",
    "wifi",
    "display",
    "mouse",
    "record",
    "screenshot",
    "pictures",
    "youtube",
    "window",
    "arrange",
    "downloads",
    "docu",
    "invoice",
    "report",
    "clock",
    "task",
    "update",
    "phone",
    "library",
    "photos",
    "printer",
    "bluetooth",
];

/// All of it as it comes: first what is known, then what the index and the module say.
fn ask(st: &mut State, q: &str) -> Vec<(String, String)> {
    (st.near, st.within, st.results) = (vec![], vec![], vec![]);
    st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new(q));
    typed(st);
    st.looking.begin(true, ["files".to_string()]);
    files(st, Answer { query: q.into(), hits: of_index(q), within: false, last: true, index: Default::default() });
    found(st, "files", of_places(q));
    st.results.iter().take(crate::views::start::ROWS).map(|h| (h.title.clone(), h.kind.to_string())).collect()
}

#[test]
fn everyday_words_find_what_they_found() {
    let mut st = pc();
    for q in USUAL {
        println!("{q:<14}| {}", ask(&mut st, q).iter().map(|(t, k)| format!("{t} [{k}]")).collect::<Vec<_>>().join(" | "));
    }
    let first = [
        ("fi", "File Explorer"),
        ("ex", "Excel"),
        ("notepad", "Notepad"),
        ("note", "Notepad"),
        ("word", "Word"),
        ("chrome", "Google Chrome"),
        ("code", "Visual Studio Code"),
        ("calc", "Calculator"),
        ("term", "Terminal"),
        ("steam", "Steam"),
        ("discord", "Discord"),
        ("settings", "Settings"),
        ("sound", "Sound"),
        ("wifi", "Wi-Fi"),
        ("display", "Display"),
        ("mouse", "Mouse"),
        ("record", "Recording Studio Lite"),
        ("screenshot", "Screenshot"),
        ("pictures", "Pictures"),
        ("youtube", "youtube"),
        ("window", "Window Spy"),
        ("arrange", "Arrange the windows of this screen"),
        ("downloads", "Downloads"),
        ("docu", "Documents"),
        ("invoice", "invoice.xlsx"),
        ("report", "report.docx"),
        ("clock", "Clock"),
        ("task", "Task Manager"),
        ("update", "Windows Update"),
        ("phone", "Phone Link"),
        ("library", "Library"),
        ("photos", "Photos"),
        ("printer", "Printers and scanners"),
        ("bluetooth", "Bluetooth and devices"),
    ];
    for (q, title) in first {
        assert_eq!(ask(&mut st, q)[0].0, title, "{q}");
    }
}
#[test]
fn the_window_for_files_is_found_like_an_app() {
    let mut st = pc();
    let ours = ("Files".to_string(), "App".to_string());
    // Below the real one where that is called so, and never below a folder or a setting.
    for (q, at) in [("files", 0), ("file", 2), ("folder", 1), ("folders", 0), ("explorer", 1), ("file explorer", 1), ("my files", 0), ("mantel files", 0), ("Explor", 2), ("file ex", 1)] {
        let v = ask(&mut st, q);
        assert_eq!(v.iter().position(|r| *r == ours), Some(at), "{q}: {v:?}");
        assert_eq!(v.iter().filter(|r| r.0 == "Files").count(), 1, "{q}: once is enough");
        if q.to_lowercase().contains("ex") {
            assert_eq!(v[0].0, "File Explorer", "{q}");
        }
    }
    assert!(ask(&mut st, "folder").iter().filter(|r| r.1 == "Folder").count() >= 3, "the folders are still there");
    // Nothing that is done with the program of an app can be done with it.
    st.drafts.insert(Field::Search, smooth_core::edit::TextBox::new("my files"));
    typed(&mut st);
    let id = format!("{APP}files");
    assert!(matches!(&st.results[0].act, Act::Launch(a) if *a == id));
    assert!(place(&st, &id).is_none() && with_app(&st, &id)[0].is_empty());

    // Off: gone from the apps, but offered with its switch. Pinned, it keeps its name.
    st.ext.hear(News::Installed(installed(&serde_json::json!({ "files": { "state": "off", "name": "Files", "version": "1.0.0" } }))));
    assert!(st.join_modules() && st.app(&id).is_none());
    let v = ask(&mut st, "explorer");
    assert!(!v.contains(&ours) && v.iter().any(|r| r.0.contains("Files")), "{v:?}");
    st.taskbar_pins.push(id.clone());
    assert!(st.join_modules());
    assert_eq!((st.app(&id).unwrap().name.as_str(), st.app_name(&id).as_str()), ("Files", "Files"));
    assert!(!ask(&mut st, "explorer").contains(&ours));
}
