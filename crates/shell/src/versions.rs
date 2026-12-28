//! Looking for a newer version: once a day by itself, which only speaks up if there is one, and whenever the person asks, who gets an answer
//! in any case. Never two at once, because `mantel-setup` puts what it fetches into one folder.

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Answer {
    #[default]
    Unasked,
    Looking,
    Newest,
    Failed(String),
}
#[derive(Default)]
pub struct Looking {
    going: bool,
    /// For the person.
    pub answer: Answer,
}
impl Looking {
    /// Whether to begin now. If one is on its way already, its answer is good for both.
    pub fn begin(&mut self, asked: bool) -> bool {
        if asked {
            self.answer = Answer::Looking;
        }
        !std::mem::replace(&mut self.going, true)
    }
    /// `found` is empty if there is nothing newer. Gives the newer version, and whether the person waits for it.
    pub fn done(&mut self, found: Result<String, String>) -> Option<(String, bool)> {
        self.going = false;
        let asked = self.answer == Answer::Looking;
        let (answer, newer) = match found {
            Ok(v) if v.is_empty() => (Answer::Newest, None),
            Ok(v) => (Answer::Unasked, Some((v, asked))),
            Err(why) => (Answer::Failed(why), None),
        };
        if asked {
            self.answer = answer;
        }
        newer
    }
    /// The answer was seen, and will not be true for ever.
    pub fn forget(&mut self) {
        if self.answer != Answer::Looking {
            self.answer = Answer::Unasked;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_asks_gets_an_answer_and_the_daily_look_is_silent() {
        let mut l = Looking::default();
        for found in [Ok(String::new()), Err("GitHub does not answer.".into())] {
            assert!(l.begin(false));
            assert_eq!((l.done(found), &l.answer), (None, &Answer::Unasked), "nobody asked");
        }
        assert!(l.begin(false));
        assert_eq!(l.done(Ok("9.9.9".into())), Some(("9.9.9".into(), false)));
        assert!(l.begin(true));
        assert_eq!((l.done(Ok(String::new())), &l.answer), (None, &Answer::Newest));
        l.forget();
        assert_eq!(l.answer, Answer::Unasked);
        assert!(l.begin(true));
        assert_eq!((l.done(Err("No.".into())), &l.answer), (None, &Answer::Failed("No.".into())));
        assert!(l.begin(true), "and again");
        assert_eq!((l.done(Ok("9.9.9".into())), &l.answer), (Some(("9.9.9".into(), true)), &Answer::Unasked));
    }
    #[test]
    fn there_is_only_one_at_a_time() {
        let mut l = Looking::default();
        assert!(l.begin(false));
        assert!(!l.begin(true), "the one that is on its way answers");
        assert!(!l.begin(true) && !l.begin(false));
        l.forget();
        assert_eq!(l.answer, Answer::Looking, "settings were closed and opened meanwhile");
        l.done(Ok(String::new()));
        assert_eq!(l.answer, Answer::Newest);
        assert!(l.begin(false));
    }
}
