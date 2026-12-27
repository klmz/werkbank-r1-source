use super::Shared;
use crate::ai::{Account, write};
use crate::{log, sys};
use r1_funcore::ai::background::Work;
use r1_funcore::domain::signal::auto;
use r1_funcore::domain::signal::state::State;

pub(super) fn write_turns(shared: &Shared, account: &Account) -> ! {
    loop {
        let (contact, input) = shared.board.wait(State::take_turn);
        let reply = write::write_text(account, &mut None, Work::AutoReply, &input, auto::to_request)
            .inspect_err(|fault| log!("signal: auto mode's turn: {fault}"))
            .ok();
        let text = reply.as_ref().map(|reply| reply.text.as_str());
        shared.board.lock().take_auto_answer(contact, text, sys::boottime_ms());
        shared.wake_thread();
        shared.board.raise();
    }
}
