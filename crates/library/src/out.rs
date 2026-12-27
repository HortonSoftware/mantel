//! What leaves the window for other programs: files on the clipboard, files pulled out with the mouse, and videos to be played.
use mantel_kit::out;
use mantel_kit::window::Handle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{CF_HDROP, DROPEFFECT_COPY};
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

pub fn copy(owner: Handle, paths: &[PathBuf]) -> Result<()> {
    out::put(owner, CF_HDROP, &out::dropped(paths))
}

/// The files as Explorer would hand them over, with all the forms that programs ask for. Those that are gone are left out.
pub fn data(paths: &[PathBuf]) -> Result<IDataObject> {
    struct Ids(Vec<*const ITEMIDLIST>);
    impl Drop for Ids {
        fn drop(&mut self) {
            self.0.iter().for_each(|p| unsafe { CoTaskMemFree(Some(*p as _)) });
        }
    }
    // SAFETY: each list is freed once, after the array has made copies.
    unsafe {
        let mut ids = Ids(vec![]);
        for p in paths {
            let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
            if SHParseDisplayName(&HSTRING::from(p.as_path()), None, &mut id, 0, None).is_ok() && !id.is_null() {
                ids.0.push(id);
            }
        }
        SHCreateShellItemArrayFromIDLists(&ids.0)?.BindToHandler(None, &BHID_DataObject)
    }
}

/// Lasts until the person lets go. They are only ever copied: the files belong to their module.
pub fn drag(window: HWND, paths: &[PathBuf]) -> Result<()> {
    out::drag(window, DROPEFFECT_COPY, || data(paths))
}

/// Only what is known to be a video is handed to Windows to open. Anything else could be a program.
pub fn plays(path: &Path) -> bool {
    let end = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "gif"].contains(&end.as_str()) && mantel_protocol::files::on_drive(path)
}
/// In the program that the person has chosen for videos. It must not end with this module.
pub fn play(path: &Path) -> std::io::Result<()> {
    if !plays(path) || !path.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    std::process::Command::new("explorer.exe").raw_arg(format!("\"{}\"", path.display())).creation_flags(CREATE_BREAKAWAY_FROM_JOB.0).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::{OleInitialize, ReleaseStgMedium};

    #[test]
    fn files_pulled_out_are_the_files_themselves() {
        let folder = std::env::temp_dir().join(format!("mantel-library-test-out-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let paths: Vec<PathBuf> = ["one.png", "zw\u{f6}lf.mp4"].iter().map(|n| folder.join(n)).collect();
        paths.iter().for_each(|p| std::fs::write(p, "x").unwrap());
        let gone = folder.join("gone.png");
        let got = unsafe {
            OleInitialize(None).unwrap();
            let d = data(&[paths[0].clone(), gone, paths[1].clone()]).unwrap();
            let f = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
            let mut m = d.GetData(&f).unwrap();
            let drop_ = HDROP(m.u.hGlobal.0);
            let n = DragQueryFileW(drop_, u32::MAX, None);
            let names: Vec<PathBuf> = (0..n)
                .map(|i| {
                    let mut b = [0; 600];
                    let n = DragQueryFileW(drop_, i, Some(&mut b));
                    String::from_utf16_lossy(&b[..n as usize]).into()
                })
                .collect();
            // What is put on the clipboard is read by the same function.
            let bytes = out::dropped(&names);
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(h) as *mut u8, bytes.len());
            let _ = GlobalUnlock(h);
            assert_eq!(DragQueryFileW(HDROP(h.0), u32::MAX, None), 2);
            let _ = GlobalFree(Some(h));
            ReleaseStgMedium(&mut m);
            names
        };
        let long = |p: &PathBuf| std::fs::canonicalize(p).unwrap();
        assert_eq!(got.iter().map(long).collect::<Vec<_>>(), paths.iter().map(long).collect::<Vec<_>>());
        assert!(data(&[folder.join("gone.png")]).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn only_videos_are_opened() {
        assert!(plays(Path::new(r"C:\a\b.MP4")));
        for no in [r"C:\a\b.exe", r"C:\a\b.lnk", r"C:\a\b", r"\\host\share\b.mp4", "b.mp4"] {
            assert!(!plays(Path::new(no)), "{no}");
        }
    }
}
