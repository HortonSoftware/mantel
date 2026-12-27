//! Turns sound into AAC, with the encoder that comes with Windows. It takes care of the delay of the format by itself: packet n holds
//! what went in as the nth 1024 samples, which the test in `read` checks.
use crate::video::contents;
use windows::core::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

/// Always 48000 pairs of left and right in a second, and 1024 of them in a packet.
pub const RATE: u32 = crate::mp4::SOUND_RATE;
pub const PACKET: usize = crate::mp4::PACKET as usize;
/// What decoders have to know: AAC of the simplest kind, 48000, two channels.
pub const CONFIG: [u8; 2] = [0x11, 0x90];
const BYTES_PER_SECOND: u32 = 24_000;

pub struct Aac {
    mft: IMFTransform,
    left: Vec<i16>,
    time: i64,
    out: i64,
}
impl Aac {
    pub fn new() -> Result<Aac> {
        crate::gpu::media()?;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            let kind = |sub: &GUID| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                Ok(t)
            };
            let input = kind(&MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE * 4)?;
            mft.SetInputType(0, &input, 0)?;
            let out = kind(&MFAudioFormat_AAC)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, BYTES_PER_SECOND)?;
            mft.SetOutputType(0, &out, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Aac { mft, left: vec![], time: 0, out: 0 })
        }
    }
    /// Left and right in turn. Gives the packets that are ready and which ones they are, because it always keeps the last two.
    pub fn put(&mut self, sound: &[f32]) -> Result<Vec<(i64, Vec<u8>)>> {
        self.left.extend(sound.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16));
        let mut out = vec![];
        let whole = self.left.len() / (PACKET * 2) * (PACKET * 2);
        for part in self.left[..whole].chunks_exact(PACKET * 2) {
            unsafe {
                let b = MFCreateMemoryBuffer(PACKET as u32 * 4)?;
                let mut at = std::ptr::null_mut();
                b.Lock(&mut at, None, None)?;
                std::ptr::copy_nonoverlapping(part.as_ptr() as *const u8, at, PACKET * 4);
                b.Unlock()?;
                b.SetCurrentLength(PACKET as u32 * 4)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&b)?;
                s.SetSampleTime(self.time * 10_000_000 / RATE as i64)?;
                s.SetSampleDuration(PACKET as i64 * 10_000_000 / RATE as i64)?;
                self.time += PACKET as i64;
                self.mft.ProcessInput(0, &s, 0)?;
            }
            while let Some(p) = self.take()? {
                out.push((self.out, p));
                self.out += 1;
            }
        }
        self.left.drain(..whole);
        Ok(out)
    }
    /// What is left. Only for the end of a sound that is not live.
    pub fn end(&mut self) -> Result<Vec<(i64, Vec<u8>)>> {
        unsafe { self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)? };
        let from = self.out;
        let rest: Vec<_> = std::iter::from_fn(|| self.take().transpose()).collect::<Result<_>>()?;
        self.out += rest.len() as i64;
        Ok((from..).zip(rest).collect())
    }
    /// Gives what is left, and goes on with this packet, as if nothing had been before it.
    pub fn skip(&mut self, to: i64) -> Result<Vec<(i64, Vec<u8>)>> {
        let rest = self.end();
        *self = Aac::new()?;
        self.out = to;
        rest
    }
    fn take(&self) -> Result<Option<Vec<u8>>> {
        unsafe {
            let s = MFCreateSample()?;
            s.AddBuffer(&MFCreateMemoryBuffer(8192)?)?;
            let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: std::mem::ManuallyDrop::new(Some(s)), ..Default::default() }];
            let mut status = 0;
            let done = self.mft.ProcessOutput(0, &mut out, &mut status);
            let [o] = out;
            let (sample, _events) = (std::mem::ManuallyDrop::into_inner(o.pSample), std::mem::ManuallyDrop::into_inner(o.pEvents));
            match done {
                Ok(()) => sample.map(|s| contents(&s)).transpose(),
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
                Err(e) => Err(e),
            }
        }
    }
}
