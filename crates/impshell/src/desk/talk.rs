use super::read_access;
use crate::net::call::Caller;
use crate::openai::Account;
use crate::storage::Data;
use crate::voiced::{Part, Shared, Worker};
use crate::wifi::radio::{Hold, NetworkDown, Online};
use crate::{crypto, log};
use r1_funcore::codec::form::{BOUNDARY_BYTES, to_boundary};
use r1_funcore::domain::cause::Cause;
use r1_funcore::domain::desk::{self, Place, WORK_LINE, parse_words, speech_call};
use r1_funcore::domain::voice::{Phase, Query, Voice};
use r1_funcore::openai::fault::Fault;
use std::ffi::CStr;
use std::io;
use std::time::Instant;

/// The worker that has what is said to a thread of werkbank's written down, with the partition the service's key is on.
pub struct Writer {
    data: Data,
    online: Online,
    caller: Caller,
}

/// The main loop's handle of that job.
pub type Talk = Part<Writer>;

impl Talk {
    /// Starts the threads, idle until a page of werkbank's shows.
    pub fn start(account: Account, data: Data, online: Online) -> io::Result<Talk> {
        Part::spawn(Writer { data, online, caller: Caller::default() }, false, account)
    }

    /// Sets the thread that shows, which a recording is taken for as it ends.
    pub fn set_place(&self, place: Option<Place>) {
        self.shared.board.lock().job.set_place(place);
    }
}

impl Writer {
    fn write_down(&self, shared: &Shared<Self>, query: Query, down: &NetworkDown) -> Result<String, Fault> {
        let sound = match query {
            Query::Text(words) => return Ok(words),
            Query::Voice { sound, .. } => sound,
        };
        shared.board.tell(Voice::begin_writing);
        let access = read_access(&self.data);
        let key = access.voice().ok_or(Fault::NoKey)?;
        let random = crypto::random::<BOUNDARY_BYTES>();
        let boundary = to_boundary(&random.ok_or_else(|| io::Error::other("no random bytes to part the form with"))?);
        let call = speech_call(key, &boundary, &sound).ok_or_else(|| io::Error::other("no address"))?;
        let start = Instant::now();
        let (status, answer) = self.caller.ask(&call, down)?;
        let words = parse_words(status, &answer)?;
        let (ms, bytes, count) = (start.elapsed().as_millis(), sound.len(), words.chars().count());
        log!("{WORK_LINE} are {count} characters, written down of {bytes} bytes in {ms} ms");
        Ok(words)
    }
}

impl Worker for Writer {
    type State = desk::Talk;
    type Stay = Hold;
    const NAME: &str = "desk";
    const THREADS: [&str; 2] = ["desk talk", "desk words"];
    const FILE: &CStr = c"desk";
    const DOWN: fn(&Hold) -> &NetworkDown = Hold::down;

    fn stay(&self, _: &Shared<Self>, _: bool) -> Result<Hold, Fault> {
        self.online.hold()
    }

    fn turn(&self, shared: &Shared<Self>, stay: &mut Option<Hold>, inputs: Vec<(Place, Query)>) {
        for (place, query) in inputs {
            let Some(hold) = stay.as_ref() else { return };
            match self.write_down(shared, query, hold.down()) {
                Ok(words) if words.is_empty() => shared.set_phase(Phase::Failed(Cause::NotHeard)),
                Ok(words) => {
                    let mut state = shared.board.lock();
                    state.job.take_words(place, words);
                    state.set_phase(Phase::Idle);
                }
                Err(fault) => {
                    log!("{WORK_LINE} are not written down: {fault}");
                    shared.fail(&fault);
                }
            }
        }
        shared.board.raise();
    }
}
