use super::Account;
use super::chat::ask_claude;
use crate::log;
use crate::wifi::radio::{Hold, NetworkDown};
use r1_funcore::ai::background::{RUNDOWN, Text, Work, Written};
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::ledger::Entry;
use r1_funcore::ai::models::{Thinking, chat};
use r1_funcore::ai::request::parse_target;
use std::time::Instant;

// Has Claude write what `request` asks in the stay `down`, and books what it cost.
fn write(account: &Account, down: &NetworkDown, request: &str, entry: Entry) -> Result<Text, Fault> {
    let (key, target) = (account.paying(Service::Claude)?, parse_target(chat::ADDRESS)?);
    let written = Written::new(ask_claude(&key, (&target, down), request, |_| {}));
    account.add(|ledger, year, month| written.book(ledger, year, month, entry));
    written.text
}

/// Has `work` written of `input` by the model of its use, as `to_request` asks for it, over the network `slot` keeps; logs and books it as funcore says of its kind.
pub fn write_text(
    account: &Account,
    slot: &mut Option<Hold>,
    work: Work,
    input: &str,
    to_request: impl FnOnce(Thinking, &str) -> String,
) -> Result<Text, Fault> {
    let (start, request) = (Instant::now(), to_request(account.thinking(work.task()), input));
    let down = account.keep_hold(Service::Claude, slot)?;
    let text = write(account, &down, &request, work.entry())?;
    log!("{}", text.to_written_line(&work.to_name(input), start.elapsed().as_millis()));
    Ok(text)
}

/// Has a day's rundown of that name written of `report` in the stay `down`, as `to_request` asks for it; logs and books it.
pub fn write_rundown(
    account: &Account,
    down: &NetworkDown,
    (topic, report): (&str, &str),
    to_request: impl FnOnce(Thinking) -> String,
) -> Result<Text, Fault> {
    let (start, (model_use, entry)) = (Instant::now(), RUNDOWN);
    let text = write(account, down, &to_request(account.thinking(model_use)), entry)?;
    log!("{}", text.to_rundown_line(topic, report.chars().count(), start.elapsed().as_millis()));
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::radio::tests::up;

    #[test]
    fn no_key_no_request() {
        let (account, mut slot) = (crate::ai::tests::unusable(), None);
        assert!(
            matches!(
                write_text(&account, &mut slot, Work::Recollection, "words", |_, input| input.into()),
                Err(Fault::Temporary(_))
            ),
            "a partition that cannot be read"
        );
        assert!(slot.is_none(), "and the network is not held for it");
        assert!(matches!(
            write_rundown(&account, &up(), ("news", "stories"), |_| "stories".into()),
            Err(Fault::Temporary(_))
        ));
    }
}
