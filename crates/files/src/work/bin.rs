//! Into the Recycle Bin, and never past it without a question.
//!
//! Windows asks by itself about one thing that is too large for the bin, or that lies where there is none. But if several are too large
//! together, it says for each of them that there was an unknown error. And one after the other they would push each other out of the bin,
//! which is deleting for good without a word. So that is looked at before.
//!
//! And if the person has turned the bin off for a drive, Windows deletes there for good and asks nobody. The same goes for a file that is only in the
//! cloud: it may be in a bin there, but not in this one. These questions are ours.
use super::engine::{perform, Ctx};
use super::exact::{exact, far, look, named};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{GetVolumeNameForVolumeMountPointW, GetVolumePathNameW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Shell::{IShellItem, FILEOPERATION_FLAGS, FOFX_RECYCLEONDELETE, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IDNO, IDYES};

/// A question for what does not go in. Not `FOF_ALLOWUNDO`, which would also put it on Explorer's list.
const BIN: FILEOPERATION_FLAGS = FILEOPERATION_FLAGS(FOFX_RECYCLEONDELETE.0 | FOF_WANTNUKEWARNING.0 | FOF_NOCONFIRMATION.0);

/// What the person has set for the bin of the drive, if it has one.
fn setting(path: &Path, what: PCWSTR) -> Option<u32> {
    let (mut root, mut name) = ([0u16; 1024], [0u16; 64]);
    let (mut value, mut n) = (0u32, 4u32);
    // SAFETY: each text and number stays within its room.
    unsafe {
        GetVolumePathNameW(&HSTRING::from(path), &mut root).ok()?;
        GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut name).ok()?;
        // Between the braces is the number of the drive.
        let name = PCWSTR(name.as_ptr()).to_string().ok()?;
        let id = name.get(name.find('{')?..=name.find('}')?)?;
        let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{id}"));
        RegGetValueW(HKEY_CURRENT_USER, &key, what, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut n)).ok().ok()?;
    }
    Some(value)
}
/// How much the bin of the drive takes, if that is known.
pub fn room(path: &Path) -> Option<u64> {
    setting(path, w!("MaxCapacity")).map(|mb| (mb as u64) << 20)
}
/// With everything in it. What cannot be read counts as nothing.
fn size(path: &Path) -> u64 {
    let Ok(Some(mark)) = look(path) else { return 0 };
    if !mark.folder || mark.link {
        return if mark.link { 0 } else { mark.size };
    }
    let (mut sum, mut todo) = (0u64, vec![exact(path)]);
    while let Some(at) = todo.pop() {
        for e in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            match e.metadata() {
                Ok(m) if m.is_dir() => todo.push(e.path()),
                Ok(m) => sum = sum.saturating_add(m.len()),
                Err(_) => {}
            }
        }
    }
    sum
}
/// What can go together, and then one by one what Windows has to ask about. An error if they do not fit in together.
fn share(sizes: &[u64], room: u64) -> std::result::Result<Vec<Vec<usize>>, String> {
    let (small, large): (Vec<usize>, Vec<usize>) = (0..sizes.len()).partition(|i| sizes[*i] < room);
    if small.len() > 1 && small.iter().fold(0u64, |n, i| n.saturating_add(sizes[*i])) >= room {
        return Err("Together they are too large for the Recycle Bin, so nothing was deleted. Delete fewer at once, or for good.".into());
    }
    Ok(Some(small).filter(|s| !s.is_empty()).into_iter().chain(large.into_iter().map(|i| vec![i])).collect())
}
/// Things of one drive have one bin, or none.
fn drives(all: &[(&IShellItem, &Path)], these: Vec<usize>) -> Vec<Vec<usize>> {
    let mut out: Vec<(Vec<u16>, Vec<usize>)> = vec![];
    for i in these {
        let mut root = vec![0u16; 1024];
        // SAFETY: the text stays within its room.
        if unsafe { GetVolumePathNameW(&HSTRING::from(all[i].1), &mut root) }.is_err() {
            root.clear();
        }
        match out.iter_mut().find(|d| d.0 == root) {
            Some(d) => d.1.push(i),
            None => out.push((root, vec![i])),
        }
    }
    out.into_iter().map(|d| d.1).collect()
}
/// "No" is what Enter and Esc say. Without a picture, because each of those comes with a sound.
fn for_good(owner: isize, what: &[&Path], cloud: bool) -> bool {
    let title = HSTRING::from(if let [one] = what { format!("Delete {} for good?", named(one)) } else { format!("Delete {} items for good?", what.len()) });
    let owner = HWND(owner as _);
    let mut c = TASKDIALOGCONFIG { cbSize: size_of::<TASKDIALOGCONFIG>() as u32, dwCommonButtons: TDCBF_YES_BUTTON | TDCBF_NO_BUTTON, nDefaultButton: IDNO.0, ..Default::default() };
    c.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT;
    c.pszWindowTitle = w!("Files");
    c.pszMainInstruction = PCWSTR(title.as_ptr());
    c.pszContent = match (what.len(), cloud) {
        (1, false) => w!("It does not go into the Recycle Bin from here."),
        (_, false) => w!("They do not go into the Recycle Bin from here."),
        (1, true) => w!("It is only in the cloud, and does not go into the Recycle Bin of this PC."),
        (_, true) => w!("They are only in the cloud, and do not go into the Recycle Bin of this PC."),
    };
    let mut pressed = 0;
    type Ask = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;
    // SAFETY: the texts live through the call, and it is that function. It is looked up because only programs with our manifest have it, and
    // others that are made with this library could not even start. A window that is gone by now is none.
    unsafe {
        if IsWindow(Some(owner)).as_bool() {
            c.hwndParent = owner;
        }
        let Some(ask) = LoadLibraryW(w!("comctl32.dll")).ok().and_then(|l| GetProcAddress(l, s!("TaskDialogIndirect"))) else { return false };
        let ask: Ask = std::mem::transmute(ask);
        ask(&c, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()).is_ok() && pressed == IDYES.0
    }
}
/// The error is one that is known before anything is touched. If nobody is to be asked, what does not go into the bin is left, and is in
/// `past_bin` afterwards.
pub(super) fn into_bin(ctx: &Rc<Ctx>, owner: isize, all: &[(&IShellItem, &Path)], ask: bool) -> std::result::Result<Result<bool>, String> {
    let (mut parts, mut never): (Vec<(Vec<usize>, bool)>, Vec<PathBuf>) = (vec![], vec![]);
    ctx.asks.set(ask);
    let (cloud, here): (Vec<usize>, Vec<usize>) = (0..all.len()).partition(|i| far(all[*i].1));
    for mut drive in drives(all, here) {
        let (at, one) = (all[drive[0]].1, drive.len() == 1);
        // Nothing of it goes into a bin, so that is asked about once. Otherwise it is about single ones, such as those with too long a path.
        let bare = room(at).is_none() || setting(at, w!("NukeOnDelete")).is_some_and(|v| v != 0);
        match room(at) {
            Some(room) if !one || !ask => {
                let mut sizes: Vec<u64> = drive.iter().map(|i| size(all[*i].1)).collect();
                if !ask {
                    let large = |i: &usize| sizes[*i] >= room;
                    never.extend((0..drive.len()).filter(large).map(|i| all[drive[i]].1.to_path_buf()));
                    drive = (0..drive.len()).filter(|i| !large(i)).map(|i| drive[i]).collect();
                    sizes.retain(|s| *s < room);
                }
                parts.extend(share(&sizes, room)?.into_iter().map(|p| p.into_iter().map(|i| drive[i]).collect::<Vec<_>>()).map(|p| (p, bare)));
            }
            _ => parts.push((drive, bare)),
        }
    }
    let last = parts.len();
    if !cloud.is_empty() {
        parts.push((cloud, true));
    }
    let (mut done, mut before) = (Ok(true), 0);
    for (n, (part, bare)) in parts.into_iter().enumerate() {
        if !matches!(done, Ok(true)) {
            break;
        }
        ctx.part.set((before as f64 / all.len() as f64, part.len() as f64 / all.len() as f64));
        before += part.len();
        let go = |part: &[usize], flags| {
            // SAFETY: the objects live through the calls.
            perform(ctx, owner, flags, |op| part.iter().try_for_each(|i| unsafe { op.DeleteItem(all[*i].0, None) }))
        };
        let cloud = n == last;
        let (mut left, mut past) = if cloud { (vec![], part) } else { (part, vec![]) };
        while !left.is_empty() {
            let before = ctx.let_go.borrow().len();
            ctx.only_bin.set(true);
            done = go(&left, BIN);
            ctx.only_bin.set(false);
            ctx.note_gone();
            let Some(one) = ctx.past_bin.borrow_mut().pop() else { break };
            // It ended there, so the others are still to be done.
            left.retain(|i| !ctx.went.borrow().contains_key(all[*i].1));
            // Once somebody has said yes to one, Windows takes everything after it past the bin as well, without asking. That is not what
            // was said yes to: the one is brought to its end, and the others begin anew.
            if ctx.let_go.borrow().len() > before {
                let (yes, others): (Vec<usize>, Vec<usize>) = left.into_iter().partition(|i| ctx.let_go.borrow().contains(all[*i].1));
                left = others;
                done = if yes.is_empty() { Ok(true) } else { go(&yes, FOF_NOCONFIRMATION) };
                ctx.note_gone();
                if !matches!(done, Ok(true)) {
                    break;
                }
                continue;
            }
            let (with, others): (Vec<usize>, Vec<usize>) = left.into_iter().partition(|i| bare || all[*i].1 == one);
            if with.is_empty() {
                break;
            }
            past.extend(with);
            left = others;
            done = Ok(true);
        }
        if past.is_empty() || !matches!(done, Ok(true)) {
            continue;
        }
        if !ask {
            never.extend(past.iter().map(|i| all[*i].1.to_path_buf()));
        } else if for_good(owner, &past.iter().map(|i| all[*i].1).collect::<Vec<_>>(), cloud) {
            done = go(&past, FOF_NOCONFIRMATION);
        } else {
            done = Ok(false);
        }
    }
    *ctx.past_bin.borrow_mut() = never;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_that_does_not_fit_into_the_bin() {
        assert_eq!(share(&[1, 2, 3], 10), Ok(vec![vec![0, 1, 2]]));
        assert_eq!(share(&[1, 20, 3, 10], 10), Ok(vec![vec![0, 2], vec![1], vec![3]]));
        assert_eq!(share(&[20], 10), Ok(vec![vec![0]]));
        assert!(share(&[6, 6], 10).is_err());
        assert!(share(&[1, 20, 9], 10).is_err());
    }
}
