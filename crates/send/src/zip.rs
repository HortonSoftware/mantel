//! Zip files, as far as they are needed on the way: folders are sent as one, because the other programs expect it.
//!
//! What goes out is not compressed, so its size is known before and nothing has to be written to the disk first. What comes in is read
//! by the list at its end, with a limit on everything, and every file is checked by its sum.

use crate::place;
use crate::stop::Stop;
use crate::why::Why;
use flate2::read::DeflateDecoder;
use flate2::Crc;
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const BIG: u64 = u32::MAX as u64;
const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const AFTER: u32 = 0x0807_4b50;
const END: u32 = 0x0605_4b50;
const END64: u32 = 0x0606_4b50;
const WHERE64: u32 = 0x0706_4b50;
/// The sum comes after the content, and names are UTF-8.
const FLAGS: u16 = 1 << 3 | 1 << 11;

/// A file on its way out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    /// Within the folder, with "/" between the parts.
    pub name: String,
    pub size: u64,
    /// The day and the time as DOS wrote them.
    pub time: (u16, u16),
}

type Out<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), Why>;

/// Little endian, one after the other.
#[derive(Default)]
struct Bytes(Vec<u8>);
impl Bytes {
    fn two(mut self, n: u16) -> Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn four(mut self, n: u32) -> Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn eight(mut self, n: u64) -> Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    fn all(mut self, b: &[u8]) -> Self {
        self.0.extend(b);
        self
    }
}

/// Reads one file as it was when it was looked at. If it has become shorter or longer, the other side would get nonsense.
pub fn feed(path: &Path, name: &str, size: u64, out: Out) -> Result<(), Why> {
    let read = |_| Why::Read(name.into());
    let mut f = File::open(place::long(path)).map_err(read)?;
    let (mut left, mut part) = (size, vec![0; 64 * 1024]);
    loop {
        let n = f.read(&mut part).map_err(read)?;
        if n as u64 > left || (n == 0 && left > 0) {
            return Err(Why::Changed(name.into()));
        }
        if n == 0 {
            return Ok(());
        }
        left -= n as u64;
        out(&part[..n])?;
    }
}

/// The whole file with everything but the contents, for which `content` answers with the sum.
fn write(items: &[Item], out: Out, content: &mut dyn FnMut(&Item, Out) -> Result<u32, Why>) -> Result<(), Why> {
    let mut at = 0u64;
    let mut list = Bytes::default();
    for i in items {
        let name = i.name.as_bytes();
        let big = i.size >= BIG;
        let version = if big { 45 } else { 20 };
        let head = |b: Bytes| b.two(version).two(FLAGS).two(0).two(i.time.1).two(i.time.0);
        // The sizes are given afterwards as well, but whoever reads from the front has to know how long they are.
        let extra = if big { Bytes::default().two(1).two(16).eight(0).eight(0).0 } else { vec![] };
        let zero = if big { u32::MAX } else { 0 };
        let local = head(Bytes::default().four(LOCAL)).four(0).four(zero).four(zero).two(name.len() as u16).two(extra.len() as u16).all(name).all(&extra).0;
        out(&local)?;
        let sum = content(i, out)?;
        let after = Bytes::default().four(AFTER).four(sum);
        let after = if big { after.eight(i.size).eight(i.size).0 } else { after.four(i.size as u32).four(i.size as u32).0 };
        out(&after)?;

        let far = at >= BIG;
        let mut extra = Bytes::default();
        if big || far {
            extra = extra.two(1).two(16 * u16::from(big) + 8 * u16::from(far));
            extra = if big { extra.eight(i.size).eight(i.size) } else { extra };
            extra = if far { extra.eight(at) } else { extra };
        }
        let size = i.size.min(BIG) as u32;
        let version = if big || far { 45 } else { 20 };
        list = head(list.four(CENTRAL).two(version)).four(sum).four(size).four(size).two(name.len() as u16).two(extra.0.len() as u16);
        list = list.two(0).two(0).two(0).four(0).four(at.min(BIG) as u32).all(name).all(&extra.0);
        at += (local.len() + after.len()) as u64 + i.size;
    }
    let (n, len) = (items.len() as u64, list.0.len() as u64);
    out(&list.0)?;
    if n >= 0xffff || len >= BIG || at >= BIG {
        let end = Bytes::default().four(END64).eight(44).two(45).two(45).four(0).four(0).eight(n).eight(n).eight(len).eight(at);
        out(&end.four(WHERE64).four(0).eight(at + len).four(1).0)?;
    }
    let n = n.min(0xffff) as u16;
    out(&Bytes::default().four(END).two(0).two(0).two(n).two(n).four(len.min(BIG) as u32).four(at.min(BIG) as u32).two(0).0)
}

/// How long the zip file will be. The same way as writing it, so that the two cannot differ.
pub fn size(items: &[Item]) -> u64 {
    let mut n = items.iter().map(|i| i.size).sum();
    let _ = write(
        items,
        &mut |b| {
            n += b.len() as u64;
            Ok(())
        },
        &mut |_, _| Ok(0),
    );
    n
}
pub fn pack(items: &[Item], out: Out) -> Result<(), Why> {
    write(items, out, &mut |i, out| {
        let mut sum = Crc::new();
        feed(&i.path, &i.name, i.size, &mut |b| {
            sum.update(b);
            out(b)
        })?;
        Ok(sum.sum())
    })
}

/// What may come out of one. A small file can unpack to more than any disk holds.
#[derive(Clone, Copy)]
pub struct Limit {
    pub bytes: u64,
    pub files: u64,
    pub folders: u64,
}
impl Limit {
    /// By what was announced, with some room, because programs count differently.
    pub fn announced(bytes: u64, files: u64) -> Limit {
        let files = files.min(MOST);
        // Nobody announces folders. There may be empty ones, and many files lie deep.
        Limit { bytes: roomy(bytes), files: (files + files / 10 + 16).min(MOST), folders: (files * 10 + 1000).min(MOST) }
    }
}
fn roomy(bytes: u64) -> u64 {
    bytes.saturating_add(bytes / 10).saturating_add(16 * 1024 * 1024)
}
/// How long a zip file with these contents can be at most. Beside each file stands its name, twice, and what belongs to it.
pub fn longest(bytes: u64, files: u64) -> u64 {
    roomy(bytes).saturating_add(files.min(MOST) * 2048)
}
/// However many were announced.
const MOST: u64 = 200_000;
/// The list of a zip file with so many files is not longer.
const LIST: u64 = 128 * 1024 * 1024;

/// Reads fixed numbers from the front.
struct Cut<'a>(&'a [u8]);
impl<'a> Cut<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn two(&mut self) -> Option<usize> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?) as usize)
    }
    fn four(&mut self) -> Option<u64> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as u64)
    }
    fn eight(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}
fn part(zip: &mut File, at: u64, len: u64) -> Option<Vec<u8>> {
    zip.seek(SeekFrom::Start(at)).ok()?;
    let mut b = vec![0; usize::try_from(len).ok()?];
    zip.read_exact(&mut b).ok()?;
    Some(b)
}

/// Where the list lies, how long it is and how many files are on it.
fn list(zip: &mut File, len: u64) -> Option<(u64, u64, u64)> {
    let from = len.saturating_sub(22 + 0xffff);
    let tail = part(zip, from, len - from)?;
    let at = (0..tail.len().checked_sub(21)?).rev().find(|i| tail[*i..].starts_with(&END.to_le_bytes()))?;
    let mut c = Cut(&tail[at + 10..]);
    let (mut n, mut size, mut start) = (c.two()? as u64, c.four()?, c.four()?);
    let end = from + at as u64;
    if n == 0xffff || size == BIG || start == BIG {
        let b = part(zip, end.checked_sub(20)?, 20)?;
        let mut c = Cut(&b);
        if c.four()? == WHERE64 as u64 {
            c.four()?;
            let b = part(zip, c.eight()?, 56)?;
            let mut c = Cut(&b);
            if c.four()? != END64 as u64 {
                return None;
            }
            c.take(28)?;
            (n, size, start) = (c.eight()?, c.eight()?, c.eight()?);
        }
    }
    (start.checked_add(size)? <= end).then_some((start, size, n))
}

struct Entry {
    name: String,
    packed: u64,
    size: u64,
    at: u64,
    sum: u32,
    deflated: bool,
    folder: bool,
    link: bool,
}
fn entry(c: &mut Cut) -> Option<Entry> {
    if c.four()? != CENTRAL as u64 {
        return None;
    }
    let by = c.two()?;
    c.two()?;
    let (flags, method) = (c.two()?, c.two()?);
    c.four()?;
    let (sum, mut packed, mut size) = (c.four()? as u32, c.four()?, c.four()?);
    let (name, extra, comment) = (c.two()?, c.two()?, c.two()?);
    c.four()?;
    let (outside, mut at) = (c.four()?, c.four()?);
    let name = String::from_utf8_lossy(c.take(name)?).into_owned();
    let mut extra = Cut(c.take(extra)?);
    c.take(comment)?;
    while extra.0.len() >= 4 {
        let (id, len) = (extra.two()?, extra.two()?);
        let mut b = Cut(extra.take(len)?);
        if id == 1 {
            // Only those are there that did not fit.
            for n in [&mut size, &mut packed, &mut at] {
                if *n == BIG {
                    *n = b.eight()?;
                }
            }
        }
    }
    // Closed with a password, or packed in a way that nobody here knows.
    if flags & 1 != 0 || ![0, 8].contains(&method) || (method == 0 && packed != size) {
        return None;
    }
    let mode = if by >> 8 == 3 { outside >> 16 & 0o170000 } else { 0 };
    Some(Entry { folder: name.ends_with(['/', '\\']) || mode == 0o040000, link: mode == 0o120000, name, packed, size, at, sum, deflated: method == 8 })
}

/// Writes at most `most` bytes. None: there is more, or it cannot be unpacked.
fn copy(from: &mut dyn Read, to: &mut File, most: u64, stop: &Stop) -> Result<Option<(u64, u32)>, Why> {
    let (mut n, mut sum, mut b) = (0u64, Crc::new(), vec![0; 64 * 1024]);
    loop {
        if stop.is() {
            return Err(Why::Stopped);
        }
        let Ok(got) = from.read(&mut b) else { return Ok(None) };
        if got == 0 {
            return Ok(Some((n, sum.sum())));
        }
        n += got as u64;
        if n > most {
            return Ok(None);
        }
        sum.update(&b[..got]);
        to.write_all(&b[..got]).map_err(|e| Why::save(&e))?;
    }
}

/// Unpacks into a folder that is ours and empty.
pub fn unpack(zip: &mut File, into: &Path, limit: Limit, stop: &Stop) -> Result<(), Why> {
    let bad = || Why::Damaged;
    let save = |e| Why::save(&e);
    let len = zip.metadata().map_err(save)?.len();
    let (start, size, n) = list(zip, len).filter(|l| l.1 <= LIST && l.2 <= MOST).ok_or_else(bad)?;
    let all = part(zip, start, size).ok_or_else(bad)?;
    let mut c = Cut(&all);
    let (mut left, mut files, mut names, mut folders) = (limit.bytes, 0, HashSet::new(), HashSet::new());
    for _ in 0..n {
        let e = entry(&mut c).ok_or_else(bad)?;
        // A link could lead out of the folder, and what is behind it would be somebody else's.
        if e.link {
            continue;
        }
        let mut parts = place::inside(&e.name).ok_or_else(bad)?;
        let mut to = into.to_path_buf();
        let last = if e.folder { None } else { parts.pop() };
        let mut folder = String::new();
        for p in &parts {
            to.push(p);
            folder = format!("{folder}/{}", p.to_lowercase());
            if !folders.contains(&folder) {
                folders.insert(folder.clone());
                if folders.len() as u64 > limit.folders {
                    return Err(bad());
                }
            }
        }
        fs::create_dir_all(&to).map_err(save)?;
        let Some(last) = last else { continue };
        files += 1;
        if files > limit.files {
            return Err(bad());
        }
        // Two names that differ only in capitals, or in what was taken out of them, are one to Windows.
        let name = (1..).map(|n| place::numbered(&last, n, false)).find(|n| names.insert(format!("{folder}/{}", n.to_lowercase()))).unwrap_or(last);
        to.push(name);

        // The front of each says how long its own name is, and this need not be the same as in the list.
        let head = part(zip, e.at, 30).filter(|h| h.starts_with(&LOCAL.to_le_bytes())).ok_or_else(bad)?;
        let mut h = Cut(&head[26..]);
        let skip = 30 + h.two().ok_or_else(bad)? as u64 + h.two().ok_or_else(bad)? as u64;
        let from = e.at + skip;
        if e.size > left || from.checked_add(e.packed).is_none_or(|end| end > start) {
            return Err(bad());
        }
        zip.seek(SeekFrom::Start(from)).map_err(save)?;
        let mut f = OpenOptions::new().write(true).create_new(true).open(&to).map_err(save)?;
        let mut raw = BufReader::with_capacity(64 * 1024, (&mut *zip).take(e.packed));
        let got = if e.deflated { copy(&mut DeflateDecoder::new(raw), &mut f, e.size, stop) } else { copy(&mut raw, &mut f, e.size, stop) }?;
        if got != Some((e.size, e.sum)) {
            return Err(bad());
        }
        left -= e.size;
        drop(f);
        place::mark(&to);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::place::tests::{names, Scratch};
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    fn item(s: &Scratch, name: &str, text: &[u8]) -> Item {
        let path = s.0.join(name.replace('/', "-"));
        fs::write(&path, text).unwrap();
        Item { path, name: name.into(), size: text.len() as u64, time: (0x5c21, 0x6000) }
    }
    fn packed(items: &[Item]) -> Vec<u8> {
        let mut all = vec![];
        pack(items, &mut |b| {
            all.extend(b);
            Ok(())
        })
        .unwrap();
        all
    }
    fn try_it(s: &Scratch, zip: &[u8], limit: Limit) -> (Result<(), Why>, PathBuf) {
        let (file, to) = (s.0.join("zip"), s.0.join("out"));
        let _ = fs::remove_dir_all(&to);
        fs::create_dir(&to).unwrap();
        fs::write(&file, zip).unwrap();
        (unpack(&mut File::open(file).unwrap(), &to, limit, &Stop::default()), to)
    }
    const PLENTY: Limit = Limit { bytes: 1 << 20, files: 100, folders: 100 };

    /// One as others make it, with whatever stands in it.
    pub struct Odd<'a> {
        pub name: &'a str,
        pub text: &'a [u8],
        /// What it says of its size.
        pub says: u32,
        pub deflated: bool,
        pub mode: u32,
        pub flags: u16,
    }
    pub fn odd<'a>(name: &'a str, text: &'a [u8]) -> Odd<'a> {
        Odd { name, text, says: text.len() as u32, deflated: true, mode: 0o100644, flags: 0 }
    }
    pub fn made(all: &[Odd]) -> Vec<u8> {
        let (mut out, mut list) = (vec![], Bytes::default());
        for o in all {
            let at = out.len() as u32;
            let mut sum = Crc::new();
            sum.update(o.text);
            let body = if o.deflated {
                let mut e = DeflateEncoder::new(vec![], Compression::best());
                e.write_all(o.text).unwrap();
                e.finish().unwrap()
            } else {
                o.text.to_vec()
            };
            let common = |b: Bytes| b.two(20).two(o.flags).two(if o.deflated { 8 } else { 0 }).four(0).four(sum.sum()).four(body.len() as u32).four(o.says).two(o.name.len() as u16).two(0);
            out.extend(common(Bytes::default().four(LOCAL)).all(o.name.as_bytes()).all(&body).0);
            list = common(list.four(CENTRAL).two(3 << 8 | 20)).two(0).two(0).two(0).four(o.mode << 16).four(at).all(o.name.as_bytes());
        }
        let n = all.len() as u16;
        let end = Bytes::default().four(END).two(0).two(0).two(n).two(n).four(list.0.len() as u32).four(out.len() as u32).two(0).0;
        [out, list.0, end].concat()
    }

    #[test]
    fn what_is_packed_comes_out_again() {
        let s = Scratch::new();
        let items = [item(&s, "a.txt", b"one"), item(&s, "b/ä.txt", &vec![7; 200_000]), item(&s, "b/empty", b"")];
        let zip = packed(&items);
        assert_eq!(size(&items), zip.len() as u64);
        let (r, to) = try_it(&s, &zip, PLENTY);
        r.unwrap();
        assert_eq!((names(&to), names(&to.join("b"))), (vec!["a.txt".into(), "b".into()], vec!["empty".into(), "ä.txt".into()]));
        assert_eq!(fs::read(to.join("b/ä.txt")).unwrap(), vec![7; 200_000]);
        // Whoever opens it is told by Windows that it came from elsewhere.
        assert!(fs::read_to_string(to.join("a.txt:Zone.Identifier")).unwrap().contains("ZoneId=3"));
    }
    /// More than four gigabytes, without having them: only what stands around the contents is looked at.
    #[test]
    fn very_large_files_get_the_long_form() {
        let of = |name: &str, size| Item { path: PathBuf::new(), name: name.into(), size, time: (0, 0) };
        let items = [of("a", 5 << 30), of("b", 3)];
        let mut all = vec![];
        let sums = &mut |_: &Item, _: Out| Ok(1);
        write(
            &items,
            &mut |b| {
                all.extend(b);
                Ok(())
            },
            sums,
        )
        .unwrap();
        assert_eq!(size(&items), all.len() as u64 + (5 << 30) + 3);
        let at = all.windows(4).position(|w| w == CENTRAL.to_le_bytes()).unwrap();
        let mut c = Cut(&all[at..]);
        let (a, b) = (entry(&mut c).unwrap(), entry(&mut c).unwrap());
        assert_eq!((a.size, a.packed, a.at), (5 << 30, 5 << 30, 0));
        assert_eq!((b.size, b.at), (3, (5 << 30) + 30 + 1 + 20 + 24));
        assert!(all.windows(4).any(|w| w == END64.to_le_bytes()));
    }
    #[test]
    fn a_file_that_changes_while_it_is_sent_is_noticed() {
        let s = Scratch::new();
        let mut i = item(&s, "a.txt", b"12345");
        for size in [4, 6] {
            i.size = size;
            assert_eq!(pack(&[i.clone()], &mut |_| Ok(())), Err(Why::Changed("a.txt".into())));
        }
        fs::remove_file(&i.path).unwrap();
        assert_eq!(pack(&[i], &mut |_| Ok(())), Err(Why::Read("a.txt".into())));
    }
    #[test]
    fn packed_by_others_and_with_doubles() {
        let s = Scratch::new();
        let zip = made(&[odd("d/", b""), odd("d/A.txt", b"one"), odd("d/a.txt", b"two"), odd(r"d\a?.txt", b"three"), Odd { mode: 0o120777, ..odd("link", b"/etc/passwd") }]);
        let (r, to) = try_it(&s, &zip, PLENTY);
        r.unwrap();
        assert_eq!((names(&to), names(&to.join("d"))), (vec!["d".to_string()], vec!["A.txt".into(), "a (2).txt".into(), "a_.txt".into()]));
    }
    #[test]
    fn no_more_comes_out_than_was_announced() {
        let s = Scratch::new();
        let of = |n: usize, name: &dyn Fn(usize) -> String| {
            let names: Vec<String> = (0..n).map(name).collect();
            made(&names.iter().map(|n| odd(n, b"")).collect::<Vec<_>>())
        };
        let one = Limit::announced(1, 1);
        assert_eq!(try_it(&s, &of(200, &|i| format!("{i}.txt")), one).0, Err(Why::Damaged), "files");
        assert_eq!(try_it(&s, &of(1100, &|i| format!("{i}/")), one).0, Err(Why::Damaged), "folders");
        assert_eq!(try_it(&s, &of(30, &|i| format!("{i}{}", "/a".repeat(60))), one).0, Err(Why::Damaged), "folders of files");
        // Deep, with empty folders, and with every file in one of its own.
        assert_eq!(try_it(&s, &of(1, &|_| format!("{}b.txt", "a/".repeat(40))), one).0, Ok(()));
        assert_eq!(try_it(&s, &of(100, &|i| format!("{i}/")), one).0, Ok(()));
        assert_eq!(try_it(&s, &of(200, &|i| format!("{i}/a/b.txt")), Limit::announced(0, 200)).0, Ok(()));
    }
    #[test]
    fn many_small_files_are_not_too_long_for_what_is_announced() {
        let name = "a long name in a folder/".repeat(20);
        let items: Vec<Item> = (0..50_000).map(|_| Item { path: PathBuf::new(), name: name.clone(), size: 1, time: (0, 0) }).collect();
        assert!(size(&items) <= longest(50_000, 50_000));
        assert!(longest(3, 1) < 17_000_000 && longest(u64::MAX, u64::MAX) == u64::MAX);
    }
    #[test]
    fn tricks_with_zip_files_are_refused() {
        let s = Scratch::new();
        let zeros = vec![0; 1 << 20];
        let refused = |zip: &[u8], limit: Limit, what: &str| {
            let (r, _) = try_it(&s, zip, limit);
            assert_eq!(r, Err(Why::Damaged), "{what}");
            assert!(!s.0.join("evil").exists() && !s.0.parent().unwrap().join("evil").exists());
        };
        for name in ["../evil", "a/../../evil", r"..\evil", "/evil", r"C:\evil", r"\\server\share\evil"] {
            refused(&made(&[odd(name, b"x")]), PLENTY, name);
        }
        refused(&made(&[odd("a", &zeros), odd("b", &zeros)]), PLENTY, "more than was announced");
        refused(&made(&[Odd { says: 10, ..odd("a", &zeros) }]), PLENTY, "more than it says itself");
        refused(&made(&[Odd { says: 10, ..odd("a", b"123") }]), PLENTY, "less than it says itself");
        refused(&made(&(0..5).map(|_| odd("a", b"")).collect::<Vec<_>>()), Limit { files: 4, ..PLENTY }, "too many");
        refused(&made(&[Odd { flags: 1, ..odd("a", b"x") }]), PLENTY, "with a password");
        let good = made(&[Odd { deflated: false, ..odd("name", b"content") }]);
        let mut broken = good.clone();
        broken[35] ^= 1;
        refused(&broken, PLENTY, "changed content");
        // Cut off anywhere, or with nonsense anywhere, it is refused or harmless, but nothing breaks.
        for i in 0..good.len() {
            assert!(try_it(&s, &good[..i], PLENTY).0.is_err());
            let mut b = good.clone();
            b[i] = 0xff;
            let _ = try_it(&s, &b, PLENTY);
        }
        refused(b"", PLENTY, "empty");
    }
}
