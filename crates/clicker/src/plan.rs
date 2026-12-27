//! How it clicks: what the person sets and what a preset keeps. The limits here cannot be passed, wherever a plan comes from, because
//! [`Plan::fit`] is done once more by the engine.
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Presses of a button in a second.
pub const MOST_PRESSES: u32 = 500;
/// Also without a limit of one's own it ends after this many clicks, or after this long.
pub const MOST_CLICKS: u64 = 10_000_000;
pub const MOST_TIME: Duration = Duration::from_secs(12 * 3600);
/// The slowest is one an hour.
const SLOWEST: Duration = Duration::from_secs(3600);
/// Holding for less than that is a click.
const LEAST_HOLD: Duration = Duration::from_millis(100);
/// Percent.
pub const MOST_SPREAD: u32 = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Single,
    Double,
    /// Down for as long as the rate says, with a short pause before the next time.
    Hold,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Per {
    #[default]
    Second,
    Minute,
    Hour,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// When somebody stops it.
    #[default]
    Never,
    Clicks(u64),
    Seconds(u64),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    #[default]
    Pointer,
    Places,
}

/// The words are those of the manifest, too.
pub const BUTTONS: [(Button, &str, &str); 3] = [(Button::Left, "left", "Left"), (Button::Right, "right", "Right"), (Button::Middle, "middle", "Middle")];
pub const KINDS: [(Kind, &str, &str); 3] = [(Kind::Single, "single", "Click"), (Kind::Double, "double", "Double"), (Kind::Hold, "hold", "Hold")];
pub const PERS: [(Per, &str); 3] = [(Per::Second, "a second"), (Per::Minute, "a minute"), (Per::Hour, "an hour")];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub rate: f64,
    pub per: Per,
    pub button: Button,
    pub kind: Kind,
    pub end: End,
    pub at: At,
    /// In pixels of the desktop. Kept while it clicks at the pointer.
    pub places: Vec<(i32, i32)>,
    /// How much longer or shorter than even a pause may be, in percent.
    pub spread: u32,
    /// Stops when the person uses the mouse.
    pub mouse_stops: bool,
}
impl Default for Plan {
    fn default() -> Self {
        Plan { rate: 10.0, per: Per::Second, button: Button::Left, kind: Kind::Single, end: End::Never, at: At::Pointer, places: vec![], spread: 0, mouse_stops: true }
    }
}

impl Per {
    fn seconds(self) -> f64 {
        match self {
            Per::Second => 1.0,
            Per::Minute => 60.0,
            Per::Hour => 3600.0,
        }
    }
}

impl Plan {
    /// With everything inside its limits.
    pub fn fit(mut self) -> Plan {
        // From a file it may be anything.
        let rate = if self.rate.is_finite() && self.rate > 0.0 { self.rate } else { Plan::default().rate };
        let (most, least) = (self.per.seconds() / self.fastest().as_secs_f64(), self.per.seconds() / SLOWEST.as_secs_f64());
        self.rate = rate.clamp(least, most);
        self.spread = self.spread.min(MOST_SPREAD);
        self.end = match self.end {
            End::Never => End::Never,
            End::Clicks(n) => End::Clicks(n.clamp(1, MOST_CLICKS)),
            End::Seconds(s) => End::Seconds(s.clamp(1, MOST_TIME.as_secs())),
        };
        self.places.truncate(mantel_capture::session::MOST_PLACES);
        self
    }
    fn fastest(&self) -> Duration {
        match self.kind {
            Kind::Single => Duration::from_secs(1) / MOST_PRESSES,
            Kind::Double => Duration::from_secs(2) / MOST_PRESSES,
            Kind::Hold => LEAST_HOLD,
        }
    }
    /// From one click to the next.
    pub fn every(&self) -> Duration {
        Duration::from_secs_f64(self.per.seconds() / self.rate).clamp(self.fastest(), SLOWEST)
    }
    /// How long it goes on at most.
    pub fn time(&self) -> Duration {
        if let End::Seconds(s) = self.end {
            MOST_TIME.min(Duration::from_secs(s))
        } else {
            MOST_TIME
        }
    }
    pub fn clicks(&self) -> u64 {
        if let End::Clicks(n) = self.end {
            MOST_CLICKS.min(n)
        } else {
            MOST_CLICKS
        }
    }
    /// About how long it will take, if it ends by itself.
    pub fn lasts(&self) -> Option<Duration> {
        match self.end {
            End::Never => None,
            End::Seconds(_) => Some(self.time()),
            End::Clicks(n) => Some(self.time().min(Duration::from_secs_f64(self.every().as_secs_f64() * n as f64))),
        }
    }
    /// When the button goes down and up within one click that has this much time, from its beginning.
    pub fn beat(&self, step: Duration) -> Beat {
        // A program that looks at the mouse once for each picture it draws should see it pressed.
        let seen = Duration::from_millis(30);
        match self.kind {
            Kind::Single => Beat([(Duration::ZERO, seen.min(step * 2 / 5)), Default::default()], 1),
            Kind::Double => {
                let d = seen.min(step / 5);
                Beat([(Duration::ZERO, d), (d * 2, d * 3)], 2)
            }
            Kind::Hold => {
                let pause = (step / 10).clamp(Duration::from_millis(10), Duration::from_millis(50));
                Beat([(Duration::ZERO, step.saturating_sub(pause)), Default::default()], 1)
            }
        }
    }

    pub fn speed(&self) -> String {
        format!("{} {}", number(self.rate), PERS[self.per as usize].1)
    }
    /// Such as "Left, 10 a second, 500 clicks".
    pub fn words(&self) -> String {
        let mut all = vec![BUTTONS[self.button as usize].2.to_string()];
        if self.kind != Kind::Single {
            all.push(KINDS[self.kind as usize].2.to_lowercase());
        }
        all.push(self.speed());
        match self.end {
            End::Never => {}
            End::Clicks(1) => all.push("1 click".into()),
            End::Clicks(n) => all.push(format!("{} clicks", grouped(n))),
            End::Seconds(s) => all.push(length(s)),
        }
        if self.at == At::Places {
            all.push(places(self.places.len()));
        }
        all.join(", ")
    }
}

pub struct Beat([(Duration, Duration); 2], usize);
impl Beat {
    pub fn presses(&self) -> &[(Duration, Duration)] {
        &self.0[..self.1]
    }
}

pub fn places(n: usize) -> String {
    if n == 1 {
        "1 place".into()
    } else {
        format!("{n} places")
    }
}
/// With at most two digits behind the point.
pub fn number(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
pub fn length(s: u64) -> String {
    match s {
        _ if s.is_multiple_of(3600) => format!("{} h", s / 3600),
        _ if s.is_multiple_of(60) => format!("{} min", s / 60),
        _ => format!("{s} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_plan_passes_the_limits() {
        let ms = Duration::from_millis;
        for (kind, least) in [(Kind::Single, ms(2)), (Kind::Double, ms(4)), (Kind::Hold, ms(100))] {
            for rate in [f64::INFINITY, f64::NAN, -4.0, 0.0, 1e300, 1e-300, 7.0] {
                for per in [Per::Second, Per::Minute, Per::Hour] {
                    let raw = Plan { rate, per, kind, spread: 999, end: End::Clicks(u64::MAX), places: vec![(1, 1); 500], ..Plan::default() };
                    let p = raw.fit();
                    assert!(p.every() >= least && p.every() <= Duration::from_secs(3600), "{p:?}");
                    assert!(p.rate.is_finite() && p.spread == 50 && p.clicks() == MOST_CLICKS && p.places.len() == 50);
                    // What is shown is what it does.
                    assert!((p.per.seconds() / p.rate - p.every().as_secs_f64()).abs() < 1e-6);
                    let beat = p.beat(p.every());
                    let all = beat.presses();
                    assert!(all.iter().all(|b| b.0 < b.1 && b.1 < p.every()) && all.windows(2).all(|w| w[0].1 < w[1].0), "{all:?}");
                }
            }
        }
        assert_eq!(Plan { end: End::Seconds(u64::MAX), ..Plan::default() }.time(), MOST_TIME);
        assert_eq!((Plan::default().time(), Plan::default().clicks()), (MOST_TIME, MOST_CLICKS), "also without one of its own");
        assert_eq!(Plan { end: End::Clicks(0), ..Plan::default() }.fit().end, End::Clicks(1));
    }
    #[test]
    fn a_plan_can_be_said_in_words() {
        let p = Plan { rate: 2.5, per: Per::Minute, button: Button::Right, kind: Kind::Double, end: End::Clicks(12_500), at: At::Places, places: vec![(0, 0)], ..Plan::default() };
        assert_eq!(p.words(), "Right, double, 2.5 a minute, 12,500 clicks, 1 place");
        assert_eq!(Plan { end: End::Seconds(90), ..Plan::default() }.words(), "Left, 10 a second, 90 s");
        assert_eq!((length(120), length(7200), number(10.0), number(0.127)), ("2 min".into(), "2 h".into(), "10".into(), "0.13".into()));
    }
}
