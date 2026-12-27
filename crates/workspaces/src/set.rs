//! What is kept: a set of windows with their places, and how each of them can be had again.
use crate::geom::{Area, Screen};
use crate::tiles::Tiles;
use serde::{Deserialize, Serialize};

pub const LONGEST: usize = 40;
/// How many shortcuts the manifest has.
pub const KEYS: u8 = 4;

/// How something is started.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum What {
    Program {
        path: String,
        #[serde(default)]
        args: Vec<String>,
        /// Where it starts.
        #[serde(default)]
        folder: Option<String>,
    },
    /// By the id of the app.
    Store {
        app: String,
    },
    Folder {
        path: String,
    },
    File {
        path: String,
    },
    Web {
        address: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Normal,
    Max,
    /// All of a screen, without a frame.
    Full,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Which of the screens of the set.
    pub screen: usize,
    /// What can be seen of it. If it is maximised or minimised, where it goes from there.
    pub area: Area,
    #[serde(default)]
    pub state: State,
    /// Minimised.
    #[serde(default)]
    pub hidden: bool,
}

/// Which program a window belongs to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    /// Of the file. Empty for something that was added by hand and may open in any program.
    #[serde(default)]
    pub path: String,
    /// The id of an app from the Store.
    #[serde(default)]
    pub app: Option<String>,
    /// What the window itself says it belongs to, such as one of several profiles of a browser.
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// For people.
    pub name: String,
    pub what: What,
    #[serde(default)]
    pub program: Program,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub title: String,
    /// None: it is opened and left where it comes up.
    #[serde(default)]
    pub place: Option<Place>,
    /// Added by hand.
    #[serde(default)]
    pub hand: bool,
    /// It ran as administrator: we can neither start nor move it.
    #[serde(default)]
    pub lofty: bool,
    /// What its window is called in [`Set::tiles`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<isize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Set {
    /// Never given twice.
    pub id: u64,
    pub name: String,
    /// Which of the shortcuts opens it, from 1.
    #[serde(default)]
    pub key: Option<u8>,
    pub screens: Vec<Screen>,
    /// The front one first.
    pub items: Vec<Item>,
    /// The screens on which windows were arranged beside and above each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<Tiles>,
}

/// What a program is like, as far as that matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// Brings its windows back by itself, so it is started once and never again for a second window.
    Restores,
    Browser,
    Terminal,
    /// Runs something else that only its command line knows. Alone it would open nothing useful.
    Host,
}

/// The name of the file, in small letters, without its end.
pub fn stem(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}
pub fn kind(path: &str) -> Kind {
    match stem(path).as_str() {
        "chrome" | "msedge" | "firefox" | "brave" | "vivaldi" | "opera" | "chromium" | "librewolf" | "zen" | "arc" | "chrome_proxy" | "msedge_proxy" | "brave_proxy" | "vivaldi_proxy" => Kind::Browser,
        "code" | "code - insiders" | "vscodium" | "cursor" | "windsurf" | "zed" | "sublime_text" => Kind::Restores,
        "windowsterminal" | "mintty" | "cmd" | "powershell" | "pwsh" | "alacritty" | "wezterm-gui" => Kind::Terminal,
        "java" | "javaw" | "python" | "pythonw" | "py" | "pyw" | "node" | "electron" | "dotnet" | "wscript" | "cscript" | "mshta" | "rundll32" | "msiexec" | "applicationframehost" | "conhost" => {
            Kind::Host
        }
        _ => Kind::Plain,
    }
}

/// The path without what an update changes in it, so that `app-1.0.9\Boat.exe` and `app-1.1.0\Boat.exe` are the same program.
pub fn steady(path: &str) -> String {
    let mut out = String::new();
    let low = path.replace('/', "\\").to_lowercase();
    let mut rest = low.as_str();
    while let Some(from) = rest.find(|c: char| c.is_ascii_digit()) {
        out.push_str(&rest[..from]);
        let run = &rest[from..];
        let to = run.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(run.len());
        // "7-zip" and "office16" keep their numbers. A version has a dot between two of them.
        let digits = run[..to].trim_end_matches('.');
        out.push_str(if digits.contains('.') { "#" } else { digits });
        out.push_str(&run[digits.len()..to]);
        rest = &run[to..];
    }
    out + rest
}

impl Item {
    pub fn kind(&self) -> Kind {
        match &self.what {
            // A page that was made an app of its own is a window like any other.
            What::Program { args, .. } if args.iter().any(|a| a.starts_with("--app-id=")) => Kind::Plain,
            What::Program { path, .. } => kind(path),
            _ => Kind::Plain,
        }
    }
    pub fn can_start(&self) -> bool {
        // What was written by hand is what the person wants.
        !self.lofty && (self.hand || self.kind() != Kind::Host)
    }
    /// A word that the title has if this is what is shown in the window: the name of a document or of a project.
    pub fn wants(&self) -> Option<String> {
        let named = |p: &str| {
            let name = p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(p).to_lowercase();
            (!name.is_empty()).then_some(name)
        };
        match &self.what {
            What::File { path } => named(path).map(|n| n.rsplit_once('.').map_or(n.clone(), |(a, _)| a.to_string())),
            What::Program { path, args, .. } if kind(path) != Kind::Terminal => {
                // What follows a switch may be anything, such as a folder for settings. Only of editors we know that it is not.
                let switch = |a: &str| kind(path) != Kind::Restores && a.starts_with(['-', '/']) && !a.contains(['=', ':']);
                let p = args.iter().enumerate().find(|(i, a)| is_path(a) && !(*i > 0 && switch(&args[i - 1])))?.1;
                // Many programs show the name of a document without its end.
                named(p).map(|n| n.rsplit_once('.').filter(|(a, _)| !a.is_empty()).map_or(n.clone(), |(a, _)| a.to_string()))
            }
            _ => None,
        }
    }
}

/// Whether a title has this name in it, and not only as a part of a longer word. Both in small letters.
pub fn says(title: &str, name: &str) -> bool {
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    !name.is_empty() && title.match_indices(name).any(|(i, _)| !letter(title[..i].chars().next_back()) && !letter(title[i + name.len()..].chars().next()))
}

/// On a drive of this computer. One in the network is not even looked at, because Windows would sign in there.
pub fn is_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}
/// Only pages, so nothing else can be started with an address. "example.com" is one too.
pub fn address(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.len() > 2000 || s.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
        return None;
    }
    let low = s.to_lowercase();
    if low.starts_with("https://") || low.starts_with("http://") {
        return (s.len() > low.find("//").unwrap_or(0) + 2).then(|| s.into());
    }
    let host = low.split(['/', '?', '#']).next().unwrap_or("");
    (host.contains('.') && !s.contains("://") && !host.contains([':', '\\', '@']) && !host.starts_with('.') && !host.ends_with('.')).then(|| format!("https://{s}"))
}

pub fn count(n: usize) -> String {
    if n == 1 {
        "1 window".into()
    } else {
        format!("{n} windows")
    }
}
impl Set {
    pub fn windows(&self) -> usize {
        self.items.iter().filter(|i| i.place.is_some()).count()
    }
    /// Such as "6 windows, 2 more".
    pub fn words(&self) -> String {
        let (n, more) = (self.windows(), self.items.iter().filter(|i| i.place.is_none()).count());
        match (n, more) {
            (0, m) => format!("{m} to open"),
            (n, 0) => count(n),
            (n, m) => format!("{}, {m} more", count(n)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_does_not_make_another_program_of_it() {
        assert_eq!(steady(r"C:\Apps\Boat\app-1.0.9190\Boat.exe"), steady(r"c:\apps\boat\app-1.1.0\boat.exe"));
        assert_ne!(steady(r"C:\Apps\7-Zip\7zFM.exe"), steady(r"C:\Apps\8-Zip\7zFM.exe"));
        assert_ne!(steady(r"C:\Office15\w.exe"), steady(r"C:\Office16\w.exe"));
        assert_eq!(steady(r"C:\a1.\b"), r"c:\a1.\b");
    }
    #[test]
    fn only_pages_are_addresses() {
        for (s, v) in [("example.com/a?b=c", Some("https://example.com/a?b=c")), ("http://127.0.0.1:80/", Some("http://127.0.0.1:80/")), (" https://example.com ", Some("https://example.com"))] {
            assert_eq!(address(s).as_deref(), v);
        }
        for s in ["", "boat", "file:///c:/a.exe", "ms-settings:display", r"C:\a.exe", r"\\there\a.exe", "javascript:alert(1)", "a b.com", "https://", "me@example.com", "x.com\"&calc"] {
            assert_eq!(address(s), None, "{s}");
        }
    }
    #[test]
    fn a_document_or_project_is_known_by_its_name() {
        let item = |what| Item { name: String::new(), what, program: Program::default(), class: String::new(), title: String::new(), place: None, hand: false, lofty: false, tile: None };
        let run = |path: &str, args: &[&str]| What::Program { path: path.into(), args: args.iter().map(|a| a.to_string()).collect(), folder: None };
        assert_eq!(item(run("Code.exe", &["-n", r"C:\Work\Harbour\"])).wants().as_deref(), Some("harbour"));
        assert_eq!(item(run("notepad.exe", &[r"C:\Work\List.final.txt"])).wants().as_deref(), Some("list.final"));
        assert_eq!(item(run("cmd.exe", &[r"C:\Work"])).wants(), None);
        assert_eq!(item(run("boat.exe", &["--data", r"C:\Work\Data"])).wants(), None, "its title would never say so");
        assert!(says("plan.pdf - reader", "plan") && says("* plan", "plan") && !says("planet - reader", "plan") && !says("webapp", "app"));
        assert_eq!(item(What::File { path: "C:/a/Plan.PDF".into() }).wants().as_deref(), Some("plan"));
        assert!(!item(run("java.exe", &[])).can_start() && item(run("boat.exe", &[])).can_start());
        assert!(Item { hand: true, ..item(run("python.exe", &[r"C:\a.py"])) }.can_start());
        assert_eq!(item(run("chrome.exe", &["--app-id=abc"])).kind(), Kind::Plain);
    }
}
