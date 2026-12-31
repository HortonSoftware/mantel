//! What the computer plays and what the microphone hears, through WASAPI. Each has a thread that sleeps until there is sound. When the
//! person plugs in headphones or takes them off, it goes on with the new device; while there is none, there is silence. Nothing here can
//! hold up a recording or end it.
use crate::aac::RATE;
use crate::flow::now;
use crate::play::Speaker;
use crate::video::SECOND;
use std::sync::Arc;
use windows::core::*;
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VT_BLOB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    System,
    Microphone,
}
/// The two halves of computer sound always start and stop together.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Computer(Option<u32>),
    /// Empty follows the Windows default, otherwise the endpoint's stable id.
    Microphone(String),
}
impl Input {
    pub fn which(&self) -> Which {
        match self {
            Self::Computer(_) => Which::System,
            Self::Microphone(_) => Which::Microphone,
        }
    }
}
pub const GAME: usize = 2;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    On,
    Missing,
    /// Windows could not split the sound. The default output still works.
    Combined,
}
/// Lane, when the first sample was heard, then left and right in turn.
pub type Heard = Box<dyn Fn(usize, i64, Vec<f32>) + Send>;
/// Whether there is sound to listen to, told when it changes.
pub type There = Box<dyn Fn(State) + Send>;

/// Just the active capture endpoints. Listing them neither opens their streams nor requests microphone access.
pub fn microphones() -> Result<Vec<(String, String)>> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let list = (|| unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = all.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..devices.GetCount()? {
            let Ok(device) = devices.Item(i) else { continue };
            let Ok(id) = device.GetId() else { continue };
            let id = take_text(id);
            if id.is_empty() {
                continue;
            }
            let key = PROPERTYKEY { fmtid: DEVPKEY_Device_FriendlyName.fmtid, pid: DEVPKEY_Device_FriendlyName.pid };
            let name = device.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&key)).ok().map(|v| v.to_string());
            out.push((id, name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Microphone".into())));
        }
        out.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        Ok(out)
    })();
    unsafe { CoUninitialize() };
    list
}

/// Strings handed over by the endpoint and property APIs are allocated by COM.
fn take_text(p: PWSTR) -> String {
    unsafe {
        let text = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        text
    }
}

pub(crate) fn gain(samples: &mut [f32], percent: u32) {
    if percent != 100 {
        let scale = percent as f32 / 100.0;
        samples.iter_mut().for_each(|v| *v = (*v * scale).clamp(-1.0, 1.0));
    }
}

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
    pub fn new(input: Input, heard: Heard, there: There) -> Result<Listen> {
        // Manual reset: a stop during asynchronous activation must also end the outer loop.
        let stop = Arc::new(Event(unsafe { CreateEventW(None, true, false, None)? }));
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("sound".into()).spawn(move || {
            let Ok(changed) = Event::new().map(Arc::new) else { return there(State::Missing) };
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return there(State::Missing);
            }
            let watch = Watch::new(&input, changed.clone());
            let mut wait = 500;
            let mut was = None;
            loop {
                let began = now();
                let end = listen(&input, &s, &changed, &heard, &mut |on| {
                    if was != Some(on) {
                        was = Some(on);
                        there(on);
                    }
                });
                match end {
                    Ok(End::Stop) => break,
                    Ok(End::Changed) => wait = 0,
                    Err(_) => {
                        if was != Some(State::Missing) {
                            was = Some(State::Missing);
                            there(State::Missing);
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
            unsafe { CoUninitialize() };
        });
        Ok(Listen { stop, thread: Some(thread.map_err(|_| Error::empty())?) })
    }
}

/// Plays sound on the device that is the usual one, until that changes.
pub struct Speak {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    size: u32,
    goes: bool,
    changed: Arc<Event>,
    _watch: Watch,
}
impl Speak {
    /// For the thread that will use it, which has COM.
    pub fn new() -> Result<Speak> {
        unsafe {
            let changed = Arc::new(Event::new()?);
            let watch = Watch::new(&Input::Computer(None), changed.clone());
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IAudioClient = all.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND / 2, 0, &FORMAT, None)?;
            Ok(Speak { render: client.GetService()?, clock: client.GetService()?, size: client.GetBufferSize()?, client, goes: false, changed, _watch: watch })
        }
    }
    fn give(&mut self, v: &[f32]) -> Result<usize> {
        unsafe {
            let n = (self.size - self.client.GetCurrentPadding()?).min(v.len() as u32 / 2);
            if n > 0 {
                let to = self.render.GetBuffer(n)? as *mut f32;
                std::ptr::copy_nonoverlapping(v.as_ptr(), to, n as usize * 2);
                self.render.ReleaseBuffer(n, 0)?;
            }
            if !self.goes {
                self.goes = true;
                self.client.Start()?;
            }
            Ok(n as usize)
        }
    }
    fn gone(&self) -> Result<u64> {
        let mut at = 0;
        unsafe {
            self.clock.GetPosition(&mut at, None)?;
            Ok((at as u128 * RATE as u128 / self.clock.GetFrequency()?.max(1) as u128) as u64)
        }
    }
}
impl Speaker for Speak {
    fn put(&mut self, v: &[f32]) -> Option<usize> {
        let same = unsafe { WaitForSingleObject(self.changed.0, 0) } != WAIT_OBJECT_0;
        same.then(|| self.give(v).ok()).flatten()
    }
    fn heard(&mut self) -> Option<u64> {
        self.gone().ok()
    }
}
impl Drop for Speak {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// Always the same, whatever the device has. Windows changes it, and a microphone with one channel is heard on both sides.
const FORMAT: WAVEFORMATEX = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };

enum End {
    Stop,
    Changed,
}
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(Arc<Event>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        self.0.set();
        Ok(())
    }
}

/// Windows' virtual loopback device takes a process tree, independently of its output endpoint.
fn process(pid: u32, mode: PROCESS_LOOPBACK_MODE, stop: &Event) -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: mode } },
    };
    // VT_BLOB borrows the parameters on our stack. PROPVARIANT normally frees its blob with
    // CoTaskMemFree on drop, so this non-owning variant must never run that destructor.
    let mut variant = std::mem::ManuallyDrop::new(PROPVARIANT::default());
    let blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: std::ptr::from_mut(&mut params).cast() };
    variant.Anonymous.Anonymous = std::mem::ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, Anonymous: PROPVARIANT_0_0_0 { blob }, ..Default::default() });
    let ready = Arc::new(Event::new()?);
    let callback: IActivateAudioInterfaceCompletionHandler = Ready(ready.clone()).into();
    unsafe {
        let job = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*variant), &callback)?;
        if WaitForMultipleObjects(&[stop.0, ready.0], false, 1000).0 != WAIT_OBJECT_0.0 + 1 {
            return Err(Error::empty());
        }
        let (mut status, mut object) = (HRESULT::default(), None);
        job.GetActivateResult(&mut status, &mut object)?;
        status.ok()?;
        object.ok_or_else(Error::empty)?.cast()
    }
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    ready: Event,
    lane: usize,
}
impl Stream {
    fn open(client: IAudioClient, lane: usize) -> Result<Self> {
        let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if lane != Which::Microphone as usize {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        unsafe {
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SECOND / 5, 0, &FORMAT, None)?;
            let ready = Event::new()?;
            client.SetEventHandle(ready.0)?;
            Ok(Self { capture: client.GetService()?, client, ready, lane })
        }
    }
    fn start(self) -> Result<Self> {
        unsafe { self.client.Start()? };
        Ok(self)
    }
    fn read(&self, heard: &Heard) -> Result<()> {
        let capture = &self.capture;
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut at) = (std::ptr::null_mut(), 0, 0, 0u64);
                capture.GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut at))?;
                let quiet = data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let v = if quiet { vec![0.0; n as usize * 2] } else { std::slice::from_raw_parts(data as *const f32, n as usize * 2).to_vec() };
                capture.ReleaseBuffer(n)?;
                // Some drivers do not know when they heard it.
                let at = if at == 0 || flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 { now() - n as i64 * SECOND / RATE as i64 } else { at as i64 };
                heard(self.lane, at, v);
            }
        }
        Ok(())
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

fn separate(pid: u32, stop: &Event) -> Result<[Stream; 2]> {
    let other = Stream::open(process(pid, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, stop)?, Which::System as usize)?;
    let game = Stream::open(process(pid, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, stop)?, GAME)?;
    Ok([other, game])
}

fn streams(input: &Input, stop: &Event) -> Result<(Vec<Stream>, State)> {
    let mut state = State::On;
    if let Input::Computer(Some(pid)) = input {
        let split = separate(*pid, stop).and_then(|[other, game]| Ok(vec![other.start()?, game.start()?]));
        if let Ok(both) = split {
            return Ok((both, state));
        }
        if unsafe { WaitForSingleObject(stop.0, 0) } == WAIT_OBJECT_0 {
            return Err(Error::empty());
        }
        state = State::Combined;
    }
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = match input {
            Input::Computer(_) => all.GetDefaultAudioEndpoint(eRender, eConsole)?,
            Input::Microphone(id) if id.is_empty() => all.GetDefaultAudioEndpoint(eCapture, eConsole)?,
            Input::Microphone(id) => all.GetDevice(&HSTRING::from(id.as_str()))?,
        };
        let stream = Stream::open(device.Activate(CLSCTX_ALL, None)?, input.which() as usize)?;
        Ok((vec![stream.start()?], state))
    }
}

fn listen(input: &Input, stop: &Event, changed: &Event, heard: &Heard, there: &mut dyn FnMut(State)) -> Result<End> {
    let (streams, state) = streams(input, stop)?;
    let mut events = vec![stop.0, changed.0];
    events.extend(streams.iter().map(|s| s.ready.0));
    there(state);
    loop {
        match unsafe { WaitForMultipleObjects(&events, false, INFINITE) }.0 - WAIT_OBJECT_0.0 {
            0 => return Ok(End::Stop),
            1 => return Ok(End::Changed),
            i => streams.get(i as usize - 2).ok_or_else(Error::from_thread)?.read(heard)?,
        }
    }
}

/// Told by Windows when another device is the usual one.
struct Watch {
    all: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
}
impl Watch {
    fn new(input: &Input, changed: Arc<Event>) -> Watch {
        let all = || -> Result<_> {
            unsafe {
                let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let pinned = match input {
                    Input::Microphone(id) if !id.is_empty() => Some(id.clone()),
                    _ => None,
                };
                let ear: IMMNotificationClient = Ear { flow: if input.which() == Which::System { eRender } else { eCapture }, pinned, changed }.into();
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
    pinned: Option<String>,
    changed: Arc<Event>,
}
impl IMMNotificationClient_Impl for Ear_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if self.pinned.is_none() && flow == self.flow && role == eConsole {
            self.changed.set();
        }
        Ok(())
    }
    fn OnDeviceStateChanged(&self, id: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        if let Some(pinned) = &self.pinned {
            if !id.is_null() && unsafe { id.to_string() }.is_ok_and(|s| s == *pinned) {
                self.changed.set();
            }
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, id: &PCWSTR) -> Result<()> {
        self.OnDeviceStateChanged(id, DEVICE_STATE_ACTIVE)
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> Result<()> {
        self.OnDeviceStateChanged(id, DEVICE_STATE_NOTPRESENT)
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_gain_is_local_and_bounded() {
        let mut samples = [0.25, -0.25, 0.75, -0.75];
        gain(&mut samples, 100);
        assert_eq!(samples, [0.25, -0.25, 0.75, -0.75]);
        gain(&mut samples, 200);
        assert_eq!(samples, [0.5, -0.5, 1.0, -1.0]);
        gain(&mut samples, 50);
        assert_eq!(samples, [0.25, -0.25, 0.5, -0.5]);
        gain(&mut samples, 0);
        assert_eq!(samples, [0.0; 4]);
    }

    #[test]
    #[ignore = "requires Windows audio services"]
    fn windows_lists_microphones_without_recording() {
        let list = microphones().unwrap();
        assert!(list.iter().all(|(id, name)| !id.is_empty() && !name.is_empty()));
        println!("Windows returned {} active microphone(s). No stream was opened.", list.len());
    }

    #[test]
    #[ignore = "requires Windows with process loopback support"]
    fn windows_accepts_both_loopback_formats() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        // Initialise both directions without starting either stream or reading any desktop audio.
        let stop = Event::new().unwrap();
        let [other, game] = separate(std::process::id(), &stop).unwrap();
        assert_eq!((other.lane, game.lane), (0, GAME));
        drop((other, game));
        unsafe { CoUninitialize() };
        println!("Windows activated and initialised both process filters at 48 kHz stereo. Neither captured samples.");
    }
}
