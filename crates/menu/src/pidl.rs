//! Names of things in the shell, as bytes that can go to another process, and what a menu is asked for.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_STREAM};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

pub(crate) fn to_hex(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    b.iter().flat_map(|b| [DIGITS[(b >> 4) as usize] as char, DIGITS[(b & 15) as usize] as char]).collect()
}
pub(crate) fn from_hex(s: &str) -> Option<Vec<u8>> {
    let v = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    b.len().is_multiple_of(2).then(|| b.chunks(2).map(|p| Some(v(p[0])? << 4 | v(p[1])?)).collect()).flatten()
}

/// An ITEMIDLIST: parts, each with its length in front, and two zeros at the end. The one with no parts is the desktop.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pidl(Vec<u8>);

impl Pidl {
    pub fn desktop() -> Pidl {
        Pidl(vec![0, 0])
    }
    /// `None` if the lengths do not add up. Whatever comes from another process goes through here.
    pub fn read(bytes: &[u8]) -> Option<Pidl> {
        let mut at = 0;
        loop {
            let n = u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as usize;
            match n {
                0 => return Some(Pidl(bytes[..at + 2].to_vec())),
                1 => return None,
                _ => at += n,
            }
        }
    }
    /// # Safety
    /// It is a list that ends.
    pub unsafe fn from_ptr(p: *const ITEMIDLIST) -> Option<Pidl> {
        if p.is_null() {
            return None;
        }
        // SAFETY: as promised by the caller; the size includes the end.
        unsafe { Self::read(std::slice::from_raw_parts(p as *const u8, ILGetSize(Some(p)) as usize)) }
    }
    /// Takes over one that Windows has made.
    unsafe fn taken(p: *mut ITEMIDLIST) -> Option<Pidl> {
        // SAFETY: made by the shell for us, and not used after this.
        unsafe {
            let it = Self::from_ptr(p);
            CoTaskMemFree(Some(p as _));
            it
        }
    }
    pub fn of(thing: &impl Interface) -> Option<Pidl> {
        // SAFETY: the pointer is taken over.
        unsafe { Self::taken(SHGetIDListFromObject(&thing.cast::<IUnknown>().ok()?).ok()?) }
    }
    pub fn parse(path: &str) -> Option<Pidl> {
        let mut p = std::ptr::null_mut();
        // SAFETY: the pointer is taken over.
        unsafe {
            SHParseDisplayName(&HSTRING::from(path), None, &mut p, 0, None).ok()?;
            Self::taken(p)
        }
    }
    pub fn ptr(&self) -> *const ITEMIDLIST {
        self.0.as_ptr() as _
    }
    pub fn is_desktop(&self) -> bool {
        self.0.len() == 2
    }
    /// What it lies in, and its own part.
    pub fn split(&self) -> Option<(Pidl, Pidl)> {
        let (mut at, mut last) = (0, None);
        loop {
            let n = u16::from_le_bytes([self.0[at], self.0[at + 1]]) as usize;
            if n == 0 {
                break;
            }
            last = Some(at);
            at += n;
        }
        let at = last?;
        let mut front = self.0[..at].to_vec();
        front.extend([0, 0]);
        Some((Pidl(front), Pidl(self.0[at..].to_vec())))
    }
    pub fn join(&self, child: &Pidl) -> Pidl {
        let mut all = self.0[..self.0.len() - 2].to_vec();
        all.extend(&child.0);
        Pidl(all)
    }
    pub fn item(&self) -> Result<IShellItem> {
        // SAFETY: the list lives through the call.
        unsafe { SHCreateItemFromIDList(self.ptr()) }
    }
    /// Its path, if it has one.
    pub fn path(&self) -> Option<PathBuf> {
        name(&self.item().ok()?, SIGDN_FILESYSPATH).map(PathBuf::from)
    }
}
pub(crate) fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: the text is ours to free.
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
impl Serialize for Pidl {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&to_hex(&self.0))
    }
}
impl<'de> Deserialize<'de> for Pidl {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        from_hex(&String::deserialize(d)?).and_then(|b| Pidl::read(&b)).ok_or_else(|| serde::de::Error::custom("not a list"))
    }
}

/// What a menu is for: some items of one folder, or the folder itself if there are none.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct What {
    pub folder: Pidl,
    /// Each as seen from the folder.
    pub items: Vec<Pidl>,
}
impl What {
    pub fn background(folder: Pidl) -> What {
        What { folder, items: vec![] }
    }
    /// `None` without any, or if they do not all lie in the same folder.
    pub fn items(all: &[Pidl]) -> Option<What> {
        let mut parts = all.iter().map(Pidl::split);
        let (folder, first) = parts.next()??;
        let mut items = vec![first];
        for p in parts {
            let (f, i) = p?;
            // The same folder can be written down in more than one way.
            // SAFETY: both lists live through the call.
            if f != folder && !unsafe { ILIsEqual(f.ptr(), folder.ptr()) }.as_bool() {
                return None;
            }
            items.push(i);
        }
        Some(What { folder, items })
    }
    /// The format that the shell calls "Shell IDList Array": a count, places, and the lists at these places, the folder first.
    pub fn read_array(b: &[u8]) -> Option<What> {
        let word = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
        let count = word(0)?;
        let list = |i: usize| Pidl::read(b.get(word(4 + 4 * i)?..)?);
        (count <= b.len() / 4).then(|| Some(What { folder: list(0)?, items: (1..=count).map(list).collect::<Option<_>>()? }))?
    }
    /// There are some, and all of them are files. The folder knows that by their lists, so no disk is asked.
    pub fn only_files(&self) -> bool {
        // A zip file is a folder, too, but no folder has a stream.
        let wanted = (SFGAO_STREAM | SFGAO_FILESYSTEM).0;
        // SAFETY: the lists live through the calls.
        let folder: Result<IShellFolder> = unsafe {
            if self.folder.is_desktop() {
                SHGetDesktopFolder()
            } else {
                SHBindToObject(None, self.folder.ptr(), None)
            }
        };
        let Ok(folder) = folder else { return false };
        // One by one: of several at once Windows never says that they have streams.
        let file = |i: &Pidl| {
            let mut a = wanted;
            // SAFETY: as above.
            unsafe { folder.GetAttributesOf(&[i.ptr()], &mut a) }.is_ok_and(|_| a & wanted == wanted)
        };
        !self.items.is_empty() && self.items.iter().all(file)
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        if self.items.is_empty() {
            return self.folder.path().into_iter().collect();
        }
        self.items.iter().filter_map(|i| self.folder.join(i).path()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(parts: &[&[u8]]) -> Pidl {
        let mut b = vec![];
        for p in parts {
            b.extend((p.len() as u16 + 2).to_le_bytes());
            b.extend(*p);
        }
        b.extend([0, 0]);
        Pidl::read(&b).unwrap()
    }

    #[test]
    fn lists_are_split_and_joined() {
        let boat = list(&[b"home", b"harbour", b"boat"]);
        let (folder, child) = boat.split().unwrap();
        assert_eq!((folder.clone(), child.clone()), (list(&[b"home", b"harbour"]), list(&[b"boat"])));
        assert_eq!(folder.join(&child), boat);
        assert_eq!(Pidl::desktop().split(), None);
        assert_eq!(Pidl::desktop().join(&child), child);
        let text = serde_json::to_string(&boat).unwrap();
        assert_eq!(serde_json::from_str::<Pidl>(&text).unwrap(), boat);
    }
    #[test]
    fn broken_lists_are_refused() {
        for b in [&[][..], &[5], &[1, 0, 0, 0], &[9, 0, 1, 0, 0], &[3, 0, 7]] {
            assert_eq!(Pidl::read(b), None, "{b:?}");
        }
        assert!(serde_json::from_str::<Pidl>("\"zz\"").is_err() && serde_json::from_str::<Pidl>("\"000\"").is_err());
    }
    #[test]
    fn only_items_of_one_folder_share_a_menu() {
        let (a, b, c) = (list(&[b"home", b"a"]), list(&[b"home", b"b"]), list(&[b"away", b"c"]));
        assert_eq!(What::items(&[a.clone(), b]).unwrap().items.len(), 2);
        assert_eq!(What::items(&[a, c]), None);
        assert_eq!(What::items(&[]), None);
    }
    #[test]
    fn the_array_of_the_shell_is_read_carefully() {
        let (folder, one, two) = (list(&[b"home"]), list(&[b"a"]), list(&[b"bb"]));
        let mut b = 2u32.to_le_bytes().to_vec();
        let mut at = 16u32;
        for l in [&folder, &one, &two] {
            b.extend(at.to_le_bytes());
            at += l.0.len() as u32;
        }
        [&folder, &one, &two].iter().for_each(|l| b.extend(&l.0));
        assert_eq!(What::read_array(&b), Some(What { folder, items: vec![one, two] }));
        for cut in 0..b.len() {
            assert_eq!(What::read_array(&b[..cut]), None, "{cut}");
        }
        b[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(What::read_array(&b), None);
    }
}
