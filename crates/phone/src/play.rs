//! What plays on this PC, whichever app plays it, and its main volume. Windows tells us both; nothing is asked at intervals, and without
//! the phone looking there is neither a thread nor anybody listening. A press for it does not go through made-up keys.

use crate::keep::hex;
use crate::lock;
use crate::remote::{Heard, Track};
use crate::small::{of_bytes, Apartment};
use crate::talk::MAX_COVER;
use crate::when::now;
use ring::digest::{digest, SHA256};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{implement, Result, HSTRING, PCWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY};

/// The volume is told no more often than this while somebody pulls at its slider.
const PACE: Duration = Duration::from_millis(100);
/// More than any cover has.
const LARGEST: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Toggle,
    Next,
    Prev,
    Mute,
    /// To this place, in milliseconds.
    Seek(u64),
    /// From 0 to 1.
    Volume(f32),
}
impl Press {
    pub fn read(what: &str, value: Option<f64>) -> Option<Press> {
        let value = value.filter(|v| v.is_finite());
        Some(match what {
            "toggle" => Press::Toggle,
            "next" => Press::Next,
            "prev" => Press::Prev,
            "mute" => Press::Mute,
            // More than a day is no place in a song.
            "seek" => Press::Seek(value?.clamp(0.0, 86_400_000.0) as u64),
            "volume" => Press::Volume(value?.clamp(0.0, 1.0) as f32),
            _ => return None,
        })
    }
}

pub type Told = Box<dyn Fn(Heard) + Send>;
/// None of these waits.
pub trait Player: Send + Sync {
    /// `told` hears how it is now and then of every change. None: nobody wants to hear it any more.
    fn watch(&self, told: Option<Told>);
    fn press(&self, what: Press);
}

/// For tests, and wherever nothing is to happen.
pub struct Nothing;
impl Player for Nothing {
    fn watch(&self, _: Option<Told>) {}
    fn press(&self, _: Press) {}
}

/// What wakes the thread.
enum Tap {
    /// Another app plays, or one has gone.
    Session,
    /// Title or cover.
    Song,
    /// Playing, position, buttons.
    State,
    Level,
    /// The sound goes to another device.
    Device,
    Press(Press),
    End,
}

/// What has come together until the thread looks. Each thing is done once, and of a slider only the last place counts.
#[derive(Default)]
struct Todo {
    session: bool,
    song: bool,
    state: bool,
    level: bool,
    device: bool,
    presses: Vec<Press>,
    end: bool,
}
impl Todo {
    fn add(&mut self, t: Tap) {
        match t {
            Tap::Session => self.session = true,
            Tap::Song => self.song = true,
            Tap::State => self.state = true,
            Tap::Level => self.level = true,
            Tap::Device => self.device = true,
            Tap::End => self.end = true,
            Tap::Press(p) => match (self.presses.last_mut(), p) {
                (Some(last @ Press::Volume(_)), Press::Volume(_)) | (Some(last @ Press::Seek(_)), Press::Seek(_)) => *last = p,
                _ => self.presses.push(p),
            },
        }
    }
}

#[derive(Default)]
pub struct Windows(Mutex<Option<Sender<Tap>>>);
impl Player for Windows {
    fn watch(&self, told: Option<Told>) {
        let mut at = lock(&self.0);
        if let Some(old) = at.take() {
            let _ = old.send(Tap::End);
        }
        *at = told.and_then(|told| {
            let (to, taps) = channel();
            let own = to.clone();
            std::thread::Builder::new().name("media".into()).spawn(move || run(&own, &taps, Some(told))).ok().map(|_| to)
        });
    }
    fn press(&self, what: Press) {
        if let Some(to) = &*lock(&self.0) {
            let _ = to.send(Tap::Press(what));
            return;
        }
        // From a button outside of the app, before anybody looks.
        let (to, taps) = channel();
        let _ = to.send(Tap::Press(what));
        let _ = to.send(Tap::End);
        let _ = std::thread::Builder::new().name("media".into()).spawn(move || run(&to, &taps, None));
    }
}

fn run(to: &Sender<Tap>, taps: &Receiver<Tap>, told: Option<Told>) {
    let _here = Apartment::enter();
    let listens = told.is_some();
    let mut media = Media::open(to, listens);
    let mut sound = Sound::open(to, listens);
    let mut todo = Todo { session: listens, level: listens, ..Todo::default() };
    let mut said = None::<Instant>;
    loop {
        // The first ones are waiting already.
        while let Ok(t) = taps.try_recv() {
            todo.add(t);
        }
        for p in todo.presses.drain(..) {
            let _ = match p {
                Press::Mute | Press::Volume(_) => sound.iter().try_for_each(|s| s.press(p)),
                _ => media.iter().try_for_each(|m| m.press(p, !listens)),
            };
        }
        if todo.end {
            return;
        }
        if std::mem::take(&mut todo.device) {
            sound = Sound::open(to, listens);
            todo.level = true;
        }
        if let Some(told) = &told {
            if let Some(m) = &mut media {
                let (session, song, state) = (std::mem::take(&mut todo.session), std::mem::take(&mut todo.song), std::mem::take(&mut todo.state));
                if session {
                    m.choose(to);
                }
                if session || song {
                    m.song();
                }
                if session || song || state {
                    told(Heard::Track(m.read()));
                }
            }
            if todo.level && said.is_none_or(|s| s.elapsed() >= PACE) {
                (todo.level, said) = (false, Some(Instant::now()));
                if let Some((level, muted)) = sound.as_ref().and_then(|s| s.level().ok()) {
                    told(Heard::Volume { level: level.into(), muted });
                }
            }
        }
        let next = match said.filter(|_| todo.level) {
            Some(s) => taps.recv_timeout(PACE.saturating_sub(s.elapsed())),
            None => taps.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(t) => todo.add(t),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// --- what plays ---

struct Media {
    manager: Manager,
    tokens: Vec<i64>,
    session: Option<Watch>,
    app: String,
    title: String,
    artist: String,
    /// The print of the picture as the app gave it, and ours of it.
    cover: Option<(String, Arc<Vec<u8>>)>,
}
struct Watch {
    session: Session,
    tokens: [i64; 3],
}
impl Watch {
    fn new(session: Session, to: &Sender<Tap>) -> Result<Watch> {
        let (a, b, c) = (to.clone(), to.clone(), to.clone());
        let tokens = [
            session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Tap::Song);
                Ok(())
            }))?,
            session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Tap::State);
                Ok(())
            }))?,
            session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                let _ = c.send(Tap::State);
                Ok(())
            }))?,
        ];
        Ok(Watch { session, tokens })
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.tokens[0]);
        let _ = self.session.RemovePlaybackInfoChanged(self.tokens[1]);
        let _ = self.session.RemoveTimelinePropertiesChanged(self.tokens[2]);
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        if let [a, b] = self.tokens[..] {
            let _ = self.manager.RemoveCurrentSessionChanged(a);
            let _ = self.manager.RemoveSessionsChanged(b);
        }
    }
}

/// Windows counts in steps of 100 ns.
fn ms(ticks: i64) -> u64 {
    (ticks / 10_000).max(0) as u64
}

impl Media {
    fn open(to: &Sender<Tap>, listens: bool) -> Option<Media> {
        let manager = Manager::RequestAsync().and_then(|a| a.join()).ok()?;
        let mut tokens = Vec::new();
        if listens {
            let (a, b) = (to.clone(), to.clone());
            let one = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                let _ = a.send(Tap::Session);
                Ok(())
            }));
            let two = manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
                let _ = b.send(Tap::Session);
                Ok(())
            }));
            tokens.extend(one.into_iter().chain(two));
        }
        Some(Media { manager, tokens, session: None, app: String::new(), title: String::new(), artist: String::new(), cover: None })
    }
    /// The one that Windows takes for the one that is meant, as for the keys of a keyboard.
    fn choose(&mut self, to: &Sender<Tap>) {
        let now = self.manager.GetCurrentSession().ok();
        if self.session.as_ref().map(|w| &w.session) != now.as_ref() {
            self.app = now.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|id| called(&id)).unwrap_or_default();
            self.session = now.and_then(|s| Watch::new(s, to).ok());
        }
    }
    fn song(&mut self) {
        let Some(w) = &self.session else { return };
        // An app that does not answer keeps what it has said last.
        let Ok(p) = w.session.TryGetMediaPropertiesAsync().and_then(|a| a.join()) else { return };
        self.title = p.Title().map(|t| t.to_string()).unwrap_or_default();
        self.artist = p.Artist().map(|t| t.to_string()).unwrap_or_default();
        let raw = p.Thumbnail().ok().and_then(|t| bytes(&t).ok()).filter(|b| !b.is_empty());
        self.cover = raw.and_then(|raw| {
            let print = hex(digest(&SHA256, &raw).as_ref());
            // It is said several times over for each song.
            match self.cover.take().filter(|c| c.0 == print) {
                Some(same) => Some(same),
                None => Some((print, Arc::new(of_bytes(&raw, MAX_COVER)?))),
            }
        });
    }
    fn read(&self) -> Option<Track> {
        let s = &self.session.as_ref()?.session;
        let read = || -> Result<Track> {
            let info = s.GetPlaybackInfo()?;
            let can = info.Controls()?;
            let time = s.GetTimelineProperties()?;
            let playing = info.PlaybackStatus()? == Status::Playing;
            let start = time.StartTime()?.Duration;
            let length = ms(time.EndTime()?.Duration - start);
            // It is as old as its stamp says, which counts from 1601. Some have none.
            let stamp = ms(time.LastUpdatedTime()?.UniversalTime);
            let age = if playing && stamp > 11_644_473_600_000 { now().saturating_sub(stamp - 11_644_473_600_000).min(6 * 3_600_000) } else { 0 };
            let position = ms(time.Position()?.Duration - start) + age;
            Ok(Track {
                app: self.app.clone(),
                title: self.title.clone(),
                artist: self.artist.clone(),
                playing,
                position: if length > 0 { position.min(length) } else { position },
                length,
                next: can.IsNextEnabled()?,
                prev: can.IsPreviousEnabled()?,
                seek: can.IsPlaybackPositionEnabled()? && length > 0,
                cover: self.cover.as_ref().map(|c| c.1.clone()),
            })
        };
        read().ok()
    }
    /// `wait`: until the app has it, because the thread ends then.
    fn press(&self, p: Press, wait: bool) -> Result<()> {
        let s = match &self.session {
            Some(w) => w.session.clone(),
            None => self.manager.GetCurrentSession()?,
        };
        let asked = match p {
            Press::Toggle => s.TryTogglePlayPauseAsync()?,
            Press::Next => s.TrySkipNextAsync()?,
            Press::Prev => s.TrySkipPreviousAsync()?,
            Press::Seek(ms) => s.TryChangePlaybackPositionAsync(s.GetTimelineProperties()?.StartTime()?.Duration + ms as i64 * 10_000)?,
            Press::Mute | Press::Volume(_) => return Ok(()),
        };
        if wait {
            asked.join()?;
        }
        Ok(())
    }
}

fn bytes(r: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let s = r.OpenReadAsync()?.join()?;
    let n = s.Size()?;
    if n > LARGEST {
        return Ok(Vec::new());
    }
    let from = DataReader::CreateDataReader(&s.GetInputStreamAt(0)?)?;
    // Fewer may come than were announced.
    let n = from.LoadAsync(n as u32)?.join()?;
    let mut out = vec![0; n as usize];
    from.ReadBytes(&mut out)?;
    Ok(out)
}

/// The name of an app as the Start menu has it, or what can be read out of its id.
fn called(id: &HSTRING) -> String {
    // SAFETY: Windows gives a text that is freed once.
    let name = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).and_then(|i| i.GetDisplayName(SIGDN_NORMALDISPLAY)).map(|p| {
            let text = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            text
        })
    };
    name.ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| plain(&id.to_string()))
}
fn plain(id: &str) -> String {
    let last = id.rsplit(['!', '\\', '/']).next().unwrap_or_default();
    last.strip_suffix(".exe").or_else(|| last.strip_suffix(".EXE")).unwrap_or(last).into()
}

// --- the volume ---

#[implement(IAudioEndpointVolumeCallback)]
struct Levels(Sender<Tap>);
impl IAudioEndpointVolumeCallback_Impl for Levels_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let _ = self.0.send(Tap::Level);
        Ok(())
    }
}
#[implement(IMMNotificationClient)]
struct Devices(Sender<Tap>);
impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eMultimedia {
            let _ = self.0.send(Tap::Device);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Sound {
    all: IMMDeviceEnumerator,
    devices: Option<IMMNotificationClient>,
    /// None: there is no device that plays sound, and perhaps later there is.
    volume: Option<(IAudioEndpointVolume, Option<IAudioEndpointVolumeCallback>)>,
}
impl Sound {
    fn open(to: &Sender<Tap>, listens: bool) -> Option<Sound> {
        // SAFETY: plain calls of COM. What is registered is taken back in `drop`.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let devices = listens.then(|| IMMNotificationClient::from(Devices(to.clone()))).filter(|d| all.RegisterEndpointNotificationCallback(d).is_ok());
            let volume = all.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)).ok().map(|v| {
                let levels = listens.then(|| IAudioEndpointVolumeCallback::from(Levels(to.clone()))).filter(|l| v.RegisterControlChangeNotify(l).is_ok());
                (v, levels)
            });
            Some(Sound { all, devices, volume })
        }
    }
    fn level(&self) -> Result<(f32, bool)> {
        let (v, _) = self.volume.as_ref().ok_or_else(windows::core::Error::empty)?;
        // SAFETY: plain values.
        unsafe { Ok((v.GetMasterVolumeLevelScalar()?, v.GetMute()?.as_bool())) }
    }
    fn press(&self, p: Press) -> Result<()> {
        let Some((v, _)) = &self.volume else { return Ok(()) };
        // SAFETY: plain values.
        unsafe {
            match p {
                Press::Mute => v.SetMute(!v.GetMute()?.as_bool(), std::ptr::null()),
                Press::Volume(l) => v.SetMasterVolumeLevelScalar(l, std::ptr::null()),
                _ => Ok(()),
            }
        }
    }
}
impl Drop for Sound {
    fn drop(&mut self) {
        // SAFETY: both were registered here.
        unsafe {
            if let Some((v, Some(l))) = &self.volume {
                let _ = v.UnregisterControlChangeNotify(l);
            }
            if let Some(d) = &self.devices {
                let _ = self.all.UnregisterEndpointNotificationCallback(d);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_a_slider_only_the_last_place_counts() {
        let mut t = Todo::default();
        for p in [Press::Volume(0.1), Press::Volume(0.2), Press::Next, Press::Next, Press::Seek(1), Press::Seek(2), Press::Volume(0.3)] {
            t.add(Tap::Press(p));
        }
        assert_eq!(t.presses, [Press::Volume(0.2), Press::Next, Press::Next, Press::Seek(2), Press::Volume(0.3)]);
    }

    #[test]
    fn strange_presses_are_none() {
        let read = |what: &str, v: Option<f64>| Press::read(what, v);
        assert_eq!((read("toggle", None), read("mute", Some(3.0))), (Some(Press::Toggle), Some(Press::Mute)));
        assert_eq!((read("volume", Some(7.0)), read("volume", Some(-1.0))), (Some(Press::Volume(1.0)), Some(Press::Volume(0.0))));
        assert_eq!((read("seek", Some(61_000.0)), read("seek", Some(-5.0))), (Some(Press::Seek(61_000)), Some(Press::Seek(0))));
        assert!([read("volume", None), read("volume", Some(f64::NAN)), read("seek", None), read("eject", None)].iter().all(Option::is_none));
    }

    #[test]
    fn apps_without_a_name_are_called_by_their_id() {
        assert_eq!((plain("Player.exe"), plain("Example.Player_1a2b!App"), plain(r"C:\a\Boat.exe")), ("Player".into(), "App".into(), "Boat".into()));
    }

    /// By hand, on a PC on which something plays: it only looks and changes nothing. What it hears is counted, not shown.
    #[test]
    #[ignore = "looks at what this PC plays"]
    fn what_plays_here_is_heard() {
        let (to, heard) = channel();
        let w = Windows::default();
        w.watch(Some(Box::new(move |h| drop(to.send(h)))));
        let until = Instant::now() + Duration::from_secs(3);
        let (mut tracks, mut levels) = (0, 0);
        while let Ok(h) = heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
            match h {
                Heard::Track(t) => {
                    tracks += 1;
                    println!("track: {}, cover: {:?} bytes", t.is_some(), t.and_then(|t| t.cover).map(|c| c.len()));
                }
                Heard::Volume { .. } => levels += 1,
            }
        }
        println!("{tracks} tracks, {levels} levels");
        w.watch(None);
        assert!(tracks > 0 && levels > 0);
        // The thread ends, and with it the last one who could say something.
        assert!(matches!(heard.recv_timeout(Duration::from_secs(5)), Err(RecvTimeoutError::Disconnected)));
    }
}
