//! What there is: the files of every module that offers some, in one order. The topic of a module holds its latest ones. The older ones
//! are asked for in pages, and only while the window is open; they go again when it closes.
use crate::time::{local, Day};
use mantel_kit::Id;
use mantel_protocol::files::{newer, File, Files, LATEST, PAGE};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The same for as long as the file exists, and different from every other.
    pub key: u64,
    pub module: Arc<str>,
    pub file: File,
    pub day: Day,
    pub minute: u32,
    /// The name as it is searched.
    pub lower: String,
}
impl Entry {
    pub fn new(module: &Arc<str>, file: File) -> Entry {
        let (day, minute) = local(file.time);
        Entry { key: key(module, file.id), module: module.clone(), day, minute, lower: file.name.to_lowercase(), file }
    }
    fn order(&self) -> (u64, u64, &str) {
        (self.file.time, self.file.id, &self.module)
    }
}
pub fn key(module: &str, id: u64) -> u64 {
    Id::from(module).with(id).0
}

/// What a module can do with its files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Can {
    pub list: bool,
    pub show: bool,
    pub copy: bool,
    pub delete: bool,
    /// Draw on a picture, no matter whose it is.
    pub draw: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pages {
    /// There are older ones that nobody has asked for.
    More,
    /// Asked for what comes before this id.
    Asked(u64),
    All,
    /// It did not work. What is there stays, and a change of the topic is reason to try again.
    Failed,
}

struct Source {
    can: Can,
    files: Vec<Arc<Entry>>,
    pages: Pages,
    /// All of it as it was, shown until the pages are through once more. Otherwise the view would jump whenever an old one goes.
    before: Option<Vec<Arc<Entry>>>,
    count: Option<u64>,
}

/// A page to ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub module: Arc<str>,
    pub before: u64,
    pub limit: usize,
}

#[derive(Default)]
pub struct Model {
    sources: HashMap<Arc<str>, Source>,
    open: bool,
    /// Deleted or found missing. They are no longer shown, whatever the module still says.
    gone: HashSet<u64>,
    all: Arc<Vec<Arc<Entry>>>,
    /// Counts up whenever something is different.
    pub version: u64,
    /// What went wrong last.
    pub trouble: Option<String>,
}

impl Model {
    /// A module offers files, or can draw on them.
    pub fn module(&mut self, module: &str, can: Can) {
        let s = self.sources.entry(module.into()).or_insert(Source { can, files: vec![], pages: Pages::All, before: None, count: None });
        s.can = can;
        self.version += 1;
    }
    /// It is no longer there, and nor are its files.
    pub fn without(&mut self, module: &str) {
        if self.sources.remove(module).is_some() {
            self.merge();
        }
    }
    pub fn modules(&self) -> Vec<Arc<str>> {
        self.sources.keys().cloned().collect()
    }
    pub fn can(&self, module: &str) -> Can {
        self.sources.get(module).map(|s| s.can).unwrap_or_default()
    }
    /// A module that draws, if there is one.
    pub fn draws(&self) -> Option<Arc<str>> {
        self.sources.iter().filter(|(_, s)| s.can.draw).map(|(m, _)| m.clone()).min()
    }

    /// The topic of a module says what its latest files are.
    pub fn latest(&mut self, module: &str, files: Files) {
        let Some((module, s)) = self.sources.get_key_value(module).map(|(m, _)| m.clone()).and_then(|m| Some((m.clone(), self.sources.get_mut(&m)?))) else { return };
        let new = entries(&module, files.files);
        let whole = match files.count {
            Some(n) => new.len() as u64 >= n,
            None => new.len() < LATEST,
        };
        s.count = files.count;
        if whole || !s.can.list {
            (s.files, s.pages, s.before) = (new, Pages::All, None);
            return self.merge();
        }
        let oldest = new.last().map(|e| newer(&e.file));
        let ids: HashSet<u64> = new.iter().map(|e| e.file.id).collect();
        // What came before joins on if it reaches up to the new ones without a gap.
        let joins = s.files.iter().any(|e| ids.contains(&e.file.id));
        let was_all = s.pages == Pages::All && !s.files.is_empty();
        let old: Vec<_> = s.files.iter().filter(|e| Some(newer(&e.file)) < oldest).cloned().collect();
        let mut all = new.clone();
        if joins {
            all.extend(old);
        }
        if joins && was_all {
            if s.count.is_none_or(|n| n == all.len() as u64) {
                (s.files, s.pages) = (all, Pages::All);
                return self.merge();
            }
            // An older one has gone, and only the module knows which.
            s.before = Some(all);
            (s.files, s.pages) = (new, Pages::More);
        } else {
            (s.files, s.pages) = (all, Pages::More);
        }
        self.merge();
    }

    /// The window opens or closes. Without it only the latest ones stay.
    pub fn open(&mut self, open: bool) {
        self.open = open;
        self.gone.clear();
        self.trouble = None;
        if !open {
            for s in self.sources.values_mut().filter(|s| s.files.len() > LATEST || s.pages != Pages::All || s.before.is_some()) {
                s.files.truncate(LATEST);
                s.files.shrink_to_fit();
                (s.pages, s.before) = (Pages::More, None);
            }
        }
        self.merge();
    }
    /// The pages that are to be asked for now. Each comes once.
    pub fn asks(&mut self) -> Vec<Ask> {
        if !self.open {
            return vec![];
        }
        let next = |(m, s): (&Arc<str>, &mut Source)| {
            let before = s.files.last().filter(|_| s.pages == Pages::More)?.file.id;
            s.pages = Pages::Asked(before);
            Some(Ask { module: m.clone(), before, limit: PAGE })
        };
        self.sources.iter_mut().filter_map(next).collect()
    }
    /// The answer. `None`: it failed.
    pub fn page(&mut self, ask: &Ask, files: Option<Files>) {
        // Meanwhile the module may have gone, or begun anew from another place.
        let Some(s) = self.sources.get_mut(&ask.module).filter(|s| s.pages == Pages::Asked(ask.before)) else { return };
        match files {
            Some(f) => {
                let n = f.files.len();
                let last = s.files.last().map(|e| newer(&e.file));
                let new = entries(&ask.module, f.files);
                let new: Vec<_> = new.into_iter().filter(|e| Some(newer(&e.file)) < last).collect();
                // One that says the same again and again must not be asked for ever.
                s.pages = if n < ask.limit || new.is_empty() { Pages::All } else { Pages::More };
                s.files.extend(new);
            }
            None => s.pages = Pages::Failed,
        }
        if matches!(s.pages, Pages::All) {
            s.before = None;
        }
        self.merge();
    }

    /// A file is not there any more.
    pub fn gone(&mut self, key: u64) {
        if self.gone.insert(key) {
            self.merge();
        }
    }

    fn merge(&mut self) {
        let shown = |s: &Source| s.before.as_ref().filter(|b| b.len() > s.files.len()).cloned();
        let mut all: Vec<Arc<Entry>> = vec![];
        // Until the pages of a module are through, older files of others would later have some of it put in between.
        let mut from = None;
        for s in self.sources.values() {
            match shown(s) {
                Some(b) => all.extend(b),
                None => {
                    if self.open && matches!(s.pages, Pages::More | Pages::Asked(_)) {
                        from = from.max(s.files.last().map(|e| e.file.time));
                    }
                    all.extend(s.files.iter().cloned());
                }
            }
        }
        all.retain(|e| from.is_none_or(|t| e.file.time >= t) && !self.gone.contains(&e.key));
        all.sort_unstable_by(|a, b| b.order().cmp(&a.order()));
        self.all = Arc::new(all);
        self.version += 1;
    }
    /// All of them, newest first.
    pub fn all(&self) -> Arc<Vec<Arc<Entry>>> {
        self.all.clone()
    }
    pub fn get(&self, key: u64) -> Option<Arc<Entry>> {
        self.all.iter().find(|e| e.key == key).cloned()
    }
}

/// In order and each once, even if the module has made a mistake.
fn entries(module: &Arc<str>, files: Vec<File>) -> Vec<Arc<Entry>> {
    let mut out: Vec<_> = files.into_iter().map(|f| Arc::new(Entry::new(module, f))).collect();
    out.sort_by(|a, b| b.order().cmp(&a.order()));
    out.dedup_by_key(|e| e.key);
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mantel_protocol::files::FileKind;

    const CAN: Can = Can { list: true, show: true, copy: true, delete: true, draw: false };

    pub fn file(id: u64, time: u64) -> File {
        File { id, kind: FileKind::Picture, path: format!("C:\\none\\{id}.png"), thumb: None, name: format!("File {id}"), time, width: 100, height: 50, bytes: 10, seconds: None }
    }
    /// A module with files 1 to n, one a second.
    pub struct Module(pub Vec<File>);
    impl Module {
        pub fn new(n: u64) -> Module {
            Module((1..=n).rev().map(|i| file(i, i * 1000)).collect())
        }
        pub fn topic(&self) -> Files {
            Files { files: self.0.iter().take(LATEST).cloned().collect(), count: Some(self.0.len() as u64) }
        }
        pub fn page(&self, a: &Ask) -> Option<Files> {
            let at = self.0.iter().position(|f| f.id == a.before)?;
            Some(Files { files: self.0[at + 1..].iter().take(a.limit).cloned().collect(), count: None })
        }
    }
    fn ids(m: &Model) -> Vec<(char, u64)> {
        m.all().iter().map(|e| (e.module.chars().next().unwrap(), e.file.id)).collect()
    }
    /// Answers every page there is to ask for. Returns how many.
    fn pages(m: &mut Model, from: &Module) -> usize {
        let mut n = 0;
        loop {
            let asks = m.asks();
            if asks.is_empty() {
                return n;
            }
            for a in asks {
                m.page(&a, from.page(&a));
                n += 1;
            }
        }
    }

    #[test]
    fn files_of_all_modules_are_merged_newest_first() {
        let mut m = Model::default();
        m.module("capture", CAN);
        m.module("recording", CAN);
        // Two at the same time: the higher id first, then by module.
        m.latest("capture", Files { files: vec![file(1, 10), file(3, 30), file(2, 30), file(3, 30)], count: Some(3) });
        m.latest("recording", Files { files: vec![file(3, 30), file(9, 20)], count: Some(2) });
        assert_eq!(ids(&m), [('r', 3), ('c', 3), ('c', 2), ('r', 9), ('c', 1)]);
        assert_eq!(m.all().iter().map(|e| e.key).collect::<HashSet<_>>().len(), 5, "the same id in two modules is not the same file");
        m.latest("nobody", Module::new(3).topic());
        assert_eq!(ids(&m).len(), 5);
    }
    #[test]
    fn a_module_that_is_off_takes_its_files_along_and_brings_them_back() {
        let mut m = Model::default();
        m.module("capture", CAN);
        m.module("recording", CAN);
        m.latest("capture", Module::new(2).topic());
        m.latest("recording", Module::new(1).topic());
        // Core empties the topics of a module that is off.
        m.latest("recording", Files::default());
        assert_eq!(ids(&m), [('c', 2), ('c', 1)]);
        assert_eq!(m.trouble, None, "quietly");
        m.latest("recording", Module::new(1).topic());
        assert_eq!(ids(&m), [('c', 2), ('r', 1), ('c', 1)]);
        m.without("capture");
        assert_eq!(ids(&m), [('r', 1)]);
    }
    #[test]
    fn ten_thousand_come_in_pages_and_only_while_the_window_is_open() {
        let (mut m, c) = (Model::default(), Module::new(10_000));
        m.module("capture", CAN);
        m.latest("capture", c.topic());
        assert_eq!((m.asks(), m.all().len()), (vec![], LATEST));
        m.open(true);
        let first = m.asks();
        assert_eq!(first, [Ask { module: "capture".into(), before: 9801, limit: PAGE }]);
        assert_eq!(m.asks(), [], "not twice");
        m.page(&first[0], c.page(&first[0]));
        assert_eq!(pages(&mut m, &c), 19);
        assert_eq!(ids(&m), (1..=10_000).rev().map(|i| ('c', i)).collect::<Vec<_>>());
        m.open(false);
        assert_eq!(m.all().len(), LATEST, "the rest is given back");
        m.open(true);
        assert_eq!((pages(&mut m, &c), m.all().len()), (20, 10_000));
    }
    #[test]
    fn older_files_wait_until_nothing_can_come_between_them() {
        let (mut m, c) = (Model::default(), Module::new(1000));
        m.open(true);
        m.module("capture", CAN);
        m.module("recording", CAN);
        m.latest("recording", Files { files: vec![file(1, 5_500), file(2, 900_500)], count: Some(2) });
        m.latest("capture", c.topic());
        assert!(!ids(&m).contains(&('r', 1)) && ids(&m).contains(&('r', 2)));
        pages(&mut m, &c);
        assert_eq!(ids(&m)[994..=996], [('c', 7), ('c', 6), ('r', 1)]);
    }
    #[test]
    fn new_and_deleted_files_change_the_list_without_a_jump() {
        let (mut m, mut c) = (Model::default(), Module::new(3000));
        m.open(true);
        m.module("capture", CAN);
        m.latest("capture", c.topic());
        pages(&mut m, &c);
        // A new one: nothing has to be asked for.
        c.0.insert(0, file(3001, 3_001_000));
        m.latest("capture", c.topic());
        assert_eq!((m.asks(), m.all().len()), (vec![], 3001));
        // An old one is deleted by somebody else. Until it is known which, the rest stays where it is.
        c.0.retain(|f| f.id != 1500);
        m.latest("capture", c.topic());
        assert_eq!(m.all().len(), 3001);
        let a = m.asks().remove(0);
        // Another one comes while the page is on its way.
        c.0.insert(0, file(3002, 3_002_000));
        m.latest("capture", c.topic());
        m.page(&a, c.page(&a));
        pages(&mut m, &c);
        assert_eq!(ids(&m), c.0.iter().map(|f| ('c', f.id)).collect::<Vec<_>>());
        // So many at once that the old ones do not join on.
        (3003..3400).for_each(|i| c.0.insert(0, file(i, i * 1000)));
        m.latest("capture", c.topic());
        pages(&mut m, &c);
        assert_eq!(ids(&m), c.0.iter().map(|f| ('c', f.id)).collect::<Vec<_>>());
    }
    #[test]
    fn a_page_that_fails_is_not_asked_for_over_and_over() {
        let (mut m, c) = (Model::default(), Module::new(3000));
        m.open(true);
        m.module("capture", CAN);
        m.latest("capture", c.topic());
        let a = m.asks().remove(0);
        m.page(&a, None);
        assert_eq!((m.asks(), m.all().len()), (vec![], LATEST));
        m.latest("capture", c.topic());
        assert_eq!((pages(&mut m, &c), m.all().len()), (6, 3000));
        // One that answers the same for ever comes to an end, too.
        m.latest("capture", Module::new(4000).topic());
        let a = m.asks().remove(0);
        m.page(&a, Some(Files { files: vec![file(3999, 3_999_000); PAGE], count: None }));
        assert_eq!(m.asks(), []);
    }
    #[test]
    fn a_file_that_has_gone_is_no_longer_shown() {
        let mut m = Model::default();
        m.module("capture", CAN);
        m.latest("capture", Module::new(3).topic());
        m.gone(key("capture", 2));
        assert_eq!(ids(&m), [('c', 3), ('c', 1)]);
        // The module has not noticed yet.
        m.latest("capture", Module::new(3).topic());
        assert_eq!(ids(&m), [('c', 3), ('c', 1)]);
    }
}
