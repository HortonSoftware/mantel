//! Takes parts out of the footage: as a video for the person, as a piece to play, or as one picture. All that can be copied is copied.
//!
//! A part can go over a gap, and is then as if the gap had never been, like a pause. It cannot go over a change of the size, the picture
//! rate or the tracks, because one video has only one of each: then there is a video for each side of it.
use crate::footage::{Footage, Info, RATE, STEP};
use crate::mp4::*;
use crate::read::{sound_of, Form, From, Reader};
use crate::store::{shrink_nv12, Room};
use crate::tape::silence;
use crate::trim;
use mantel_capture::shots::Picture;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

type Taken = Vec<(Info, File)>;

/// Where it may begin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// Where it was asked for, to a fiftieth of a second. The first pictures may have to be encoded again. If no encoder here can do that,
    /// it begins at the key before.
    Exact,
    /// At the key before, up to two seconds earlier while something moved and ten on a still screen. Nothing is encoded.
    Key,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub path: PathBuf,
    /// Where it lies in the footage.
    pub from: u64,
    pub to: u64,
    /// How many pictures were encoded again.
    pub again: usize,
}

fn nothing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "There is no footage of that any more.")
}
/// Those that fit in one video each.
fn alike(all: Taken) -> Vec<Taken> {
    let mut out: Vec<Taken> = vec![];
    for p in all {
        match out.last_mut() {
            Some(o) if o[0].0.form == p.0.form => o.push(p),
            _ => out.push(vec![p]),
        }
    }
    out
}
fn bytes(f: &mut File, s: &Sample) -> io::Result<Vec<u8>> {
    let mut b = vec![0; s.size as usize];
    f.seek(SeekFrom::Start(s.at))?;
    f.read_exact(&mut b)?;
    Ok(b)
}

/// The new video while it is put together.
struct Out<D: Disk> {
    w: Writer<D>,
    parts: Vec<Part>,
    /// The newest picture, and when it begins.
    held: Option<(u64, Vec<u8>, bool)>,
}
impl<D: Disk> Out<D> {
    fn picture(&mut self, at: u64, data: Vec<u8>, key: bool) -> io::Result<()> {
        let mut at = at;
        if let Some((from, old, key)) = self.held.take() {
            at = at.max(from + 1);
            self.parts[0].add(&old, (at - from) as u32, key);
        }
        self.held = Some((at, data, key));
        if self.parts[0].len() >= RATE {
            self.write()?;
        }
        Ok(())
    }
    fn write(&mut self) -> io::Result<()> {
        self.w.add(&self.parts)?;
        self.parts.iter_mut().enumerate().for_each(|(i, p)| *p = Part::new(i));
        Ok(())
    }
}

/// Puts what lies between two places into one video. Says where it really begins, and how many pictures were encoded again.
fn join<D: Disk>(all: &mut Taken, from: u64, to: u64, start: Start, disk: D) -> io::Result<(D, u64, usize)> {
    let mut disk = Some(disk);
    let mut out: Option<Out<D>> = None;
    let (mut begun, mut again) = (from, 0);
    // How long it is by now, in steps.
    let mut long = 0;
    for n in 0..all.len() {
        let next = all.get(n + 1).map(|p| p.0);
        let (info, file) = &mut all[n];
        let m = Movie::read(file)?;
        let v = m.video().filter(|v| *v == 0).ok_or(io::ErrorKind::InvalidData)?;
        let video = &m.samples[v];
        // In the time of this one.
        let mut lo = (from.max(info.from()) - info.from() + STEP / 2) / STEP;
        let hi = ((to.min(info.to()) - info.from()).div_ceil(STEP)).min(info.steps);
        let (mut first, mut new) = (0, vec![]);
        if out.is_none() {
            lo = lo.min(hi.saturating_sub(1));
            let Some(p) = trim::Plan::new(video, trim::Cut { from: lo, to: hi }) else { continue };
            first = p.first;
            if p.again() > 0 {
                if start == Start::Exact {
                    let mut b = vec![];
                    file.seek(SeekFrom::Start(0))?;
                    file.read_to_end(&mut b)?;
                    new = trim::again(From::Bytes(&b), video, p.first..p.copy, m.size(), &m.tracks[v].config).unwrap_or_default();
                }
                if new.is_empty() {
                    first = (0..=p.first).rev().find(|i| video[*i].key).unwrap_or(0);
                    lo = (video[first].time / STEP).min(lo);
                }
            }
            (begun, again) = (info.from() + lo * STEP, new.len());
        }
        let o = match &mut out {
            Some(o) => o,
            None => {
                let w = Writer::new(disk.take().ok_or(io::ErrorKind::Other)?, m.tracks.clone())?;
                out.insert(Out { w, parts: (0..m.tracks.len()).map(Part::new).collect(), held: None })
            }
        };
        // The last pictures can be a moment behind the end. They only have a place there if it goes on without a gap.
        let on = next.is_some_and(|i| i.run == info.run && i.from() == info.to());
        let end = if on { u64::MAX } else { hi * STEP };
        for (i, s) in video.iter().enumerate().skip(first) {
            let time = if i == 0 { info.lead as u64 } else { s.time };
            if time >= end {
                break;
            }
            let at = if o.held.is_none() { 0 } else { long * STEP + time.saturating_sub(lo * STEP) };
            match new.get(i - first) {
                Some(p) => o.picture(at, p.data.clone(), p.key)?,
                None => o.picture(at, bytes(file, s)?, s.key)?,
            }
        }
        for t in 1..m.tracks.len() {
            for i in lo..hi {
                match m.samples[t].get(i as usize) {
                    Some(s) => o.parts[t].add(&bytes(file, s)?, PACKET, true),
                    None => o.parts[t].add(silence(), PACKET, true),
                }
            }
        }
        long += hi - lo;
        o.write()?;
    }
    let mut o = out.ok_or_else(nothing)?;
    if let Some((at, data, key)) = o.held.take() {
        o.parts[0].add(&data, (long * STEP).saturating_sub(at).max(1) as u32, key);
    }
    o.write()?;
    Ok((o.w.finish()?, begun, again))
}

/// Saves what lies between two places as a video in a folder, or as several, see above. Footage that goes meanwhile is still in it.
pub fn save(footage: &Footage, from: u64, to: u64, start: Start, folder: &Path, name: &str) -> io::Result<Vec<Saved>> {
    let all = alike(footage.take(from, to));
    if all.is_empty() {
        return Err(nothing());
    }
    // As much as it can be at most, so that it does not fail at the very end.
    let need: u64 = all.iter().flatten().map(|p| p.0.bytes).sum();
    if crate::tape::free(&folder.join(name)) < need + crate::tape::LEAST {
        return Err(io::Error::new(io::ErrorKind::StorageFull, "There is not enough room on the disk."));
    }
    let mut out = vec![];
    for mut some in all {
        let Room { to: path, part, file } = Room::new(folder, name)?;
        let last = some.last().map_or(to, |p| p.0.to().min(to));
        let first = some[0].0.from().max(from);
        let done = join(&mut some, first, last, start, file).and_then(|(file, begun, again)| {
            drop(file);
            std::fs::rename(&part, &path).map(|_| Saved { path, from: begun, to: last, again })
        });
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        out.push(done?);
    }
    Ok(out)
}

/// A part of the footage as a whole MP4 file in memory, for whoever plays it.
pub struct Piece {
    pub bytes: Vec<u8>,
    /// Where it lies. It begins at a key, so earlier than asked for, and can end earlier, see [`piece`].
    pub from: u64,
    pub to: u64,
}
/// What lies between two places, up to the next gap or change. The next piece begins at its `to`. It is copied, and needs about as much
/// memory as there is on the disk: 2.5 MB a second at 20 Mbit/s.
pub fn piece(footage: &Footage, from: u64, to: u64) -> io::Result<Piece> {
    let mut all = footage.take(from, to);
    let end = all.windows(2).position(|p| p[0].0.run != p[1].0.run || p[0].0.to() != p[1].0.from()).map_or(all.len(), |i| i + 1);
    all.truncate(end);
    let Some(last) = all.last().map(|p| p.0) else { return Err(nothing()) };
    let first = from.max(all[0].0.from());
    let to = to.min(last.to());
    let (disk, from, _) = join(&mut all, first, to, Start::Key, Cursor::new(vec![]))?;
    Ok(Piece { bytes: disk.into_inner(), from, to })
}
impl Piece {
    /// Its pictures one after another. Their times count from `from` on.
    pub fn pictures(&self, form: Form) -> windows::core::Result<Reader> {
        Reader::of(From::Bytes(&self.bytes), form)
    }
    /// Left and right in turn, 48000 of each in a second, from `from` on. The first track is what players take. Empty if there is no sound.
    pub fn sound(&self) -> windows::core::Result<Vec<f32>> {
        let m = Movie::read(&mut Cursor::new(&self.bytes)).unwrap_or_default();
        if m.tracks.len() < 2 {
            return Ok(vec![]);
        }
        sound_of(From::Bytes(&self.bytes), 0)
    }
}

/// What was heard between two places that have no gap between them: left and right in turn, 48000 of each in a second, for all of the time
/// and beginning exactly there. It is silence where there is nothing. It goes on from what was heard before without a click.
pub fn sound(footage: &Footage, from: u64, to: u64) -> io::Result<Vec<f32>> {
    let pairs = |places: u64| (places * SOUND_RATE as u64 / RATE) as usize;
    let mut out = vec![0.0; pairs(to - from) * 2];
    // A decoder needs what comes before to be right from the start.
    let mut all = footage.take(from.saturating_sub(3 * STEP), to);
    let Some(run) = all.iter().find(|p| p.0.to() > from).map(|p| p.0.run) else { return Err(nothing()) };
    all.retain(|p| p.0.run == run);
    let mut w = None;
    let (mut part, mut begun) = (Part::new(0), 0);
    for (info, file) in &mut all {
        let m = Movie::read(file)?;
        let (Some(track), Some(samples)) = (m.tracks.get(1), m.samples.get(1)) else { return Ok(out) };
        if w.is_none() {
            let track = Track { main: true, ..track.clone() };
            w = Some(Writer::new(Cursor::new(vec![]), vec![track])?);
            begun = info.from() + (from.saturating_sub(3 * STEP).max(info.from()) - info.from()) / STEP * STEP;
        }
        let steps = begun.max(info.from()).saturating_sub(info.from()) / STEP..(to.min(info.to()) - info.from()).div_ceil(STEP).min(info.steps);
        for i in steps {
            match samples.get(i as usize) {
                Some(s) => part.add(&bytes(file, s)?, PACKET, true),
                None => part.add(silence(), PACKET, true),
            }
        }
    }
    let mut w = w.ok_or_else(nothing)?;
    w.add(&[part])?;
    let pcm = sound_of(From::Bytes(&w.finish()?.into_inner()), 0).map_err(|e| io::Error::other(e.message()))?;
    let skip = pairs(from - begun.min(from)) * 2;
    out.iter_mut().zip(pcm.iter().skip(skip)).for_each(|(o, v)| *o = *v);
    Ok(out)
}

/// What was seen at a place, not wider than `wide`. With [`Start::Key`] it is the key before, which is a good deal quicker, for looking
/// around. All that is read from the disk is read before it is decoded, so it holds nobody up.
pub fn picture(footage: &Footage, at: u64, wide: u32, start: Start) -> io::Result<Picture> {
    let p = piece(footage, at, at + 1)?;
    let bad = |e: windows::core::Error| io::Error::other(e.message());
    let mut r = p.pictures(Form::Nv12).map_err(bad)?;
    let f = match start {
        Start::Key => r.frame(),
        Start::Exact => r.at(((at - p.from.min(at)) as i64) * 1000 / 9),
    };
    let f = f.map_err(bad)?.ok_or_else(nothing)?;
    Ok(shrink_nv12(&f.px, f.w, f.h, wide))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::aac::Aac;
    use crate::footage::tests::ROOM;
    use crate::footage::Limits;
    use crate::gpu::Gpu;
    use crate::read::tests::{number, onset, Folder};
    use crate::reel::{Job, Reel};
    use crate::tape::Hear;
    use crate::video::tests::{bar, whole};
    use crate::video::*;
    use std::sync::Arc;
    use windows::Win32::Graphics::Direct3D::*;

    const HEAR: Hear = Hear { system: true, microphone: false };
    /// Footage of made-up pictures, ten a second, with a click whenever the 0th of 30 comes. Each part of the list is a run of so many
    /// seconds in this size.
    pub fn made(name: &str, runs: &[(i64, u32)], limits: Limits) -> (Footage, Folder) {
        let d = Folder::new(name);
        let f = Footage::open(&d.0, limits).unwrap();
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        for (n, (seconds, w)) in runs.iter().enumerate() {
            let shape = Shape { w: *w, h: 180, fps: 30 };
            let start = 1_000_000 + n as u64 * 600_000;
            let job = Job { footage: f.clone(), size: (*w, 180), fps: 30, hear: HEAR, from: 0, wall: Box::new(move |t| start + t as u64 / 10_000), trouble: Box::new(|e| panic!("{e}")) };
            let mut r = Reel::new(job).unwrap();
            let mut line = Line::new(|t| Encoder::processor(&gpu, shape, t)).unwrap();
            for i in 0..seconds * 10 {
                line.put(&gpu, Input::Draws(&whole(&bar(&gpu, *w, 180, i as u32 % 30))), i * SECOND / 10, i % 20 == 0).unwrap();
            }
            let (packets, config) = line.end().unwrap();
            r.config(&config);
            let pcm: Vec<f32> = (0..seconds * 96_000 + 8192).map(|i| if i / 2 % 144_000 < 900 { 0.8 } else { 0.0 }).collect();
            let end = seconds * 48_000 / 1024;
            let mut sound = Aac::new().unwrap().put(&pcm).unwrap().into_iter().filter(|s| s.0 < end).peekable();
            for p in packets {
                // Later than the pictures, as in life.
                while let Some(s) = sound.next_if(|s| s.0 * 1024 * SECOND / 48_000 < p.time - SECOND / 4) {
                    r.sound(&(0, s.0, s.1.into()));
                }
                r.video(&Arc::new(p));
            }
            sound.for_each(|s| r.sound(&(0, s.0, s.1.into())));
            r.pause(seconds * SECOND);
            r.finish().unwrap().join().unwrap();
        }
        (f, d)
    }
    fn frames(p: &Path) -> Vec<(i64, u32)> {
        let mut r = Reader::video(p, Form::Colours).unwrap();
        std::iter::from_fn(|| r.frame().unwrap()).map(|f| (f.time, number(&f))).collect()
    }
    /// The pictures follow each other, ten in a second, and the clicks come with their picture.
    fn check(p: &Path, seconds: f64) -> Vec<(i64, u32)> {
        let m = Movie::read(&mut File::open(p).unwrap()).unwrap();
        assert!(m.whole && (m.seconds() - seconds).abs() < 0.05, "{} is not {seconds}", m.seconds());
        assert_eq!(m.len(0) / STEP, m.len(1) / 1024);
        let f = frames(p);
        assert_eq!(f.len(), m.samples[0].len(), "all can be decoded");
        let pcm = crate::read::sound(p, 0).unwrap();
        for (time, _) in f.iter().skip(1).filter(|f| f.1 == 0) {
            let seen = *time as f64 / SECOND as f64;
            let heard = onset(&pcm, ((seen - 0.2) * 48_000.0) as usize) as f64 / 48_000.0;
            assert!((seen - heard).abs() < 0.012, "{seen} {heard}");
        }
        f
    }

    #[test]
    fn a_clip_over_many_videos_is_one_and_has_no_seam() {
        let (f, d) = made("clip", &[(34, 320)], ROOM);
        assert_eq!(f.take(0, u64::MAX).len(), 4);
        let to = d.0.join("videos");
        std::fs::create_dir_all(&to).unwrap();
        // From one key: nothing is encoded again, and it goes on over three seams.
        let s = save(&f, 5 * RATE, 32 * RATE, Start::Key, &to, "Clip a").unwrap();
        assert_eq!((s.len(), s[0].again), (1, 0));
        assert!(s[0].from.abs_diff(4 * RATE) <= STEP);
        let all = check(&s[0].path, 28.0);
        assert!(all.windows(2).all(|w| (w[0].1 + 1) % 30 == w[1].1), "{all:?}");
        assert!(all.iter().enumerate().skip(1).all(|(i, f)| (f.0 - i as i64 * SECOND / 10).abs() < SECOND / 40), "{all:?}");
        // Exactly from in between.
        let s = save(&f, 135 * RATE / 10, 15 * RATE, Start::Exact, &to, "Clip a").unwrap();
        assert!(s[0].path.ends_with("Clip a (2).mp4") && s[0].again == 5 && s[0].from.abs_diff(135 * RATE / 10) <= STEP, "{s:?}");
        let all = check(&s[0].path, 1.5);
        assert_eq!(all[0].1, 15, "13.5 seconds are picture 135");
        assert!(save(&f, 90 * RATE, 91 * RATE, Start::Exact, &to, "Clip a").is_err());
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 2);
    }
    #[test]
    fn a_gap_is_left_out_and_another_size_is_another_video() {
        let (f, d) = made("clip-gap", &[(4, 320), (4, 320), (4, 256)], ROOM);
        let s = save(&f, 0, 12 * RATE, Start::Exact, &d.0, "Clip").unwrap();
        assert_eq!(s.len(), 2);
        let all = check(&s[0].path, 8.0);
        assert_eq!((all[39].1, all[40].1), (9, 0), "the second run begins anew");
        check(&s[1].path, 4.0);
        // The last seconds reach over a short gap, but not over one of ten minutes.
        let end = f.list().sessions.last().unwrap().to;
        assert_eq!(f.back(end, 6).unwrap(), f.list().sessions[2].from);
    }
    #[test]
    fn a_clip_is_whole_although_its_beginning_is_deleted_meanwhile() {
        let (f, d) = made("clip-gone", &[(24, 320)], ROOM);
        let mut all = f.take(0, 24 * RATE);
        f.clear().unwrap();
        let path = d.0.join("a.mp4");
        let (file, from, _) = join(&mut all, 0, 24 * RATE, Start::Exact, crate::tape::create(&path).unwrap()).unwrap();
        drop(file);
        assert_eq!(from, 0);
        check(&path, 24.0);
    }
    #[test]
    fn pictures_and_sound_can_be_looked_up_and_played() {
        let (f, _d) = made("clip-look", &[(23, 320), (3, 320)], ROOM);
        let lit = |p: &Picture| (0..p.w as usize).filter(|x| p.bgra[(p.h as usize / 2 * p.w as usize + x) * 4 + 1] > 160).min().unwrap() as u32;
        for at in [0u64, 7, 99, 101, 229] {
            let p = picture(&f, at * RATE / 10 + RATE / 20, 160, Start::Exact).unwrap();
            assert_eq!((p.w, p.h), (160, 90));
            assert!((lit(&p) as i64 - (at as i64 % 30) * 4).abs() <= 1, "{at}: {}", lit(&p));
        }
        let p = picture(&f, 57 * RATE / 10, 4000, Start::Key).unwrap();
        assert!(p.w == 320 && (lit(&p) as i64 - 80).abs() <= 1, "the key at four seconds");
        // From one piece to the next until there is nothing more.
        let (mut at, mut heard, mut seen, mut n) = (RATE, 0, 0, 0);
        let end = f.list().sessions.last().unwrap().to;
        while at < end {
            let p = piece(&f, at, at + 8 * RATE).unwrap();
            assert!(p.from <= at && p.to > at);
            let skip = (at - p.from) as f64 / RATE as f64;
            let mut r = p.pictures(Form::Nv12).unwrap();
            while let Some(f) = r.frame().unwrap() {
                seen += (f.time as f64 / 1e7 >= skip - 0.02) as usize;
            }
            heard += p.sound().unwrap().len() / 2 - (skip * 48_000.0) as usize;
            (at, n) = (p.to, n + 1);
        }
        assert_eq!(n, 4, "a gap ends a piece");
        assert!((248..=254).contains(&seen), "{seen}");
        assert!((heard as f64 / 48_000.0 - 25.0).abs() < 0.2, "{heard}");
    }
}
