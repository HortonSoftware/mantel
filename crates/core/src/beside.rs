//! Mantel began as a copy of Smooth, and both can be installed. They share no file, name or key, but there is
//! only one taskbar to hide and one set of keys to take.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// Hide the taskbar and take the keys, as far as the settings say.
    Take,
    /// Only be there: nothing is hidden and no key is taken.
    Look,
    /// Smooth has them. Say so, and touch nothing.
    Refuse,
}

/// `trial`: started with `--try`. That copy never takes anything, so it may stand beside Smooth.
pub fn stand(smooth: bool, trial: bool) -> Stand {
    match (smooth, trial) {
        (_, true) => Stand::Look,
        (true, false) => Stand::Refuse,
        (false, false) => Stand::Take,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_taskbars_never_fight() {
        assert_eq!(stand(false, false), Stand::Take);
        assert_eq!(stand(true, false), Stand::Refuse);
        assert_eq!([stand(false, true), stand(true, true)], [Stand::Look; 2]);
    }
}
