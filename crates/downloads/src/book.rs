//! All downloads that are known, wherever they come from. No clock and no Windows in here: the time comes with each call.
use std::path::PathBuf;

/// How many that are over are kept. The bar has room for few.
const OVER: usize = 20;
/// After a longer pause between two looks the speed is that of the whole time.
const LONG: u64 = 8_000;
/// Two looks closer together say nothing about speed.
const CLOSE: u64 = 400;
/// Steam does not say when it has stopped. If it has not written anything for so long, nobody knows any more.
pub const QUIET: u64 = 10 * 60_000;
/// Then the speed is not worth telling any more.
const OLD: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Which connection, and the number of the download there.
    Browser(u64, i64),
    Steam(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Paused,
    /// The browser has a question about it.
    Asks,
    Done,
    /// It ended before it was whole.
    Failed,
}
impl State {
    pub fn over(self) -> bool {
        matches!(self, State::Done | State::Failed)
    }
}
/// A name as it can be shown. Signs that nobody sees go: some turn the letters around, and then `gpj.exe` looks like `exe.jpg`.
pub fn plain(name: &str) -> String {
    name.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect()
}
/// What a source says about one of its downloads.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub source: Source,
    pub name: String,
    pub path: Option<PathBuf>,
    pub got: u64,
    pub all: Option<u64>,
    pub state: State,
    /// It could go on after it has failed.
    pub more: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    pub id: u64,
    pub news: News,
    /// Bytes in a second.
    pub speed: Option<f64>,
    /// When `got` was looked at, and what it was.
    at: (u64, u64),
    /// In the panel.
    pub listed: bool,
    /// Since when there is a notice.
    pub told: Option<u64>,
}
impl Load {
    pub fn share(&self) -> Option<f64> {
        let all = self.news.all.filter(|a| *a > 0)?;
        Some((self.news.got as f64 / all as f64).clamp(0.0, 1.0))
    }
    /// Seconds.
    pub fn left(&self) -> Option<f64> {
        let speed = self.speed.filter(|s| *s >= 1.0 && self.news.state == State::Running)?;
        Some(self.news.all?.saturating_sub(self.news.got) as f64 / speed)
    }
    fn hear(&mut self, news: News, now: u64) {
        let since = now.saturating_sub(self.at.0);
        if news.state != State::Running || self.news.state != State::Running || news.got < self.at.1 {
            // It begins anew.
            (self.speed, self.at) = (None, (now, news.got));
        } else if since >= CLOSE && (news.got != self.at.1 || matches!(news.source, Source::Browser(..))) {
            // Steam writes only now and then, and says nothing in between.
            let v = (news.got - self.at.1) as f64 * 1000.0 / since as f64;
            self.speed = Some(match self.speed {
                Some(was) if since < LONG => was * 0.6 + v * 0.4,
                _ => v,
            });
            self.at = (now, news.got);
        }
        self.news = news;
    }
}

#[derive(Default)]
pub struct Book {
    pub all: Vec<Load>,
    last: u64,
    /// The person looks at the panel, so nothing has to be told.
    pub looking: bool,
    /// The person wants to be told.
    pub notices: bool,
}
impl Book {
    /// `now`: so that numbers are not used again after a restart.
    pub fn new(now: u64) -> Book {
        Book { last: now, notices: true, ..Default::default() }
    }
    pub fn get(&self, id: u64) -> Option<&Load> {
        self.all.iter().find(|l| l.id == id)
    }
    pub fn under_way(&self) -> impl Iterator<Item = &Load> {
        self.all.iter().filter(|l| !l.news.state.over())
    }
    /// All that is under way at one connection. What is missing was taken away.
    pub fn list(&mut self, of: u64, news: Vec<News>, now: u64) {
        self.all.retain(|l| l.news.state.over() || !matches!(l.news.source, Source::Browser(o, _) if o == of) || news.iter().any(|n| n.source == l.news.source));
        for n in news {
            self.hear(n, now);
        }
        self.tidy();
    }
    /// One is new, further, or over.
    pub fn one(&mut self, news: News, now: u64) {
        self.hear(news, now);
        self.tidy();
    }
    fn hear(&mut self, news: News, now: u64) {
        let over = news.state.over();
        let i = self.all.iter().position(|l| l.news.source == news.source && !(l.news.state == State::Done && matches!(news.source, Source::Steam(_)) && !over));
        let i = i.unwrap_or_else(|| {
            self.last += 1;
            self.all.push(Load { id: self.last, news: News { state: State::Paused, ..news.clone() }, speed: None, at: (now, news.got), listed: true, told: None });
            self.all.len() - 1
        });
        let l = &mut self.all[i];
        let was = l.news.state;
        l.hear(news, now);
        l.listed = true;
        if !over {
            // It goes on after all.
            l.told = None;
        } else if !was.over() && !self.looking && self.notices {
            l.told = Some(now);
        }
    }
    /// The connection is gone, and with it what it had under way. What it has brought stays.
    pub fn gone(&mut self, of: u64) {
        self.all.retain(|l| l.news.state.over() || !matches!(l.news.source, Source::Browser(o, _) if o == of));
        // Nobody could go on with it any more.
        for l in self.all.iter_mut().filter(|l| matches!(l.news.source, Source::Browser(o, _) if o == of)) {
            l.news.more = false;
        }
        self.tidy();
    }
    /// A game that is not being loaded any more, without being done.
    pub fn left(&mut self, game: u32) {
        self.all.retain(|l| l.news.state.over() || l.news.source != Source::Steam(game));
        self.tidy();
    }
    pub fn no_steam(&mut self) {
        self.all.retain(|l| !matches!(l.news.source, Source::Steam(_)));
        self.tidy();
    }
    pub fn look(&mut self, looking: bool) {
        self.looking = looking;
        if looking {
            // The panel says it now.
            self.all.iter_mut().filter(|l| l.listed).for_each(|l| l.told = None);
        }
        self.tidy();
    }
    /// The notice of one goes.
    pub fn hide(&mut self, id: u64) {
        self.all.iter_mut().filter(|l| l.id == id).for_each(|l| l.told = None);
        self.tidy();
    }
    /// Steam has been silent for too long. Says when to look again.
    pub fn age(&mut self, now: u64) -> Option<u64> {
        self.all.retain(|l| !(l.steams() && now.saturating_sub(l.at.0) >= QUIET));
        let mut next = None;
        for l in self.all.iter_mut().filter(|l| l.steams()) {
            let since = now.saturating_sub(l.at.0);
            if since >= OLD {
                l.speed = None;
            }
            let wait = if since >= OLD { QUIET } else { OLD } - since;
            next = Some(next.map_or(wait, |n: u64| n.min(wait)));
        }
        self.tidy();
        next
    }
    /// Once nothing is loading and nobody looks, the list of what is done is not needed any more.
    fn tidy(&mut self) {
        if !self.looking && self.under_way().next().is_none() {
            self.all.iter_mut().for_each(|l| l.listed = false);
        }
        self.all.retain(|l| l.listed || l.told.is_some());
        let mut over = self.all.iter().filter(|l| l.news.state.over()).count();
        self.all.retain(|l| {
            !l.news.state.over() || over <= OVER || {
                over -= 1;
                false
            }
        });
    }
    /// All together, those that are done since it began included, so that it does not go back when one is done. None: nobody knows.
    pub fn share(&self) -> Option<f64> {
        let mut sum = (0.0, 0.0);
        for l in self.all.iter().filter(|l| l.listed && l.news.state != State::Failed) {
            let (got, all) = (l.news.got as f64, l.news.all.filter(|a| *a > 0));
            match (l.news.state, all) {
                (State::Done, _) => sum = (sum.0 + got, sum.1 + got),
                (_, Some(all)) => sum = (sum.0 + got.min(all as f64), sum.1 + all as f64),
                _ => return None,
            }
        }
        (sum.1 > 0.0).then(|| sum.0 / sum.1)
    }
}
impl Load {
    fn steams(&self) -> bool {
        matches!(self.news.source, Source::Steam(_)) && !self.news.state.over()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(id: i64, got: u64, all: u64, state: State) -> News {
        News { source: Source::Browser(1, id), name: format!("{id}.zip"), path: None, got, all: (all > 0).then_some(all), state, more: false }
    }
    use State::*;

    #[test]
    fn speed_and_time_left_follow_what_arrives() {
        let mut b = Book::new(0);
        b.list(1, vec![news(1, 0, 10_000, Running)], 0);
        assert_eq!((b.all[0].speed, b.all[0].left()), (None, None));
        b.list(1, vec![news(1, 1000, 10_000, Running)], 1000);
        assert_eq!((b.all[0].speed, b.all[0].left(), b.all[0].share()), (Some(1000.0), Some(9.0), Some(0.1)));
        // Too soon to say anything.
        b.list(1, vec![news(1, 5000, 10_000, Running)], 1010);
        assert_eq!(b.all[0].speed, Some(1000.0));
        b.list(1, vec![news(1, 5000, 10_000, Paused)], 2000);
        assert_eq!((b.all[0].speed, b.all[0].left()), (None, None));
        b.list(1, vec![news(1, 5000, 10_000, Running)], 60_000);
        b.list(1, vec![news(1, 7000, 10_000, Running)], 61_000);
        assert_eq!(b.all[0].speed, Some(2000.0), "the pause does not count");
        // It stands still.
        for t in 62..72 {
            b.list(1, vec![news(1, 7000, 10_000, Running)], t * 1000);
        }
        assert!(b.all[0].speed.unwrap() < 20.0);
    }
    #[test]
    fn the_ring_does_not_go_back_when_one_is_done() {
        let mut b = Book::new(0);
        b.list(1, vec![news(1, 900, 1000, Running), news(2, 0, 1000, Running)], 0);
        assert_eq!(b.share(), Some(0.45));
        b.one(news(1, 1000, 1000, Done), 10);
        b.list(1, vec![news(2, 0, 1000, Running)], 10);
        assert_eq!((b.share(), b.under_way().count(), b.all.len()), (Some(0.5), 1, 2));
        b.list(1, vec![news(2, 0, 1000, Running), news(3, 5, 0, Running)], 20);
        assert_eq!(b.share(), None, "one does not say how large it is");
    }
    #[test]
    fn it_is_told_only_if_nobody_looks() {
        let mut b = Book::new(0);
        b.list(1, vec![news(1, 0, 10, Running), news(2, 0, 10, Running)], 0);
        b.look(true);
        b.one(news(1, 10, 10, Done), 5);
        assert_eq!(b.all.iter().filter(|l| l.told.is_some()).count(), 0);
        b.look(false);
        b.one(news(2, 3, 10, Failed), 7);
        let told: Vec<_> = b.all.iter().map(|l| (l.news.state, l.listed, l.told)).collect();
        assert_eq!(told, [(Failed, false, Some(7))], "the panel is empty, the notice stays");
        let id = b.all[0].id;
        // It goes on, and the same row comes back.
        b.list(1, vec![news(2, 4, 10, Running)], 8);
        assert_eq!((b.all[0].id, b.all[0].listed, b.all[0].told), (id, true, None));
        b.one(news(2, 10, 10, Done), 9);
        b.hide(id);
        assert!(b.all.is_empty());
        // Small ones are over before anybody heard that they began.
        b.one(news(9, 3, 3, Done), 10);
        assert_eq!(b.all[0].told, Some(10));
        // The person does not want to hear.
        b.notices = false;
        b.one(news(10, 3, 3, Done), 10);
        assert_eq!(b.all.len(), 1);
    }
    #[test]
    fn what_was_taken_away_goes_without_a_word() {
        let mut b = Book::new(0);
        b.list(1, vec![news(1, 0, 10, Running), news(2, 0, 10, Asks)], 0);
        b.list(1, vec![news(2, 0, 10, Asks)], 1);
        assert_eq!(b.all.len(), 1);
        b.gone(1);
        assert!(b.all.is_empty());
        for i in 0..50 {
            b.one(news(i, 1, 1, Done), 2);
        }
        assert_eq!((b.all.len(), b.all[0].news.source), (OVER, Source::Browser(1, 30)), "the newest");
    }
    #[test]
    fn steam_that_says_nothing_more_is_not_believed_for_ever() {
        let game = |got, state| News { source: Source::Steam(7), name: "Harbour".into(), path: None, got, all: Some(1000), state, more: false };
        let mut b = Book::new(0);
        b.one(game(0, Running), 0);
        b.one(game(100, Running), 10_000);
        assert_eq!((b.all[0].speed, b.age(10_000)), (Some(10.0), Some(OLD)));
        assert_eq!((b.age(10_000 + OLD), b.all[0].speed), (Some(QUIET - OLD), None));
        assert_eq!((b.age(10_000 + QUIET), b.all.len()), (None, 0));
        b.one(game(100, Running), 0);
        b.one(game(1000, Done), 5);
        b.one(game(0, Running), 9);
        assert_eq!(b.all.iter().map(|l| l.news.state).collect::<Vec<_>>(), [Done, Running], "an update later is another one");
    }
}
