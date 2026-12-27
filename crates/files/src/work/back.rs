//! Taking back what was done. It goes by what the engine has reported, looks at each thing again, and leaves alone what has changed.
use super::bin::into_bin;
use super::deed::{any, inside, Deed, Did};
use super::engine::{end, perform, taken, Ctx};
use super::exact::{exact, item, look, named, says, target};
use super::wire::{How, Note};
use super::Tally;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::core::HSTRING;
use windows::Win32::Foundation::ERROR_DIR_NOT_EMPTY;
use windows::Win32::UI::Shell::{IShellItem, FILEOPERATION_FLAGS};

/// Something that can be taken back, with where it goes, or nowhere if that is the Recycle Bin.
struct Step<'a> {
    deed: &'a Deed,
    item: IShellItem,
    own: PathBuf,
    to: Option<IShellItem>,
}
/// Folders that things go back to. One that went away with the last of them is made again.
#[derive(Default)]
struct Homes {
    known: HashMap<PathBuf, IShellItem>,
    made: Vec<PathBuf>,
}
impl Homes {
    fn get(&mut self, folder: &Path) -> Result<IShellItem, String> {
        if let Some(i) = self.known.get(folder) {
            return Ok(i.clone());
        }
        let missing: Vec<PathBuf> = folder.ancestors().take_while(|p| matches!(look(p), Ok(None))).map(PathBuf::from).collect();
        for p in missing.into_iter().rev() {
            std::fs::create_dir(exact(&p)).map_err(|e| format!("The folder {} is gone, and could not be made again: {e}", named(&p)))?;
            self.made.push(p);
        }
        let (path, mark) = target(folder)?;
        let i = item(&path, &mark, true)?;
        self.known.insert(folder.into(), i.clone());
        Ok(i)
    }
}
/// Why something is left alone, in a line for the person.
enum Not {
    /// It may be another time: a name is taken, or a drive is not there.
    Now(String),
    /// It is gone or not the same any more. If that stayed on the list, nothing before it could ever be taken back.
    Ever(String),
}
fn step<'a>(ctx: &Ctx, homes: &mut Homes, d: &'a Deed) -> Result<Step<'a>, Not> {
    let name = named(&d.to);
    let now = look(&d.to).map_err(|e| Not::Now(format!("{}: {}.", named(if d.did == Did::Recycled { &d.from } else { &d.to }), says(&e))))?;
    if now.is_none() && !d.to.ancestors().last().is_some_and(Path::exists) {
        return Err(Not::Now(format!("The drive of {name} is not there.")));
    }
    if d.did == Did::Recycled && !now.is_some_and(|n| n.is(&d.mark)) {
        return Err(Not::Ever(format!("{} is not in the Recycle Bin any more.", named(&d.from))));
    }
    let now = now.ok_or_else(|| Not::Ever(format!("{name} is not there any more.")))?;
    if !now.is(&d.mark) {
        return Err(Not::Ever(format!("{name} is another one by now, so it was left alone.")));
    }
    let mut to = None;
    if d.did == Did::Copied {
        if d.over {
            return Err(Not::Ever(format!("{name} has replaced another one, so it was left.")));
        }
        // What somebody has written into a copy since is worth keeping.
        if now != d.mark || d.inside.is_some_and(|i| inside(&d.to) != Some(i)) || (d.mark.folder && !d.mark.link && d.inside.is_none()) {
            return Err(Not::Ever(format!("{name} has changed since, so it was left as it is.")));
        }
    } else {
        // Something may have been written to it since. That moves along. What comes out of the bin leaves its entry there behind, as with
        // Windows' own "Restore"; without its file the bin does not show it.
        taken(&d.to, &d.mark, &d.from).map_err(Not::Now)?;
        to = Some(homes.get(d.from.parent().unwrap_or(&d.from)).map_err(Not::Now)?);
    }
    let (item, own) = ctx.mean(&d.to, &d.mark).map_err(Not::Now)?;
    Ok(Step { deed: d, item, own, to })
}

pub(super) fn undo(ctx: &Rc<Ctx>, owner: isize, deeds: &[Deed]) -> Note {
    let (mut homes, mut steps, mut left_alone) = (Homes::default(), vec![], vec![]);
    // What could not be done now, because it is in use, in the way or stopped by the person, can be tried again.
    let mut again: HashSet<*const Deed> = HashSet::new();
    let mut tally = Tally { of: deeds.iter().filter(|d| d.did != Did::OnTheWay).count() as u32, ..Tally::default() };
    let (folders, rest): (Vec<&Deed>, Vec<&Deed>) = deeds.iter().rev().partition(|d| [Did::Made, Did::OnTheWay].contains(&d.did));
    for d in rest {
        match step(ctx, &mut homes, d) {
            Ok(s) => steps.push(s),
            Err(Not::Ever(e)) => left_alone.push(e),
            Err(Not::Now(e)) => {
                again.insert(d);
                left_alone.push(e);
            }
        }
    }
    let mut done = Ok(true);
    ctx.past_bin.take();
    // One job was only one kind of thing, so one of these is empty.
    let (to_bin, home): (Vec<&Step>, Vec<&Step>) = steps.iter().partition(|s| s.to.is_none());
    if !to_bin.is_empty() {
        match into_bin(ctx, owner, &to_bin.iter().map(|s| (&s.item, s.own.as_path())).collect::<Vec<_>>(), false) {
            Ok(d) => done = d,
            Err(e) => left_alone.push(e),
        }
        // Nothing is ever deleted for good to take something back.
        left_alone.extend(ctx.past_bin.borrow().iter().map(|p| format!("{} does not go into the Recycle Bin from here, so it was left.", named(p))));
    }
    if !home.is_empty() {
        done = perform(ctx, owner, FILEOPERATION_FLAGS(0), |op| {
            home.iter().try_for_each(|s| {
                let name = HSTRING::from(s.deed.from.file_name().unwrap_or_default());
                // SAFETY: objects and texts live through the calls.
                unsafe {
                    match &s.to {
                        None => Ok(()),
                        Some(_) if s.deed.did == Did::Renamed => op.RenameItem(&s.item, &name, None),
                        Some(to) => op.MoveItem(&s.item, to, &name, None),
                    }
                }
            })
        });
    }
    let mut new = vec![];
    for s in &steps {
        match ctx.went.borrow().get(&s.own) {
            Some(to) => {
                new.extend(to.clone().filter(|_| s.to.is_some()));
                tally.done += 1;
                tally.over += u32::from(s.deed.over);
            }
            None if ctx.past_bin.borrow().contains(&s.own) => {}
            None => drop(again.insert(s.deed)),
        }
    }
    for d in folders {
        let now = look(&d.to);
        let same = matches!(&now, Ok(Some(m)) if m.is(&d.mark));
        // In one step, and only if nothing is in it.
        let gone = if same { std::fs::remove_dir(exact(&d.to)) } else { Ok(()) };
        match (d.did, now, gone) {
            (Did::OnTheWay, _, Ok(())) => {}
            (Did::OnTheWay, _, Err(_)) => drop(again.insert(d)),
            (_, Err(e), _) => {
                again.insert(d);
                left_alone.push(format!("{}: {}.", named(&d.to), says(&e)));
            }
            (_, Ok(_), Ok(())) if same => tally.done += 1,
            (_, Ok(_), Ok(())) => left_alone.push(format!("{} is not there any more.", named(&d.to))),
            // Whatever is in it was not part of what is taken back.
            (_, _, Err(e)) if e.raw_os_error() == Some(ERROR_DIR_NOT_EMPTY.0 as i32) => left_alone.push(format!("{} has something in it by now, so it was left.", named(&d.to))),
            (_, _, Err(e)) => {
                again.insert(d);
                left_alone.push(format!("{}: {}.", named(&d.to), says(&e)));
            }
        }
    }
    // Folders that nothing has come back to. Those with something in them stay.
    homes.made.iter().rev().for_each(|p| drop(std::fs::remove_dir(exact(p))));
    let again: Vec<Deed> = deeds.iter().filter(|d| again.contains(&std::ptr::from_ref(*d))).cloned().collect();
    let (mut how, mut text) = end(ctx, done);
    if how == How::Done && !left_alone.is_empty() {
        how = How::Failed;
        text = match &left_alone[..] {
            [one] => one.clone(),
            [one, more @ ..] => format!("{one} {} more could not be taken back either.", more.len()),
            [] => text,
        };
    }
    Note::End { how, new, says: text, deeds: if any(&again) { again } else { vec![] }, tally }
}
