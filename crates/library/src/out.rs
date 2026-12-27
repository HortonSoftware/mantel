//! What leaves the window for other programs: files on the clipboard, files pulled out with the mouse, and videos to be played.
use mantel_kit::window::Handle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize, CF_HDROP, DROPEFFECT_COPY};
use windows::Win32::System::Threading::CREATE_BREAKAWAY_FROM_JOB;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;

/// The files the way Explorer copies them: a header, then the paths, each with a zero, then one more.
pub fn dropped(paths: &[PathBuf]) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    let head = size_of::<DROPFILES>() as u32;
    let mut out = vec![];
    // Where the paths begin, a point that says nothing here, inside of a window: no, and letters of two bytes.
    for v in [head, 0, 0, 0, 1] {
        out.extend(v.to_le_bytes());
    }
    for p in paths {
        out.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    out.extend([0, 0]);
    out
}

pub fn copy(owner: Handle, paths: &[PathBuf]) -> Result<()> {
    let bytes = dropped(paths);
    // SAFETY: the memory is as large as what is written, and belongs to the clipboard once that has taken it.
    unsafe {
        // Another program may have it open for a moment.
        let mut tries = 0;
        while let Err(e) = OpenClipboard(Some(owner.hwnd())) {
            tries += 1;
            if tries == 10 {
                return Err(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let done = EmptyClipboard().and_then(|()| {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(h) as *mut u8;
            if to.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(h);
            SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(h.0))).map(drop).inspect_err(|_| {
                let _ = GlobalFree(Some(h));
            })
        });
        CloseClipboard()?;
        done
    }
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
    // SAFETY: the thread is the one of the window, and its loop goes on inside.
    unsafe {
        OleInitialize(None)?;
        let done = data(paths).and_then(|d| SHDoDragDrop(Some(window), &d, None, DROPEFFECT_COPY)).map(drop);
        OleUninitialize();
        done
    }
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
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Ole::ReleaseStgMedium;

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
            let bytes = dropped(&names);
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
