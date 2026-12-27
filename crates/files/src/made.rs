//! Made-up folders, places and pictures, for tests and for pictures of the window. No disk is touched.
use crate::lock;
use crate::seen::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Something in a folder. Where it ends in a backslash it is a folder.
pub fn item(name: &str, size: u64, changed: u64) -> Item {
    let (name, folder) = name.strip_suffix('\\').map_or((name, false), |n| (n, true));
    Item { name: name.into(), folder, link: false, hidden: name.starts_with('.'), away: false, size: if folder { 0 } else { size }, changed }
}

struct Kept {
    items: Vec<Item>,
    how: How,
    version: u64,
    told: Vec<Told>,
}
/// As in Windows, large and small letters are the same in a path.
fn low(p: &Path) -> PathBuf {
    p.to_string_lossy().to_lowercase().into()
}
#[derive(Clone, Default)]
pub struct Folders(Arc<Mutex<HashMap<PathBuf, Kept>>>, Arc<Mutex<Vec<PathBuf>>>);
impl Folders {
    pub fn put(&self, path: &str, items: Vec<Item>) {
        self.say(path, Some(items), How::Ready)
    }
    /// Without items it still has what it had.
    pub fn say(&self, path: &str, items: Option<Vec<Item>>, how: How) {
        let told = {
            let mut all = lock(&self.0);
            let k = all.entry(low(path.as_ref())).or_insert(Kept { items: vec![], how: How::Ready, version: 0, told: vec![] });
            if let Some(i) = items {
                k.items = i;
            }
            (k.how, k.version) = (how, k.version + 1);
            k.told.clone()
        };
        told.iter().for_each(|t| t());
    }
    pub fn change(&self, path: &str, f: impl FnOnce(&mut Vec<Item>)) {
        let mut items = lock(&self.0)[&low(path.as_ref())].items.clone();
        f(&mut items);
        self.put(path, items);
    }
    /// Which ones were read, since the last time.
    pub fn read(&self) -> Vec<PathBuf> {
        std::mem::take(&mut lock(&self.1))
    }
}
struct Open {
    all: Folders,
    path: PathBuf,
    order: Mutex<Order>,
    last: Mutex<Option<(u64, Order, Arc<Seen>)>>,
}
impl Disk for Folders {
    fn open(&self, path: PathBuf, order: Order, told: Told) -> Box<dyn Folder> {
        lock(&self.1).push(path.clone());
        if let Some(k) = lock(&self.0).get_mut(&low(&path)) {
            k.told.push(told);
        }
        Box::new(Open { all: self.clone(), path, order: Mutex::new(order), last: Mutex::default() })
    }
}
impl Folder for Open {
    fn seen(&self) -> Arc<Seen> {
        let all = lock(&self.all.0);
        let Some(k) = all.get(&low(&self.path)) else { return Arc::new(Seen { items: Arc::default(), how: How::Failed(Why::Gone), version: 1 }) };
        let (order, mut last) = (*lock(&self.order), lock(&self.last));
        if let Some((_, _, s)) = last.as_ref().filter(|l| (l.0, l.1) == (k.version, order)) {
            return s.clone();
        }
        let mut items: Vec<Item> = k.items.iter().filter(|i| order.hidden || !i.hidden).cloned().collect();
        sort(&mut items, order);
        // Like the disk: what looks the same is no news.
        let s = match last.as_ref() {
            Some((_, _, s)) if *s.items == items && s.how == k.how => s.clone(),
            l => Arc::new(Seen { items: Arc::new(items), how: k.how.clone(), version: l.map_or(1, |l| l.2.version + 1) }),
        };
        *last = Some((k.version, order, s.clone()));
        s
    }
    fn order(&self, order: Order) {
        *lock(&self.order) = order;
    }
    fn again(&self) {
        lock(&self.all.1).push(self.path.clone());
    }
}
fn sort(items: &mut [Item], o: Order) {
    items.sort_by_cached_key(|i| i.name.to_string_lossy().to_lowercase());
    match o.by {
        By::Name => {}
        By::Changed => items.sort_by_key(|i| i.changed),
        By::Kind => items.sort_by_cached_key(|i| crate::path::ending(&i.name)),
        By::Size => items.sort_by_key(|i| i.size),
    }
    if o.down {
        items.reverse();
    }
    items.sort_by_key(|i| !i.folder);
}

pub struct Fixed(pub Arc<Vec<Shortcut>>);
impl Fixed {
    pub fn some() -> Fixed {
        const GB: u64 = 1 << 30;
        let of = |name: &str, path: &str, sign, room| Shortcut { name: name.into(), path: path.into(), sign, room };
        let own = |name: &str, sign| of(name, &format!(r"C:\Users\someone\{name}"), sign, None);
        Fixed(Arc::new(vec![
            of("someone", r"C:\Users\someone", Sign::Home, None),
            own("Desktop", Sign::Desktop),
            own("Documents", Sign::Documents),
            own("Downloads", Sign::Downloads),
            own("Pictures", Sign::Pictures),
            own("Music", Sign::Music),
            own("Videos", Sign::Videos),
            own("Cloud", Sign::Cloud),
            of("Windows (C:)", r"C:\", Sign::Drive, Some((212 * GB, 930 * GB))),
            of("Work (D:)", r"D:\", Sign::Drive, Some((61 * GB, 1863 * GB))),
            of("Stick (E:)", r"E:\", Sign::Removable, Some((27 * GB, 29 * GB))),
            of("Archive (N:)", r"N:\", Sign::Network, None),
        ]))
    }
}
impl Places for Fixed {
    fn all(&self) -> Arc<Vec<Shortcut>> {
        self.0.clone()
    }
    fn again(&self) {}
}

/// No pictures at all: the window shows its own signs.
pub struct Blind;
impl Pictures for Blind {
    fn want(&self, _: Vec<Want>) {}
    fn get(&self, _: &Want) -> Option<Arc<Pixels>> {
        None
    }
}
