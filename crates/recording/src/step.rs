//! Keeps sound in step with the pictures. Both carry the time of the same clock, but a sound card counts its 48000 samples by a clock of
//! its own, which is a little fast or slow: over an hour that is easily a third of a second. And when nothing is played, Windows gives
//! no sound at all, not even silence. A `Lane` takes what one source gives with its times, and gives an unbroken stream by the clock of
//! the pictures: silence where nothing came, and otherwise stretched by so little that nobody can hear it.
use crate::video::SECOND;
use std::collections::VecDeque;
use std::sync::OnceLock;

const RATE: f64 = crate::mp4::SOUND_RATE as f64;
/// Samples on each side that make up one in between.
const SIDE: usize = 12;
const PHASES: usize = 256;
/// From here on it is not the clock but a hole: 50 milliseconds at once, or 10 that stay.
const HOLE: f64 = 0.05 * RATE;
const STAYS: f64 = 0.01 * RATE;

/// The sample at a time, counted from the start.
pub fn place(time: i64) -> f64 {
    time as f64 * RATE / SECOND as f64
}
pub fn time(place: i64) -> i64 {
    (place as i128 * SECOND as i128 / RATE as i128) as i64
}

#[derive(Default)]
pub struct Lane {
    /// Pairs that are put together but not yet given away, and the place of the first.
    out: VecDeque<[f32; 2]>,
    base: i64,
    /// What came in and is still needed for what lies between two samples, and where in it the next one is taken.
    into: Vec<[f32; 2]>,
    at: f64,
    /// How far what comes lies before or behind the clock, smoothed.
    off: f64,
    going: bool,
}

/// For each place between two samples what the ones around it count. Linear or cubic ways would dull the high tones by a different amount
/// at each place, which sounds like slow waves.
fn sinc() -> &'static Vec<[f32; SIDE * 2]> {
    static TABLE: OnceLock<Vec<[f32; SIDE * 2]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let pi = std::f64::consts::PI;
        let one = |p: usize| {
            let mut t = [0f64; SIDE * 2];
            for (i, v) in t.iter_mut().enumerate() {
                let x = i as f64 - (SIDE as f64 - 1.0) - p as f64 / PHASES as f64;
                let window = 0.42 + 0.5 * (pi * x / SIDE as f64).cos() + 0.08 * (2.0 * pi * x / SIDE as f64).cos();
                *v = if x.abs() < 1e-9 { 1.0 } else { (pi * x).sin() / (pi * x) * window };
            }
            let sum: f64 = t.iter().sum();
            t.map(|v| (v / sum) as f32)
        };
        (0..=PHASES).map(one).collect()
    })
}
fn between(s: &[[f32; 2]], at: f64) -> [f32; 2] {
    let p = at.fract() * PHASES as f64;
    let (i, k) = (p as usize, p.fract() as f32);
    let (a, b) = (&sinc()[i], &sinc()[i + 1]);
    let from = at as usize + 1 - SIDE;
    let mut out = [0.0; 2];
    for ((a, b), s) in a.iter().zip(b).zip(&s[from..from + SIDE * 2]) {
        let w = a + (b - a) * k;
        out[0] += s[0] * w;
        out[1] += s[1] * w;
    }
    out
}

impl Lane {
    /// Sound whose first pair was heard at `time`, counted from the start.
    pub fn push(&mut self, time: i64, sound: &[f32]) {
        if sound.len() < 2 {
            return;
        }
        // Where the next pair would go, and where it belongs.
        let next = self.base + self.out.len() as i64;
        let waiting = if self.going { self.into.len() as f64 - self.at } else { 0.0 };
        let off = place(time) - (next as f64 + waiting);
        self.off += (off - self.off) * 0.05;
        if !self.going || off.abs() > HOLE || self.off.abs() > STAYS {
            // Begins anew at the right place: later with silence before it, earlier without what is too late by now.
            let at = place(time);
            let start = at.ceil() as i64;
            while self.base + (self.out.len() as i64) < start {
                self.out.push_back([0.0; 2]);
            }
            let next = self.base + self.out.len() as i64;
            self.into = vec![[0.0; 2]; SIDE - 1];
            self.at = (SIDE - 1) as f64 + (next as f64 - at);
            (self.off, self.going) = (0.0, true);
        }
        self.into.extend(sound.chunks_exact(2).map(|p| [p[0], p[1]]));
        // Behind the clock means that too little came: each pair is taken a little earlier. It takes two seconds to catch up, and is never
        // more than a thirtieth of a half tone.
        let step = 1.0 - (self.off / (RATE * 2.0)).clamp(-0.002, 0.002);
        while (self.at as usize) + SIDE < self.into.len() {
            self.out.push_back(between(&self.into, self.at));
            self.at += step;
        }
        let gone = (self.at as usize + 1).saturating_sub(SIDE).min(self.into.len());
        self.into.drain(..gone);
        self.at -= gone as f64;
    }
    /// All up to this place, no matter whether anything came. Places before the last call are gone.
    pub fn pull(&mut self, until: i64) -> Vec<f32> {
        let n = (until - self.base).max(0) as usize;
        let have = n.min(self.out.len());
        let mut v: Vec<f32> = self.out.drain(..have).flatten().collect();
        if have < n {
            // What still comes for this time comes too late.
            v.resize(n * 2, 0.0);
            self.going = false;
        }
        self.base += n as i64;
        v
    }
    /// Goes on at this place, and nothing before it is ever given away.
    pub fn skip(&mut self, to: i64) {
        *self = Lane { base: to, ..Lane::default() };
    }
}

/// Add all inputs before limiting, so their order makes no difference to the mix.
pub fn mix(inputs: &[Vec<f32>]) -> Vec<f32> {
    let soft = |v: f32| {
        let l = v.abs();
        if l <= 0.8 {
            v
        } else {
            v.signum() * (0.8 + 0.2 * (1.0 - (-(l - 0.8) / 0.2).exp()))
        }
    };
    let mut out = vec![0.0; inputs.first().map_or(0, Vec::len)];
    for track in inputs {
        for (sum, x) in out.iter_mut().zip(track) {
            *sum += x;
        }
    }
    out.iter_mut().for_each(|x| *x = soft(*x));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sound card whose clock is wrong by `ppm`, with a click every ten seconds by the right clock, and times that waver.
    fn run(ppm: f64, seconds: i64) -> Vec<f32> {
        let mut lane = Lane::default();
        let mut out = vec![];
        let own = RATE * (1.0 + ppm / 1e6);
        let mut n = 0i64;
        let mut seed = 7u32;
        while (n as f64) < own * seconds as f64 {
            let chunk: Vec<f32> = (n..n + 480)
                .flat_map(|i| {
                    let t = i as f64 / own;
                    [if t % 10.0 < 0.02 { 0.8 } else { 0.0 }; 2]
                })
                .collect();
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let waver = (seed >> 16) as f64 % 8000.0 - 4000.0;
            let t = (n as f64 / own * SECOND as f64 + waver) as i64;
            lane.push(t.max(0), &chunk);
            n += 480;
            if n % 24_000 == 0 {
                out.extend(lane.pull(place((n as f64 / own * SECOND as f64) as i64 - SECOND / 4) as i64));
            }
        }
        out
    }
    #[test]
    fn sound_stays_in_step_for_an_hour_with_a_wrong_clock() {
        for ppm in [-200.0, 150.0] {
            let out = run(ppm, 3600);
            // Without help it would be off by half a second and more at the end.
            let mut worst = 0i64;
            for k in 1..359i64 {
                let from = (k * 480_000 - 4800) as usize;
                let at = (from..from + 9600).find(|i| out[i * 2] > 0.4).expect("a click is missing") as i64;
                worst = worst.max((at - k * 480_000).abs());
            }
            println!("{ppm} ppm: at most {worst} samples off");
            assert!(worst <= 48, "a millisecond");
        }
    }
    #[test]
    fn silence_is_filled_in_and_the_next_sound_is_at_its_place() {
        let mut l = Lane::default();
        let tone = vec![0.5; 9600];
        l.push(SECOND / 10, &tone);
        assert_eq!(l.pull(24_000).len(), 48_000);
        // Nothing for five seconds, then again.
        let quiet = l.pull(240_000);
        assert!(quiet.iter().all(|v| *v == 0.0));
        l.push(5 * SECOND + SECOND / 2, &tone);
        let v = l.pull(288_000);
        let at = v.iter().position(|v| *v > 0.25).unwrap() / 2;
        assert!(at.abs_diff(24_000) <= 1, "{at}");
        // What comes too late is left out, and does not push the rest back.
        l.push(5 * SECOND, &vec![0.9; 9600]);
        l.push(6 * SECOND + SECOND / 10, &tone);
        let v = l.pull(300_000);
        let at = v.iter().position(|v| *v > 0.25).unwrap() / 2;
        assert!(at.abs_diff(4800) <= 1, "{at}");
    }
    #[test]
    fn stretching_leaves_tones_as_they_are() {
        // 10000 Hz from a card that is 100 ppm fast: all of it is taken between two samples.
        let mut l = Lane::default();
        let own = RATE * 1.0001;
        let mut out = vec![];
        for c in 0..500i64 {
            let v: Vec<f32> = (c * 480..c * 480 + 480).flat_map(|i| [((i as f64 / own * 10_000.0 * std::f64::consts::TAU).sin() * 0.5) as f32; 2]).collect();
            l.push((c as f64 * 480.0 / own * SECOND as f64) as i64, &v);
        }
        out.extend(l.pull(220_000));
        let loud = |s: &[f32]| (s.iter().map(|v| (v * v) as f64).sum::<f64>() / s.len() as f64).sqrt();
        for part in out[96_000..].chunks_exact(4800) {
            assert!((loud(part) - 0.35355).abs() < 0.004, "{}", loud(part));
        }
    }
    #[test]
    fn a_mix_is_never_too_loud() {
        let v = mix(&[vec![0.3, 0.9, -1.0, 0.0], vec![0.4, 0.9, -1.0, 0.0]]);
        assert!((v[0] - 0.7).abs() < 1e-6 && v[3] == 0.0);
        assert!(v[1] < 1.0 && v[1] > 0.95 && v[2] > -1.0);
    }
}
