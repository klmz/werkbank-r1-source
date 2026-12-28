//! What is said to be written down and no more: the words then go to the computer the device types on, or to Home Assistant.

use super::voice::{Job, Keep, Phase, Query};
use alloc::string::String;
use alloc::vec::Vec;
use core::convert::Infallible;

/// What such a job reports: how it stands, and the words written down.
pub struct Said {
    pub(crate) phase: Phase,
    pub(crate) words: Vec<String>,
}

/// The job that has what is said written down.
#[derive(Default)]
pub struct Dictation {
    words: Vec<String>,
}

impl Dictation {
    /// Takes the words of what was said, for the main loop.
    pub fn take_words(&mut self, words: String) {
        self.words.push(words);
    }
}

impl Job for Dictation {
    type Input = Query;
    type Chore = Infallible;
    type Report = Said;
    const KEEP: Keep = Keep::Newest;

    fn take_query(&mut self, query: Query) -> Option<Query> {
        Some(query)
    }

    // The words are another service's than the one a connection is made ahead to.
    fn is_written_down(&self) -> bool {
        false
    }

    fn report(&mut self, phase: Phase) -> Said {
        Said { phase, words: core::mem::take(&mut self.words) }
    }
}
