//! Paths as people write and read them.
use crate::seen::{Place, Shortcut};
use crate::words::plain;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// Where the known folders and drives are.
pub const START: &str = "This PC";

/// The way to a folder: each part with its name, the drive or the share first. A drive has the name it has among the places.
pub fn crumbs(path: &Path, known: &[Shortcut]) -> Vec<(String, PathBuf)> {
    let (mut out, mut at) = (vec![], PathBuf::new());
    for c in path.components() {
        at.push(c.as_os_str());
        match c {
            Component::Prefix(_) => {}
            Component::RootDir => {
                let own = known.iter().find(|s| same_path(&s.path, &at)).map(|s| s.name.clone());
                let name = own.unwrap_or_else(|| plain(at.as_os_str()).trim_end_matches('\\').to_string());
                out.push((name, at.clone()));
            }
            _ => out.push((plain(c.as_os_str()), at.clone())),
        }
    }
    out
}
pub fn name(place: &Place, known: &[Shortcut]) -> String {
    match place {
        Place::Start => START.into(),
        Place::Folder(p) => match p.file_name() {
            Some(n) => plain(n),
            None => crumbs(p, known).pop().map_or_else(|| plain(p.as_os_str()), |c| c.0),
        },
    }
}
/// Above a drive are all the places.
pub fn above(place: &Place) -> Option<Place> {
    match place {
        Place::Start => None,
        Place::Folder(p) => Some(p.parent().filter(|p| p.is_absolute()).map_or(Place::Start, |p| Place::Folder(p.into()))),
    }
}
/// Whether it says everything there is to know about where it is. A share needs the name of its computer.
pub fn whole(path: &Path) -> bool {
    path.is_absolute() && matches!(path.components().next(), Some(Component::Prefix(_)))
}

/// Large and small letters are the same in a path.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
/// The part of the path that Windows changes when a program hands it over as text, or nothing if it stays as it is. A dot or a space at
/// the end of a name goes, and then it is the path of another file.
pub fn changed(path: &Path) -> Option<OsString> {
    if std::path::absolute(path).is_ok_and(|p| p.as_os_str() == path.as_os_str()) {
        return None;
    }
    let odd = path.components().filter_map(|c| if let Component::Normal(n) = c { Some(n) } else { None }).find(|n| n.as_encoded_bytes().ends_with(b".") || n.as_encoded_bytes().ends_with(b" "));
    Some(odd.or(path.file_name()).unwrap_or(path.as_os_str()).to_owned())
}
/// The name of a computer alone, in which nothing can be listed.
pub fn no_share(text: &str) -> bool {
    let text = text.trim().trim_matches('"').replace('/', "\\");
    text.strip_prefix(r"\\").is_some_and(|r| !r.starts_with(['?', '.']) && r.split('\\').filter(|p| !p.is_empty()).count() < 2)
}

/// What somebody typed or pasted: maybe in quotes, with %variables%, with the slashes of the web, or from the folder that is open.
/// Nothing is looked up on a disk.
pub fn typed(text: &str, base: Option<&Path>, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let text = text.trim();
    let text = text.strip_prefix('"').unwrap_or(text);
    let text = text.strip_suffix('"').unwrap_or(text).trim();
    if text.is_empty() {
        return None;
    }
    let mut full = OsString::new();
    let mut rest = text;
    if let Some(r) = text.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with(['\\', '/'])) {
        full.push(var("USERPROFILE")?);
        rest = r;
    }
    while let Some(i) = rest.find('%') {
        full.push(rest[..i].replace('/', "\\"));
        let after = &rest[i + 1..];
        // A sign that stands for nothing is a part of the name.
        match after.find('%').and_then(|n| Some((n, var(&after[..n]).filter(|_| n > 0)?))) {
            Some((n, v)) => {
                full.push(v);
                rest = &after[n + 1..];
            }
            None => {
                full.push("%");
                rest = after;
            }
        }
    }
    full.push(rest.replace('/', "\\"));
    // "C:" is the folder in which some program happens to be on that drive. Nobody means that.
    if full.len() == 2 && full.as_encoded_bytes()[1] == b':' {
        full.push("\\");
    }
    // Windows would look for that on the drive at hand.
    if no_share(&full.to_string_lossy()) {
        return None;
    }
    let path = PathBuf::from(full);
    let path = if whole(&path) {
        path
    } else if path.as_os_str().as_encoded_bytes().contains(&b':') {
        // An address of the web, or a word that only Explorer knows.
        return None;
    } else {
        base?.join(path)
    };
    // Takes out "..", which is a matter of words alone.
    let path = std::path::absolute(path).ok().filter(|p| whole(p))?;
    Some(path.components().collect())
}
pub fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}
pub fn ending(name: &OsStr) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seen::Sign;

    fn var(name: &str) -> Option<OsString> {
        match name.to_uppercase().as_str() {
            "USERPROFILE" => Some(r"C:\Users\someone".into()),
            "WORK" => Some(r"D:\Work".into()),
            _ => None,
        }
    }

    #[test]
    fn paths_are_understood_as_people_write_them() {
        let base = Path::new(r"C:\Harbour\Boats");
        let t = |s: &str| typed(s, Some(base), &var).map(|p| p.to_string_lossy().into_owned());
        for (from, to) in [
            (r"C:\Harbour", r"C:\Harbour"),
            (r#"  "C:\Two words\a b"  "#, r"C:\Two words\a b"),
            (r"C:\Harbour\", r"C:\Harbour"),
            ("C:", r"C:\"),
            ("c:/harbour/sail", r"c:\harbour\sail"),
            (r"%WORK%\plans", r"D:\Work\plans"),
            (r"%userprofile%", r"C:\Users\someone"),
            (r"D:\100%\of%nothing%", r"D:\100%\of%nothing%"),
            ("~", r"C:\Users\someone"),
            ("~/Music", r"C:\Users\someone\Music"),
            (r"C:\a\..\b\.\c", r"C:\b\c"),
            ("sails", r"C:\Harbour\Boats\sails"),
            ("..", r"C:\Harbour"),
            (r"\Windows", r"C:\Windows"),
            (r"\\server\share\x", r"\\server\share\x"),
        ] {
            assert_eq!(t(from).as_deref(), Some(to), "{from}");
        }
        for no in ["", "  ", "\"\"", r"\\server", r"\\server\", "//server", "https://example.com/a", "shell:startup"] {
            assert_eq!(t(no), None, "{no}");
        }
        assert_eq!(typed("sails", None, &var), None, "from where?");
    }
    #[test]
    fn names_that_windows_would_change_are_known() {
        let c = |s: &str| changed(Path::new(s)).map(|n| n.to_string_lossy().into_owned());
        for same in [r"C:\", r"C:\Harbour\boat.txt", r"C:\Harbour\.secret", r"C:\a b\c", r"\\server\share\x"] {
            assert_eq!(c(same), None, "{same}");
        }
        for (path, name) in [(r"C:\Harbour\boat.txt.", "boat.txt."), (r"C:\Harbour\boat.txt ", "boat.txt "), (r"C:\Harbour\tools.\x.txt", "tools."), (r"\\server\share\x.", "x.")] {
            assert_eq!(c(path).as_deref(), Some(name), "{path}");
        }
        assert!(same_path(Path::new(r"c:\harbour"), Path::new(r"C:\Harbour")));
    }
    #[test]
    fn the_way_to_a_folder_has_names() {
        let known = [Shortcut { name: "Windows (C:)".into(), path: r"C:\".into(), sign: Sign::Drive, room: None }];
        let c = crumbs(Path::new(r"C:\Harbour\Boats"), &known);
        assert_eq!(c.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Windows (C:)", "Harbour", "Boats"]);
        assert_eq!(c.iter().map(|c| c.1.to_str().unwrap()).collect::<Vec<_>>(), [r"C:\", r"C:\Harbour", r"C:\Harbour\Boats"]);
        let c = crumbs(Path::new(r"\\server\share\x"), &[]);
        assert_eq!((c.len(), c[0].0.as_str(), c[1].0.as_str()), (2, r"\\server\share", "x"));
        let up = |s: &str| above(&Place::Folder(s.into()));
        assert_eq!(up(r"C:\Harbour"), Some(Place::Folder(r"C:\".into())));
        assert_eq!((up(r"C:\"), up(r"\\server\share\"), above(&Place::Start)), (Some(Place::Start), Some(Place::Start), None));
        assert_eq!((name(&Place::Folder(r"D:\".into()), &known), name(&Place::Folder(r"C:\".into()), &known)), ("D:".into(), "Windows (C:)".into()));
    }
}
