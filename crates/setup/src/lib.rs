//! Everything that puts Mantel on a computer and takes it away again. A program of its own, because whoever swaps the folder of the bar must
//! not lie in it, and because it has to work when the bar does not. See docs/INSTALL.md.
//!
//! Each change writes down first what it is about to do, in the folder of this program. If it is interrupted, [`repair`] puts things back
//! as they were: before anything else is done here, and at the next sign-in.
pub mod files;
pub mod folder;
pub mod links;
pub mod package;
pub mod page;
pub mod places;
pub mod procs;
pub mod reg;
pub mod release;
pub mod remove;
pub mod running;
pub mod sign;
pub mod takeover;

use places::Places;

/// What went wrong, in words for the person.
pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Default)]
pub struct Repaired {
    /// What was put right.
    pub said: Vec<String>,
    /// It was a removal, so there is nothing here any more.
    pub removed: bool,
    /// Somebody has their place back.
    pub back: bool,
    /// What could not be put right, and stands in the way of nothing else.
    pub wrong: Option<String>,
}

/// Puts right what was interrupted.
pub fn repair(p: &Places) -> Result<Repaired> {
    if remove::pending(p) || folder::pending(p) || takeover::pending(p) {
        // Windows forgets the line before it follows it, and this may go wrong again.
        p.again(true);
    }
    put_right(p).inspect_err(|e| files::log(p, e))
}
fn put_right(p: &Places) -> Result<Repaired> {
    if let Some(said) = remove::resume(p)? {
        return Ok(Repaired { said: vec![said], removed: true, ..Default::default() });
    }
    let mut r = Repaired { said: folder::resume(p)?.into_iter().collect(), ..Default::default() };
    match takeover::resume(p) {
        Ok(said) => {
            r.back = said.is_some();
            r.said.extend(said);
        }
        // Such as a Smooth that does not start any more. Mantel can be updated and removed all the same.
        Err(e) => {
            files::log(p, &e);
            r.wrong = Some(e);
        }
    }
    takeover::forget_removed(p)?;
    folder::tidy(p);
    p.again(takeover::pending(p));
    Ok(r)
}
