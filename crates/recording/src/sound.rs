//! What the computer plays and what the microphone hears, through WASAPI. Each has a thread that sleeps until there is sound. When the
//! person plugs in headphones or takes them off, it goes on with the new device; while there is none, there is silence. Nothing here can
//! hold up a recording or end it.
use crate::aac::RATE;
use crate::flow::now;
use crate::video::SECOND;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    System,
    Microphone,
}
/// Left and right in turn, and when the first of them was heard.
pub type Heard = Box<dyn Fn(i64, Vec<f32>) + Send>;
/// Whether there is sound to listen to, told when it changes.
pub type There = Box<dyn Fn(bool) + Send>;

struct Event(HANDLE);
unsafe impl Send for Event {}
unsafe impl Sync for Event {}
impl Event {
    fn new() -> Result<Event> {
        Ok(Event(unsafe { CreateEventW(None, false, false, None)? }))
    }
    fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Listens until it is dropped.
pub struct Listen {
    stop: Arc<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Listen {
    fn drop(&mut self) {
        self.stop.set();
        let _ = self.thread.take().map(|t| t.join());
    }
}
impl Listen {
    pub fn new(which: Which, heard: Heard, there: There) -> Result<Listen> {
        let stop = Arc::new(Event::new()?);
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("sound".into()).spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let Ok(changed) = Event::new().map(Arc::new) else { return };
            let watch = Watch::new(which, changed.clone());
            let mut wait = 500;
            let mut was = None;
            loop {
                let began = now();
                let end = listen(which, &s, &changed, &heard, &mut |on| {
                    if was != Some(on) {
                        was = Some(on);
                        there(on);
                    }
                });
                match end {
                    Ok(End::Stop) => break,
                    Ok(End::Changed) => wait = 0,
                    Err(_) => {
                        if was != Some(false) {
                            was = Some(false);
                            there(false);
                        }
                        // One that worked for a while gets a quick second try.
                        wait = if now() - began > 20 * SECOND { 500 } else { (wait * 2).clamp(500, 30_000) };
                    }
                }
                // A new device is worth a try at once.
                if wait > 0 && unsafe { WaitForMultipleObjects(&[s.0, changed.0], false, wait) } == WAIT_OBJECT_0 {
                    break;
                }
            }
            drop(watch);
        });
        Ok(Listen { stop, thread: Some(thread.map_err(|_| Error::empty())?) })
    }
}

enum End {
    Stop,
    Changed,
}
fn listen(which: Which, stop: &Event, changed: &Event, heard: &Heard, there: &mut dyn FnMut(bool)) -> Result<End> {
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = all.GetDefaultAudioEndpoint(if which == Which::System { eRender } else { eCapture }, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // Always the same, whatever the device has. Windows changes it, and a microphone with one channel is heard on both sides.
        let format = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
        let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if which == Which::System {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // Enough for when this thread gets no turn for a while.
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND / 5, 0, &format, None)?;
        let ready = Event::new()?;
        client.SetEventHandle(ready.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        there(true);
        loop {
            // While nothing plays, Windows says nothing, and this sleeps.
            match WaitForMultipleObjects(&[stop.0, changed.0, ready.0], false, INFINITE).0 - WAIT_OBJECT_0.0 {
                0 => {
                    let _ = client.Stop();
                    return Ok(End::Stop);
                }
                1 => return Ok(End::Changed),
                2 => {}
                _ => return Err(Error::from_thread()),
            }
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut at) = (std::ptr::null_mut(), 0, 0, 0u64);
                capture.GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut at))?;
                let quiet = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let v = if quiet { vec![0.0; n as usize * 2] } else { std::slice::from_raw_parts(data as *const f32, n as usize * 2).to_vec() };
                capture.ReleaseBuffer(n)?;
                // Some drivers do not know when they heard it.
                let at = if at == 0 || flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 { now() - n as i64 * SECOND / RATE as i64 } else { at as i64 };
                heard(at, v);
            }
        }
    }
}

/// Told by Windows when another device is the usual one.
struct Watch {
    all: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
}
impl Watch {
    fn new(which: Which, changed: Arc<Event>) -> Watch {
        let all = || -> Result<_> {
            unsafe {
                let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let ear: IMMNotificationClient = Ear { flow: if which == Which::System { eRender } else { eCapture }, changed }.into();
                all.RegisterEndpointNotificationCallback(&ear)?;
                Ok((all, ear))
            }
        };
        Watch { all: all().ok() }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((all, ear)) = &self.all {
            let _ = unsafe { all.UnregisterEndpointNotificationCallback(ear) };
        }
    }
}
#[implement(IMMNotificationClient)]
struct Ear {
    flow: EDataFlow,
    changed: Arc<Event>,
}
impl IMMNotificationClient_Impl for Ear_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == self.flow && role == eConsole {
            self.changed.set();
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}
