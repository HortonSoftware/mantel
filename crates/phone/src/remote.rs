//! What the phone is told about the PC while it looks: what plays, the volume, and what can be pressed. It has no line and no clock.
//! What has been said already is not said again.

use crate::keep::hex;
use crate::pc::House;
use crate::talk::{Pc, Playing, Say, Song};
use mantel_protocol::Value;
use ring::digest::{Context, SHA256};
use std::sync::Arc;

/// How far a song may be from where it should be, before the phone is told. Players say it anew every few seconds.
const OFF: u64 = 1500;

/// Something that plays, or could.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Now, in milliseconds.
    pub position: u64,
    pub length: u64,
    pub next: bool,
    pub prev: bool,
    pub seek: bool,
    /// A small JPEG.
    pub cover: Option<Arc<Vec<u8>>>,
}
impl Track {
    /// With the cover, because that often comes later than the title, and whoever keeps it by the id should not keep the wrong one.
    fn id(&self) -> String {
        let mut c = Context::new(&SHA256);
        for part in [self.app.as_bytes(), self.title.as_bytes(), self.artist.as_bytes(), self.cover.as_ref().map_or(&[], |c| c.as_slice())] {
            c.update(&(part.len() as u64).to_be_bytes());
            c.update(part);
        }
        hex(&c.finish().as_ref()[..12])
    }
}

/// What a player says.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Track(Option<Track>),
    Volume { level: f64, muted: bool },
}

struct Told {
    track: Option<Track>,
    id: String,
    /// By the clock that nobody sets.
    run: u64,
}

#[derive(Default)]
pub struct Remote {
    pub media: bool,
    pub pc: bool,
    /// How often it has begun to look at the one and the other.
    begun: (u64, u64),
    told: Option<Told>,
    volume: Option<(f64, bool)>,
    house: House,
    said: Option<Pc>,
}

fn cut(text: &str) -> String {
    text.trim().chars().take(300).collect()
}

impl Remote {
    pub fn watch(&mut self, media: bool, pc: bool) {
        if !media {
            (self.told, self.volume) = (None, None);
        }
        if !pc {
            (self.house, self.said) = (House::default(), None);
        }
        self.begun.0 += u64::from(media && !self.media);
        self.begun.1 += u64::from(pc && !self.pc);
        (self.media, self.pc) = (media, pc);
    }
    /// What to listen to, each with a number that is another one after a pause: then all has to be heard from the beginning.
    pub fn wanted(&self) -> (Option<u64>, Option<u64>) {
        (self.media.then_some(self.begun.0), self.pc.then_some(self.begun.1))
    }

    pub fn hear(&mut self, what: Heard, run: u64) -> Option<Say> {
        // The last word of a player that was sent away.
        if !self.media {
            return None;
        }
        match what {
            Heard::Volume { level, muted } => {
                let now = ((level.clamp(0.0, 1.0) * 1000.0).round() / 1000.0, muted);
                (self.volume.replace(now) != Some(now)).then_some(Say::Volume { level: now.0, muted })
            }
            Heard::Track(track) => {
                let track = track.map(|t| Track { title: cut(&t.title), artist: cut(&t.artist), app: cut(&t.app), ..t }).filter(|t| !t.title.is_empty());
                if self.told.as_ref().is_some_and(|told| same(told, &track, run)) {
                    return None;
                }
                let id = track.as_ref().map(Track::id).unwrap_or_default();
                let song = track.as_ref().map(|t| Song {
                    id: id.clone(),
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    app: t.app.clone(),
                    playing: t.playing,
                    position: t.position,
                    length: t.length,
                    next: t.next,
                    prev: t.prev,
                    seek: t.seek,
                    cover: t.cover.is_some(),
                });
                self.told = Some(Told { track, id, run });
                Some(Say::Playing(Playing { song }))
            }
        }
    }

    /// Of the song that plays now. Of another one the phone does not need it any more.
    pub fn cover(&self, id: &str) -> Option<Say> {
        let told = self.told.as_ref().filter(|t| t.id == id)?;
        let jpeg = base64(told.track.as_ref()?.cover.as_ref()?);
        Some(Say::Cover { id: id.into(), jpeg: Some(jpeg) })
    }

    /// `sleeps`: this PC can be put to sleep.
    pub fn topic(&mut self, topic: &str, data: &Value, sleeps: bool) -> Vec<Say> {
        if !self.pc {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.house.hear(topic, data) {
            out.push(Say::Fresh);
        }
        let now = self.house.state(sleeps);
        if now != self.said {
            out.extend(now.clone().map(Say::Pc));
            self.said = now;
        }
        out
    }
}

fn same(told: &Told, now: &Option<Track>, run: u64) -> bool {
    match (&told.track, now) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let due = a.position + if a.playing { run.saturating_sub(told.run) } else { 0 };
            // At its end it stands there until the next one comes.
            let due = if a.length > 0 { due.min(a.length) } else { due };
            due.abs_diff(b.position) < OFF && Track { position: b.position, ..a.clone() } == *b
        }
        _ => false,
    }
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_told_once_and_again_when_something_is_different() {
        let mut r = Remote::default();
        let song = Track { app: "Player".into(), title: "Harbour".into(), playing: true, position: 1000, length: 180_000, ..Track::default() };
        let mut hear = |t: &Track, run| match r.hear(Heard::Track(Some(t.clone())), run) {
            Some(Say::Playing(p)) => p.song,
            None => None,
            other => panic!("{other:?}"),
        };
        assert_eq!(hear(&song, 0), None, "nobody has asked");
        r.watch(true, false);
        let mut hear = |t: &Track, run| match r.hear(Heard::Track(Some(t.clone())), run) {
            Some(Say::Playing(p)) => p.song,
            None => None,
            other => panic!("{other:?}"),
        };
        let first = hear(&song, 0).unwrap();
        assert!(!first.cover && first.position == 1000);
        // It goes on as expected.
        assert_eq!(hear(&Track { position: 6200, ..song.clone() }, 5000), None);
        // Somebody has moved it.
        assert_eq!(hear(&Track { position: 90_000, ..song.clone() }, 5000).unwrap().id, first.id);
        let cover = Track { position: 90_000, cover: Some(Arc::new(vec![1, 2, 3])), ..song.clone() };
        let second = hear(&cover, 5000).unwrap();
        assert!(second.cover && second.id != first.id);
        assert_eq!(r.cover(&first.id), None);
        assert_eq!(r.cover(&second.id), Some(Say::Cover { id: second.id, jpeg: Some("AQID".into()) }));
        assert_eq!(r.hear(Heard::Track(None), 6000), Some(Say::Playing(Playing::default())));
        assert_eq!(r.hear(Heard::Track(None), 6000), None);
        assert_eq!(r.hear(Heard::Volume { level: f64::from(0.4f32), muted: false }, 0), Some(Say::Volume { level: 0.4, muted: false }));
        assert_eq!(r.hear(Heard::Volume { level: 0.4, muted: false }, 0), None);
    }

    #[test]
    fn base64_is_that_of_everybody() {
        let all = ["", "f", "fo", "foo", "foob", "fooba", "foobar"].map(|t| base64(t.as_bytes()));
        assert_eq!(all, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg==", "Zm9vYmE=", "Zm9vYmFy"]);
    }
}
