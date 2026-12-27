use super::Account;
use crate::log;
use crate::wifi::radio::NetworkDown;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::models::transcriber;
use r1_funcore::ai::request::{JSON, parse_target};
use r1_funcore::ai::transcript::{self, Subject};
use r1_funcore::codec::http::POST;
use std::time::Instant;

/// Makes the connection a recording's words go over ahead, in the stay `down` ends, for an account that may pay for them: the words then wait for no handshake.
pub fn prepare(account: &Account, down: &NetworkDown) {
    let ready = account
        .paying(Service::Gemini)
        .and_then(|_| Ok(account.prepare_connection(&parse_target(transcriber::ADDRESS)?, down)?));
    if let Err(reason) = ready {
        log!("ai: no connection stands ready for a recording's words: {reason}");
    }
}

/// Has a recording of `seconds` written down, the words of `vocabulary` as they are written there, and books it as its subject's; `down` tells when the network is gone. Returns the words, empty where nothing was said.
pub fn transcribe(
    account: &Account,
    down: &NetworkDown,
    (recording, seconds): (&[u8], u64),
    (subject, vocabulary): (Subject, &[String]),
) -> Result<String, Fault> {
    let (key, start) = (account.paying(Service::Gemini)?, Instant::now());
    let target = parse_target(transcriber::ADDRESS)?;
    let request = transcript::request(recording, vocabulary);
    let (status, answer) = key.ask((&target, down), POST, Some(JSON), request.as_bytes(), |_| {})?;
    let words = transcript::parse_answer(&answer).map_err(|error| error.to_fault(status))?;
    // What was written down was paid for, whatever becomes of it here.
    let micros = transcript::sound_micros(seconds);
    account.add(|ledger, year, month| {
        subject.book(ledger, (year, month), seconds, micros);
        true
    });
    log!("{}", transcript::to_log_line(&words, recording.len(), subject, start.elapsed().as_millis(), seconds));
    Ok(words)
}

/// Books a note whose transcript is complete and stored; its sound's pieces were booked as they were paid.
pub fn book_note(account: &Account) {
    account.add(|ledger, year, month| {
        ledger.add_note(year, month);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::radio::tests::up;

    #[test]
    fn no_key_no_transcript() {
        let (account, down) = (crate::ai::tests::unusable(), up());
        let spellings = [String::from("Jörg")];
        assert!(
            matches!(
                transcribe(&account, &down, (b"sound", 3), (Subject::Message, &spellings)),
                Err(Fault::Temporary(_))
            ),
            "a partition that cannot be read"
        );
        prepare(&account, &down);
        assert_eq!(account.0.pool.idle_count(), 0, "and no connection is made ahead for words nobody can pay for");
        book_note(&account);
    }
}
