//! The process that asks Windows for pictures, and how the window talks to it: questions on its input, answers on its output. It shows
//! nothing, and goes when its input ends.
use super::{shell, Hear, Kid, AT_ONCE, LARGEST};
use crate::lock;
use crate::seen::Pixels;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read, Result, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::FromRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::LibraryLoader::SetDllDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The word that makes the program this one.
pub const WORD: &str = "--pictures";
/// A path of Windows is not longer.
const LONGEST: usize = 1 << 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// The icon of an ending, or of folders. No file is looked at.
    Kind { ending: String, folder: bool },
    /// The icon of this very file or folder.
    Own(PathBuf),
    /// What is in the file.
    Thumb(PathBuf),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub what: What,
    pub size: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Got(Pixels),
    /// None of its own.
    Nothing,
    /// Not now: it is written to, or made elsewhere.
    Later,
    /// Files with this ending have no thumbnails.
    Never,
}

fn number(r: &mut impl Read) -> Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn odd() -> Error {
    ErrorKind::InvalidData.into()
}
fn write_ask(to: &mut impl Write, id: u32, a: &Ask) -> Result<()> {
    let (kind, text): (u32, Vec<u16>) = match &a.what {
        What::Kind { ending, folder } => (*folder as u32, ending.encode_utf16().collect()),
        What::Own(p) => (2, p.as_os_str().encode_wide().collect()),
        What::Thumb(p) => (3, p.as_os_str().encode_wide().collect()),
    };
    let mut b: Vec<u8> = [id, kind, a.size, text.len() as u32].iter().flat_map(|n| n.to_le_bytes()).collect();
    b.extend(text.iter().flat_map(|c| c.to_le_bytes()));
    to.write_all(&b)
}
fn read_ask(from: &mut impl Read) -> Result<(u32, Ask)> {
    let (id, kind, size, n) = (number(from)?, number(from)?, number(from)?, number(from)? as usize);
    if n > LONGEST {
        return Err(odd());
    }
    let mut b = vec![0; n * 2];
    from.read_exact(&mut b)?;
    let text = OsString::from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
    let what = match kind {
        0 | 1 => What::Kind { ending: text.to_string_lossy().into_owned(), folder: kind == 1 },
        2 => What::Own(text.into()),
        3 => What::Thumb(text.into()),
        _ => return Err(odd()),
    };
    Ok((id, Ask { what, size }))
}
fn write_answer(to: &mut impl Write, id: u32, a: &Answer) -> Result<()> {
    let (kind, w, h, bytes): (u32, u32, u32, &[u8]) = match a {
        Answer::Got(p) => (0, p.width, p.height, &p.bytes),
        Answer::Nothing => (1, 0, 0, &[]),
        Answer::Later => (2, 0, 0, &[]),
        Answer::Never => (3, 0, 0, &[]),
    };
    let head: Vec<u8> = [id, kind, w, h].iter().flat_map(|n| n.to_le_bytes()).collect();
    to.write_all(&head)?;
    to.write_all(bytes)
}
/// Code of others runs over there, so nothing it says is believed without a look.
fn read_answer(from: &mut impl Read) -> Result<(u32, Answer)> {
    let (id, kind, width, height) = (number(from)?, number(from)?, number(from)?, number(from)?);
    let a = match kind {
        0 if (1..=LARGEST).contains(&width) && (1..=LARGEST).contains(&height) => {
            let mut bytes = vec![0; width as usize * height as usize * 4];
            from.read_exact(&mut bytes)?;
            Answer::Got(Pixels { width, height, bytes, thumb: false })
        }
        1 => Answer::Nothing,
        2 => Answer::Later,
        3 => Answer::Never,
        _ => return Err(odd()),
    };
    Ok((id, a))
}

struct Process {
    child: Child,
    to: ChildStdin,
}
impl Kid for Process {
    fn ask(&mut self, id: u32, ask: &Ask) {
        // It fails only if the other side is gone, and that is heard anyway. There is a thread over there that always reads.
        let _ = write_ask(&mut self.to, id, ask);
    }
    fn kill(&mut self) {
        // Its end is not waited for: something that hangs in a driver may take its time.
        let _ = self.child.kill();
    }
}
pub(crate) fn start(program: &Path, env: &[(String, String)], hear: Hear) -> Result<Box<dyn Kid>> {
    let mut c = Command::new(program);
    c.arg(WORD).envs(env.iter().cloned()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // Not where we are: that folder could not be renamed for as long as it runs.
    if let Some(f) = program.parent().filter(|f| f.is_dir()) {
        c.current_dir(f);
    }
    let mut child = c.creation_flags(CREATE_NO_WINDOW.0).spawn()?;
    let (to, from) = (child.stdin.take().ok_or_else(odd)?, child.stdout.take().ok_or_else(odd)?);
    let mut p = Process { child, to };
    let reader = std::thread::Builder::new().name("pictures heard".into()).spawn(move || {
        let mut from = BufReader::with_capacity(1 << 16, from);
        while let Ok(a) = read_answer(&mut from) {
            hear(Some(a));
        }
        hear(None);
    });
    if let Err(e) = reader {
        p.kill();
        return Err(e);
    }
    Ok(Box::new(p))
}

/// Whether the program was started as the helper.
pub fn asked() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == WORD)
}
struct Line {
    asks: Mutex<VecDeque<(u32, Ask)>>,
    /// A semaphore with one for each question.
    count: isize,
    /// Questions without an answer.
    open: AtomicUsize,
    out: Mutex<File>,
}
/// The helper, until its input ends.
pub fn run() -> ! {
    // SAFETY: called once, at the start of a process of our own. The handle is ours alone from here on.
    let (out, count) = unsafe {
        // If it crashes, nobody is told on the screen.
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        // Nothing that lies in the folder we happen to be in is loaded.
        let _ = SetDllDirectoryW(w!(""));
        // Until a new program asks for a message, the pointer may show that something is starting.
        let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        let out = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or_default();
        // What a handler writes there would be taken for an answer.
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default());
        (File::from_raw_handle(out.0), CreateSemaphoreW(None, 0, i32::MAX, None).unwrap_or_default())
    };
    let line = Arc::new(Line { asks: Default::default(), count: count.0 as isize, open: AtomicUsize::new(0), out: Mutex::new(out) });
    for _ in 0..AT_ONCE {
        let line = line.clone();
        std::thread::spawn(move || serve(&line));
    }
    let mut from = BufReader::new(std::io::stdin().lock());
    // What cannot be read ends it: who is on the other side is not who we think.
    while let Ok(a) = read_ask(&mut from) {
        line.open.fetch_add(1, Ordering::SeqCst);
        lock(&line.asks).push_back(a);
        // SAFETY: the semaphore lives as long as the process.
        let _ = unsafe { ReleaseSemaphore(count, 1, None) };
    }
    // What is being made now may go into the store of Windows. But one that hangs keeps nobody here.
    let left = std::mem::take(&mut *lock(&line.asks)).len();
    line.open.fetch_sub(left, Ordering::SeqCst);
    for _ in 0..50 {
        if line.open.load(Ordering::SeqCst) == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    end(0)
}
/// Without taking apart what others have loaded, which is where many of them fail or wait forever.
fn end(code: u32) -> ! {
    // SAFETY: ourselves.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}
fn serve(line: &Line) {
    let count = HANDLE(line.count as _);
    // SAFETY: a thread of ours, with an apartment for as long as it lives. Handlers expect one like that.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        loop {
            // A handler may have left a window here, and whoever sends something to all windows waits for it.
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            if MsgWaitForMultipleObjects(Some(&[count]), false, INFINITE, QS_ALLINPUT) != WAIT_OBJECT_0 {
                continue;
            }
            let Some((id, ask)) = lock(&line.asks).pop_front() else { continue };
            // Icons as fast as they come, but thumbnails leave the processor to those who need it.
            let _ = SetThreadPriority(GetCurrentThread(), if matches!(ask.what, What::Thumb(_)) { THREAD_PRIORITY_BELOW_NORMAL } else { THREAD_PRIORITY_NORMAL });
            let answer = made_up(&ask).unwrap_or_else(|| std::panic::catch_unwind(|| shell::answer(&ask)).unwrap_or(Answer::Nothing));
            // If nobody listens any more, the input ends as well.
            let _ = write_answer(&mut *lock(&line.out), id, &answer);
            line.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Handlers made up for the tests, in builds for them only.
#[cfg(debug_assertions)]
fn made_up(ask: &Ask) -> Option<Answer> {
    let What::Thumb(p) = &ask.what else { return None };
    std::env::var_os("MANTEL_FILES_MADE")?;
    match p.extension()?.to_str()? {
        "crash" => end(3),
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(60));
        },
        "fine" => Some(Answer::Got(Pixels { width: 1, height: 1, bytes: vec![9; 4], thumb: false })),
        _ => None,
    }
}
#[cfg(not(debug_assertions))]
fn made_up(_: &Ask) -> Option<Answer> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_answers_arrive_as_they_were_sent() {
        let odd = PathBuf::from(OsString::from_wide(&[67, 58, 92, 0xd800, 97]));
        let asks = [
            Ask { what: What::Kind { ending: "txt".into(), folder: false }, size: 16 },
            Ask { what: What::Kind { ending: String::new(), folder: true }, size: 24 },
            Ask { what: What::Own(odd.clone()), size: 256 },
            Ask { what: What::Thumb(odd), size: 96 },
        ];
        let mut b = vec![];
        asks.iter().enumerate().for_each(|(i, a)| write_ask(&mut b, i as u32, a).unwrap());
        let mut from = &b[..];
        for (i, a) in asks.iter().enumerate() {
            assert_eq!(read_ask(&mut from).unwrap(), (i as u32, a.clone()));
        }
        assert!(read_ask(&mut from).is_err());
        let answers = [Answer::Got(Pixels { width: 2, height: 1, bytes: vec![1, 2, 3, 4, 5, 6, 7, 8], thumb: false }), Answer::Nothing, Answer::Later, Answer::Never];
        let mut b = vec![];
        answers.iter().for_each(|a| write_answer(&mut b, 7, a).unwrap());
        let mut from = &b[..];
        answers.iter().for_each(|a| assert_eq!(read_answer(&mut from).unwrap(), (7, a.clone())));
        let large: Vec<u8> = [1u32, 0, u32::MAX, u32::MAX].iter().flat_map(|n| n.to_le_bytes()).collect();
        assert!(read_answer(&mut &large[..]).is_err(), "no room is made for that");
    }
}
