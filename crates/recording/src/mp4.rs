//! MP4 files that are good at every moment. While something is recorded the file grows in fragments, each of them whole in itself, so
//! that whatever ends the program leaves everything up to the last fragment. At the end one table of contents for all of it is put
//! behind them, and 16 bytes at the start are changed so that the fragments count as plain data from then on. After that it is an
//! ordinary file that every player can jump around in, and nothing had to be copied for it.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

/// What a file is written to. Tests have one that gets full.
pub trait Disk: Read + Write + Seek {
    fn cut(&mut self, len: u64) -> io::Result<()>;
    fn settle(&mut self) -> io::Result<()>;
}
impl Disk for File {
    fn cut(&mut self, len: u64) -> io::Result<()> {
        self.set_len(len)
    }
    fn settle(&mut self) -> io::Result<()> {
        self.sync_data()
    }
}

/// A file in memory.
impl Disk for io::Cursor<Vec<u8>> {
    fn cut(&mut self, len: u64) -> io::Result<()> {
        self.get_mut().truncate(len as usize);
        Ok(())
    }
    fn settle(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Parts of a second in which the times of a video are counted. Sound counts its samples.
pub const VIDEO_RATE: u32 = 90_000;
pub const SOUND_RATE: u32 = 48_000;
/// Samples in one packet of sound.
pub const PACKET: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video { w: u32, h: u32 },
    Sound,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub kind: Kind,
    /// Editors show it.
    pub name: String,
    /// What a decoder has to know first: the `avcC` record of H.264, or the few bytes that describe AAC.
    pub config: Vec<u8>,
    /// Players take it by themselves. The other tracks with sound are there for editing.
    pub main: bool,
}
impl Track {
    pub fn rate(&self) -> u32 {
        match self.kind {
            Kind::Video { .. } => VIDEO_RATE,
            Kind::Sound => SOUND_RATE,
        }
    }
}

/// One picture or packet of sound as it lies in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub at: u64,
    pub size: u32,
    /// When it begins and how long it lasts, in the time of its track.
    pub time: u64,
    pub len: u32,
    /// A decoder can begin here.
    pub key: bool,
}

/// What one track adds to the file: one after another without a gap.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub track: usize,
    /// Length, size and whether it is a key.
    pub samples: Vec<(u32, u32, bool)>,
    pub data: Vec<u8>,
}
impl Part {
    pub fn new(track: usize) -> Part {
        Part { track, ..Default::default() }
    }
    pub fn add(&mut self, data: &[u8], len: u32, key: bool) {
        self.samples.push((len, data.len() as u32, key));
        self.data.extend_from_slice(data);
    }
    pub fn len(&self) -> u64 {
        self.samples.iter().map(|s| s.0 as u64).sum()
    }
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// The table of contents of one track, small enough to keep it for many hours.
#[derive(Default)]
struct Table {
    sizes: Vec<u32>,
    /// How many follow each other with the same length.
    lens: Vec<(u32, u32)>,
    keys: Vec<u32>,
    /// Where each run begins, and how many are in it.
    runs: Vec<(u64, u32)>,
    time: u64,
}
impl Table {
    fn add(&mut self, at: u64, samples: &[(u32, u32, bool)]) {
        for (len, size, key) in samples {
            self.sizes.push(*size);
            if *key {
                self.keys.push(self.sizes.len() as u32);
            }
            match self.lens.last_mut() {
                Some((n, l)) if l == len => *n += 1,
                _ => self.lens.push((1, *len)),
            }
            self.time += *len as u64;
        }
        self.runs.push((at, samples.len() as u32));
    }
}

/// `ftyp` and the 16 bytes that become the head of all data.
const FTYP: usize = 32;
const HEAD: u64 = FTYP as u64;
/// Where a mark of our own lies, see [`Writer::marked`].
pub const MARK: u64 = HEAD + 16;

pub struct Writer<D> {
    disk: D,
    tracks: Vec<Track>,
    tables: Vec<Table>,
    /// Up to here everything is whole.
    end: u64,
    count: u32,
}

impl<D: Disk> Writer<D> {
    pub fn new(disk: D, tracks: Vec<Track>) -> io::Result<Writer<D>> {
        Self::marked(disk, tracks, &[])
    }
    /// With a box that only we understand at [`MARK`]. Others pass over it, and it stays there when the file is finished.
    pub fn marked(mut disk: D, tracks: Vec<Track>, mark: &[u8]) -> io::Result<Writer<D>> {
        let mut b = Boxes::default();
        b.put(b"ftyp", |b| {
            b.raw(b"isom");
            b.u32(512);
            [b"isom", b"iso5", b"avc1", b"mp41"].iter().for_each(|n| b.raw(*n));
        });
        debug_assert_eq!(b.0.len(), FTYP);
        b.put(b"free", |b| b.raw(&[0; 8]));
        debug_assert_eq!(b.0.len() as u64, MARK);
        b.raw(mark);
        let tables: Vec<Table> = tracks.iter().map(|_| Table::default()).collect();
        moov(&mut b, &tracks, &tables, true);
        disk.seek(SeekFrom::Start(0))?;
        disk.write_all(&b.0)?;
        Ok(Writer { disk, tracks, tables, end: b.0.len() as u64, count: 0 })
    }
    /// How long a track is by now.
    pub fn time(&self, track: usize) -> u64 {
        self.tables[track].time
    }
    pub fn bytes(&self) -> u64 {
        self.end
    }
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// Adds a fragment. If that fails, nothing of it stays, and what was there before is still good.
    pub fn add(&mut self, parts: &[Part]) -> io::Result<()> {
        let parts: Vec<&Part> = parts.iter().filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return Ok(());
        }
        self.count += 1;
        let mut b = Boxes::default();
        let mut holes = vec![];
        b.put(b"moof", |b| {
            b.full(b"mfhd", 0, 0, |b| b.u32(self.count));
            for p in &parts {
                b.put(b"traf", |b| {
                    // Places count from the start of the fragment.
                    b.full(b"tfhd", 0, 0x020000, |b| b.u32(p.track as u32 + 1));
                    b.full(b"tfdt", 1, 0, |b| b.u64(self.tables[p.track].time));
                    b.full(b"trun", 0, 0x000701, |b| {
                        b.u32(p.samples.len() as u32);
                        holes.push(b.0.len());
                        b.u32(0);
                        for (len, size, key) in &p.samples {
                            b.u32(*len);
                            b.u32(*size);
                            b.u32(if *key { 0x0200_0000 } else { 0x0101_0000 });
                        }
                    });
                });
            }
        });
        let mut at = b.0.len() + 8;
        let size: usize = parts.iter().map(|p| p.data.len()).sum();
        b.u32(size as u32 + 8);
        b.raw(b"mdat");
        let mut places = vec![];
        for (p, hole) in parts.iter().zip(holes) {
            b.0[hole..hole + 4].copy_from_slice(&(at as u32).to_be_bytes());
            places.push(self.end + at as u64);
            b.raw(&p.data);
            at += p.data.len();
        }
        self.append(&b.0)?;
        for (p, at) in parts.iter().zip(places) {
            self.tables[p.track].add(at, &p.samples);
        }
        Ok(())
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let done = self.disk.seek(SeekFrom::Start(self.end)).and_then(|_| self.disk.write_all(bytes));
        match done {
            Ok(()) => self.end += bytes.len() as u64,
            Err(e) => {
                let _ = self.disk.cut(self.end);
                return Err(e);
            }
        }
        Ok(())
    }
    /// Writes the mark again, which has to be as long as before.
    pub fn mark(&mut self, mark: &[u8]) -> io::Result<()> {
        self.disk.seek(SeekFrom::Start(MARK))?;
        self.disk.write_all(mark)
    }
    /// What was written so far also survives a power cut.
    pub fn settle(&mut self) -> io::Result<()> {
        self.disk.settle()
    }
    /// Turns it into an ordinary file. If there is no room for that, it stays as it is, which most players also understand.
    pub fn finish(mut self) -> io::Result<D> {
        let mut b = Boxes::default();
        moov(&mut b, &self.tracks, &self.tables, false);
        let data = self.end;
        self.append(&b.0)?;
        // The new table has to be there before the old one is hidden.
        self.disk.settle()?;
        let mut head = vec![0, 0, 0, 1];
        head.extend(b"mdat");
        head.extend((data - HEAD).to_be_bytes());
        self.disk.seek(SeekFrom::Start(HEAD))?;
        self.disk.write_all(&head)?;
        self.disk.settle()?;
        Ok(self.disk)
    }
}

/// Bytes with boxes in boxes: a size, four letters, and what is in it.
#[derive(Default)]
struct Boxes(Vec<u8>);
impl Boxes {
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    fn u16(&mut self, v: u16) {
        self.raw(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.raw(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.raw(&v.to_be_bytes());
    }
    fn put(&mut self, name: &[u8; 4], f: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.u32(0);
        self.raw(name);
        f(self);
        let size = (self.0.len() - at) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    fn full(&mut self, name: &[u8; 4], version: u8, flags: u32, f: impl FnOnce(&mut Self)) {
        self.put(name, |b| {
            b.u32((version as u32) << 24 | flags);
            f(b);
        });
    }
    /// No turning, no scaling.
    fn matrix(&mut self) {
        [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000].into_iter().for_each(|v| self.u32(v));
    }
}

/// `growing`: only what the tracks are, because the samples come in fragments.
fn moov(b: &mut Boxes, tracks: &[Track], tables: &[Table], growing: bool) {
    let long = |i: usize| tables[i].time * 1000 / tracks[i].rate() as u64;
    b.put(b"moov", |b| {
        b.full(b"mvhd", 1, 0, |b| {
            // Neither when nor where it was made is in the file.
            b.u64(0);
            b.u64(0);
            b.u32(1000);
            b.u64((0..tracks.len()).map(long).max().unwrap_or(0));
            b.u32(0x10000);
            b.u16(0x100);
            b.raw(&[0; 10]);
            b.matrix();
            b.raw(&[0; 24]);
            b.u32(tracks.len() as u32 + 1);
        });
        for (i, (t, table)) in tracks.iter().zip(tables).enumerate() {
            let video = matches!(t.kind, Kind::Video { .. });
            b.put(b"trak", |b| {
                // Some players play all that are switched on at once, so the parts of the mix are not.
                b.full(b"tkhd", 1, if t.main { 7 } else { 6 }, |b| {
                    b.u64(0);
                    b.u64(0);
                    b.u32(i as u32 + 1);
                    b.u32(0);
                    b.u64(long(i));
                    b.raw(&[0; 8]);
                    b.u16(0);
                    b.u16(if video { 0 } else { 1 });
                    b.u16(if video { 0 } else { 0x100 });
                    b.u16(0);
                    b.matrix();
                    let (w, h) = if let Kind::Video { w, h } = t.kind { (w, h) } else { (0, 0) };
                    b.u32(w << 16);
                    b.u32(h << 16);
                });
                b.put(b"mdia", |b| {
                    b.full(b"mdhd", 1, 0, |b| {
                        b.u64(0);
                        b.u64(0);
                        b.u32(t.rate());
                        b.u64(table.time);
                        // "und": no language.
                        b.u16(0x55c4);
                        b.u16(0);
                    });
                    b.full(b"hdlr", 0, 0, |b| {
                        b.u32(0);
                        b.raw(if video { b"vide" } else { b"soun" });
                        b.raw(&[0; 12]);
                        b.raw(t.name.as_bytes());
                        b.raw(&[0]);
                    });
                    b.put(b"minf", |b| {
                        if video {
                            b.full(b"vmhd", 0, 1, |b| b.raw(&[0; 8]));
                        } else {
                            b.full(b"smhd", 0, 0, |b| b.raw(&[0; 4]));
                        }
                        b.put(b"dinf", |b| {
                            b.full(b"dref", 0, 0, |b| {
                                b.u32(1);
                                b.full(b"url ", 0, 1, |_| {});
                            })
                        });
                        b.put(b"stbl", |b| stbl(b, t, table));
                    });
                });
            });
        }
        if growing {
            b.put(b"mvex", |b| {
                for i in 0..tracks.len() {
                    b.full(b"trex", 0, 0, |b| [i as u32 + 1, 1, 0, 0, 0].into_iter().for_each(|v| b.u32(v)));
                }
            });
        }
    });
}
fn stbl(b: &mut Boxes, t: &Track, table: &Table) {
    b.full(b"stsd", 0, 0, |b| {
        b.u32(1);
        match t.kind {
            Kind::Video { w, h } => b.put(b"avc1", |b| {
                b.raw(&[0; 6]);
                b.u16(1);
                b.raw(&[0; 16]);
                b.u16(w as u16);
                b.u16(h as u16);
                b.u32(0x48_0000);
                b.u32(0x48_0000);
                b.u32(0);
                b.u16(1);
                b.raw(&[0; 32]);
                b.u16(0x18);
                b.u16(0xffff);
                b.put(b"avcC", |b| b.raw(&t.config));
                // The colours of ordinary screens as television counts them.
                b.put(b"colr", |b| {
                    b.raw(b"nclx");
                    [1, 1, 1].into_iter().for_each(|v| b.u16(v));
                    b.raw(&[0]);
                });
                b.put(b"pasp", |b| {
                    b.u32(1);
                    b.u32(1);
                });
            }),
            Kind::Sound => b.put(b"mp4a", |b| {
                b.raw(&[0; 6]);
                b.u16(1);
                b.raw(&[0; 8]);
                b.u16(2);
                b.u16(16);
                b.u32(0);
                b.u32(SOUND_RATE << 16);
                b.full(b"esds", 0, 0, |b| {
                    let n = t.config.len() as u8;
                    b.raw(&[3, 23 + n, 0, 0, 0, 4, 15 + n, 0x40, 0x15, 0, 0, 0]);
                    b.u32(0);
                    b.u32(0);
                    b.raw(&[5, n]);
                    b.raw(&t.config);
                    b.raw(&[6, 1, 2]);
                });
            }),
        }
    });
    b.full(b"stts", 0, 0, |b| {
        b.u32(table.lens.len() as u32);
        for (n, len) in &table.lens {
            b.u32(*n);
            b.u32(*len);
        }
    });
    if matches!(t.kind, Kind::Video { .. }) {
        b.full(b"stss", 0, 0, |b| {
            b.u32(table.keys.len() as u32);
            table.keys.iter().for_each(|k| b.u32(*k));
        });
    }
    // Only where the number of samples in a run is another one.
    let mut runs: Vec<(u32, u32)> = vec![];
    for (i, (_, n)) in table.runs.iter().enumerate() {
        if runs.last().is_none_or(|r| r.1 != *n) {
            runs.push((i as u32 + 1, *n));
        }
    }
    b.full(b"stsc", 0, 0, |b| {
        b.u32(runs.len() as u32);
        for (first, n) in runs {
            b.u32(first);
            b.u32(n);
            b.u32(1);
        }
    });
    b.full(b"stsz", 0, 0, |b| {
        b.u32(0);
        b.u32(table.sizes.len() as u32);
        table.sizes.iter().for_each(|s| b.u32(*s));
    });
    b.full(b"co64", 0, 0, |b| {
        b.u32(table.runs.len() as u32);
        table.runs.iter().for_each(|r| b.u64(r.0));
    });
}

/// A file that was read: its tracks and where everything in it lies.
#[derive(Debug, Default)]
pub struct Movie {
    pub tracks: Vec<Track>,
    pub samples: Vec<Vec<Sample>>,
    /// It has the table for all of it. Otherwise it is still growing, or was cut off.
    pub whole: bool,
    /// Where the last good fragment ends.
    end: u64,
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

/// Numbers from a box, never beyond its end.
struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if n > self.0.len() {
            return Err(broken("a part of the file ends too early"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn n(&mut self, n: usize) -> io::Result<u64> {
        Ok(self.take(n)?.iter().fold(0, |v, b| v << 8 | *b as u64))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(self.n(4)? as u32)
    }
    /// The version and the flags, which many boxes begin with.
    fn head(&mut self) -> io::Result<(u8, u32)> {
        let v = self.u32()?;
        Ok(((v >> 24) as u8, v & 0xff_ffff))
    }
    /// How many entries follow, but no more than there can be.
    fn count(&mut self, each: usize) -> io::Result<usize> {
        let n = self.u32()? as usize;
        if n > self.0.len() / each {
            return Err(broken("a table in the file is longer than its box"));
        }
        Ok(n)
    }
    fn next(&mut self) -> io::Result<Option<([u8; 4], Bytes<'a>)>> {
        if self.0.len() < 8 {
            return Ok(None);
        }
        let size = self.u32()? as usize;
        let name = self.take(4)?.try_into().unwrap();
        let size = size.checked_sub(8).ok_or_else(|| broken("a box has no size"))?;
        Ok(Some((name, Bytes(self.take(size)?))))
    }
    fn find(&self, name: &[u8; 4]) -> io::Result<Bytes<'a>> {
        self.maybe(name)?.ok_or_else(|| broken("a part of the file is missing"))
    }
    fn maybe(&self, name: &[u8; 4]) -> io::Result<Option<Bytes<'a>>> {
        let mut b = Bytes(self.0);
        while let Some((n, inner)) = b.next()? {
            if n == *name {
                return Ok(Some(inner));
            }
        }
        Ok(None)
    }
}

/// Larger than the table of a recording of several days.
const MOST: u64 = 1 << 30;

impl Movie {
    pub fn read(f: &mut (impl Read + Seek)) -> io::Result<Movie> {
        let len = f.seek(SeekFrom::End(0))?;
        let mut m = Movie::default();
        let mut at = 0;
        let mut begun = false;
        // The place and the table of a fragment whose data comes next.
        let mut open: Option<(u64, Vec<u8>)> = None;
        while at + 8 <= len {
            f.seek(SeekFrom::Start(at))?;
            let mut head = [0; 16];
            f.read_exact(&mut head[..8])?;
            let name: [u8; 4] = head[4..8].try_into().unwrap();
            let mut size = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
            let mut skip = 8;
            if size == 1 && at + 16 <= len {
                f.read_exact(&mut head[8..])?;
                size = u64::from_be_bytes(head[8..].try_into().unwrap());
                skip = 16;
            }
            // What was cut off ends here.
            if size < skip || at.checked_add(size).is_none_or(|end| end > len) {
                break;
            }
            let mut inner = |most: u64| -> io::Result<Vec<u8>> {
                if size > most {
                    return Err(broken("a table in the file is too large"));
                }
                let mut v = vec![0; (size - skip) as usize];
                f.read_exact(&mut v)?;
                Ok(v)
            };
            match &name {
                b"moov" if !begun => {
                    let v = inner(MOST)?;
                    m.moov(&v)?;
                    begun = true;
                    m.end = at + size;
                    if m.whole {
                        break;
                    }
                }
                b"moof" if begun => open = Some((at, inner(MOST)?)),
                b"mdat" => {
                    if let Some((from, v)) = open.take() {
                        m.moof(&v, from, at + size)?;
                        m.end = at + size;
                    }
                }
                b"ftyp" | b"free" => {}
                // The table at the end of a file that was not finished to the last byte.
                _ if begun => break,
                _ => {}
            }
            at += size;
        }
        if !begun || m.tracks.is_empty() {
            return Err(broken("this is not a video that can be read"));
        }
        Ok(m)
    }

    fn moov(&mut self, b: &[u8]) -> io::Result<()> {
        let mut b = Bytes(b);
        self.whole = b.maybe(b"mvex")?.is_none();
        while let Some((name, trak)) = b.next()? {
            if name != *b"trak" {
                continue;
            }
            let main = trak.find(b"tkhd")?.head()?.1 & 1 == 1;
            let mdia = trak.find(b"mdia")?;
            let mut hdlr = mdia.find(b"hdlr")?;
            hdlr.take(8)?;
            let what = hdlr.take(4)?;
            hdlr.take(12)?;
            let name = String::from_utf8_lossy(hdlr.0).trim_end_matches('\0').to_string();
            let stbl = mdia.find(b"minf")?.find(b"stbl")?;
            let mut stsd = stbl.find(b"stsd")?;
            stsd.take(8)?;
            let (_, mut entry) = stsd.next()?.ok_or_else(|| broken("a track says not what it is"))?;
            let (kind, config) = match what {
                b"vide" => {
                    entry.take(24)?;
                    let (w, h) = (entry.n(2)? as u32, entry.n(2)? as u32);
                    entry.take(50)?;
                    (Kind::Video { w, h }, entry.find(b"avcC")?.0.to_vec())
                }
                b"soun" => {
                    entry.take(28)?;
                    let esds = entry.find(b"esds")?.0;
                    // Ours always has it here, with sizes of one byte. Other programs write them longer.
                    if esds.get(24) != Some(&5) {
                        return Err(broken("the sound is described in another way"));
                    }
                    let n = *esds.get(25).ok_or_else(|| broken("the sound is not described"))? as usize;
                    (Kind::Sound, esds.get(26..26 + n).ok_or_else(|| broken("the sound is not described"))?.to_vec())
                }
                _ => continue,
            };
            self.tracks.push(Track { kind, name, config, main });
            self.samples.push(if self.whole { table(&stbl)? } else { vec![] });
        }
        Ok(())
    }
    fn moof(&mut self, b: &[u8], from: u64, end: u64) -> io::Result<()> {
        let mut b = Bytes(b);
        while let Some((name, traf)) = b.next()? {
            if name != *b"traf" {
                continue;
            }
            let mut tfhd = traf.find(b"tfhd")?;
            tfhd.head()?;
            let track = (tfhd.u32()? as usize).wrapping_sub(1);
            let mut tfdt = traf.find(b"tfdt")?;
            tfdt.head()?;
            let mut time = tfdt.n(8)?;
            let mut trun = traf.find(b"trun")?;
            if trun.head()?.1 != 0x701 {
                return Err(broken("a fragment of another program"));
            }
            let n = trun.u32()? as usize;
            let mut at = from + trun.u32()? as u64;
            if n > trun.0.len() / 12 {
                return Err(broken("a table in the file is longer than its box"));
            }
            let to = self.samples.get_mut(track).ok_or_else(|| broken("a fragment of no track"))?;
            for _ in 0..n {
                let (len, size, flags) = (trun.u32()?, trun.u32()?, trun.u32()?);
                if at + size as u64 > end {
                    return Err(broken("a fragment points beyond its end"));
                }
                to.push(Sample { at, size, time, len, key: flags & 0x1_0000 == 0 });
                (at, time) = (at + size as u64, time + len as u64);
            }
        }
        Ok(())
    }

    pub fn video(&self) -> Option<usize> {
        self.tracks.iter().position(|t| matches!(t.kind, Kind::Video { .. }))
    }
    /// How long a track is, in its own time.
    pub fn len(&self, track: usize) -> u64 {
        self.samples[track].last().map_or(0, |s| s.time + s.len as u64)
    }
    pub fn seconds(&self) -> f64 {
        (0..self.tracks.len()).map(|i| self.len(i) as f64 / self.tracks[i].rate() as f64).fold(0.0, f64::max)
    }
    /// Width and height.
    pub fn size(&self) -> (u32, u32) {
        self.video().map_or((0, 0), |v| if let Kind::Video { w, h } = self.tracks[v].kind { (w, h) } else { (0, 0) })
    }
}
fn table(stbl: &Bytes) -> io::Result<Vec<Sample>> {
    if stbl.maybe(b"ctts")?.is_some() {
        return Err(broken("its pictures are not in the order they are shown in"));
    }
    let list = |name: &[u8; 4], each: usize| -> io::Result<(Bytes, usize)> {
        let mut b = stbl.find(name)?;
        b.head()?;
        let n = b.count(each)?;
        Ok((b, n))
    };
    let mut sizes = stbl.find(b"stsz")?;
    sizes.take(8)?;
    let n = sizes.count(4)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(Sample { at: 0, size: sizes.u32()?, time: 0, len: 0, key: true });
    }
    let (mut lens, count) = list(b"stts", 8)?;
    let (mut i, mut time) = (0, 0);
    for _ in 0..count {
        let (n, len) = (lens.u32()? as usize, lens.u32()?);
        for s in out.iter_mut().skip(i).take(n) {
            (s.time, s.len) = (time, len);
            time += len as u64;
        }
        i = i.saturating_add(n);
    }
    if stbl.maybe(b"stss")?.is_some() {
        let (mut keys, n) = list(b"stss", 4)?;
        out.iter_mut().for_each(|s| s.key = false);
        for _ in 0..n {
            let k = keys.u32()? as usize;
            if let Some(s) = out.get_mut(k.wrapping_sub(1)) {
                s.key = true;
            }
        }
    }
    let (mut runs, count) = list(b"stsc", 12)?;
    let runs: Vec<(usize, usize)> = (0..count).map(|_| Ok((runs.u32()? as usize, runs.u32()? as usize, runs.u32()?))).map(|r: io::Result<_>| r.map(|r| (r.0, r.1))).collect::<io::Result<_>>()?;
    let (mut places, count) = list(b"co64", 8)?;
    let (mut i, mut r) = (0, 0);
    for run in 1..=count {
        let mut at = places.n(8)?;
        while runs.get(r + 1).is_some_and(|x| x.0 <= run) {
            r += 1;
        }
        for s in out.iter_mut().skip(i).take(runs.get(r).map_or(0, |x| x.1)) {
            s.at = at;
            at += s.size as u64;
            i += 1;
        }
    }
    Ok(out)
}

/// Finishes a file that was cut off: what lies behind the last good fragment goes, and the table is made. False if it was whole already.
pub fn repair<D: Disk>(mut disk: D) -> io::Result<bool> {
    let m = Movie::read(&mut disk)?;
    if m.whole {
        return Ok(false);
    }
    if m.video().is_none_or(|v| m.samples[v].is_empty()) {
        return Err(broken("nothing was recorded yet"));
    }
    disk.cut(m.end)?;
    let mut tables: Vec<Table> = vec![];
    for samples in &m.samples {
        let mut t = Table::default();
        let mut run: Vec<(u32, u32, bool)> = vec![];
        let (mut from, mut next) = (0, u64::MAX);
        for s in samples {
            if s.at != next && !run.is_empty() {
                t.add(from, &std::mem::take(&mut run));
            }
            if run.is_empty() {
                from = s.at;
            }
            run.push((s.len, s.size, s.key));
            next = s.at + s.size as u64;
        }
        if !run.is_empty() {
            t.add(from, &run);
        }
        tables.push(t);
    }
    Writer { disk, tracks: m.tracks, tables, end: m.end, count: 0 }.finish()?;
    Ok(true)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A disk in memory that takes no more than `room` bytes.
    pub struct Small {
        pub data: Cursor<Vec<u8>>,
        pub room: u64,
    }
    impl Small {
        pub fn new(room: u64) -> Small {
            Small { data: Cursor::new(vec![]), room }
        }
    }
    impl Read for Small {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.data.read(b)
        }
    }
    impl Seek for Small {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.data.seek(to)
        }
    }
    impl Write for Small {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let n = (self.room.saturating_sub(self.data.position())).min(b.len() as u64) as usize;
            if n == 0 && !b.is_empty() {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.data.write(&b[..n])
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Disk for Small {
        fn cut(&mut self, len: u64) -> io::Result<()> {
            self.data.get_mut().truncate(len as usize);
            Ok(())
        }
        fn settle(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn tracks() -> Vec<Track> {
        vec![
            Track { kind: Kind::Video { w: 640, h: 360 }, name: "Screen".into(), config: vec![1, 0x64, 0, 0x1f, 0xff], main: true },
            Track { kind: Kind::Sound, name: "All sound".into(), config: vec![0x11, 0x90], main: true },
            Track { kind: Kind::Sound, name: "Microphone".into(), config: vec![0x11, 0x90], main: false },
        ]
    }
    /// Half a second: 30 pictures and some sound, all bytes telling which fragment they are from.
    fn half(i: u32) -> Vec<Part> {
        let mut v = Part::new(0);
        (0..30).for_each(|n| v.add(&vec![i as u8; 100 + n as usize], 1500, n == 0));
        let mut out = vec![v];
        for t in 1..3 {
            let mut s = Part::new(t);
            (0..23 + i % 2).for_each(|_| s.add(&[i as u8 + 100; 40], PACKET, true));
            out.push(s);
        }
        out
    }
    fn check(m: &Movie, data: &[u8], fragments: u32) {
        assert_eq!(m.tracks, tracks());
        assert_eq!(m.samples[0].len(), 30 * fragments as usize);
        assert_eq!(m.len(0), fragments as u64 * 45_000);
        for (n, s) in m.samples[0].iter().enumerate() {
            assert_eq!((s.time, s.key, s.size), (n as u64 * 1500, n % 30 == 0, 100 + n as u32 % 30));
            assert!(data[s.at as usize..][..s.size as usize].iter().all(|b| *b as usize == n / 30));
        }
        assert_eq!(m.samples[1], m.samples[1].iter().enumerate().map(|(i, s)| Sample { time: i as u64 * 1024, len: 1024, size: 40, key: true, ..*s }).collect::<Vec<_>>());
    }

    #[test]
    fn a_file_is_good_while_it_grows_and_after_it_is_finished() {
        let mut w = Writer::new(Small::new(u64::MAX), tracks()).unwrap();
        for i in 0..5 {
            w.add(&half(i)).unwrap();
            let data = w.disk.data.get_ref().clone();
            let m = Movie::read(&mut Cursor::new(&data)).unwrap();
            assert!(!m.whole);
            check(&m, &data, i + 1);
        }
        let data = w.finish().unwrap().data.into_inner();
        let m = Movie::read(&mut Cursor::new(&data)).unwrap();
        assert!(m.whole);
        check(&m, &data, 5);
        assert_eq!(m.seconds(), 2.5);
    }
    #[test]
    fn cut_off_anywhere_it_keeps_every_whole_fragment() {
        let mut w = Writer::new(Small::new(u64::MAX), tracks()).unwrap();
        let mut ends = vec![w.bytes()];
        for i in 0..4 {
            w.add(&half(i)).unwrap();
            ends.push(w.bytes());
        }
        let grown = w.disk.data.get_ref().clone();
        let whole = w.finish().unwrap().data.into_inner();
        // Also in the middle of being finished: the new table is there, the head is still the old one.
        let mut torn = whole.clone();
        torn[HEAD as usize..HEAD as usize + 16].copy_from_slice(&grown[HEAD as usize..HEAD as usize + 16]);
        for (from, step) in [(&grown, 97), (&torn, 997)] {
            for len in (ends[1] as usize..=from.len()).step_by(step) {
                let mut d = Small::new(u64::MAX);
                d.data.get_mut().extend_from_slice(&from[..len]);
                assert!(repair(&mut d).unwrap());
                let data = d.data.into_inner();
                let m = Movie::read(&mut Cursor::new(&data)).unwrap();
                assert!(m.whole);
                check(&m, &data, ends.iter().filter(|e| **e as usize <= len).count() as u32 - 1);
            }
        }
        let mut d = Small::new(u64::MAX);
        d.data.get_mut().extend_from_slice(&whole);
        assert!(!repair(&mut d).unwrap(), "there is nothing to do");
        assert_eq!(d.data.into_inner(), whole);
        let mut d = Small::new(u64::MAX);
        d.data.get_mut().extend_from_slice(&grown[..ends[1] as usize - 1]);
        assert!(repair(&mut d).is_err(), "nothing in it is whole");
    }
    #[test]
    fn a_full_disk_costs_only_the_last_fragment() {
        let mut w = Writer::new(Small::new(31_800), tracks()).unwrap();
        let failed = (0..).find(|i| w.add(&half(*i)).is_err()).unwrap();
        assert!(failed > 2);
        assert_eq!(w.disk.data.get_ref().len() as u64, w.bytes(), "nothing half is left");
        let data = w.finish().unwrap().data.into_inner();
        check(&Movie::read(&mut Cursor::new(&data)).unwrap(), &data, failed);
        // Not even room for the table: it stays a file in fragments.
        let mut w = Writer::new(Small::new(u64::MAX), tracks()).unwrap();
        (0..3).for_each(|i| w.add(&half(i)).unwrap());
        w.disk.room = w.bytes() + 50;
        let mut disk = std::mem::replace(&mut w.disk, Small::new(0));
        let before = w.bytes();
        w.disk = Small { data: std::mem::take(&mut disk.data), room: disk.room };
        let mut b = Boxes::default();
        moov(&mut b, &w.tracks, &w.tables, false);
        assert!(w.append(&b.0).is_err());
        let data = w.disk.data.into_inner();
        assert_eq!(data.len() as u64, before);
        check(&Movie::read(&mut Cursor::new(&data)).unwrap(), &data, 3);
    }
    #[test]
    fn broken_files_are_refused_and_do_no_harm() {
        let mut w = Writer::new(Small::new(u64::MAX), tracks()).unwrap();
        w.add(&half(0)).unwrap();
        let whole = w.finish().unwrap().data.into_inner();
        // One byte wrong anywhere in the tables: an error or another result, but never a panic.
        for i in 0..whole.len() {
            for v in [0, 0x7f, 0xff] {
                let mut d = whole.clone();
                d[i] = v;
                let _ = Movie::read(&mut Cursor::new(&d));
            }
        }
        assert!(Movie::read(&mut Cursor::new(b"not a video at all".to_vec())).is_err());
    }
    impl Disk for &mut Small {
        fn cut(&mut self, len: u64) -> io::Result<()> {
            (**self).cut(len)
        }
        fn settle(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}
