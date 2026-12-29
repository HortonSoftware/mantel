//! Which windows take part.
use crate::geom::Rect;
use std::sync::OnceLock;

/// What Windows says about a window at the top.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// `WS_THICKFRAME`: the person can change its size.
    pub sizable: bool,
    /// It has a title, or at least a button in a taskbar: `WS_CAPTION`, `WS_MINIMIZEBOX`, `WS_MAXIMIZEBOX`, `WS_EX_APPWINDOW`.
    pub ordinary: bool,
    /// `WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE`.
    pub tool: bool,
    /// `WS_EX_TOPMOST`, such as the mini player.
    pub topmost: bool,
    /// Belongs to another window, or has the frame or the class of a dialog.
    pub dialog: bool,
    /// `WS_EX_TRANSPARENT`: clicks go through it, as with the overlays of games, which cover the whole screen all the time.
    pub clear: bool,
    /// Of Windows itself: the desktop, the taskbar.
    pub shell: bool,
    /// We may not move it, because its program runs with more rights.
    pub above_us: bool,
    /// Without its ending, in small letters.
    pub program: String,
    pub maximised: bool,
    /// What one sees of it, and the screen it is on.
    pub place: Rect,
    pub screen: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Tile,
    /// It could, but the person has its program on the list.
    Listed,
    Never,
}

impl Facts {
    /// Over everything, the taskbar included. A maximised window does that too if there is no taskbar; only some games are maximised and
    /// have no frame.
    pub fn full(&self) -> bool {
        !(self.maximised && self.sizable) && !self.shell && !self.tool && !self.clear && self.place.covers(&self.screen)
    }
    pub fn kind(&self, floats: &[String]) -> Kind {
        if !self.sizable || !self.ordinary || self.tool || self.topmost || self.dialog || self.shell || self.above_us {
            Kind::Never
        } else if floats.contains(&self.program) {
            Kind::Listed
        } else {
            Kind::Tile
        }
    }
}

/// What is said about the class of a window in a line of `apps.txt`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Class<'a> {
    Any,
    Is(&'a str),
    Begins(&'a str),
    Has(&'a str),
}
/// One line: the program, if it says one, and the class.
type Line<'a> = (Option<&'a str>, Class<'a>);

/// None: it says nothing that we know.
fn line(text: &str) -> Option<Line<'_>> {
    let mut out = (None, Class::Any);
    for part in text.split('\t') {
        if let Some(exe) = part.strip_prefix("exe=") {
            out.0 = Some(exe);
            continue;
        }
        let class = part.strip_prefix("class")?;
        let what = class.get(1..).filter(|w| !w.is_empty())?;
        out.1 = match class.as_bytes()[0] {
            b'=' => Class::Is(what),
            b'^' => Class::Begins(what),
            b'*' => Class::Has(what),
            _ => return None,
        };
    }
    Some(out)
}
fn lines() -> impl Iterator<Item = &'static str> {
    include_str!("../apps.txt").lines().map(str::trim_end).filter(|l| !l.is_empty() && !l.starts_with('#'))
}
/// Whether a window of this program with this class is better not arranged by itself. The program without its ending, in small letters.
pub fn shy(program: &str, class: &str) -> bool {
    static ALL: OnceLock<Vec<Line>> = OnceLock::new();
    ALL.get_or_init(|| lines().filter_map(line).collect()).iter().any(|(exe, c)| {
        exe.is_none_or(|e| e == program)
            && match c {
                Class::Any => true,
                Class::Is(s) => class == *s,
                Class::Begins(s) => class.starts_with(s),
                Class::Has(s) => class.contains(s),
            }
    })
}

/// The list of the settings: names with commas, as people write them.
pub fn programs(text: &str) -> Vec<String> {
    text.split([',', ';', '\n']).map(program).filter(|s| !s.is_empty()).collect()
}
/// "C:\…\Notepad.exe" and "Notepad" are the same.
pub fn program(path: &str) -> String {
    let name = path.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().trim().to_lowercase();
    name.strip_suffix(".exe").map(String::from).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::rect;

    #[test]
    fn only_ordinary_windows_take_part() {
        let ok = Facts { sizable: true, ordinary: true, program: "notes".into(), place: rect(0, 0, 800, 600), screen: rect(0, 0, 1920, 1080), ..Facts::default() };
        assert_eq!(ok.kind(&[]), Kind::Tile);
        assert_eq!(ok.kind(&programs("Paint, C:\\Apps\\Notes.EXE")), Kind::Listed);
        let never: [fn(&mut Facts); 7] = [|f| f.sizable = false, |f| f.ordinary = false, |f| f.tool = true, |f| f.topmost = true, |f| f.dialog = true, |f| f.shell = true, |f| f.above_us = true];
        for change in never {
            let mut f = ok.clone();
            change(&mut f);
            assert_eq!(f.kind(&programs("notes")), Kind::Never, "{f:?}");
        }
    }
    #[test]
    fn a_game_is_full_and_a_maximised_window_is_not() {
        let screen = rect(0, 0, 1920, 1080);
        let f = Facts { place: screen, screen, ..Facts::default() };
        assert!(f.full());
        assert!(Facts { maximised: true, ..f.clone() }.full(), "without a frame");
        assert!(!Facts { maximised: true, sizable: true, ..f.clone() }.full() && !Facts { shell: true, ..f.clone() }.full());
        assert!(!Facts { clear: true, ..f.clone() }.full() && !Facts { tool: true, ..f.clone() }.full(), "the overlay of a game");
        assert!(!Facts { place: rect(0, 40, 1920, 1040), ..f }.full());
    }
    #[test]
    fn every_line_of_the_list_of_apps_says_something() {
        let bad: Vec<&str> = lines().filter(|l| line(l).is_none_or(|l| l == (None, Class::Any))).collect();
        assert!(bad.is_empty() && lines().count() > 100, "{bad:?}");
        assert_eq!(line("exe=a b\tclass^Afx:"), Some((Some("a b"), Class::Begins("Afx:"))));
        assert_eq!((line("title=x"), line("class~x"), line("class="), line("class")), (None, None, None, None));
    }
    #[test]
    fn some_windows_are_better_not_arranged() {
        assert!(shy("steamwebhelper", "SDL_app"), "the windows of Steam are not those of steam.exe");
        assert!(shy("mspaint", "MSPaintApp") && shy("calculatorapp", "ApplicationFrameWindow"), "by the program alone");
        // All of it has to be so.
        assert!(shy("explorer", "CabinetWClass") && !shy("explorer", "Other") && !shy("other", "CabinetWClass"));
        assert!(shy("any", "MsoSplash") && !shy("any", "MsoSplash2"), "the same");
        assert!(shy("any", "TWizardForm.UnicodeClass") && !shy("any", "My TWizardForm"), "begins with it");
        assert!(shy("acad", "My Afx:0040") && !shy("any", "My Afx:0040"), "has it in it");
        assert!(!shy("notepad", "Notepad") && !shy("", ""));
    }
    #[test]
    fn the_list_is_read_as_people_write_it() {
        assert_eq!(programs(" Paint.exe,, \"Calc\" ;C:/x/Music Box.exe\n"), ["paint", "calc", "music box"]);
        assert!(programs(" ").is_empty());
    }
}
