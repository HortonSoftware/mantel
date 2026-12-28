//! The pictures and recordings of several modules as one list, the newest first. Each module gives its own page by page; here is only
//! what they have given, and which page is missing to go on. Nothing is asked for here.

use crate::pc::MAKERS;
use crate::talk::Shot;
use mantel_protocol::files::{on_drive, File, FileKind, ListInput};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;

/// How many are asked of a module at once.
const PAGE: usize = 200;

/// "capture/41"
pub fn key(text: &str) -> Option<(usize, u64)> {
    let (module, id) = text.split_once('/')?;
    Some((MAKERS.iter().position(|m| *m == module)?, id.parse().ok()?))
}

/// What a module has to be asked for first.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub module: usize,
    pub input: ListInput,
}

/// Where one stands in the list: its time, then the module, then its place there. The greater the older.
type Place = (Reverse<u64>, usize, usize);

#[derive(Default)]
struct Part {
    /// With a time that never goes up, whatever the clock did when they were made.
    files: Vec<(u64, File)>,
    whole: bool,
}
#[derive(Default)]
pub struct Shelf {
    parts: [Part; MAKERS.len()],
    /// Which times those had that the phone was given. One of them may be deleted before it asks what comes after it.
    given: HashMap<(usize, u64), u64>,
}

impl Shelf {
    fn missing(&self, module: usize) -> Missing {
        Missing { module, input: ListInput { before: self.parts[module].files.last().map(|f| f.1.id), limit: PAGE } }
    }
    /// What a module has answered. None: it is off, or does not know where to go on.
    pub fn add(&mut self, m: &Missing, files: Option<Vec<File>>) {
        let part = &mut self.parts[m.module];
        let files = files.unwrap_or_default();
        part.whole = files.len() < m.input.limit;
        for f in files {
            let time = part.files.last().map_or(f.time, |l| l.0.min(f.time));
            part.files.push((time, f));
        }
    }
    /// The last one that is known of a module has been deleted, so nothing can be asked for after it.
    pub fn anew(&mut self, module: usize) {
        self.parts[module] = Part::default();
    }
    /// Forgets the lists, but not where the phone is in them.
    pub fn rest(&mut self) {
        self.parts = Default::default();
    }

    fn all(&self) -> Vec<(Place, usize, &File)> {
        let mut all = Vec::new();
        for (m, part) in self.parts.iter().enumerate() {
            all.extend(part.files.iter().enumerate().map(|(i, (time, f))| ((Reverse(*time), m, i), m, f)));
        }
        all.sort_by_key(|a| a.0);
        all
    }

    /// The next ones after `before`, or from the newest on, and whether there are more.
    pub fn page(&mut self, before: Option<&str>, limit: usize) -> Result<(Vec<Shot>, bool), Missing> {
        let Some(text) = before else { return self.from(|_| true, limit) };
        let Some((m, id)) = key(text) else { return Ok((Vec::new(), false)) };
        let part = &self.parts[m];
        let at = part.files.iter().position(|f| f.1.id <= id);
        if at.is_none() && !part.whole {
            return Err(self.missing(m));
        }
        let at = at.unwrap_or(part.files.len());
        if let Some((time, _)) = part.files.get(at).filter(|f| f.1.id == id) {
            let after = (Reverse(*time), m, at);
            return self.from(|p| *p > after, limit);
        }
        // It has been deleted meanwhile. Of its module go on with the next one, of the others with what is older. If nobody knows its time
        // any more, that of the one before it has to do, and without one everything: the phone leaves out what it has.
        let time = self.given.get(&(m, id)).copied().or_else(|| part.files.get(at.checked_sub(1)?).map(|f| f.0));
        self.from(|p| if p.1 == m { p.2 >= at } else { time.is_none_or(|t| (p.0, p.1) > (Reverse(t), m)) }, limit)
    }
    fn from(&mut self, wanted: impl Fn(&Place) -> bool, limit: usize) -> Result<(Vec<Shot>, bool), Missing> {
        // Of a module with more to come nothing is known beyond its last one, so the list is certain only down to there.
        let ends = self.parts.iter().enumerate().filter(|(_, p)| !p.whole).map(|(m, p)| (p.files.len().checked_sub(1).map(|i| (Reverse(p.files[i].0), m, i)), m));
        let end = ends.min();
        let sure = |p: &Place| end.is_none_or(|(e, _)| e.is_some_and(|e| *p <= e));
        let all: Vec<_> = self.all().into_iter().filter(|(p, _, _)| wanted(p) && sure(p)).collect();
        match end {
            Some((_, m)) if all.len() <= limit => Err(self.missing(m)),
            _ => {
                let (page, more) = (all.iter().take(limit).filter_map(|(_, m, f)| shot(*m, f)).collect(), all.len() > limit);
                let given: Vec<_> = all.iter().take(limit).map(|(p, m, f)| ((*m, f.id), p.0 .0)).collect();
                self.given.extend(given);
                Ok((page, more))
            }
        }
    }

    /// None: there is no such file, or it lies where it is not looked for.
    pub fn find(&self, text: &str) -> Result<Option<File>, Missing> {
        let Some((m, id)) = key(text) else { return Ok(None) };
        let part = &self.parts[m];
        match part.files.iter().find(|f| f.1.id == id) {
            Some((_, f)) => Ok(Some(f.clone()).filter(|f| on_drive(Path::new(&f.path)))),
            None if part.whole || part.files.last().is_some_and(|f| f.1.id < id) => Ok(None),
            None => Err(self.missing(m)),
        }
    }
    /// It has been deleted.
    pub fn forget(&mut self, text: &str) {
        if let Some((m, id)) = key(text) {
            self.parts[m].files.retain(|f| f.1.id != id);
        }
    }
}

fn shot(module: usize, f: &File) -> Option<Shot> {
    let kind = match f.kind {
        FileKind::Picture => "picture",
        FileKind::Video => "video",
        FileKind::Unknown => return None,
    };
    Some(Shot {
        key: format!("{}/{}", MAKERS[module], f.id),
        kind: kind.into(),
        name: f.name.chars().take(200).collect(),
        time: f.time,
        width: f.width,
        height: f.height,
        bytes: f.bytes,
        seconds: f.seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: u64, time: u64) -> File {
        File { id, kind: FileKind::Picture, path: format!("C:\\{id}.png"), thumb: None, name: format!("{id}"), time, width: 1, height: 1, bytes: 1, seconds: None }
    }
    /// What the modules have, newest first, and what they are asked for.
    struct Made {
        all: [Vec<File>; 2],
        asked: usize,
        shelf: Shelf,
    }
    impl Made {
        fn answer(&mut self, m: Missing) {
            self.asked += 1;
            let all = &self.all[m.module];
            match m.input.before.map_or(Some(0), |b| all.iter().position(|f| f.id == b).map(|i| i + 1)) {
                Some(from) => self.shelf.add(&m, Some(all[from..].iter().take(m.input.limit).cloned().collect())),
                None => self.shelf.anew(m.module),
            }
        }
        fn page(&mut self, before: Option<&str>, limit: usize) -> (Vec<String>, bool) {
            loop {
                match self.shelf.page(before, limit) {
                    Ok((all, more)) => return (all.into_iter().map(|s| s.key).collect(), more),
                    Err(m) => self.answer(m),
                }
            }
        }
        fn walk(&mut self, limit: usize) -> Vec<String> {
            let mut all: Vec<String> = Vec::new();
            loop {
                let (page, more) = self.page(all.last().cloned().as_deref(), limit);
                assert!(!more || page.len() == limit);
                all.extend(page);
                if !more {
                    return all;
                }
            }
        }
    }

    #[test]
    fn two_lists_become_one_page_after_page() {
        // One picture each minute, and a recording at every tenth, at the same time as a picture.
        let pictures: Vec<File> = (1..=1000).rev().map(|i| file(i, i * 60)).collect();
        let videos: Vec<File> = (1..=100).rev().map(|i| file(i, i * 600)).collect();
        let mut m = Made { all: [pictures, videos], asked: 0, shelf: Shelf::default() };
        let (first, more) = m.page(None, 3);
        assert_eq!((first, more, m.asked), (vec!["capture/1000".to_string(), "recording/100".into(), "capture/999".into()], true, 2), "no more than it takes");
        let all = m.walk(60);
        assert_eq!(all.len(), 1100);
        let mut once = all.clone();
        once.sort();
        once.dedup();
        assert_eq!(once.len(), 1100);
        let time = |k: &String| key(k).map(|(m, id)| id * [60, 600][m]).unwrap();
        assert!(all.is_sorted_by(|a, b| time(a) >= time(b)));
        // Exactly to the end.
        m.all = [vec![file(2, 2), file(1, 1)], vec![]];
        m.shelf = Shelf::default();
        assert_eq!(m.page(None, 2), (vec!["capture/2".into(), "capture/1".into()], false));
    }

    #[test]
    fn deleted_ones_do_not_stop_the_list() {
        let mut m = Made { all: [(1..=5).rev().map(|i| file(i, i * 10)).collect(), vec![file(1, 25)]], asked: 0, shelf: Shelf::default() };
        // The phone still has a list from before.
        m.all[0].remove(2);
        assert_eq!(m.page(Some("capture/3"), 9).0, ["recording/1", "capture/2", "capture/1"]);
        // It was the newest.
        assert_eq!(m.page(Some("capture/9"), 9).0, ["capture/5", "capture/4", "recording/1", "capture/2", "capture/1"]);
        // It was the oldest.
        m.all[0].truncate(2);
        m.shelf = Shelf::default();
        assert_eq!(m.page(Some("capture/1"), 9).0, ["recording/1"]);
        for odd in ["capture/", "other/1", "", "capture/-1"] {
            assert_eq!(m.page(Some(odd), 9), (vec![], false), "{odd}");
        }
        // The only one of its module: what the others have goes on after its time, and nothing comes twice.
        let two = || Made { all: [vec![file(7, 30)], vec![file(3, 40), file(2, 20), file(1, 10)]], asked: 0, shelf: Shelf::default() };
        m = two();
        assert_eq!(m.page(None, 2).0, ["recording/3", "capture/7"]);
        m.all[0].clear();
        m.shelf.rest();
        assert_eq!(m.page(Some("capture/7"), 9).0, ["recording/2", "recording/1"]);
        // The newest of its module, with older ones left: what lies between them is not passed over.
        m = two();
        m.all[0].push(file(6, 5));
        assert_eq!(m.page(None, 2).0, ["recording/3", "capture/7"]);
        m.shelf.forget("capture/7");
        assert_eq!(m.page(Some("capture/7"), 9).0, ["recording/2", "recording/1", "capture/6"]);
        // Nobody knows its time any more, and the list goes on all the same.
        m = two();
        m.all[0].clear();
        assert_eq!(m.page(Some("capture/7"), 9).0, ["recording/3", "recording/2", "recording/1"]);
        // The last one that was given has gone: the module is asked anew.
        m = Made { all: [vec![], vec![file(1, 25)]], asked: 0, shelf: Shelf::default() };
        m.all[0] = (1..=500).rev().map(|i| file(i, i * 10)).collect();
        m.shelf = Shelf::default();
        assert!(m.page(None, 60).1);
        m.all[0].retain(|f| f.id != 301);
        assert_eq!(m.page(Some("capture/301"), 2).0, ["capture/300", "capture/299"]);
        assert_eq!(m.shelf.find("capture/301"), Ok(None));
        assert_eq!(m.shelf.find("capture/300").unwrap().unwrap().id, 300);
    }

    #[test]
    fn a_clock_that_went_back_loses_nothing() {
        let mut m = Made { all: [vec![file(4, 50), file(3, 90), file(2, 100), file(1, 10)], vec![file(2, 60), file(1, 40)]], asked: 0, shelf: Shelf::default() };
        let all = m.walk(1);
        assert_eq!(all.len(), 6, "{all:?}");
    }
}
