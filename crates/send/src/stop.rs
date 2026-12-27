//! Stopping from another thread. Whatever waits somewhere says beforehand how it is woken: a socket is closed, a word is sent.

use crate::lock;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Wake = Box<dyn FnOnce() + Send>;
#[derive(Default)]
struct Inner {
    on: bool,
    next: u64,
    wakes: BTreeMap<u64, Wake>,
}

#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Inner>>);

impl Stop {
    /// For good.
    pub fn stop(&self) {
        let wakes = {
            let mut i = lock(&self.0);
            i.on = true;
            std::mem::take(&mut i.wakes)
        };
        wakes.into_values().for_each(|w| w());
    }
    pub fn is(&self) -> bool {
        lock(&self.0).on
    }
    /// Called once when it is stopped, or right now if it was already. No longer called once the guard is gone.
    #[must_use]
    pub fn when(&self, wake: impl FnOnce() + Send + 'static) -> Guard {
        let mut i = lock(&self.0);
        let id = i.next;
        i.next += 1;
        if i.on {
            drop(i);
            wake();
        } else {
            i.wakes.insert(id, Box::new(wake));
        }
        Guard(self.clone(), id)
    }
}

pub struct Guard(Stop, u64);
impl Drop for Guard {
    fn drop(&mut self) {
        let gone = lock(&self.0 .0).wakes.remove(&self.1);
        drop(gone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    #[test]
    fn who_waits_is_woken_once_and_who_has_left_is_not() {
        let (stop, n) = (Stop::default(), Arc::new(AtomicU32::new(0)));
        let add = |by: u32| {
            let n = n.clone();
            move || {
                n.fetch_add(by, SeqCst);
            }
        };
        let _one = stop.when(add(1));
        drop(stop.when(add(10)));
        stop.stop();
        stop.stop();
        assert_eq!((n.load(SeqCst), stop.is()), (1, true));
        let _late = stop.when(add(100));
        assert_eq!(n.load(SeqCst), 101);
    }
}
