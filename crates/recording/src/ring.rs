//! Instant replay: the last seconds, already encoded, in memory. It never holds more than it may, whatever happens on the screen: then
//! it reaches less far back.
use crate::step::time;
use crate::tape::Sound;
use crate::video::{Packet, SECOND};
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub seconds: u32,
    pub bytes: usize,
}
impl Limits {
    /// At most 75 Mbit/s at the encoder's peak, plus four AAC tracks and packet overhead.
    /// Allow a key up to five seconds earlier and two seconds while a save drains. No reservation.
    pub fn automatic(seconds: u32) -> Self {
        Self { seconds, bytes: ((seconds as usize + 7) * 10).clamp(256, 4096) << 20 }
    }
}
pub struct Ring {
    pub limits: Limits,
    video: VecDeque<Arc<Packet>>,
    sound: VecDeque<Sound>,
    bytes: usize,
}
/// What keeping a packet costs beside its data.
const EACH: usize = 96;

/// What was kept at one moment. The data is shared with the ring, so taking it costs nothing.
pub struct Clip {
    pub video: Vec<Arc<Packet>>,
    pub sound: Vec<Sound>,
}

impl Ring {
    pub fn new(limits: Limits) -> Ring {
        Ring { limits, video: VecDeque::new(), sound: VecDeque::new(), bytes: 0 }
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn video(&mut self, p: &Arc<Packet>) {
        // A decoder can do nothing with what comes before the first key.
        if self.video.is_empty() && !p.key {
            return;
        }
        self.bytes += p.data.len() + EACH;
        self.video.push_back(p.clone());
        self.trim();
    }
    pub fn sound(&mut self, s: &Sound) {
        self.bytes += s.2.len() + EACH;
        self.sound.push_back(s.clone());
        self.trim();
    }
    /// Pictures can only go from one key to the next.
    fn trim(&mut self) {
        while let Some(newest) = self.video.back().map(|p| p.time) {
            let next = self.video.iter().skip(1).position(|p| p.key).map(|i| i + 1);
            let old = next.is_some_and(|i| newest - self.video[i].time >= self.limits.seconds as i64 * SECOND);
            if !old && self.bytes <= self.limits.bytes {
                break;
            }
            // One picture after another without a key that is too large by itself: it starts over at the next key.
            for _ in 0..next.unwrap_or(self.video.len()) {
                self.bytes -= self.video.pop_front().map_or(0, |p| p.data.len() + EACH);
            }
            let from = self.video.front().map_or(newest, |p| p.time);
            while self.sound.front().is_some_and(|s| time((s.1 + 1) * 1024) <= from) {
                self.bytes -= self.sound.pop_front().map_or(0, |s| s.2.len() + EACH);
            }
        }
        // Only sound comes while a screen is asleep.
        while self.bytes > self.limits.bytes && self.sound.pop_front().map(|s| self.bytes -= s.2.len() + EACH).is_some() {}
    }
    /// What it holds up to this moment, from the last key that is far enough back.
    pub fn clip(&self, until: i64) -> Option<Clip> {
        let video: Vec<_> = self.video.iter().filter(|p| p.time <= until).cloned().collect();
        let least = until - self.limits.seconds as i64 * SECOND;
        let from = video.iter().rposition(|p| p.key && p.time <= least).unwrap_or(0);
        let start = video.get(from)?.time;
        Some(Clip { video: video[from..].to_vec(), sound: self.sound.iter().filter(|s| time((s.1 + 1) * 1024) > start && time(s.1 * 1024) < until).cloned().collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sixty pictures a second of this size, a key every two seconds, and sound.
    fn run(r: &mut Ring, from: i64, seconds: i64, size: usize) {
        for i in from * 60..(from + seconds) * 60 {
            r.video(&Arc::new(Packet { data: vec![0; if i % 120 == 0 { size * 8 } else { size }], time: i * SECOND / 60, key: i % 120 == 0 }));
            for n in i * 800 / 1024..(i + 1) * 800 / 1024 {
                r.sound(&(0, n, Arc::from([0u8; 400].as_slice())));
            }
            assert!(r.bytes() <= r.limits.bytes, "{} at {i}", r.bytes());
            let real: usize = r.video.iter().map(|p| p.data.len() + EACH).sum::<usize>() + r.sound.iter().map(|s| s.2.len() + EACH).sum::<usize>();
            assert_eq!(r.bytes(), real);
        }
    }
    #[test]
    fn it_holds_the_last_seconds_and_no_more() {
        let mut r = Ring::new(Limits { seconds: 30, bytes: 100 << 20 });
        run(&mut r, 0, 95, 5000);
        let c = r.clip(95 * SECOND).unwrap();
        let long = (95 * SECOND - c.video[0].time) as f64 / SECOND as f64;
        assert!(c.video[0].key && (30.0..=32.1).contains(&long), "{long}");
        assert!(r.bytes() < 32 * (60 * 5700 + 47 * 500) + 60_000, "{}", r.bytes());
        // The sound covers the same time.
        assert!((time(c.sound[0].1 * 1024) - c.video[0].time).abs() < 214_000 && c.sound.len() > 1400);
    }
    #[test]
    fn a_busy_screen_makes_it_shorter_but_never_larger() {
        let mut r = Ring::new(Limits { seconds: 60, bytes: 10 << 20 });
        run(&mut r, 0, 60, 2000);
        run(&mut r, 60, 40, 50_000);
        let c = r.clip(100 * SECOND).unwrap();
        assert!(c.video[0].key);
        let long = (100 * SECOND - c.video[0].time) / SECOND;
        assert!((1..4).contains(&long), "{long}");
        // One picture alone is larger than all it may hold.
        let mut r = Ring::new(Limits { seconds: 60, bytes: 100_000 });
        run(&mut r, 0, 10, 40_000);
        run(&mut r, 10, 4, 10);
        assert!(r.clip(14 * SECOND).is_some(), "it goes on afterwards");
    }
}
