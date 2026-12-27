use super::Place;
use crate::domain::voice::{Job, Keep, Phase, Query};
use alloc::string::String;
use alloc::vec::Vec;
use core::convert::Infallible;

/// What the job of what is said to a thread reports: how it stands, and the words written down with the thread they were said in.
pub struct Said {
    pub(crate) phase: Phase,
    pub(crate) words: Vec<(Place, String)>,
}

/// The job that has what is said to a thread written down.
#[derive(Default)]
pub struct Talk {
    // The thread that shows, which a recording is taken for as it ends.
    place: Option<Place>,
    words: Vec<(Place, String)>,
}

impl Talk {
    /// Sets the thread that shows; none leaves the one before, as a recording may just have ended in it.
    pub fn set_place(&mut self, place: Option<Place>) {
        self.place = place.or(self.place.take());
    }

    /// Takes the words of what was said in `place`, for the main loop.
    pub fn take_words(&mut self, place: Place, words: String) {
        self.words.push((place, words));
    }
}

impl Job for Talk {
    type Input = (Place, Query);
    type Chore = Infallible;
    type Report = Said;
    const KEEP: Keep = Keep::Newest;

    fn take_query(&mut self, query: Query) -> Option<(Place, Query)> {
        Some((self.place.clone()?, query))
    }

    // The words are another service's than the one a connection is made ahead to.
    fn is_written_down(&self) -> bool {
        false
    }

    fn report(&mut self, phase: Phase) -> Said {
        Said { phase, words: core::mem::take(&mut self.words) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_stay_with_their_thread() {
        let thread = |thread| Place::Thread { project: "app-a".into(), thread };
        let mut talk = Talk::default();
        let sound = || Query::Voice { sound: b"m4a".to_vec(), seconds: 2 };
        assert!(talk.take_query(sound()).is_none(), "no thread, nothing to say it in");
        talk.set_place(Some(thread(1)));
        let (place, _) = talk.take_query(sound()).unwrap();
        talk.set_place(None);
        assert_eq!(talk.take_query(sound()).unwrap().0, thread(1), "the page left as the button was let go");
        talk.set_place(Some(thread(2)));
        talk.take_words(place, "hello".into());
        let said = talk.report(Phase::Idle);
        assert_eq!(said.words, [(thread(1), "hello".into())]);
        assert!(talk.report(Phase::Idle).words.is_empty() && !talk.is_written_down());
    }
}
