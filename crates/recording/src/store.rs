//! The recordings: MP4 files in a folder, a small list of them, and a small picture of each. The files are what counts. If the list is
//! lost or broken it is made again from them, and a recording that was cut off is finished when the folder is opened.
use crate::mp4::{repair, Movie};
use crate::read::{about, Form, Reader};
use crate::tape::{create, PART};
use mantel_capture::png;
use mantel_capture::shots::Picture;
use mantel_capture::store::{name as capture_name, write};
use mantel_protocol::{json, Value};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const LIST: &str = "index.json";
const SMALL: &str = "thumbs";
/// How wide a small picture is at most.
const WIDE: u32 = 480;
/// How many files the topic has at most. Older ones come with the command.
pub const LATEST: usize = 200;
/// How many can be asked for at once.
pub const PAGE: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub file: String,
    pub w: u32,
    pub h: u32,
    /// Milliseconds since 1970, when it ended.
    pub time: u64,
    pub seconds: f64,
    pub bytes: u64,
}
#[derive(Default, Serialize, Deserialize)]
struct List {
    version: u32,
    /// Ids are never used twice.
    next: u64,
    videos: Vec<Entry>,
}

pub struct Store {
    folder: PathBuf,
    /// Oldest first.
    list: List,
}

/// What a new file is called: "Recording 2026-03-09 at 4.00.05 PM".
pub fn name(what: &str, time: u64) -> String {
    // The day and the clock are written as for a picture, only the first word is another one.
    let n = capture_name(time);
    format!("{what} {}", n.split_once(' ').map_or("", |p| p.1))
}
/// A place in `folder` that nothing has yet, not even something that is still being written.
pub fn place(folder: &Path, name: &str) -> PathBuf {
    let at = |n: u32| folder.join(if n == 1 { format!("{name}.mp4") } else { format!("{name} ({n}).mp4") });
    let taken = |p: &Path| p.exists() || part(p).exists();
    (1..).map(at).find(|p| !taken(p)).unwrap_or_default()
}
/// A place that is taken at once, with a file that is called `.part` until all is in it. Without that, two who write for a while could
/// be given the same name, and the second would replace the first.
pub struct Room {
    pub to: PathBuf,
    pub part: PathBuf,
    pub file: fs::File,
}
impl Room {
    pub fn new(folder: &Path, name: &str) -> io::Result<Room> {
        loop {
            let to = place(folder, name);
            let part = part(&to);
            match create(&part) {
                // Somebody was quicker, and may even have finished in between.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Ok(file) if to.exists() => {
                    drop(file);
                    let _ = fs::remove_file(&part);
                }
                r => return r.map(|file| Room { to, part, file }),
            }
        }
    }
}
fn part(p: &Path) -> PathBuf {
    let mut n = p.as_os_str().to_os_string();
    n.push(".");
    n.push(PART);
    n.into()
}

/// What has to be read from a file before it can be in the list. It takes a moment, so it is done before the store is asked for.
pub struct Read {
    file: String,
    w: u32,
    h: u32,
    time: u64,
    seconds: f64,
    bytes: u64,
    small: Option<Vec<u8>>,
}
impl Read {
    pub fn new(path: &Path) -> io::Result<Read> {
        let mut f = fs::File::open(path)?;
        let m = Movie::read(&mut f).ok().filter(|m| m.video().is_some_and(|v| !m.samples[v].is_empty()));
        let data = f.metadata()?;
        let time = data.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let ((w, h), seconds) = match m {
            Some(m) => (m.size(), m.seconds()),
            // Of another program. It can be played and shown, but not cut.
            None => about(path).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "there is no picture in it"))?,
        };
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(Read { file, w, h, time, seconds, bytes: data.len(), small: small(path, 0.0).and_then(|p| png::encode(&p).ok()) })
    }
}
/// What is seen at a moment, not wider than [`WIDE`].
pub fn small(path: &Path, seconds: f64) -> Option<Picture> {
    let mut r = Reader::video(path, Form::Colours).ok()?;
    if seconds > 0.0 {
        r.seek((seconds * 1e7) as i64).ok()?;
    }
    let f = r.frame().ok()??;
    Some(shrink(&f.px, f.w, f.h, WIDE))
}
/// How large a picture is that is not wider than `wide`.
pub fn fitted((w, h): (u32, u32), wide: u32) -> (u32, u32) {
    let wide = wide.max(1);
    if w <= wide {
        (w, h)
    } else {
        (wide, (h as u64 * wide as u64 / w as u64).max(1) as u32)
    }
}
/// The mean of all points that come together in one.
pub fn shrink(px: &[u8], w: u32, h: u32, wide: u32) -> Picture {
    let (tw, th) = fitted((w, h), wide);
    let mut bgra = Vec::with_capacity((tw * th * 4) as usize);
    let span = |i: u32, of: u32, from: u32| ((i as u64 * from as u64 / of as u64) as u32, (((i + 1) as u64 * from as u64).div_ceil(of as u64) as u32).min(from));
    for y in 0..th {
        let (y0, y1) = span(y, th, h);
        for x in 0..tw {
            let (x0, x1) = span(x, tw, w);
            let mut sum = [0u32; 3];
            for v in y0..y1 {
                let row = &px[((v * w + x0) * 4) as usize..((v * w + x1) * 4) as usize];
                row.chunks_exact(4).for_each(|p| (0..3).for_each(|c| sum[c] += p[c] as u32));
            }
            let n = (y1 - y0) * (x1 - x0);
            bgra.extend(sum.map(|s| ((s + n / 2) / n) as u8));
            bgra.push(255);
        }
    }
    Picture { w: tw, h: th, bgra }
}

/// The same for a picture as encoders take it: brightness for each point, and colour for four of them together.
pub fn shrink_nv12(px: &[u8], w: u32, h: u32, wide: u32) -> Picture {
    let (tw, th) = fitted((w, h), wide);
    let mut bgra = Vec::with_capacity((tw * th * 4) as usize);
    let colours = (w * h) as usize;
    let span = |i: u32, of: u32, from: u32| ((i as u64 * from as u64 / of as u64) as u32, (((i + 1) as u64 * from as u64).div_ceil(of as u64) as u32).min(from));
    let mut row = vec![0u32; tw as usize];
    for y in 0..th {
        let (y0, y1) = span(y, th, h);
        row.fill(0);
        for v in y0..y1 {
            let line = &px[(v * w) as usize..((v + 1) * w) as usize];
            row.iter_mut().enumerate().for_each(|(x, sum)| {
                let (x0, x1) = span(x as u32, tw, w);
                *sum += line[x0 as usize..x1 as usize].iter().map(|b| *b as u32).sum::<u32>();
            });
        }
        for x in 0..tw {
            let (x0, x1) = span(x, tw, w);
            let light = (row[x as usize] as f32 / ((y1 - y0) * (x1 - x0)) as f32 - 16.0) * 1.1644;
            let at = colours + ((y0 + y1) / 4 * w + (x0 + x1) / 4 * 2) as usize;
            let c = px.get(at..at + 2).unwrap_or(&[128, 128]);
            let (u, v) = (c[0] as f32 - 128.0, c[1] as f32 - 128.0);
            // As television counts the colours of ordinary screens.
            bgra.extend([light + 2.1124 * u, light - 0.2132 * u - 0.5329 * v, light + 1.7927 * v].map(|c| c.round().clamp(0.0, 255.0) as u8));
            bgra.push(255);
        }
    }
    Picture { w: tw, h: th, bgra }
}

impl Store {
    pub fn open(folder: &Path) -> io::Result<Store> {
        fs::create_dir_all(folder.join(SMALL))?;
        for f in fs::read_dir(folder)?.flatten() {
            let path = f.path();
            if path.extension().is_some_and(|e| e == PART) {
                rescue(&path);
            }
        }
        let path = folder.join(LIST);
        let read = fs::read(&path).ok().map(|b| serde_json::from_slice::<List>(&b));
        if let Some(Err(_)) = read {
            // Kept, in case somebody wants to see what became of it.
            let _ = fs::rename(&path, folder.join("index.broken.json"));
        }
        let mut s = Store { folder: folder.into(), list: read.and_then(|r| r.ok()).unwrap_or(List { version: 1, next: 1, videos: vec![] }) };
        s.meet()?;
        Ok(s)
    }
    /// Files that somebody took away leave the list, and new ones join it.
    fn meet(&mut self) -> io::Result<()> {
        let folder = self.folder.clone();
        let was = self.list.videos.len();
        // Only plain names: a list with another path in it must not lead `delete` to a file elsewhere.
        self.list.videos.retain(|e| Path::new(&e.file).file_name().is_some_and(|n| n == e.file.as_str()) && folder.join(&e.file).is_file());
        let mut changed = self.list.videos.len() != was;
        self.list.next = self.list.next.max(1 + self.list.videos.iter().map(|e| e.id).max().unwrap_or(0));
        let mut new = vec![];
        for f in fs::read_dir(&folder)?.flatten() {
            let Ok(name) = f.file_name().into_string() else { continue };
            if name.to_ascii_lowercase().ends_with(".mp4") && !self.list.videos.iter().any(|e| e.file == name) {
                // What cannot be read is somebody else's, and stays where it is.
                new.extend(Read::new(&f.path()).ok());
            }
        }
        new.sort_by_key(|r| r.time);
        changed |= !new.is_empty();
        for r in new {
            self.join(r);
        }
        if changed {
            self.keep()?;
        }
        Ok(())
    }
    fn keep(&self) -> io::Result<()> {
        write(&self.folder.join(LIST), &serde_json::to_vec_pretty(&self.list)?)
    }
    fn join(&mut self, r: Read) -> Entry {
        let e = Entry { id: self.list.next, file: r.file, w: r.w, h: r.h, time: r.time, seconds: r.seconds, bytes: r.bytes };
        self.list.next += 1;
        if let Some(b) = r.small {
            let _ = write(&self.small(&e), &b);
        }
        self.list.videos.push(e.clone());
        self.list.videos.sort_by_key(|e| (e.time, e.id));
        e
    }
    /// A file that lies in the folder already.
    pub fn add(&mut self, r: Read) -> Entry {
        if let Some(e) = self.list.videos.iter().find(|e| e.file == r.file) {
            return e.clone();
        }
        let e = self.join(r);
        // The recording is there. Without the list it is found again.
        let _ = self.keep();
        e
    }
    /// False if there is no such recording.
    pub fn delete(&mut self, id: u64) -> io::Result<bool> {
        let Some(e) = self.get(id).cloned() else { return Ok(false) };
        match fs::remove_file(self.path(&e)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let _ = fs::remove_file(self.small(&e));
        self.list.videos.retain(|e| e.id != id);
        self.keep()?;
        Ok(true)
    }
    pub fn folder(&self) -> &Path {
        &self.folder
    }
    pub fn path(&self, e: &Entry) -> PathBuf {
        self.folder.join(&e.file)
    }
    pub fn small(&self, e: &Entry) -> PathBuf {
        self.folder.join(SMALL).join(format!("{}.png", e.id))
    }
    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.list.videos.iter().find(|e| e.id == id)
    }
    /// Newest first.
    pub fn newest(&self) -> impl Iterator<Item = &Entry> {
        self.list.videos.iter().rev()
    }

    /// One as every module that makes files describes it.
    fn describe(&self, e: &Entry) -> Value {
        let mut v = json!({
            "id": e.id, "kind": "video", "path": self.path(e).to_string_lossy(), "name": e.file.strip_suffix(".mp4").unwrap_or(&e.file),
            "time": e.time, "width": e.w, "height": e.h, "bytes": e.bytes, "seconds": e.seconds
        });
        let small = self.small(e);
        if small.is_file() {
            v["thumb"] = json!(small.to_string_lossy());
        }
        v
    }
    /// The topic: the newest, and how many there are in all.
    pub fn latest(&self) -> Value {
        json!({ "files": self.newest().take(LATEST).map(|e| self.describe(e)).collect::<Vec<_>>(), "count": self.list.videos.len() })
    }
    /// What is older than one of them. None if that one is not there any more.
    pub fn older(&self, before: Option<u64>, limit: usize) -> Option<Value> {
        let from = match before {
            Some(id) => self.newest().position(|e| e.id == id)? + 1,
            None => 0,
        };
        Some(json!({ "files": self.newest().skip(from).take(limit.min(PAGE)).map(|e| self.describe(e)).collect::<Vec<_>>() }))
    }
}

/// Finishes a recording that was cut off, and gives it its name.
fn rescue(path: &Path) {
    // One that is still being written cannot be opened like this.
    let Ok(f) = fs::File::options().read(true).write(true).open(path) else { return };
    let whole = repair(f);
    let empty = whole.is_err() && fs::metadata(path).is_ok_and(|m| m.len() < 1 << 16);
    if whole.is_ok() {
        let to = path.with_extension("");
        let name = to.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let to = if to.exists() { (2..).map(|n| to.with_file_name(format!("{name} ({n}).mp4"))).find(|p| !p.exists()).unwrap_or(to) } else { to };
        let _ = fs::rename(path, to);
    } else if empty {
        // It ended before there was a picture.
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::aac::CONFIG;
    use crate::gpu::Gpu;
    use crate::mp4::*;
    use crate::read::tests::Folder;
    use crate::tape::create;
    use crate::video::tests::{bar, whole};
    use crate::video::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    /// A second of made-up pictures. Without `finish` it ends as if the power had gone.
    pub fn video(path: &Path, seconds: i64, finish: bool) {
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        let mut line = Line::new(|t| Encoder::processor(&gpu, Shape { w: 640, h: 360, fps: 30 }, t)).unwrap();
        for i in 0..seconds * 10 {
            line.put(&gpu, Input::Draws(&whole(&bar(&gpu, 640, 360, i as u32 % 36))), i * SECOND / 10, i % 10 == 0).unwrap();
        }
        let (packets, config) = line.end().unwrap();
        let tracks =
            vec![Track { kind: Kind::Video { w: 640, h: 360 }, name: "Screen".into(), config, main: true }, Track { kind: Kind::Sound, name: "System".into(), config: CONFIG.to_vec(), main: true }];
        let mut w = Writer::new(create(path).unwrap(), tracks).unwrap();
        for p in packets.chunks(10) {
            let mut v = Part::new(0);
            p.iter().for_each(|p| v.add(&p.data, 9000, p.key));
            w.add(&[v]).unwrap();
        }
        if finish {
            w.finish().unwrap();
        }
    }

    /// `samples/other.mp4` is a made-up one from ffmpeg, whose pictures do not lie in the order they are shown in.
    #[test]
    fn a_video_of_another_program_is_listed_but_not_cut() {
        let dir = Folder::new("other");
        let folder = dir.0.join("videos");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Clip.mp4");
        fs::write(&path, include_bytes!("../samples/other.mp4")).unwrap();
        assert!(Movie::read(&mut fs::File::open(&path).unwrap()).is_err());
        let s = Store::open(&folder).unwrap();
        let e = s.newest().next().unwrap().clone();
        assert_eq!((e.file.as_str(), e.w, e.h, e.seconds.round()), ("Clip.mp4", 320, 180, 2.0));
        assert!(s.small(&e).is_file());
        let room = Room::new(&folder, "Clip cut").unwrap();
        assert_eq!(crate::trim::trim(&path, room, crate::trim::Cut::near(0.5, 1.5, 2.0)).err().unwrap().to_string(), "Mantel did not record it");
        assert_eq!(fs::read_dir(&folder).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "mp4")).count(), 1);
    }
    #[test]
    fn recordings_are_found_again_and_cut_off_ones_finished() {
        let dir = Folder::new("store");
        let folder = dir.0.join("videos");
        let mut s = Store::open(&folder).unwrap();
        let at = place(&folder, &name("Recording", 1_773_072_005_000));
        assert!(at.file_name().unwrap().to_string_lossy().starts_with("Recording 2026-03-09 at "));
        video(&at, 2, true);
        assert_ne!(place(&folder, &name("Recording", 1_773_072_005_000)), at);
        let one = s.add(Read::new(&at).unwrap());
        assert_eq!((one.id, one.w, one.h), (1, 640, 360));
        assert!((one.seconds - 2.0).abs() < 0.01);
        let p = png::load(&s.small(&one)).unwrap();
        assert_eq!((p.w, p.h), (480, 270));
        assert!(p.bgra.chunks(4).any(|c| c[0] > 128) && p.bgra.chunks(4).any(|c| c[0] < 128));

        // The program was killed: a file that was cut off, one that had not begun, and no list.
        video(&folder.join("Recording b.mp4.part"), 3, false);
        fs::write(folder.join("Recording c.mp4.part"), b"half").unwrap();
        fs::write(folder.join(LIST), b"{").unwrap();
        fs::write(folder.join("other.mp4"), b"not a video").unwrap();
        let mut s = Store::open(&folder).unwrap();
        let files: Vec<_> = s.newest().map(|e| (e.file.clone(), e.seconds.round())).collect();
        assert_eq!(files, [("Recording b.mp4".to_string(), 3.0), (one.file.clone(), 2.0)]);
        assert!(folder.join("other.mp4").exists() && !folder.join("Recording c.mp4.part").exists());

        let v = s.latest();
        assert_eq!((v["count"].as_u64(), v["files"][0]["name"].as_str(), v["files"][0]["kind"].as_str()), (Some(2), Some("Recording b"), Some("video")));
        // The library reads it with the type of the protocol, which leaves out what does not fit.
        assert_eq!(mantel_protocol::files::Files::read(&v).files.len(), 2);
        let id = v["files"][0]["id"].as_u64().unwrap();
        let older = s.older(Some(id), 10).unwrap();
        assert_eq!((older["files"].as_array().unwrap().len(), older.get("count")), (1, None));
        assert!(s.older(Some(99), 10).is_none());
        let small = PathBuf::from(v["files"][0]["thumb"].as_str().unwrap());
        assert!(s.delete(id).unwrap() && !s.delete(id).unwrap());
        assert!(!small.exists() && !folder.join("Recording b.mp4").exists());
    }
    #[test]
    fn what_is_being_written_is_left_alone() {
        let dir = Folder::new("store-busy");
        let path = dir.0.join("Recording.mp4.part");
        let mut f = create(&path).unwrap();
        std::io::Write::write_all(&mut f, b"now").unwrap();
        Store::open(&dir.0).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn a_list_leads_to_no_file_elsewhere() {
        let top = std::env::temp_dir().join(format!("mantel-recording-elsewhere-{}", std::process::id()));
        let folder = top.join("videos");
        fs::create_dir_all(&folder).unwrap();
        let other = top.join("other.mp4");
        fs::write(&other, b"of somebody else").unwrap();
        for file in ["../other.mp4".to_string(), other.to_string_lossy().into_owned()] {
            let e = Entry { id: 1, file, w: 2, h: 2, time: 1, seconds: 1.0, bytes: 1 };
            fs::write(folder.join(LIST), serde_json::to_vec(&List { version: 1, next: 2, videos: vec![e] }).unwrap()).unwrap();
            let mut s = Store::open(&folder).unwrap();
            assert!(s.newest().next().is_none() && !s.delete(1).unwrap());
        }
        assert!(other.exists());
        fs::remove_dir_all(&top).unwrap();
    }
}
