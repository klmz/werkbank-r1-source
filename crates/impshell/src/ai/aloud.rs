use super::{Account, Key};
use crate::sync::Board;
use crate::sys;
use crate::wifi::radio::NetworkDown;
use r1_funcore::ai::aloud::{self, News};
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::ai::ledger::Kind;
use r1_funcore::ai::models::reader::ADDRESS;
use r1_funcore::ai::request::{JSON, parse_target};
use r1_funcore::codec::http::Target;
use std::io;
use std::mem;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A reader's stay with the speech model: passage after passage of one text, each asked for on a thread of its own that hands on the voice as it comes.
pub struct ReadingSession {
    key: Key,
    target: Target,
    down: NetworkDown,
    style: String,
    board: Arc<Board<Vec<News>>>,
    is_over: Arc<AtomicBool>,
}

fn read_passage(
    key: &Key,
    route: (&Target, &NetworkDown),
    request: &str,
    mut on_event: impl FnMut(&str) -> bool,
) -> Result<(), Fault> {
    let (status, body) = key.ask_stream(route, JSON, request.as_bytes(), &mut on_event)?;
    aloud::check_end(status, &body)
}

impl ReadingSession {
    /// Makes the connection in the stay `down` that the passages, said in `style`, go over.
    pub fn open(account: &Account, down: &NetworkDown, style: &str) -> Result<ReadingSession, Fault> {
        let (key, target) = (account.paying(Service::Gemini)?, parse_target(ADDRESS)?);
        account.prepare_connection(&target, down)?;
        ReadingSession::new(key, target, down, style)
    }

    fn new(key: Key, target: Target, down: &NetworkDown, style: &str) -> Result<ReadingSession, Fault> {
        let (board, is_over) = (Arc::new(Board::new(Vec::new())?), Arc::new(AtomicBool::new(false)));
        Ok(ReadingSession { key, target, down: down.clone(), style: style.into(), board, is_over })
    }

    /// Asks for a passage, whose voice and end come as news.
    pub fn ask(&self, words: &str) -> io::Result<()> {
        let request = aloud::request(&self.style, words);
        let (key, target, down) = (self.key.clone(), self.target.clone(), self.down.clone());
        let (board, is_over) = (Arc::clone(&self.board), Arc::clone(&self.is_over));
        sys::spawn_background("passage", move || {
            let tell = |news: News| {
                board.tell(|waiting| {
                    waiting.push(news);
                    true
                });
            };
            let end = read_passage(&key, (&target, &down), &request, |event| {
                tell(News::Event(event.into()));
                !is_over.load(Ordering::Relaxed)
            });
            tell(News::End(end));
        })
    }

    /// Readable when there is news of the passage asked for.
    pub fn fd(&self) -> RawFd {
        self.board.fd()
    }

    /// Takes what has come since it was last asked.
    pub fn take_news(&self) -> Vec<News> {
        self.board.take(mem::take)
    }
}

// A passage on its way when the reading is let go of is read no further than the next of its events, and its connection closed.
impl Drop for ReadingSession {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

/// Books a reading of that kind, all its passages together, at `micros` millionths of a dollar.
pub fn book_reading(account: &Account, kind: Kind, micros: u64) {
    account.add(|ledger, year, month| {
        ledger.add_reading(year, month, kind, micros);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::tests::{GEMINI_KEY, unusable};
    use crate::net::served::serve_answers;
    use crate::sys::Epoll;
    use crate::wifi::radio::tests::up;
    use std::time::Duration;

    #[test]
    fn passages_by_their_events() {
        let stream = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"candidates\":[1]}\r\n\r\ndata: {\"candidates\":[2]}\r\n\r\n";
        let refusal = r#"{"error":{"code":400,"message":"No.","status":"INVALID_ARGUMENT"}}"#;
        let refused = format!("HTTP/1.1 400 Bad Request\r\nContent-Length: {}\r\n\r\n{refusal}", refusal.len());
        let (target, receiver) = serve_answers("/v1beta/say", vec![stream.into(), refused.into_bytes()]);
        let key = Key { secret: GEMINI_KEY.into(), account: unusable() };
        let session = ReadingSession::new(key, target, &up(), "Calm.").unwrap();
        let mut epoll = Epoll::with_fd(session.fd());
        let mut read = |words: &str| {
            session.ask(words).unwrap();
            let mut news = Vec::new();
            while !matches!(news.last(), Some(News::End(_))) {
                assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7]);
                news.extend(session.take_news());
            }
            news
        };
        assert_eq!(
            read("One."),
            [News::Event("{\"candidates\":[1]}".into()), News::Event("{\"candidates\":[2]}".into()), News::End(Ok(()))]
        );
        assert_eq!(
            read("Two."),
            [News::End(Err(Fault::Refused("status 400, INVALID_ARGUMENT: No.".into())))],
            "a passage refused says why"
        );
        let requests = receiver.recv().unwrap();
        assert!(requests[0].1.contains(&format!("\r\nx-goog-api-key: {GEMINI_KEY}\r\n")), "{}", requests[0].1);
        assert_eq!(requests[0].2, aloud::request("Calm.", "One.").as_bytes());
    }

    #[test]
    fn no_key_no_session() {
        assert!(matches!(ReadingSession::open(&unusable(), &up(), "x"), Err(Fault::Temporary(_))));
    }
}
