use crate::ai::Account;
use crate::voiced::{Part, Shared, Worker};
use crate::wifi::radio::{Hold, NetworkDown};
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::transcript::Subject;
use r1_funcore::domain::cause::Cause;
use r1_funcore::domain::keyboard;
use r1_funcore::domain::voice::{Phase, Query};
use std::ffi::CStr;
use std::io;

const UNWRITTEN: &str = "keyboard: the words for the computer are not written down";

/// The worker that has what is said for the computer written down.
pub struct Writer;

/// The main loop's handle of that job.
pub type Talk = Part<Writer>;

impl Talk {
    /// Starts the threads, idle until the computer's page shows.
    pub fn start(account: Account) -> io::Result<Talk> {
        Part::spawn(Writer, false, account)
    }
}

impl Worker for Writer {
    type State = keyboard::Talk;
    type Stay = Hold;
    const NAME: &str = "keyboard";
    const THREADS: [&str; 2] = ["keys talk", "keys words"];
    const FILE: &CStr = c"keyboard";
    const DOWN: fn(&Hold) -> &NetworkDown = Hold::down;

    fn stay(&self, shared: &Shared<Self>, _: bool) -> Result<Hold, Fault> {
        shared.account.hold(Service::Gemini)
    }

    fn turn(&self, shared: &Shared<Self>, stay: &mut Option<Hold>, inputs: Vec<Query>) {
        for query in inputs {
            let Some(hold) = stay.as_ref() else { return };
            match shared.write_down(query, hold.down(), (Subject::Keyboard, &[]), UNWRITTEN) {
                Ok(words) if words.is_empty() => shared.set_phase(Phase::Failed(Cause::NotHeard)),
                Ok(words) => {
                    let mut state = shared.board.lock();
                    state.job.take_words(words);
                    state.set_phase(Phase::Idle);
                }
                Err(fault) => shared.fail(&fault),
            }
        }
        shared.board.raise();
    }
}
