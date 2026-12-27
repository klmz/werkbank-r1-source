use crate::ai::{Account, write};
use crate::log;
use crate::sys;
use crate::voiced::{ChoreRunner, Part, Shared, Worker};
use crate::wifi::radio::{Hold, NetworkDown};
use r1_funcore::ai::background::Work;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::transcript::Subject;
use r1_funcore::domain::bell;
use r1_funcore::domain::bell::state;
use r1_funcore::domain::voice::{Query, Voice};
use std::ffi::CStr;
use std::io;

/// The worker of the job that takes a request said or typed to the bell.
pub struct Taker;

/// The main loop's handle of that job.
pub type Setter = Part<Taker>;

impl Setter {
    /// Starts the threads, idle until the bell's list shows.
    pub fn start(account: Account) -> io::Result<Setter> {
        Part::spawn(Taker, false, account)
    }
}

// Writes a request said down, and has the language model read it into the calls that change the bell, in the stay `stay` keeps, which the model's step lets go of where it waits long.
fn read(shared: &Shared<Taker>, query: Query, stay: &mut Option<Hold>) -> Result<String, Fault> {
    let down = shared.account.keep_hold(Service::Claude, stay)?;
    let subject = (Subject::BellRequest, &[][..]);
    let request = shared.write_down(query, &down, subject, "bell: the request said is not written down")?;
    shared.board.tell(Voice::begin_reading);
    let input = shared.board.lock().to_input(&request, sys::realtime_seconds());
    write::write_text(&shared.account, stay, Work::BellCalls, &input, bell::to_request)
        .map(|reply| reply.text)
        .inspect_err(|fault| log!("bell: the request is not read: {fault}"))
}

impl Worker for Taker {
    type State = state::Setter;
    type Stay = Hold;
    const NAME: &str = "bell";
    const THREADS: [&str; 2] = ["bell", "bell request"];
    const FILE: &CStr = c"bell";
    const CHORE: Option<ChoreRunner<Self>> = Some(|shared, standing| shared.board.lock().set_standing(standing));
    const DOWN: fn(&Hold) -> &NetworkDown = Hold::down;

    fn stay(&self, shared: &Shared<Self>, _: bool) -> Result<Hold, Fault> {
        shared.account.hold(Service::Claude)
    }

    fn turn(&self, shared: &Shared<Self>, stay: &mut Option<Hold>, queries: Vec<Query>) {
        for query in queries {
            let reply = read(shared, query, stay);
            shared.board.tell(|state| state.take_reply(reply));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Data;
    use crate::sync::tests::wait_until;
    use crate::sys::Epoll;
    use crate::wifi::radio::tests::without_networks;
    use r1_funcore::domain::bell::Bell;
    use r1_funcore::domain::bell::state::Standing;
    use r1_funcore::domain::cause::Cause;
    use r1_funcore::domain::voice::{Bid, Phase};
    use std::time::Duration;

    #[test]
    fn typed_request_no_key_fails() {
        let radio = without_networks();
        let setter = Setter::start(Account::new(Data::unusable(), radio.online())).unwrap();
        let mut epoll = Epoll::with_fd(setter.fd());
        assert!(setter.is_off());
        setter.want(true);
        setter.ask(vec![Bid::Job(Standing(Bell::default(), 0)), Bid::Text("at seven".into())]);
        let mut phase = Phase::Idle;
        while phase == Phase::Idle {
            assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7], "the screen is told");
            phase = setter.latest().phase;
        }
        wait_until(|| setter.is_off());
        assert_eq!(
            setter.latest().phase,
            Phase::Failed(Cause::NoAnswer),
            "the key cannot be read: the network is not held, and nothing is asked"
        );
        setter.want(false);
        assert!(setter.is_off());
    }
}
