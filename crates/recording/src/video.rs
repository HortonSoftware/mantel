//! Turns pictures into H.264, on the graphics card where it can, otherwise with Windows' own encoder on the processor. The pictures come
//! whenever there is something new, not at a fixed rate.
use crate::gpu::{Draw, Gpu};
use std::collections::VecDeque;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VARIANT;

/// Times here are in units of 100 nanoseconds, as Windows counts them.
pub const SECOND: i64 = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub w: u32,
    pub h: u32,
    /// The most pictures in a second.
    pub fps: u32,
}
impl Shape {
    /// What the content of a screen needs to stay sharp while it moves. A still one costs a fraction of it.
    pub fn bits(&self) -> u32 {
        ((self.w as u64 * self.h as u64 * self.fps as u64 / 10) as u32).clamp(3_000_000, 50_000_000)
    }
    /// The size of the video for something this large: even, and not more than encoders and players take.
    pub fn fit(w: u32, h: u32, fps: u32) -> Shape {
        let k = (4096.0 / w as f64).min(2304.0 / h as f64).min(1.0);
        // Encoders refuse what is smaller than this.
        let even = |v: u32, least: u32| (((v as f64 * k).round() as u32) & !1).max(least);
        Shape { w: even(w, 146), h: even(h, 98), fps }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    /// As it lies in an MP4 file: each part with its length before it.
    pub data: Vec<u8>,
    pub time: i64,
    pub key: bool,
}

/// What an encoder on the graphics card has to say, from one of its own threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// It takes another picture.
    Need,
    Have,
    /// All that it was given has come out.
    Done,
    Broken,
}
pub type Tell = Arc<dyn Fn(Said) + Send + Sync>;

pub enum Input<'a> {
    Draws(&'a [Draw<'a>]),
    /// Pixels in the form NV12.
    Pixels(&'a [u8]),
}

pub struct Encoder {
    mft: IMFTransform,
    api: ICodecAPI,
    how: How,
    pub shape: Shape,
    /// How many pictures it takes now.
    room: u32,
    last: i64,
    /// What decoders have to know, once the first picture has come out.
    pub config: Option<Vec<u8>>,
    pub out: VecDeque<Packet>,
    pub done: bool,
}
enum How {
    Card(IMFVideoSampleAllocatorEx),
    Processor { to: ID3D11Texture2D, by: ID3D11Texture2D, tell: Tell },
}

#[implement(IMFAsyncCallback)]
struct Ear {
    of: IMFMediaEventGenerator,
    tell: Tell,
}
#[allow(non_upper_case_globals)]
impl IMFAsyncCallback_Impl for Ear_Impl {
    fn GetParameters(&self, _: *mut u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, result: Ref<IMFAsyncResult>) -> Result<()> {
        let event = unsafe { self.of.EndGetEvent(result.as_ref()) };
        let Ok(event) = event else {
            // It was shut down, or its device is gone.
            (self.tell)(Said::Broken);
            return Ok(());
        };
        let (kind, status) = unsafe { (event.GetType().unwrap_or(0), event.GetStatus().unwrap_or(S_OK)) };
        // Asked for before it is told, so that nothing waits for the one who is told.
        let next = unsafe { self.of.BeginGetEvent(&self.to_interface::<IMFAsyncCallback>(), None) };
        match MF_EVENT_TYPE(kind as i32) {
            _ if status.is_err() => (self.tell)(Said::Broken),
            METransformNeedInput => (self.tell)(Said::Need),
            METransformHaveOutput => (self.tell)(Said::Have),
            METransformDrainComplete => (self.tell)(Said::Done),
            _ => {}
        }
        if next.is_err() {
            (self.tell)(Said::Broken);
        }
        Ok(())
    }
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}
fn kind(shape: Shape, sub: &GUID) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, sub)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(shape.w, shape.h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(shape.fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

/// The encoder of the card the device is on.
fn on_card(gpu: &Gpu) -> Result<IMFTransform> {
    unsafe {
        let mut a = None;
        MFCreateAttributes(&mut a, 1)?;
        let a = a.ok_or_else(Error::empty)?;
        let luid = std::slice::from_raw_parts(&gpu.adapter as *const LUID as *const u8, size_of::<LUID>());
        a.SetBlob(&MFT_ENUM_ADAPTER_LUID, luid)?;
        let out = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        let (mut list, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, None, Some(&out), &a, &mut list, &mut n)?;
        let found: Vec<IMFActivate> = (0..n as usize).filter_map(|i| list.add(i).read()).collect();
        CoTaskMemFree(Some(list as _));
        found.first().ok_or_else(|| Error::new(MF_E_NOT_FOUND, "the graphics card has no encoder"))?.ActivateObject()
    }
}

impl Encoder {
    /// On the card if that works, otherwise on the processor.
    pub fn new(gpu: &Gpu, shape: Shape, bits: Option<u32>, tell: Tell) -> Result<Encoder> {
        let slow = Shape { fps: shape.fps.min(30), ..shape };
        Self::card_with(gpu, shape, bits.unwrap_or(shape.bits()), tell.clone()).or_else(|_| Self::processor_with(gpu, slow, bits.unwrap_or(slow.bits()), tell))
    }
    pub fn card(gpu: &Gpu, shape: Shape, tell: Tell) -> Result<Encoder> {
        Self::card_with(gpu, shape, shape.bits(), tell)
    }
    fn card_with(gpu: &Gpu, shape: Shape, bits: u32, tell: Tell) -> Result<Encoder> {
        unsafe {
            let mft = on_card(gpu)?;
            mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)?;
            let input = Self::types(&mft, shape, bits)?;
            let mut pool: Option<IMFVideoSampleAllocatorEx> = None;
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut pool as *mut _ as _)?;
            let pool = pool.ok_or_else(Error::empty)?;
            pool.SetDirectXManager(&gpu.manager)?;
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a = a.ok_or_else(Error::empty)?;
            a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32)?;
            a.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
            pool.InitializeSampleAllocatorEx(2, 12, &a, &input)?;
            let of: IMFMediaEventGenerator = mft.cast()?;
            let e = Self::with(mft, How::Card(pool), shape)?;
            let ear: IMFAsyncCallback = Ear { of: of.clone(), tell }.into();
            of.BeginGetEvent(&ear, None)?;
            e.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            e.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(e)
        }
    }
    pub fn processor(gpu: &Gpu, shape: Shape, tell: Tell) -> Result<Encoder> {
        Self::processor_with(gpu, shape, shape.bits(), tell)
    }
    fn processor_with(gpu: &Gpu, shape: Shape, bits: u32, tell: Tell) -> Result<Encoder> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mft: IMFTransform = CoCreateInstance(&CMSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)?;
            Self::types(&mft, shape, bits)?;
            let (to, by) = gpu.plain(shape.w, shape.h)?;
            let mut e = Self::with(mft, How::Processor { to, by, tell }, shape)?;
            e.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            e.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            e.room = 1;
            Ok(e)
        }
    }
    fn types(mft: &IMFTransform, shape: Shape, bits: u32) -> Result<IMFMediaType> {
        unsafe {
            // Before the types, because some encoders read it only then.
            let api: ICodecAPI = mft.cast()?;
            // Each encoder knows only some of these.
            let set = |what: &GUID, v: VARIANT| {
                let _ = api.SetValue(what, &v);
            };
            set(&CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32).into());
            set(&CODECAPI_AVEncCommonMeanBitRate, bits.into());
            set(&CODECAPI_AVEncCommonMaxBitRate, (bits / 2 * 3).into());
            // Keys are asked for by the clock. This is only for encoders that do not listen.
            set(&CODECAPI_AVEncMPVGOPSize, (shape.fps * 10).into());
            // Every picture comes out in the order it went in, and at once.
            set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());
            set(&CODECAPI_AVLowLatencyMode, true.into());
            let out = kind(shape, &MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            mft.SetOutputType(0, &out, 0)?;
            let input = kind(shape, &MFVideoFormat_NV12)?;
            mft.SetInputType(0, &input, 0)?;
            Ok(input)
        }
    }
    fn with(mft: IMFTransform, how: How, shape: Shape) -> Result<Encoder> {
        Ok(Encoder { api: mft.cast()?, mft, how, shape, room: 0, last: -1, config: None, out: VecDeque::new(), done: false })
    }

    pub fn on_the_card(&self) -> bool {
        matches!(self.how, How::Card(_))
    }
    /// Whether it takes a picture now. If not, the next one is best the newest there is then.
    pub fn ready(&self) -> bool {
        self.room > 0 && !self.done
    }
    /// A picture that is seen from `time` on. With `key`, decoders can begin at it.
    pub fn put(&mut self, gpu: &Gpu, input: Input, time: i64, key: bool) -> Result<()> {
        unsafe {
            let sample = match &self.how {
                How::Card(pool) => {
                    let sample = pool.AllocateSample()?;
                    let buffer = sample.GetBufferByIndex(0)?;
                    let on: IMFDXGIBuffer = buffer.cast()?;
                    let mut t: Option<ID3D11Texture2D> = None;
                    on.GetResource(&ID3D11Texture2D::IID, &mut t as *mut _ as _)?;
                    let (t, slice) = (t.ok_or_else(Error::empty)?, on.GetSubresourceIndex()?);
                    match input {
                        Input::Draws(d) => gpu.draw(&t, slice, d)?,
                        Input::Pixels(p) => gpu.context.UpdateSubresource(&t, slice, None, p.as_ptr() as _, self.shape.w, 0),
                    }
                    buffer.SetCurrentLength(buffer.GetMaxLength()?)?;
                    sample
                }
                How::Processor { to, by, .. } => {
                    let size = self.shape.w * self.shape.h * 3 / 2;
                    let sample = MFCreateSample()?;
                    let buffer = MFCreateMemoryBuffer(size)?;
                    let mut at = std::ptr::null_mut();
                    buffer.Lock(&mut at, None, None)?;
                    let pixels = std::slice::from_raw_parts_mut(at, size as usize);
                    let done = match input {
                        Input::Draws(d) => gpu.draw(to, 0, d).and_then(|_| gpu.read(to, by, self.shape.w, self.shape.h, pixels)),
                        Input::Pixels(p) => {
                            pixels.copy_from_slice(p);
                            Ok(())
                        }
                    };
                    buffer.Unlock()?;
                    done?;
                    buffer.SetCurrentLength(size)?;
                    sample.AddBuffer(&buffer)?;
                    sample
                }
            };
            // Two at the same moment would confuse it.
            let time = time.max(self.last + 1);
            self.last = time;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(SECOND / self.shape.fps as i64)?;
            if key {
                let _ = self.api.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &1u32.into());
            }
            self.mft.ProcessInput(0, &sample, 0)?;
            if let How::Processor { tell, .. } = &self.how {
                let tell = tell.clone();
                while self.take()? {}
                if !self.out.is_empty() {
                    tell(Said::Have);
                }
            } else {
                self.room -= 1;
            }
            Ok(())
        }
    }
    /// Has to be called with everything it says.
    pub fn said(&mut self, s: Said) -> Result<()> {
        match s {
            Said::Need => self.room += 1,
            Said::Have if self.on_the_card() => {
                self.take()?;
            }
            Said::Have => {}
            Said::Done => self.done = true,
            Said::Broken => return Err(Error::new(E_FAIL, "the encoder stopped working")),
        }
        Ok(())
    }
    /// No more pictures come. `done` is set when the last one is out.
    pub fn end(&mut self) -> Result<()> {
        unsafe {
            self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
            if let How::Processor { tell, .. } = &self.how {
                let tell = tell.clone();
                while self.take()? {}
                tell(Said::Done);
            }
            Ok(())
        }
    }
    /// Takes one picture out, if there is one.
    fn take(&mut self) -> Result<bool> {
        unsafe {
            let info = self.mft.GetOutputStreamInfo(0)?;
            let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
            if info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 == 0 {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 16))?)?;
                out[0].pSample = std::mem::ManuallyDrop::new(Some(s));
            }
            let mut status = 0;
            let done = self.mft.ProcessOutput(0, &mut out, &mut status);
            let [o] = out;
            let (sample, _events) = (std::mem::ManuallyDrop::into_inner(o.pSample), std::mem::ManuallyDrop::into_inner(o.pEvents));
            match done {
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(false),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    let t = self.mft.GetOutputAvailableType(0, 0)?;
                    self.mft.SetOutputType(0, &t, 0)?;
                    return Ok(true);
                }
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            let sample = sample.ok_or_else(Error::empty)?;
            let bytes = contents(&sample)?;
            let (data, config) = pack(&bytes);
            if let (Some(c), None) = (config, &self.config) {
                self.config = Some(c);
            }
            let key = sample.GetUINT32(&MFSampleExtension_CleanPoint).is_ok_and(|v| v != 0);
            self.out.push_back(Packet { data, time: sample.GetSampleTime()?, key });
            Ok(true)
        }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if self.on_the_card() {
                // NVIDIA's still works on a thread of its own when it has said that all is done, and brings the program down if it is
                // shut down meanwhile. It gives no sign when that is over: without this wait it happened in about one of twelve cuts on
                // a busy computer.
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // Those on the card wait for their next event otherwise, and never go.
            if let Ok(s) = self.mft.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
        }
    }
}

/// All bytes of a sample.
pub fn contents(sample: &IMFSample) -> Result<Vec<u8>> {
    unsafe {
        let b = sample.ConvertToContiguousBuffer()?;
        let (mut at, mut n) = (std::ptr::null_mut(), 0);
        b.Lock(&mut at, None, Some(&mut n))?;
        let v = std::slice::from_raw_parts(at, n as usize).to_vec();
        b.Unlock()?;
        Ok(v)
    }
}

/// The parts of a picture, which encoders put behind each other with 0 0 1 between them.
fn parts(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i + 2] > 1 {
            i += 3;
        } else if b[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).map(|s| s - 3).chain([b.len()]);
    starts.iter().zip(ends).map(|(s, e)| b[*s..e].trim_ascii_end_zeros()).filter(|p| !p.is_empty()).collect()
}
trait Trim {
    fn trim_ascii_end_zeros(&self) -> &Self;
}
impl Trim for [u8] {
    /// A part never ends with zeros. Those there belong to the mark of the next one.
    fn trim_ascii_end_zeros(&self) -> &[u8] {
        &self[..self.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)]
    }
}
/// The picture as it lies in a file, and what is said about all of them if it is with this one.
fn pack(b: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut out = Vec::with_capacity(b.len() + 16);
    let (mut sps, mut pps) = (None, None);
    for p in parts(b) {
        match p[0] & 31 {
            7 => sps = sps.or(Some(p)),
            8 => pps = pps.or(Some(p)),
            // Marks between pictures and notes of the encoder.
            6 | 9 | 12 => {}
            _ => {
                out.extend((p.len() as u32).to_be_bytes());
                out.extend(p);
            }
        }
    }
    (out, sps.filter(|s| s.len() > 3).zip(pps).map(|(s, p)| config(s, p)))
}
/// The record `avcC`.
fn config(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut c = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    for (i, p) in [sps, pps].into_iter().enumerate() {
        if i == 1 {
            c.push(1);
        }
        c.extend((p.len() as u16).to_be_bytes());
        c.extend(p);
    }
    // These profiles say what the colours are made of. It is always 4:2:0 with 8 bits.
    if ![66, 77, 88].contains(&sps[1]) {
        c.extend([0xfd, 0xf8, 0xf8, 0]);
    }
    c
}

/// For work that is not live: puts pictures in one after another and waits for each to come out.
pub struct Line {
    pub encoder: Encoder,
    said: std::sync::mpsc::Receiver<Said>,
}
impl Line {
    pub fn new(make: impl FnOnce(Tell) -> Result<Encoder>) -> Result<Line> {
        let (tell, said) = std::sync::mpsc::channel();
        let tell = std::sync::Mutex::new(tell);
        let encoder = make(Arc::new(move |s| {
            let _ = tell.lock().unwrap().send(s);
        }))?;
        Ok(Line { encoder, said })
    }
    fn hear(&mut self) -> Result<()> {
        let s = self.said.recv_timeout(std::time::Duration::from_secs(10)).map_err(|_| Error::new(E_FAIL, "the encoder does not answer"))?;
        self.encoder.said(s)
    }
    pub fn put(&mut self, gpu: &Gpu, input: Input, time: i64, key: bool) -> Result<()> {
        while !self.encoder.ready() {
            self.hear()?;
        }
        self.encoder.put(gpu, input, time, key)
    }
    /// All pictures that are not taken out yet.
    pub fn end(mut self) -> Result<(Vec<Packet>, Vec<u8>)> {
        self.encoder.end()?;
        while !self.encoder.done {
            self.hear()?;
        }
        let config = self.encoder.config.take().ok_or_else(|| Error::new(E_FAIL, "the encoder gave no pictures"))?;
        Ok((self.encoder.out.drain(..).collect(), config))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::gpu::{rect, Picture};
    use windows::Win32::Graphics::Direct3D::*;

    /// A made-up picture with a white bar that says which one it is: its place counts in steps of 8.
    pub fn bar(gpu: &Gpu, w: u32, h: u32, n: u32) -> Picture {
        let x = n * 8 % (w - 16);
        let px: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |i| if i >= x && i < x + 16 { [255; 4] } else { [(y * 90 / h) as u8 + 20, 40, 60, 255] })).collect();
        gpu.load(w, h, &px).unwrap()
    }
    pub fn whole(p: &Picture) -> [Draw<'_>; 1] {
        let r = rect(0.0, 0.0, p.w as f32, p.h as f32);
        [Draw { picture: p, from: r, to: r, white: 1.0 }]
    }
    fn run(gpu: &Gpu, mut line: Line, n: u32) -> (Vec<Packet>, Vec<u8>) {
        for i in 0..n {
            let p = bar(gpu, 320, 180, i);
            line.put(gpu, Input::Draws(&whole(&p)), i as i64 * SECOND / 30, i % 20 == 0).unwrap();
        }
        line.end().unwrap()
    }
    fn check(packets: &[Packet], config: &[u8]) {
        assert_eq!(packets.len(), 50);
        for (i, p) in packets.iter().enumerate() {
            assert_eq!(p.time, i as i64 * SECOND / 30, "in the order they went in");
            assert_eq!(p.key, i % 20 == 0, "{i}");
            let len = u32::from_be_bytes(p.data[..4].try_into().unwrap()) as usize;
            assert!(len + 4 <= p.data.len());
        }
        assert_eq!(config[0], 1);
        assert_eq!(config[5], 0xe1);
    }

    #[test]
    fn the_processor_encodes_pictures_in_order_with_keys_where_asked() {
        let gpu = Gpu::new(D3D_DRIVER_TYPE_WARP).unwrap();
        let (p, c) = run(&gpu, Line::new(|t| Encoder::processor(&gpu, Shape { w: 320, h: 180, fps: 30 }, t)).unwrap(), 50);
        check(&p, &c);
    }
    #[test]
    #[ignore = "requires a hardware H.264 encoder with high frame rate support"]
    fn hardware_encodes_each_replay_rate_with_its_own_timestamps() {
        let gpu = Gpu::new(D3D_DRIVER_TYPE_HARDWARE).unwrap();
        let pictures: Vec<_> = (0..8).map(|n| bar(&gpu, 320, 180, n)).collect();
        for fps in [60, 120, 144] {
            let mut line = Line::new(|t| Encoder::card(&gpu, Shape { w: 320, h: 180, fps }, t)).unwrap();
            let time = |i: usize| i as i64 * SECOND / fps as i64;
            for i in 0..fps as usize {
                line.put(&gpu, Input::Draws(&whole(&pictures[i % pictures.len()])), time(i), i == 0).unwrap();
            }
            let (packets, _) = line.end().unwrap();
            assert_eq!(packets.len(), fps as usize);
            assert!(packets.iter().enumerate().all(|(i, p)| p.time == time(i)));
            println!("Hardware H.264 at {fps} fps returned {fps} timestamped frames for one second of synthetic 320 x 180 input.");
        }
    }
    #[test]
    fn the_card_encodes_pictures_in_order_with_keys_where_asked() {
        let Ok(gpu) = Gpu::new(D3D_DRIVER_TYPE_HARDWARE) else { return eprintln!("no graphics card") };
        let line = match Line::new(|t| Encoder::card(&gpu, Shape { w: 320, h: 180, fps: 30 }, t)) {
            Ok(l) => l,
            Err(e) => return eprintln!("skipped, no encoder on the card: {e}"),
        };
        let (p, c) = run(&gpu, line, 50);
        check(&p, &c);
    }
    #[test]
    fn parts_are_found_and_put_together_for_a_file() {
        let b = [0, 0, 0, 1, 9, 16, 0, 0, 0, 1, 0x67, 0x64, 0, 31, 5, 0, 0, 0, 1, 0x68, 7, 0, 0, 1, 0x65, 1, 0, 2, 0, 0, 1, 0x65, 3];
        let (data, c) = pack(&b);
        assert_eq!(data, [0, 0, 0, 4, 0x65, 1, 0, 2, 0, 0, 0, 2, 0x65, 3]);
        assert_eq!(c.unwrap(), [1, 0x64, 0, 31, 0xff, 0xe1, 0, 5, 0x67, 0x64, 0, 31, 5, 1, 0, 2, 0x68, 7, 0xfd, 0xf8, 0xf8, 0]);
    }
    #[test]
    fn the_video_is_never_larger_than_players_take() {
        let s = |w, h| (Shape::fit(w, h, 60).w, Shape::fit(w, h, 60).h);
        assert_eq!(s(2560, 1440), (2560, 1440));
        assert_eq!(s(1001, 701), (1000, 700));
        assert_eq!(s(5120, 1440), (4096, 1152));
        assert_eq!(s(24, 30), (146, 98));
    }
}
