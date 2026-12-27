use crate::ai::Account;
use crate::voiced::{Part, Shared, Worker};
use crate::wifi::radio::{Hold, NetworkDown};
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::transcript::Subject;
use r1_funcore::domain::cause::Cause;
use r1_funcore::domain::desk::{self, Place};
use r1_funcore::domain::voice::{Phase, Query};
use std::ffi::CStr;
use std::io;

const UNWRITTEN: &str = "desk: the words said to werkbank are not written down";

/// The worker that has what is said to a thread of werkbank's written down.
pub struct Writer;

/// The main loop's handle of that job.
pub type Talk = Part<Writer>;

impl Talk {
    /// Starts the threads, idle until a page of werkbank's shows.
    pub fn start(account: Account) -> io::Result<Talk> {
        Part::spawn(Writer, false, account)
    }

    /// Sets the thread that shows, which a recording is taken for as it ends.
    pub fn set_place(&self, place: Option<Place>) {
        self.shared.board.lock().job.set_place(place);
    }
}

impl Worker for Writer {
    type State = desk::Talk;
    type Stay = Hold;
    const NAME: &str = "desk";
    const THREADS: [&str; 2] = ["desk talk", "desk words"];
    const FILE: &CStr = c"desk";
    const DOWN: fn(&Hold) -> &NetworkDown = Hold::down;

    fn stay(&self, shared: &Shared<Self>, _: bool) -> Result<Hold, Fault> {
        shared.account.hold(Service::Gemini)
    }

    fn turn(&self, shared: &Shared<Self>, stay: &mut Option<Hold>, inputs: Vec<(Place, Query)>) {
        for (place, query) in inputs {
            let Some(hold) = stay.as_ref() else { return };
            match shared.write_down(query, hold.down(), (Subject::Desk, &[]), UNWRITTEN) {
                Ok(words) if words.is_empty() => shared.set_phase(Phase::Failed(Cause::NotHeard)),
                Ok(words) => {
                    let mut state = shared.board.lock();
                    state.job.take_words(place, words);
                    state.set_phase(Phase::Idle);
                }
                Err(fault) => shared.fail(&fault),
            }
        }
        shared.board.raise();
    }
}
