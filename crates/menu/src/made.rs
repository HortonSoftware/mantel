//! A handler of menus for the tests that does what handlers do at their worst. The names of the files say what: "hang", "crash" or
//! "slow", and for the menu under "New" "stuck" or "late".
use crate::pidl::What;
use std::path::PathBuf;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::{MSAAMENUINFO, MSAA_MENU_SIG};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[implement(IContextMenu3)]
struct Made {
    folder: PathBuf,
    first: String,
}
pub(crate) fn handler(what: &What) -> IContextMenu {
    let first = what.paths().first().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let m: IContextMenu3 = Made { folder: what.folder.path().unwrap_or_default(), first }.into();
    m.cast().expect("it is one")
}
const VERBS: [&str; 9] = ["open", "cut", "", "new", "newfolder", "drawn", "off", "gone", "words"];
const WORDS: PCWSTR = w!("Painted words");

impl IContextMenu_Impl for Made_Impl {
    fn QueryContextMenu(&self, menu: HMENU, _: u32, first: u32, _: u32, flags: u32) -> HRESULT {
        match self.first.as_str() {
            "hang" => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            "crash" => std::process::abort(),
            "slow" => std::thread::sleep(Duration::from_millis(700)),
            _ => {}
        }
        // SAFETY: the menu is the one we were given.
        unsafe {
            let sub = CreatePopupMenu().unwrap_or_default();
            let _ = AppendMenuW(menu, MF_STRING, first as usize, w!("&Open\tEnter"));
            let _ = SetMenuDefaultItem(menu, first, 0);
            let _ = AppendMenuW(menu, MF_STRING, first as usize + 1, w!("Cu&t"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Ne&w"));
            let _ = SetMenuItemInfoW(menu, 3, true, &MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_ID, wID: first + 3, ..Default::default() });
            let _ = AppendMenuW(menu, MF_OWNERDRAW, first as usize + 5, PCWSTR(5 as _));
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, first as usize + 6, w!("Off"));
            let said = MSAAMENUINFO { dwMSAASignature: MSAA_MENU_SIG as u32, cchWText: WORDS.len() as u32, pszWText: PWSTR(WORDS.0 as _) };
            // It has to last as long as the menu, which nobody tells us.
            let _ = AppendMenuW(menu, MF_OWNERDRAW, first as usize + 8, PCWSTR(Box::into_raw(Box::new(said)) as _));
            if flags & CMF_EXTENDEDVERBS != 0 {
                let _ = AppendMenuW(menu, MF_STRING, first as usize + 7, w!("Only with Shift"));
            }
        }
        HRESULT(9)
    }
    fn InvokeCommand(&self, c: *const CMINVOKECOMMANDINFO) -> Result<()> {
        // SAFETY: the structure of the caller; a small number stands for the entry.
        let id = unsafe { (*c).lpVerb.0 as usize };
        let _ = std::fs::write(self.folder.join("invoked.log"), VERBS.get(id).copied().unwrap_or("?"));
        if VERBS.get(id) == Some(&"newfolder") {
            std::fs::create_dir(self.folder.join("New folder"))?;
        }
        Ok(())
    }
    fn GetCommandString(&self, id: usize, kind: u32, _: *const u32, name: PSTR, room: u32) -> Result<()> {
        let v = VERBS.get(id).filter(|v| !v.is_empty() && kind == GCS_VERBW && room > 20).ok_or(E_INVALIDARG)?;
        for (i, c) in v.encode_utf16().chain([0]).enumerate() {
            // SAFETY: there is room for more than the longest one.
            unsafe { *(name.0 as *mut u16).add(i) = c };
        }
        Ok(())
    }
}
impl IContextMenu2_Impl for Made_Impl {
    fn HandleMenuMsg(&self, m: u32, w: WPARAM, l: LPARAM) -> Result<()> {
        self.HandleMenuMsg2(m, w, l, std::ptr::null_mut())
    }
}
impl IContextMenu3_Impl for Made_Impl {
    fn HandleMenuMsg2(&self, m: u32, w: WPARAM, l: LPARAM, _: *mut LRESULT) -> Result<()> {
        // SAFETY: each message brings the structure that belongs to it.
        unsafe {
            match m {
                WM_INITMENUPOPUP if GetMenuItemCount(Some(HMENU(w.0 as _))) == 0 => {
                    match self.first.as_str() {
                        "stuck" => loop {
                            std::thread::sleep(Duration::from_secs(1));
                        },
                        "late" => std::thread::sleep(Duration::from_millis(700)),
                        _ => {}
                    }
                    // The number of the first one is always 1 here.
                    AppendMenuW(HMENU(w.0 as _), MF_STRING, 5, w!("&Folder"))?;
                }
                WM_MEASUREITEM => {
                    let i = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
                    (i.itemWidth, i.itemHeight) = (90, 20);
                }
                WM_DRAWITEM => {
                    let i = &*(l.0 as *const DRAWITEMSTRUCT);
                    let b = CreateSolidBrush(COLORREF(0x40a0ff));
                    FillRect(i.hDC, &RECT { left: 4, top: 4, right: 60, bottom: 16 }, b);
                    let _ = DeleteObject(b.into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}
