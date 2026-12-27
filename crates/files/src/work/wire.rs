//! How the program and the process of a job talk: one order on its input, then a letter if it has to stop; what happens on its output.
use super::deed::{Deed, Did};
use super::exact::Mark;
use super::{Job, Tally};
use std::ffi::OsString;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

/// The letter for: stop. The end of the input is not one, because then only the program that asked is gone.
pub const STOP: u8 = b's';
/// More than any order or answer has, and an end for one that is made up.
const MOST: u32 = 1 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Do(Job),
    Undo(Vec<Deed>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Done,
    Stopped,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Going(Option<u16>),
    /// Told at once, for the case that the process does not live to its end.
    Did(Deed),
    End {
        how: How,
        /// What there is now that was not there before.
        new: Vec<PathBuf>,
        says: String,
        /// What can be taken back after this. After an undo: what can still be.
        deeds: Vec<Deed>,
        tally: Tally,
    },
}

fn odd() -> Error {
    ErrorKind::InvalidData.into()
}
#[derive(Default)]
struct Out(Vec<u8>);
impl Out {
    fn n(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.n(b.len() as u64);
        self.0.extend(b);
    }
    fn text(&mut self, s: &std::ffi::OsStr) {
        let b: Vec<u8> = s.encode_wide().flat_map(u16::to_le_bytes).collect();
        self.bytes(&b);
    }
    fn paths(&mut self, all: &[PathBuf]) {
        self.n(all.len() as u64);
        all.iter().for_each(|p| self.text(p.as_os_str()));
    }
    fn deed(&mut self, d: &Deed) {
        self.n(d.did as u64);
        self.text(d.from.as_os_str());
        self.text(d.to.as_os_str());
        let (a, b) = d.mark.id.unwrap_or_default();
        let (i, k) = d.inside.unwrap_or_default();
        let flags = [d.mark.folder, d.mark.link, d.over, d.mark.id.is_some(), d.inside.is_some()];
        self.n(flags.iter().rev().fold(0, |n, f| n << 1 | *f as u64));
        [a, b as u64, (b >> 64) as u64, d.mark.size, d.mark.changed, i, k].iter().for_each(|v| self.n(*v));
    }
    fn deeds(&mut self, all: &[Deed]) {
        self.n(all.len() as u64);
        all.iter().for_each(|d| self.deed(d));
    }
    fn send(self, to: &mut impl Write) -> Result<()> {
        let mut b = (self.0.len() as u32).to_le_bytes().to_vec();
        b.extend(self.0);
        to.write_all(&b)?;
        to.flush()
    }
}
struct In<'a>(&'a [u8]);
impl In<'_> {
    fn n(&mut self) -> Result<u64> {
        let (a, b) = self.0.split_first_chunk().ok_or_else(odd)?;
        self.0 = b;
        Ok(u64::from_le_bytes(*a))
    }
    /// How many follow. Each has at least one byte, so a made-up number asks for no room.
    fn count(&mut self) -> Result<usize> {
        usize::try_from(self.n()?).ok().filter(|n| *n <= self.0.len()).ok_or_else(odd)
    }
    fn bytes(&mut self) -> Result<Vec<u8>> {
        let n = self.count()?;
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a.to_vec())
    }
    fn text(&mut self) -> Result<OsString> {
        Ok(OsString::from_wide(&self.bytes()?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()))
    }
    fn path(&mut self) -> Result<PathBuf> {
        Ok(self.text()?.into())
    }
    fn paths(&mut self) -> Result<Vec<PathBuf>> {
        (0..self.count()?).map(|_| self.path()).collect()
    }
    fn deed(&mut self) -> Result<Deed> {
        const ALL: [Did; 6] = [Did::Copied, Did::Moved, Did::Renamed, Did::Made, Did::OnTheWay, Did::Recycled];
        let did = *ALL.get(self.n()? as usize).ok_or_else(odd)?;
        let (from, to, flags) = (self.path()?, self.path()?, self.n()?);
        let is = |i: u32| flags >> i & 1 == 1;
        let mut v = [0; 7];
        for v in &mut v {
            *v = self.n()?;
        }
        let mark = Mark { id: is(3).then_some((v[0], v[1] as u128 | (v[2] as u128) << 64)), folder: is(0), link: is(1), size: v[3], changed: v[4] };
        Ok(Deed { did, from, to, mark, over: is(2), inside: is(4).then_some((v[5], v[6])) })
    }
    fn deeds(&mut self) -> Result<Vec<Deed>> {
        (0..self.count()?).map(|_| self.deed()).collect()
    }
}
fn body(from: &mut impl Read) -> Result<Vec<u8>> {
    let mut n = [0; 4];
    from.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n);
    if n > MOST {
        return Err(odd());
    }
    let mut b = vec![];
    from.take(n as u64).read_to_end(&mut b)?;
    // Half an order is none.
    if b.len() == n as usize {
        Ok(b)
    } else {
        Err(ErrorKind::UnexpectedEof.into())
    }
}

pub fn write_order(to: &mut impl Write, owner: isize, order: &Order) -> Result<()> {
    let mut o = Out::default();
    o.n(owner as u64);
    match order {
        Order::Do(Job::Copy { what, to }) => (o.n(0), o.paths(what), o.text(to.as_os_str())).0,
        Order::Do(Job::Move { what, to }) => (o.n(1), o.paths(what), o.text(to.as_os_str())).0,
        Order::Do(Job::Recycle(what)) => (o.n(2), o.paths(what)).0,
        Order::Do(Job::Erase(what)) => (o.n(3), o.paths(what)).0,
        Order::Do(Job::Rename { what, name }) => (o.n(4), o.text(what.as_os_str()), o.text(name)).0,
        Order::Do(Job::Folder { inside, name }) => (o.n(5), o.text(inside.as_os_str()), o.text(name)).0,
        Order::Undo(deeds) => (o.n(6), o.deeds(deeds)).0,
    }
    o.send(to)
}
pub fn read_order(from: &mut impl Read) -> Result<(isize, Order)> {
    let b = body(from)?;
    let mut i = In(&b);
    let owner = i.n()? as isize;
    let order = match i.n()? {
        0 => Order::Do(Job::Copy { what: i.paths()?, to: i.path()? }),
        1 => Order::Do(Job::Move { what: i.paths()?, to: i.path()? }),
        2 => Order::Do(Job::Recycle(i.paths()?)),
        3 => Order::Do(Job::Erase(i.paths()?)),
        4 => Order::Do(Job::Rename { what: i.path()?, name: i.text()? }),
        5 => Order::Do(Job::Folder { inside: i.path()?, name: i.text()? }),
        6 => Order::Undo(i.deeds()?),
        _ => return Err(odd()),
    };
    if i.0.is_empty() {
        Ok((owner, order))
    } else {
        Err(odd())
    }
}
pub fn write_note(to: &mut impl Write, note: &Note) -> Result<()> {
    let mut o = Out::default();
    match note {
        Note::Going(n) => {
            o.n(0);
            o.n(n.map_or(u64::MAX, u64::from));
        }
        Note::Did(d) => {
            o.n(1);
            o.deed(d);
        }
        Note::End { how, new, says, deeds, tally } => {
            o.n(2);
            o.n(*how as u64);
            o.paths(new);
            o.text(says.as_ref());
            o.deeds(deeds);
            [tally.done, tally.of, tally.over].iter().for_each(|n| o.n(u64::from(*n)));
        }
    }
    o.send(to)
}
pub fn read_note(from: &mut impl Read) -> Result<Note> {
    let b = body(from)?;
    let mut i = In(&b);
    Ok(match i.n()? {
        0 => Note::Going(Some(i.n()?).filter(|n| *n <= 1000).map(|n| n as u16)),
        1 => Note::Did(i.deed()?),
        2 => {
            let how = *[How::Done, How::Stopped, How::Failed].get(i.n()? as usize).ok_or_else(odd)?;
            Note::End { how, new: i.paths()?, says: i.text()?.to_string_lossy().into_owned(), deeds: i.deeds()?, tally: Tally { done: i.n()? as u32, of: i.n()? as u32, over: i.n()? as u32 } }
        }
        _ => return Err(odd()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_orders_arrive_as_they_were_sent() {
        let odd = PathBuf::from(OsString::from_wide(&[67, 58, 92, 0xd800, 97]));
        let deed = |did, n: u128| Deed {
            did,
            from: odd.clone(),
            to: r"C:\b".into(),
            mark: Mark { id: (n > 0).then_some((7, n << 70 | 3)), folder: n > 1, link: n > 2, size: 5, changed: 6 },
            over: n > 1,
            inside: (n > 1).then_some((8, 9)),
        };
        let deeds = vec![deed(Did::Copied, 0), deed(Did::Moved, 1), deed(Did::Renamed, 2), deed(Did::Made, 3), deed(Did::OnTheWay, 1), deed(Did::Recycled, 2)];
        let (what, to) = (vec![odd.clone(), r"C:\a".into()], PathBuf::from(r"D:\"));
        for o in [
            Order::Do(Job::Copy { what: what.clone(), to: to.clone() }),
            Order::Do(Job::Move { what: what.clone(), to: to.clone() }),
            Order::Do(Job::Recycle(what.clone())),
            Order::Do(Job::Erase(vec![])),
            Order::Do(Job::Rename { what: odd.clone(), name: "x".into() }),
            Order::Do(Job::Folder { inside: to, name: "New folder".into() }),
            Order::Undo(deeds.clone()),
        ] {
            let mut b = vec![];
            write_order(&mut b, -5, &o).unwrap();
            assert_eq!(read_order(&mut &b[..]).unwrap(), (-5, o));
            assert!(read_order(&mut &b[..b.len() - 1]).is_err(), "half an order is none");
        }
        let mut b = vec![];
        let notes = [
            Note::Going(None),
            Note::Going(Some(1000)),
            Note::Did(deeds[1].clone()),
            Note::End { how: How::Failed, new: what, says: "\u{201c}x\u{201d}".into(), deeds, tally: Tally { done: 1, of: 3, over: 2 } },
        ];
        notes.iter().for_each(|n| write_note(&mut b, n).unwrap());
        let mut from = &b[..];
        notes.iter().for_each(|n| assert_eq!(&read_note(&mut from).unwrap(), n));
        assert!(read_order(&mut &[255u8; 40][..]).is_err());
    }
}
