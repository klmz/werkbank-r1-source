use super::{Account, Key};
use crate::log;
use crate::wifi::radio::NetworkDown;
use r1_funcore::ai::chat::answer::{Answer, Event, Failure, Stream};
use r1_funcore::ai::chat::request::turn_request;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::models::{Task, chat};
use r1_funcore::ai::request::{JSON, parse_target};
use r1_funcore::codec::http::Target;
use std::time::Instant;

type TurnRequest<'a> = (&'a str, &'a [&'a str], &'a str);

// Puts a request to Claude and reads its answer as it streams, handing `on_event` what it writes and searches.
pub(super) fn ask_claude(
    key: &Key,
    (target, down): (&Target, &NetworkDown),
    request: &str,
    mut on_event: impl FnMut(Event),
) -> Result<Answer, Failure> {
    let mut stream = Stream::default();
    let result = key.ask_stream((target, down), JSON, request.as_bytes(), |data| {
        match stream.take(data) {
            Event::Other => {}
            event => on_event(event),
        }
        true
    });
    match result {
        Ok((status, body)) => stream.finish(status, &body),
        Err(e) if stream.has_end() => {
            log!("ai: the connection failed after the answer's end, which stands: {e}");
            stream.finish(0, &[])
        }
        // What came until then is paid for, as far as the service had counted it.
        Err(e) => Err(Failure { fault: e.into(), paid: Box::new(stream.into_paid()) }),
    }
}

/// The conversation's requests to Claude in one stay in the network.
pub struct Conversation {
    account: Account,
    down: NetworkDown,
}

impl Conversation {
    /// Requests with the account's key in the stay `down`; nothing connects before it is needed.
    pub fn new(account: &Account, down: &NetworkDown) -> Conversation {
        Conversation { account: account.clone(), down: down.clone() }
    }

    /// Makes the turns' connection, so that a turn waits for no handshake once a recorded message is written down.
    pub fn prepare(&self) {
        let ready = self
            .account
            .paying(Service::Claude)
            .and_then(|_| Ok(self.account.prepare_connection(&parse_target(chat::ADDRESS)?, &self.down)?));
        if let Err(reason) = ready {
            log!("ai: no connection stands ready for the conversation: {reason}");
        }
    }

    /// Puts a turn to Claude, handing `on_event` what its answer writes and searches, and books the answer as the conversation's, a turn of its own where `is_first`. A failed answer is booked as far as the service counted it.
    pub fn turn(
        &self,
        (instructions, items, tools): TurnRequest<'_>,
        is_first: bool,
        on_event: impl FnMut(Event),
    ) -> Result<Answer, Fault> {
        let (start, account) = (Instant::now(), &self.account);
        let (key, target) = (account.paying(Service::Claude)?, parse_target(chat::ADDRESS)?);
        let request = turn_request(account.thinking(Task::Chat), instructions, items, tools);
        match ask_claude(&key, (&target, &self.down), &request, on_event) {
            Ok(answer) => {
                account.add(|ledger, year, month| {
                    answer.add_to_ledger(ledger, year, month, is_first);
                    true
                });
                log!("{}", answer.to_turn_line(items.len(), start.elapsed().as_millis()));
                Ok(answer)
            }
            Err(Failure { fault, paid }) => {
                account.add(|ledger, year, month| paid.add_failed_to_ledger(ledger, year, month, is_first));
                log!("{}", paid.to_failed_line());
                Err(fault)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::tests::{CLAUDE_KEY, unusable};
    use crate::net::served::serve_answers;
    use crate::wifi::radio::tests::up;

    const EVENTS: &str = concat!(
        "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-haiku-5-5\",\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n",
        "event: ping\ndata: {\"type\":\"ping\"}\n\n",
        "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Gut\"}}\n\n",
        "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":2}}\n\n",
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
    );

    fn stream(events: &str) -> Vec<u8> {
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{events}").into_bytes()
    }

    #[test]
    fn answers_as_they_stream() {
        let (cut, _) = EVENTS.split_once("event: message_delta").unwrap();
        let refusal = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let refused = format!("HTTP/1.1 529 Overloaded\r\nContent-Length: {}\r\n\r\n{refusal}", refusal.len());
        let (target, receiver) = serve_answers("/v1/messages", vec![stream(EVENTS), stream(cut), refused.into_bytes()]);
        let key = Key { secret: CLAUDE_KEY.into(), account: unusable() };
        let down = up();
        let mut events = Vec::new();
        let answer = ask_claude(&key, (&target, &down), "{}", |event| events.push(event)).unwrap();
        assert_eq!((answer.text(), answer.is_complete()), ("Gut".into(), true));
        assert_eq!(events, [Event::Text("Gut".into())], "each piece of the text as it comes, and nothing else");
        let failure = ask_claude(&key, (&target, &down), "{}", |_| {}).unwrap_err();
        assert!(matches!(failure.fault, Fault::Temporary(_)), "an answer cut short is none: {:?}", failure.fault);
        assert_eq!(failure.paid.usage.input, 10, "and is paid for as far as it was counted");
        let failure = ask_claude(&key, (&target, &down), "{}", |_| {}).unwrap_err();
        assert!(matches!(failure.fault, Fault::Temporary(_)), "a service too busy may answer next time");
        let requests = receiver.recv().unwrap();
        assert!(
            requests[0].1.starts_with("POST /v1/messages HTTP/1.1\r\n")
                && requests[0].1.contains(&format!("\r\nx-api-key: {CLAUDE_KEY}\r\n"))
                && requests[0].1.contains("\r\nanthropic-version: "),
            "{}",
            requests[0].1
        );
    }

    #[test]
    fn no_key_no_request() {
        let conversation = Conversation::new(&unusable(), &up());
        assert!(matches!(conversation.turn(("x", &[], "[]"), true, |_| {}), Err(Fault::Temporary(_))));
        conversation.prepare();
        assert_eq!(conversation.account.0.pool.idle_count(), 0, "nor a connection for what nobody can pay for");
    }

    // Asks the service itself, by the key in ANTHROPIC_API_KEY: run by hand, for a few cents.
    #[test]
    #[ignore]
    fn service_answers_and_caches() {
        use r1_funcore::ai::chat::request::{build_tools, function_output, user_message};
        use r1_funcore::domain::chat::tools::functions;
        use r1_funcore::domain::settings::Tools;
        let key = Key { secret: std::env::var("ANTHROPIC_API_KEY").expect("a key"), account: unusable() };
        let (target, down) = (parse_target(chat::ADDRESS).unwrap(), up());
        let tools = build_tools(None, true, &functions(Tools::default()));
        let instructions = "You are the robot of a pocket device. ".repeat(200);
        let mut thread = vec![user_message("Read the battery, then say only: ok.", &[])];
        let ask = |thread: &[String]| {
            let items: Vec<&str> = thread.iter().map(String::as_str).collect();
            let request = turn_request(key.account.thinking(Task::Chat), &instructions, &items, &tools);
            let answer = ask_claude(&key, (&target, &down), &request, |_| {}).unwrap();
            println!("{}", answer.to_turn_line(items.len(), 0));
            answer
        };
        let first = ask(&thread);
        thread.extend(first.to_item());
        thread.extend(first.calls().iter().map(|call| function_output(&call.id, "80%")));
        let second = ask(&thread);
        assert!(second.usage.cache_reads > 0 && second.is_complete(), "{second:?}");
    }
}
