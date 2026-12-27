//! What has really happened to files, as the engine of Windows reported it. Undo knows nothing else.
use super::exact::{exact, look, named, Mark};
use super::Job;
use crate::words::called;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Copied,
    Moved,
    Renamed,
    /// A new folder that somebody asked for.
    Made,
    /// A folder that came to be on the way. It goes again if it is empty by then, and stays without a word if not.
    OnTheWay,
    Recycled,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deed {
    pub did: Did,
    pub from: PathBuf,
    /// Where it is now. In the Recycle Bin that is the name it has there.
    pub to: PathBuf,
    /// As it was right after it was done.
    pub mark: Mark,
    /// Another one was replaced for it, and that one is gone for good.
    pub over: bool,
    /// Everything in a copied folder, see [`inside`].
    pub inside: Option<(u64, u64)>,
}
impl Deed {
    pub fn new(did: Did, from: PathBuf, to: PathBuf) -> Deed {
        let mark = look(&to).ok().flatten().unwrap_or_default();
        Deed { did, from, to, mark, over: false, inside: None }
    }
}

/// How many things are in a folder, and one number for all their names, sizes and times. No file is opened and no link followed. `None`:
/// something could not be read.
pub fn inside(folder: &Path) -> Option<(u64, u64)> {
    let root = exact(folder);
    let (mut n, mut sum, mut todo) = (0u64, 0u64, vec![root.clone()]);
    while let Some(at) = todo.pop() {
        for e in std::fs::read_dir(&at).ok()? {
            let e = e.ok()?;
            let (m, path) = (e.metadata().ok()?, e.path());
            // A link to a folder is no folder for this.
            let folder = m.is_dir();
            let mut h = DefaultHasher::new();
            path.strip_prefix(&root).ok()?.hash(&mut h);
            use std::os::windows::fs::MetadataExt;
            (folder, m.is_symlink(), if folder { (0, 0) } else { (m.file_size(), m.last_write_time()) }).hash(&mut h);
            // In whatever order they come.
            sum = sum.wrapping_add(h.finish());
            n += 1;
            if folder {
                todo.push(path);
            }
        }
    }
    Some((n, sum))
}

/// Out of everything that was reported: what is inside of something new goes with that. `begun` are the folders whose copy or move has
/// begun but not ended, at the places where they were to go.
pub fn tidy(all: Vec<Deed>, begun: Vec<PathBuf>) -> Vec<Deed> {
    let (mut whole, mut way) = (HashSet::new(), begun);
    for d in all.iter().filter(|d| d.mark.folder && !d.mark.link && [Did::Copied, Did::Moved].contains(&d.did)) {
        // Something that was left out is still in the old one, so this one was not simply moved.
        if d.did == Did::Moved && look(&d.from).ok().flatten().is_some() {
            way.push(d.to.clone());
        } else {
            whole.insert(d.to.clone());
        }
    }
    let within = |p: &Path| p.ancestors().skip(1).any(|a| whole.contains(a));
    way.retain(|p| !within(p));
    way.sort_by_key(|p| p.as_os_str().len());
    way.dedup();
    let mut out: Vec<Deed> = way.iter().map(|p| Deed::new(Did::OnTheWay, PathBuf::new(), p.clone())).filter(|d| d.mark.folder && !d.mark.link).collect();
    out.extend(all.into_iter().filter(|d| !within(&d.to) && !way.contains(&d.to)));
    for d in out.iter_mut().filter(|d| d.did == Did::Copied && d.mark.folder && !d.mark.link) {
        d.inside = inside(&d.to);
    }
    out
}
/// Whether anything can be taken back.
pub fn any(deeds: &[Deed]) -> bool {
    deeds.iter().any(|d| d.did != Did::OnTheWay && !(d.did == Did::Copied && d.over))
}

/// What it was, for "Undo …".
pub fn label(job: &Job, deeds: &[Deed]) -> String {
    let (what, all): (_, &[PathBuf]) = match job {
        Job::Copy { what, .. } => ("Copy", what),
        Job::Move { what, .. } => ("Move", what),
        Job::Recycle(what) | Job::Erase(what) => ("Delete", what),
        Job::Rename { what, .. } => ("Rename", std::slice::from_ref(what)),
        Job::Folder { .. } => {
            let name = deeds.first().and_then(|d| d.to.file_name()).map(called).unwrap_or_default();
            return format!("New folder {name}");
        }
    };
    let asked: HashSet<PathBuf> = all.iter().map(|p| p.components().collect()).collect();
    let done: HashSet<&Path> = deeds.iter().filter_map(|d| d.from.ancestors().find(|a| asked.contains(*a))).collect();
    let n = if done.is_empty() { all.len() } else { done.len() };
    match done.into_iter().next().or(all.first().map(PathBuf::as_path)) {
        Some(one) if n == 1 => format!("{what} of {}", named(one)),
        _ => format!("{what} of {n} items"),
    }
}
