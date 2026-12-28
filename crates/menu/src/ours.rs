//! Our own few entries. In the menu of a folder the ones for its view are among them, because outside of Explorer nobody else brings them.
use crate::order::{Own, OwnLine, Spot};
use windows::core::GUID;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::*;

/// How a folder can look: name, mode, size of the pictures, and whether the desktop can look so.
pub const LOOKS: [(&str, FOLDERVIEWMODE, i32); 8] = [
    ("Extra large icons", FVM_ICON, 256),
    ("Large icons", FVM_ICON, 96),
    ("Medium icons", FVM_ICON, 48),
    ("Small icons", FVM_SMALLICON, 16),
    ("List", FVM_LIST, 16),
    ("Details", FVM_DETAILS, 16),
    ("Tiles", FVM_TILE, 48),
    ("Content", FVM_CONTENT, 32),
];
/// The desktop only has pictures, and its small ones are larger.
pub const DESK_LOOKS: [(usize, i32); 3] = [(1, 96), (2, 48), (3, 32)];
const STORAGE: GUID = GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac);
pub const SORTS: [(&str, PROPERTYKEY); 4] = [
    ("Name", PROPERTYKEY { fmtid: STORAGE, pid: 10 }),
    ("Date modified", PROPERTYKEY { fmtid: STORAGE, pid: 14 }),
    ("Type", PROPERTYKEY { fmtid: STORAGE, pid: 4 }),
    ("Size", PROPERTYKEY { fmtid: STORAGE, pid: 12 }),
];
/// Name, bit, and whether it is on without the bit.
pub const FLAGS: [(&str, FOLDERFLAGS, bool); 3] = [("Auto arrange icons", FWF_AUTOARRANGE, false), ("Align icons to grid", FWF_SNAPTOGRID, false), ("Show desktop icons", FWF_NOICONS, true)];

/// How the view of a folder is now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Looks {
    pub desktop: bool,
    pub look: Option<usize>,
    /// Which one, and whether the last comes first.
    pub sort: Option<(usize, bool)>,
    pub flags: [bool; 3],
}
/// What there is to say about the things that were clicked on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Things {
    /// 0 for the folder itself.
    pub items: usize,
    /// They have a place on a disk.
    pub real: bool,
    /// One folder.
    pub folder: bool,
    /// Send Files is there.
    pub send: bool,
    /// These are files, and a phone is there that takes them.
    pub phone: bool,
}

pub fn lines(t: Things, view: Option<Looks>) -> Vec<OwnLine> {
    let mut out = vec![];
    let mut add = |own, text, glyph, spot| out.push(OwnLine::new(own, text, glyph, spot));
    if t.items == 0 && t.real {
        add(Own::NewFolder, "New folder", "folder", Spot::Quick);
    }
    if let Some(v) = view.filter(|_| t.items == 0) {
        out.push(OwnLine::new(Own::Refresh, "Refresh", "refresh", Spot::Quick));
        let line = |own, text: &str, chosen, apart| OwnLine { chosen, apart, ..OwnLine::new(own, text, "", Spot::Middle) };
        let mut kids: Vec<OwnLine> = if v.desktop {
            DESK_LOOKS.iter().map(|(i, _)| line(Own::Look(*i), LOOKS[*i].0, v.look == Some(*i), false)).collect()
        } else {
            LOOKS.iter().enumerate().map(|(i, l)| line(Own::Look(i), l.0, v.look == Some(i), false)).collect()
        };
        if v.desktop {
            kids.extend(FLAGS.iter().enumerate().map(|(i, f)| line(Own::Flag(i), f.0, v.flags[i], i == 0)));
        }
        out.push(OwnLine { kids, ..OwnLine::new(Own::Group, "View", "show", Spot::First) });
        let mut kids: Vec<OwnLine> = SORTS.iter().enumerate().map(|(i, s)| line(Own::Sort(i), s.0, v.sort.is_some_and(|s| s.0 == i), false)).collect();
        if let Some((_, down)) = v.sort {
            kids.extend([(false, "Ascending"), (true, "Descending")].map(|(d, n)| line(Own::Descending(d), n, d == down, !d)));
        }
        out.push(OwnLine { kids, ..OwnLine::new(Own::Group, "Sort by", "filter", Spot::First) });
        if v.desktop {
            out.push(OwnLine::new(Own::Display, "Display settings", "screen", Spot::Last));
            out.push(OwnLine::new(Own::Personalise, "Personalise", "brush", Spot::Last));
        }
    }
    let mut add = |own, text, glyph| out.push(OwnLine::new(own, text, glyph, Spot::Middle));
    if t.real {
        if t.send && t.items > 0 {
            add(Own::Send, "Send with Send Files", "send");
        }
        if t.phone && t.items > 0 {
            add(Own::ToPhone, "Send to phone", "phone");
        }
        if t.items == 0 || t.folder {
            add(Own::Terminal, "Open in terminal", "window");
        }
        add(Own::CopyPath, "Copy path", "copy");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(t: Things, v: Option<Looks>) -> Vec<String> {
        lines(t, v).into_iter().map(|l| l.text).collect()
    }
    #[test]
    fn our_own_entries_are_there_when_they_can_do_something() {
        let file = Things { items: 1, real: true, ..Things::default() };
        assert_eq!(all(file, Some(Looks::default())), ["Copy path"]);
        assert_eq!(all(Things { send: true, folder: true, ..file }, None), ["Send with Send Files", "Open in terminal", "Copy path"]);
        assert_eq!(all(Things { send: true, phone: true, ..file }, None), ["Send with Send Files", "Send to phone", "Copy path"]);
        assert!(all(Things { real: false, send: true, phone: true, ..file }, None).is_empty(), "the bin has no path");
        assert_eq!(all(Things { items: 0, ..file }, None), ["New folder", "Open in terminal", "Copy path"], "without a view there is nothing to sort");
    }
    #[test]
    fn the_view_shows_how_it_is() {
        let folder = Things { items: 0, real: true, ..Things::default() };
        let of = |v: Looks, name: &str| lines(folder, Some(v)).into_iter().find(|l| l.text == name).unwrap().kids;
        let chosen = |k: &[OwnLine]| k.iter().filter(|k| k.chosen).map(|k| k.text.clone()).collect::<Vec<_>>();
        let v = Looks { look: Some(5), sort: Some((1, true)), ..Looks::default() };
        assert_eq!((chosen(&of(v, "View")), of(v, "View").len()), (vec!["Details".to_string()], 8));
        assert_eq!(chosen(&of(v, "Sort by")), ["Date modified", "Descending"]);
        let v = Looks { desktop: true, look: Some(2), flags: [false, true, true], sort: None };
        assert_eq!(chosen(&of(v, "View")), ["Medium icons", "Align icons to grid", "Show desktop icons"]);
        assert_eq!(of(v, "View").len(), 6);
        assert_eq!(of(v, "Sort by").len(), 4);
        assert!(all(folder, Some(v)).contains(&"Display settings".to_string()));
    }
}
