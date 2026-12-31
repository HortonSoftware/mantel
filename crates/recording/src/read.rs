//! Reads videos back: for the small pictures, for encoding a part again, and for the tests, which look at what really is in a file.
use crate::gpu::Gpu;
use crate::video::{contents, SECOND};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;

#[derive(Clone, Copy, PartialEq)]
pub enum Form {
    /// Blue, green, red.
    Colours,
    /// As encoders take it.
    Nv12,
}
pub struct Frame {
    pub time: i64,
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Width, height and seconds of a video, whoever made it.
pub fn about(path: &Path) -> Result<((u32, u32), f64)> {
    let mut r = Reader::video(path, Form::Colours)?;
    let f = r.frame()?.ok_or(MF_E_INVALIDREQUEST)?;
    Ok(((f.w, f.h), r.seconds()?))
}

pub struct Reader {
    r: IMFSourceReader,
    form: Form,
    w: u32,
    h: u32,
    /// Lines in memory, which can be more than are seen.
    lines: u32,
    /// From one line to the next.
    pitch: i32,
}
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// What is read: a file, or one in memory.
#[derive(Clone, Copy)]
pub enum From<'a> {
    Path(&'a Path),
    Bytes(&'a [u8]),
}
/// Who brings the pictures into the form that is wanted.
enum By<'a> {
    Nobody,
    Processor,
    /// It also decodes them.
    Card(&'a Gpu),
}
fn open(from: From, by: By) -> Result<IMFSourceReader> {
    crate::gpu::media()?;
    unsafe {
        let mut a = None;
        MFCreateAttributes(&mut a, 3)?;
        let a = a.ok_or_else(Error::empty)?;
        match by {
            By::Nobody => {}
            By::Processor => a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?,
            By::Card(gpu) => {
                a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &gpu.manager)?;
                a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            }
        }
        let r = match from {
            From::Path(p) => MFCreateSourceReaderFromURL(&HSTRING::from(p), &a)?,
            From::Bytes(b) => {
                let s = MFCreateMFByteStreamOnStream(&SHCreateMemStream(Some(b)).ok_or(E_OUTOFMEMORY)?)?;
                s.cast::<IMFAttributes>()?.SetString(&MF_BYTESTREAM_CONTENT_TYPE, w!("video/mp4"))?;
                MFCreateSourceReaderFromByteStream(&s, &a)?
            }
        };
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        Ok(r)
    }
}
fn halves(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

impl Reader {
    pub fn seconds(&self) -> Result<f64> {
        let v = unsafe { self.r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)? };
        Ok(u64::try_from(&v)? as f64 / SECOND as f64)
    }
    pub fn video(path: &Path, form: Form) -> Result<Reader> {
        Self::of(From::Path(path), form)
    }
    pub fn of(from: From, form: Form) -> Result<Reader> {
        unsafe {
            let r = open(from, if form == Form::Colours { By::Processor } else { By::Nobody })?;
            r.SetStreamSelection(VIDEO, true)?;
            let (w, h) = halves(r.GetNativeMediaType(VIDEO, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, if form == Form::Colours { &MFVideoFormat_RGB32 } else { &MFVideoFormat_NV12 })?;
            r.SetCurrentMediaType(VIDEO, None, &t)?;
            let mut out = Reader { r, form, w, h, lines: h, pitch: 0 };
            out.shape()?;
            Ok(out)
        }
    }
    /// Decoded and made smaller by the card, as colours, not wider than `wide`. Only what is shown comes back from it.
    pub fn small(from: From, gpu: &Gpu, wide: u32) -> Result<Reader> {
        unsafe {
            let r = open(from, By::Card(gpu))?;
            r.SetStreamSelection(VIDEO, true)?;
            let (all_w, all_h) = halves(r.GetNativeMediaType(VIDEO, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let (w, h) = crate::store::fitted((all_w, all_h), wide);
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
            // The height is not a whole number, and without this there would be a black line at the edge to make up for it.
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, ((all_w * h) as u64) << 32 | (all_h * w) as u64)?;
            r.SetCurrentMediaType(VIDEO, None, &t)?;
            let mut out = Reader { r, form: Form::Colours, w, h, lines: h, pitch: 0 };
            out.shape()?;
            Ok(out)
        }
    }
    fn shape(&mut self) -> Result<()> {
        unsafe {
            let t = self.r.GetCurrentMediaType(VIDEO)?;
            let (w, h) = halves(t.GetUINT64(&MF_MT_FRAME_SIZE)?);
            self.lines = h;
            let plain = w as i32 * if self.form == Form::Colours { 4 } else { 1 };
            self.pitch = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(plain, |v| v as i32);
        }
        Ok(())
    }
    /// Goes on from the key before this moment.
    pub fn seek(&mut self, time: i64) -> Result<()> {
        let to = |t: i64| unsafe { self.r.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(t.max(0))) };
        // The last moment counts as behind the end, and there Windows does not go.
        to(time).or_else(|_| to((self.seconds()? * SECOND as f64) as i64 - SECOND / 10)).or_else(|_| to(0))
    }
    pub fn frame(&mut self) -> Result<Option<Frame>> {
        let next = self.sample()?;
        next.map(|(time, s)| Ok(Frame { time, w: self.w, h: self.h, px: self.pixels(&s)? })).transpose()
    }
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }
    /// The next one as it comes from the decoder.
    pub fn sample(&mut self) -> Result<Option<(i64, IMFSample)>> {
        unsafe {
            loop {
                let (mut flags, mut time, mut sample) = (0, 0, None);
                self.r.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Ok(None);
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    self.shape()?;
                }
                if let Some(s) = sample {
                    return Ok(Some((time, s)));
                }
            }
        }
    }
    pub fn pixels(&self, s: &IMFSample) -> Result<Vec<u8>> {
        unsafe {
            let b = s.ConvertToContiguousBuffer()?;
            let two: Result<IMF2DBuffer> = b.cast();
            let (mut at, mut pitch) = (std::ptr::null_mut(), self.pitch);
            match &two {
                Ok(two) => two.Lock2D(&mut at, &mut pitch)?,
                Err(_) => {
                    b.Lock(&mut at, None, None)?;
                    if pitch < 0 {
                        // The last line comes first.
                        at = at.offset(-(pitch as isize) * (self.lines as isize - 1));
                    }
                }
            }
            let row = self.w as usize * if self.form == Form::Colours { 4 } else { 1 };
            let mut out = Vec::with_capacity(row * self.h as usize * 3 / 2);
            let mut lines = |from: usize, n: u32| (0..n as usize).for_each(|y| out.extend_from_slice(std::slice::from_raw_parts(at.offset((from + y) as isize * pitch as isize), row)));
            lines(0, self.h);
            if self.form == Form::Nv12 {
                lines(self.lines as usize, self.h / 2);
            }
            match &two {
                Ok(two) => two.Unlock2D()?,
                Err(_) => b.Unlock()?,
            }
            Ok(out)
        }
    }
    /// The picture that is seen at a moment.
    pub fn at(&mut self, time: i64) -> Result<Option<Frame>> {
        self.seek(time)?;
        let mut last = None;
        // Only the one that is wanted is copied.
        while let Some(s) = self.sample()? {
            if s.0 > time + SECOND / 1000 {
                last = last.or(Some(s));
                break;
            }
            last = Some(s);
        }
        last.map(|(time, s)| Ok(Frame { time, w: self.w, h: self.h, px: self.pixels(&s)? })).transpose()
    }
}

/// One track with sound, decoded: left and right in turn, from the start of the file on.
pub fn sound(path: &Path, track: u32) -> Result<Vec<f32>> {
    sound_of(From::Path(path), track)
}

/// Media Foundation can enumerate the last (disabled) audio track first. Give it just the requested
/// AAC packets in MP4 order. The timeline already feeds us one track for most playback requests.
fn isolate(file: &mut (impl std::io::Read + std::io::Seek), track: u32) -> std::io::Result<Option<Vec<u8>>> {
    use crate::mp4::{Kind, Movie, Part, Track, Writer};
    use std::io::{Cursor, Error, SeekFrom};
    let Ok(m) = Movie::read(file) else { return Ok(None) };
    let sounds: Vec<_> = m.tracks.iter().enumerate().filter(|(_, t)| t.kind == Kind::Sound).collect();
    if sounds.len() < 2 {
        return Ok(None);
    }
    let &(index, audio) = sounds.get(track as usize).ok_or_else(|| Error::other("There is no such audio track."))?;
    let mut out = Writer::new(Cursor::new(vec![]), vec![Track { main: true, ..audio.clone() }])?;
    let mut data = vec![];
    for chunk in m.samples[index].chunks(256) {
        let mut part = Part::new(0);
        for s in chunk {
            file.seek(SeekFrom::Start(s.at))?;
            data.resize(s.size as usize, 0);
            file.read_exact(&mut data)?;
            part.add(&data, s.len, s.key);
        }
        out.add(&[part])?;
    }
    Ok(Some(out.finish()?.into_inner()))
}
pub fn sound_of(from: From, track: u32) -> Result<Vec<f32>> {
    let one = match from {
        From::Path(p) => std::fs::File::open(p).and_then(|mut f| isolate(&mut f, track)),
        From::Bytes(b) => isolate(&mut std::io::Cursor::new(b), track),
    }
    .map_err(|_| Error::empty())?;
    let (from, track) = match &one {
        Some(b) => (From::Bytes(b), 0),
        None => (from, track),
    };
    unsafe {
        let r = open(from, By::Nobody)?;
        let is = |i: u32| r.GetNativeMediaType(i, 0).and_then(|t| t.GetGUID(&MF_MT_MAJOR_TYPE)).is_ok_and(|g| g == MFMediaType_Audio);
        let i = (0..16).filter(|i| is(*i)).nth(track as usize).ok_or_else(Error::empty)?;
        r.SetStreamSelection(i, true)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        r.SetCurrentMediaType(i, None, &t)?;
        let mut out: Vec<f32> = vec![];
        loop {
            let (mut flags, mut time, mut sample) = (0, 0i64, None);
            r.ReadSample(i, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))?;
            if let Some(s) = sample {
                // Where the file says it belongs, not merely behind the one before.
                let at = ((time as f64 * 48_000.0 / SECOND as f64).round() as usize) * 2;
                if at > out.len() {
                    out.resize(at, 0.0);
                }
                out.extend(contents(&s)?.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::aac::*;
    use crate::mp4::*;
    use crate::video::tests::{bar, whole};
    use crate::video::*;
    use windows::Win32::Graphics::Direct3D::*;

    pub struct Folder(pub std::path::PathBuf);
    impl Folder {
        pub fn new(name: &str) -> Folder {
            // Two tests may choose the same name, and run at the same time.
            static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("mantel-recording-{name}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Folder(p)
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    /// Which of the pictures of `bar` this is, for the first ones.
    pub fn number(f: &Frame) -> u32 {
        let row = f.h as usize / 2 * f.w as usize;
        let lit: Vec<usize> = (0..f.w as usize).filter(|x| f.px[(row + x) * 4 + 2] > 160).collect();
        assert!((14..=18).contains(&lit.len()), "{lit:?}");
        assert!(f.px[(f.w * 4 - 4) as usize] + 40 < f.px[f.px.len() - 4], "it stands on its head");
        (lit[0] as u32 + 4) / 8
    }
    /// Where the first loud sound is.
    pub fn onset(s: &[f32], from: usize) -> usize {
        s.iter().skip(from * 2).position(|v| v.abs() > 0.25).unwrap() / 2 + from
    }

    #[test]
    fn what_was_encoded_comes_back_at_its_time() {
        let dir = Folder::new("back");
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        let mut line = Line::new(|t| Encoder::processor(&gpu, Shape { w: 320, h: 180, fps: 30 }, t)).unwrap();
        for i in 0..30 {
            line.put(&gpu, Input::Draws(&whole(&bar(&gpu, 320, 180, i))), i as i64 * SECOND / 30, i == 0).unwrap();
        }
        let (packets, config) = line.end().unwrap();
        let mut aac = Aac::new().unwrap();
        // Silence, and half a second in a tone.
        let pcm: Vec<f32> = (0..48_000 * 2).map(|i| if i / 2 >= 24_000 { ((i / 2) as f32 * 0.2).sin() * 0.8 } else { 0.0 }).collect();
        let mut sound = aac.put(&pcm).unwrap();
        sound.extend(aac.end().unwrap());
        let path = dir.0.join("a.mp4");
        let file = std::fs::File::options().read(true).write(true).create_new(true).open(&path).unwrap();
        let tracks =
            vec![Track { kind: Kind::Video { w: 320, h: 180 }, name: "Screen".into(), config, main: true }, Track { kind: Kind::Sound, name: "All sound".into(), config: CONFIG.to_vec(), main: true }];
        let mut w = Writer::new(file, tracks).unwrap();
        let (mut v, mut s) = (Part::new(0), Part::new(1));
        packets.iter().for_each(|p| v.add(&p.data, 3000, p.key));
        sound.iter().for_each(|p| s.add(&p.1, 1024, true));
        w.add(&[v, s]).unwrap();
        {
            let mut r = Reader::video(&path, Form::Colours).unwrap();
            for i in 0..30 {
                let f = r.frame().unwrap().unwrap();
                assert_eq!((f.w, f.h, number(&f)), (320, 180, i), "while it grows");
                assert!((f.time - i as i64 * SECOND / 30).abs() < 200);
            }
            assert!(r.frame().unwrap().is_none());
        }
        w.finish().unwrap();
        let mut r = Reader::video(&path, Form::Colours).unwrap();
        assert_eq!((0..).map_while(|_| r.frame().unwrap()).map(|f| number(&f)).collect::<Vec<_>>(), (0..30).collect::<Vec<_>>());
        assert_eq!(number(&r.at(SECOND / 2 + 1000).unwrap().unwrap()), 15);
        let pcm = super::sound(&path, 0).unwrap();
        assert_eq!(sound.len(), 46, "whole packets only");
        assert!(onset(&pcm, 0).abs_diff(24_000) < 8);
    }
}
