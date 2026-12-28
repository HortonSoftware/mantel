//! Shows our pointers and puts those of the person back. While ours are shown there is a helper outside of Core's job that does the
//! latter if this program dies, and a file that says so, in case somebody ends both.
use crate::desk::{Desk, Minder};
use crate::draw::{draw, Image};
use crate::plan::{Look, State};
use crate::shapes::{Shape, ALL};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;

const MARK: &str = "shown";
const MOMENT: Duration = Duration::from_secs(10);

/// The set as it was drawn last.
type Drawn = (Look, Vec<(Shape, Vec<Image>)>);

pub struct Keeper {
    mark: PathBuf,
    shown: Option<Look>,
    set: Option<Drawn>,
    /// With the time it was started.
    helper: Option<(Box<dyn Minder>, Instant)>,
}

impl Keeper {
    pub fn new(folder: &Path) -> std::io::Result<Keeper> {
        std::fs::create_dir_all(folder)?;
        Ok(Keeper { mark: folder.join(MARK), shown: None, set: None, helper: None })
    }
    /// Make it so. `again`: also if nothing is different, because Windows may have put its own ones back.
    pub fn settle(&mut self, desk: &dyn Desk, state: State, again: bool) -> Result<(), String> {
        let State::On(look) = state else { return self.back(desk) };
        self.show(desk, look, again).or_else(|why| self.back(desk).and(Err(why)))
    }
    /// If it does not work, some of ours may be there.
    fn show(&mut self, desk: &dyn Desk, look: Look, again: bool) -> Result<(), String> {
        if self.shown == Some(look) && !again {
            return Ok(());
        }
        // Before the first pointer changes.
        if self.helper.is_none() {
            self.helper = Some((desk.helper()?, Instant::now()));
        }
        std::fs::write(&self.mark, b"").map_err(|e| format!("It could not be written down: {e}"))?;
        if self.set.as_ref().is_none_or(|s| s.0 != look) {
            self.set = Some((look, ALL.map(|s| (s, draw(look.set, s, look.size, look.colours, look.still))).into()));
        }
        // From here on something may be different, whatever happens.
        self.shown = Some(look);
        let set = self.set.iter().flat_map(|s| &s.1);
        if set.fold(true, |ok, (shape, all)| (desk.set(*shape, all, look.made_for) || shape.may_fail()) && ok) {
            return Ok(());
        }
        Err("Windows did not take the pointers.".into())
    }
    fn back(&mut self, desk: &dyn Desk) -> Result<(), String> {
        self.set = None;
        if self.shown.is_none() && !self.mark.exists() {
            return Ok(());
        }
        let well = desk.back();
        self.shown = None;
        // If it did not work, the helper goes on trying.
        if let Some(h) = self.helper.take().filter(|_| well) {
            h.0.all_is_well();
        }
        if !well {
            return Err("Windows did not put its pointers back yet.".into());
        }
        let _ = std::fs::remove_file(&self.mark);
        Ok(())
    }
    /// Is set once the helper has ended, which it should not do by itself.
    pub fn helper(&self) -> Option<HANDLE> {
        self.helper.as_ref().and_then(|h| h.0.ended())
    }
    /// The next `settle` starts another one. If this one did not even last a moment, neither would that, and nothing of ours stays.
    pub fn helper_lost(&mut self, desk: &dyn Desk) -> Result<(), String> {
        if self.helper.take().is_some_and(|h| h.1.elapsed() < MOMENT) {
            self.back(desk)?;
            return Err("The helper that puts the pointers back does not stay.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{look, Facts, Settings};
    use mantel_protocol::look::Look as Bar;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Default)]
    struct Made {
        did: Rc<RefCell<Vec<String>>>,
        refuses: Cell<Option<Shape>>,
        no_helper: Cell<bool>,
        stuck: Cell<bool>,
    }
    struct Helper(Rc<RefCell<Vec<String>>>);
    impl Minder for Helper {
        fn all_is_well(self: Box<Self>) {
            self.0.borrow_mut().push("well".into());
        }
    }
    impl Desk for Made {
        fn facts(&self, _: Option<&Bar>) -> Facts {
            Facts::default()
        }
        fn set(&self, shape: Shape, all: &[Image], _: u32) -> bool {
            self.did.borrow_mut().push(format!("{shape:?} {}", all[0].size));
            self.refuses.get() != Some(shape)
        }
        fn back(&self) -> bool {
            self.did.borrow_mut().push("back".into());
            !self.stuck.get()
        }
        fn helper(&self) -> Result<Box<dyn Minder>, String> {
            if self.no_helper.get() {
                return Err("No helper.".into());
            }
            self.did.borrow_mut().push("helper".into());
            Ok(Box::new(Helper(self.did.clone())))
        }
    }
    impl Made {
        fn took(&self) -> Vec<String> {
            std::mem::take(&mut self.did.borrow_mut())
        }
    }
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            Folder(std::env::temp_dir().join(format!("mantel-pointers-{name}-{}", std::process::id())))
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn on(dpi: u32) -> State {
        State::On(look(&Settings { on: true, ..Settings::default() }, &Facts { dpi, ..Facts::default() }))
    }

    #[test]
    fn those_of_the_person_come_back() {
        let (f, d) = (Folder::new("back"), Made::default());
        let mut k = Keeper::new(&f.0).unwrap();
        k.settle(&d, State::Off, true).unwrap();
        assert!(d.took().is_empty(), "nothing is touched before it is switched on");
        k.settle(&d, on(96), false).unwrap();
        let did = d.took();
        assert_eq!((did[0].as_str(), did[1].as_str(), did.len()), ("helper", "Arrow 32", 1 + ALL.len()), "the helper is there first");
        k.settle(&d, on(96), false).unwrap();
        assert!(d.took().is_empty(), "nothing is different");
        k.settle(&d, on(96), true).unwrap();
        assert_eq!(d.took().len(), ALL.len(), "Windows may have put its own back");
        k.settle(&d, on(144), false).unwrap();
        assert_eq!(d.took()[0], "Arrow 48");
        // Windows would stretch them now, although they look the same.
        let stretched = look(&Settings { on: true, size: crate::plan::Size::Large, ..Settings::default() }, &Facts { base: 64, ..Facts::default() });
        k.settle(&d, State::On(stretched), false).unwrap();
        assert_eq!(d.took()[0], "Arrow 48");
        k.settle(&d, State::Away(crate::plan::Why::Own), false).unwrap();
        assert_eq!(d.took(), ["back", "well"]);
        k.settle(&d, State::Off, false).unwrap();
        assert!(d.took().is_empty());
    }
    #[test]
    fn without_a_helper_nothing_changes_and_a_lost_one_is_replaced() {
        let (f, d) = (Folder::new("helper"), Made::default());
        let mut k = Keeper::new(&f.0).unwrap();
        d.no_helper.set(true);
        assert!(k.settle(&d, on(96), false).is_err());
        k.settle(&d, State::Off, false).unwrap();
        assert!(d.took().is_empty());
        d.no_helper.set(false);
        k.settle(&d, on(96), false).unwrap();
        d.took();
        assert!(k.helper_lost(&d).is_err());
        assert_eq!(d.took(), ["back"], "one that dies at once would do so again and again");
        k.settle(&d, on(96), false).unwrap();
        k.helper.as_mut().unwrap().1 -= MOMENT;
        d.took();
        k.helper_lost(&d).unwrap();
        k.settle(&d, on(96), true).unwrap();
        assert_eq!(d.took()[0], "helper");
        // Lost again, and this time there is no other: ours do not stay without one.
        k.helper.as_mut().unwrap().1 -= MOMENT;
        k.helper_lost(&d).unwrap();
        d.no_helper.set(true);
        assert!(k.settle(&d, on(96), true).is_err());
        assert_eq!(d.took(), ["back"]);
        assert!(!k.mark.exists());
    }
    #[test]
    fn a_set_is_whole_or_not_there() {
        let (f, d) = (Folder::new("whole"), Made::default());
        let mut k = Keeper::new(&f.0).unwrap();
        d.refuses.set(Some(Shape::Pin));
        k.settle(&d, on(96), false).unwrap();
        d.refuses.set(Some(Shape::Text));
        d.took();
        assert!(k.settle(&d, on(120), false).is_err());
        assert_eq!(d.took()[ALL.len()..], ["back", "well"]);
        // If they cannot be put back, the helper is not told that all is well.
        d.refuses.set(None);
        k.settle(&d, on(96), false).unwrap();
        d.took();
        d.stuck.set(true);
        assert!(k.settle(&d, State::Off, false).is_err());
        assert_eq!(d.took(), ["back"]);
        d.stuck.set(false);
        k.settle(&d, State::Off, false).unwrap();
        assert_eq!(d.took(), ["back"], "it is tried again");
    }
    #[test]
    fn what_was_left_behind_is_tidied_up_by_the_next_start() {
        let (f, d) = (Folder::new("left"), Made::default());
        Keeper::new(&f.0).unwrap().settle(&d, on(96), false).unwrap();
        d.took();
        let mut k = Keeper::new(&f.0).unwrap();
        k.settle(&d, State::Off, false).unwrap();
        k.settle(&d, State::Off, false).unwrap();
        assert_eq!(d.took(), ["back"], "once");
    }
}
