//! Cuts a part out of a recording into a new file. The start and the end each fall on the edge of a packet of sound, 21.3 milliseconds
//! apart, so that sound and pictures stay together exactly: at most 10.7 milliseconds from where they were asked for.
//!
//! The pictures up to the end are copied as they are. A decoder can only begin at a key, of which there is one every two seconds, or
//! every five on a still screen. If the start is not at one, the pictures from there to the next key are encoded again and the rest is
//! copied. That takes an encoder that describes its pictures in the same way as the one that made the file; if there is none here, all
//! of them are encoded again. Nothing of what was cut away is in the new file.
use crate::gpu::Gpu;
use crate::mp4::*;
use crate::read::{Form, From, Reader};
use crate::store::Room;
use crate::video::*;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use windows::Win32::Graphics::Direct3D::*;

/// Edges are counted in packets of sound.
pub const STEP: f64 = PACKET as f64 / SOUND_RATE as f64;
/// A packet in the time of a video track.
const PER: u64 = PACKET as u64 * VIDEO_RATE as u64 / SOUND_RATE as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub from: u64,
    pub to: u64,
}
impl Cut {
    /// The edges next to these seconds.
    pub fn near(from: f64, to: f64, seconds: f64) -> Cut {
        let all = (seconds / STEP).ceil().max(1.0) as u64;
        let from = ((from / STEP).round().max(0.0) as u64).min(all - 1);
        Cut { from, to: ((to / STEP).round().max(0.0) as u64).clamp(from + 1, all) }
    }
    pub fn seconds(&self) -> (f64, f64) {
        (self.from as f64 * STEP, self.to as f64 * STEP)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The picture that is seen at the start, and the first one that is not in it any more.
    pub first: usize,
    pub end: usize,
    /// From here on the pictures are copied.
    pub copy: usize,
}
impl Plan {
    pub fn new(video: &[Sample], cut: Cut) -> Option<Plan> {
        let (from, to) = (cut.from * PER, cut.to * PER);
        let mut first = video.partition_point(|s| s.time <= from).checked_sub(1)?;
        // A key that comes within half a step is meant, and is seen that little bit earlier.
        first += video.get(first + 1).is_some_and(|s| s.key && s.time - from <= PER / 2) as usize;
        let end = video.partition_point(|s| s.time < to);
        let copy = (first..end).find(|i| video[*i].key).unwrap_or(end);
        (first < end).then_some(Plan { first, end, copy })
    }
    /// How many pictures have to be encoded again.
    pub fn again(&self) -> usize {
        self.copy - self.first
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    /// Where the edges are in the old file, in seconds.
    pub from: f64,
    pub to: f64,
    /// How many pictures were encoded again, and of how many.
    pub again: usize,
    pub pictures: usize,
}

fn failed(e: windows::core::Error) -> io::Error {
    io::Error::other(e.message())
}

/// On the card with this many pictures in a second, or on the processor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Card(u32),
    Processor,
}
/// All that a file of ours can have been made with. The description of the pictures depends on it.
const WAYS: [By; 5] = [By::Card(60), By::Card(144), By::Card(120), By::Card(30), By::Processor];

/// Encodes some of the pictures again. With `like` it gives up as soon as it is seen that the pictures are described in another way.
fn encode(gpu: &Gpu, from: From, video: &[Sample], range: std::ops::Range<usize>, size: (u32, u32), by: By, like: Option<&[u8]>) -> windows::core::Result<(Vec<Packet>, Vec<u8>)> {
    let other = || windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "the pictures are described in another way");
    let shape = |fps| Shape { w: size.0, h: size.1, fps };
    let mut line = Line::new(|t| match by {
        By::Card(fps) => Encoder::card(gpu, shape(fps), t),
        By::Processor => Encoder::processor(gpu, shape(30), t),
    })?;
    let when = |i: usize| (video[i].time * 1000 / 9) as i64;
    let mut r = Reader::of(from, Form::Nv12)?;
    let mut i = (0..=range.start).rev().find(|i| video[*i].key).unwrap_or(0);
    r.seek(when(i))?;
    let mut key = None;
    while let Some(f) = r.frame()? {
        // Going to a place can end at an earlier key.
        if f.time < when(i) - 100 {
            continue;
        }
        if range.contains(&i) {
            let first = key.is_none_or(|k| f.time - k >= 2 * SECOND);
            if first {
                key = Some(f.time);
            }
            line.put(gpu, Input::Pixels(&f.px), f.time, first)?;
            if like.zip(line.encoder.config.as_deref()).is_some_and(|(a, b)| a != b) {
                return Err(other());
            }
        }
        i += 1;
        if i == range.end {
            break;
        }
    }
    let (packets, config) = line.end()?;
    if packets.len() != range.len() {
        return Err(windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "some pictures could not be read"));
    }
    if like.is_some_and(|l| l != config) {
        return Err(other());
    }
    Ok((packets, config))
}
fn device() -> windows::core::Result<Gpu> {
    Gpu::new(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Gpu::new(D3D_DRIVER_TYPE_WARP))
}
/// Some of the pictures again, so that they fit in one file with the rest. None if no encoder here makes them like that.
pub fn again(from: From, video: &[Sample], range: std::ops::Range<usize>, size: (u32, u32), config: &[u8]) -> Option<Vec<Packet>> {
    let mut gpu = device().ok()?;
    for by in WAYS {
        if let Ok(p) = encode(&gpu, from, video, range.clone(), size, by, Some(config)) {
            return Some(p.0);
        }
        // Whatever went wrong there may have cost the device.
        if gpu.lost() {
            gpu = device().ok()?;
        }
    }
    None
}

/// Writes the part to a new file, which has its name only when it is whole.
pub fn trim(path: &Path, room: Room, cut: Cut) -> io::Result<Done> {
    let Room { to, part, file } = room;
    let done = make(path, file, cut).and_then(|d| std::fs::rename(&part, to).map(|()| d));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}
fn make(path: &Path, file: File, cut: Cut) -> io::Result<Done> {
    let mut old = File::open(path)?;
    let m = Movie::read(&mut old).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Mantel did not record it"))?;
    let v = m.video().ok_or(io::ErrorKind::InvalidData)?;
    let video = &m.samples[v];
    let plan = Plan::new(video, cut).ok_or_else(|| io::Error::other("there is no picture in this part"))?;
    let mut tracks = m.tracks.clone();
    let mut new: Vec<Packet> = vec![];
    let mut copy = plan.copy;
    if plan.again() > 0 {
        match again(From::Path(path), video, plan.first..plan.copy, m.size(), &tracks[v].config) {
            Some(p) => new = p,
            None => {
                let gpu = device().map_err(failed)?;
                let all = |by| encode(&gpu, From::Path(path), video, plan.first..plan.end, m.size(), by, None);
                let p = all(By::Card(60)).or_else(|_| all(By::Processor)).map_err(failed)?;
                (new, tracks[v].config, copy) = (p.0, p.1, plan.end);
            }
        }
    }
    write(&mut old, &m, v, tracks, plan, cut, &new, file)?;
    let (from, to) = cut.seconds();
    Ok(Done { from, to, again: copy - plan.first, pictures: plan.end - plan.first })
}

#[allow(clippy::too_many_arguments)]
fn write(old: &mut File, m: &Movie, v: usize, tracks: Vec<Track>, plan: Plan, cut: Cut, new: &[Packet], to: File) -> io::Result<()> {
    let video = &m.samples[v];
    let mut read = |s: &Sample| -> io::Result<Vec<u8>> {
        let mut b = vec![0; s.size as usize];
        old.seek(SeekFrom::Start(s.at))?;
        old.read_exact(&mut b)?;
        Ok(b)
    };
    let mut w = Writer::new(to, tracks)?;
    let mut parts: Vec<Part> = (0..m.tracks.len()).map(Part::new).collect();
    let (from, end) = (cut.from * PER, cut.to * PER);
    let mut heard = cut.from as usize;
    for i in plan.first..plan.end {
        // The first one is seen from the start on, the last one up to the end.
        let next = if i + 1 < plan.end { video[i + 1].time } else { end };
        let len = (next - if i == plan.first { from } else { video[i].time }) as u32;
        match new.get(i - plan.first) {
            Some(p) => parts[v].add(&p.data, len, p.key),
            None => parts[v].add(&read(&video[i])?, len, video[i].key),
        }
        if parts[v].len() >= VIDEO_RATE as u64 || i + 1 == plan.end {
            // The sound of the same time.
            let until = if i + 1 == plan.end { cut.to } else { next / PER } as usize;
            for t in (0..m.tracks.len()).filter(|t| *t != v) {
                for s in m.samples[t].get(heard..until.min(m.samples[t].len())).unwrap_or_default() {
                    parts[t].add(&read(s)?, s.len, true);
                }
            }
            heard = until;
            w.add(&parts)?;
            parts = (0..m.tracks.len()).map(Part::new).collect();
        }
    }
    w.finish().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aac::{Aac, CONFIG};
    use crate::read::sound;
    use crate::read::tests::{number, onset, Folder};
    use crate::tape::create;
    use crate::video::tests::{bar, whole};

    /// Four seconds of 30 pictures each with a key every second, and a click in the sound every half second.
    fn made(dir: &Folder, card: bool) -> Option<std::path::PathBuf> {
        let gpu = Gpu::new(if card { D3D_DRIVER_TYPE_HARDWARE } else { D3D_DRIVER_TYPE_WARP }).ok()?;
        let shape = |fps| Shape { w: 320, h: 180, fps };
        let mut line = Line::new(|t| if card { Encoder::card(&gpu, shape(60), t) } else { Encoder::processor(&gpu, shape(30), t) }).ok()?;
        for i in 0..120 {
            line.put(&gpu, Input::Draws(&whole(&bar(&gpu, 320, 180, i % 36))), i as i64 * SECOND / 30, i % 30 == 0).unwrap();
        }
        let (packets, config) = line.end().unwrap();
        let mut aac = Aac::new().unwrap();
        let pcm: Vec<f32> = (0..48_000 * 4 * 2 + 8192).map(|i| if i / 2 % 24_000 < 900 && i / 2 > 900 { 0.8 } else { 0.0 }).collect();
        let sound: Vec<_> = aac.put(&pcm).unwrap().into_iter().take(188).collect();
        let path = dir.0.join("long.mp4");
        let tracks =
            vec![Track { kind: Kind::Video { w: 320, h: 180 }, name: "Screen".into(), config, main: true }, Track { kind: Kind::Sound, name: "System".into(), config: CONFIG.to_vec(), main: true }];
        let mut w = Writer::new(create(&path).unwrap(), tracks).unwrap();
        let (mut v, mut s) = (Part::new(0), Part::new(1));
        packets.iter().for_each(|p| v.add(&p.data, 3000, p.key));
        sound.iter().for_each(|p| s.add(&p.1, PACKET, true));
        w.add(&[v, s]).unwrap();
        w.finish().unwrap();
        Some(path)
    }
    fn frames(p: &Path) -> Vec<(i64, u32)> {
        let mut r = Reader::video(p, Form::Colours).unwrap();
        std::iter::from_fn(|| r.frame().unwrap()).map(|f| (f.time, number(&f))).collect()
    }
    /// The part has exactly the pictures of the old one, from the edge on, and the clicks at the same distance.
    fn check(old: &Path, new: &Path, d: Done) {
        let (a, b) = (frames(old), frames(new));
        let from = (d.from * SECOND as f64) as i64;
        let first = a.iter().rposition(|f| f.0 <= from + 100).unwrap();
        assert_eq!(b.len(), d.pictures);
        for (i, f) in b.iter().enumerate() {
            assert_eq!(f.1, a[first + i].1, "picture {i}");
            assert!((f.0 - (a[first + i].0 - from).max(0)).abs() < 300, "picture {i} at {}", f.0);
        }
        let m = Movie::read(&mut File::open(new).unwrap()).unwrap();
        assert!((m.seconds() - (d.to - d.from)).abs() < 1e-3, "{}", m.seconds());
        assert_eq!(m.len(0) * 48 / 90, m.len(1));
        // The first click after the start.
        let click = (1..8).map(|i| i as f64 * 0.5).find(|c| *c > d.from + 0.03).unwrap() - d.from;
        assert!((onset(&sound(new, 0).unwrap(), 1200) as f64 / 48_000.0 - click).abs() < 0.001);
    }

    fn room(dir: &Folder) -> Room {
        Room::new(&dir.0, "part").unwrap()
    }

    #[test]
    fn two_cuts_at_the_same_time_are_two_files() {
        let dir = Folder::new("trim-twice");
        let old = made(&dir, false).unwrap();
        // The second is asked for before the first is written, and is ready sooner.
        let (a, b) = (room(&dir), room(&dir));
        let (first, second) = (a.to.clone(), b.to.clone());
        trim(&old, b, Cut::near(2.0, 4.0, 4.0)).unwrap();
        trim(&old, a, Cut::near(0.0, 1.0, 4.0)).unwrap();
        let long = |p: &Path| Movie::read(&mut File::open(p).unwrap()).unwrap().seconds();
        assert!((long(&first) - 1.0).abs() < 0.03 && (long(&second) - 2.0).abs() < 0.03);
        // One that fails leaves nothing behind.
        let c = room(&dir);
        let part = c.part.clone();
        assert!(trim(&dir.0.join("none.mp4"), c, Cut::near(0.0, 1.0, 4.0)).is_err());
        assert!(!part.exists());
    }
    #[test]
    fn at_a_key_all_is_copied() {
        let dir = Folder::new("trim-key");
        let old = made(&dir, false).unwrap();
        let new = dir.0.join("part.mp4");
        // 2.005 seconds is the edge next to two seconds, within the picture that is a key.
        let cut = Cut::near(2.0, 3.3, 4.0);
        let d = trim(&old, room(&dir), cut).unwrap();
        assert_eq!((d.again, d.pictures), (0, 40));
        assert!((d.from - 2.0).abs() < 0.0107 && (d.to - 3.3).abs() < 0.0107);
        check(&old, &new, d);
        // The copied pictures are the same to the last byte.
        let bytes = |p: &Path, i: usize| {
            let mut f = File::open(p).unwrap();
            let s = Movie::read(&mut f).unwrap().samples[0][i];
            let mut b = vec![0; s.size as usize];
            f.seek(SeekFrom::Start(s.at)).unwrap();
            f.read_exact(&mut b).unwrap();
            b
        };
        assert_eq!(bytes(&old, 70), bytes(&new, 10));
    }
    #[test]
    fn between_keys_only_the_first_pictures_are_encoded_again() {
        for card in [false, true] {
            let dir = Folder::new(if card { "trim-card" } else { "trim-between" });
            let Some(old) = made(&dir, card) else {
                eprintln!("no encoder on the card");
                continue;
            };
            let new = dir.0.join("part.mp4");
            let d = trim(&old, room(&dir), Cut::near(1.4, 3.7, 4.0)).unwrap();
            println!("card {card}: {} of {} pictures encoded again", d.again, d.pictures);
            assert_eq!(d.again, 18, "from picture 42 to the key at 60");
            check(&old, &new, d);
        }
    }
    #[test]
    fn a_file_of_another_encoder_is_encoded_again_as_a_whole() {
        let dir = Folder::new("trim-other");
        let old = made(&dir, false).unwrap();
        // The level in the description is another one: it says the same about the pictures, but not in the same way.
        let mut b = std::fs::read(&old).unwrap();
        let config = Movie::read(&mut File::open(&old).unwrap()).unwrap().tracks[0].config.clone();
        while let Some(at) = b.windows(config.len()).position(|w| w == config) {
            b[at + 3] = 50;
        }
        std::fs::write(&old, b).unwrap();
        let new = dir.0.join("part.mp4");
        let d = trim(&old, room(&dir), Cut::near(1.4, 2.6, 4.0)).unwrap();
        assert_eq!(d.again, d.pictures);
        check(&old, &new, d);
    }
    #[test]
    fn edges_are_found_and_kept_apart() {
        let c = Cut::near(1.0, 1.0, 10.0);
        assert_eq!((c.from, c.to), (47, 48));
        assert_eq!(Cut::near(-5.0, 99.0, 10.0), Cut { from: 0, to: 469 });
        assert_eq!(Cut::near(50.0, 99.0, 10.0), Cut { from: 468, to: 469 });
        let s = |time, len, key| Sample { at: 0, size: 0, time, len, key };
        // An edge a few milliseconds before a key is no reason to encode anything.
        let keys = [s(0, 1000, true), s(1000, 1500, false), s(2500, 1500, true), s(4000, 90_000, false)];
        assert_eq!(Plan::new(&keys, Cut { from: 1, to: 2 }).unwrap(), Plan { first: 2, end: 3, copy: 2 });
        // One still picture for all of it.
        let still = [s(0, 900_000, true), s(900_000, 90_000, false)];
        assert_eq!(Plan::new(&still, Cut::near(5.0, 6.0, 11.0)).unwrap(), Plan { first: 0, end: 1, copy: 0 });
        assert_eq!(Plan::new(&still, Cut::near(10.5, 11.0, 11.0)).unwrap(), Plan { first: 1, end: 2, copy: 2 });
    }
}
