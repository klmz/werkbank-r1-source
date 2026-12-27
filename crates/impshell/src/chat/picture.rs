use super::Robot;
use crate::ai::image;
use crate::net::web;
use crate::voiced::Shared;
use crate::wifi::radio::NetworkDown;
use crate::{clock, log};
use r1_funcore::ai::fault::Fault;
use r1_funcore::codec::http::Target;
use r1_funcore::domain::chat::picture::{Call, Errand, HEADERS, Outcome, Step, to_made_line};
use r1_funcore::net::fetch::{Fetched, check_head};
use r1_funcore::storage::CHAT_TALK;
use std::io;

// Asks for what is at `target` on a connection of its own, as a picture or the page that names one, and reads it or where the asker is sent on.
fn fetch(target: &Target, down: &NetworkDown) -> io::Result<Fetched> {
    web::fetch_at(target, &HEADERS, |head| check_head(head, target), down)
}

impl Shared<Robot> {
    fn draw(&self, prompt: &str, down: &NetworkDown) -> Result<Vec<u8>, Fault> {
        let (picture, cost) =
            image::draw(&self.account, down, prompt).inspect_err(|fault| log!("chat: no picture is drawn: {fault}"))?;
        log!("{}", to_made_line(&cost));
        Ok(picture)
    }

    // Runs the errand of a call for a picture over the turn's stay, writes the day's entry of a picture that shows, and returns the model's answer.
    pub(super) fn show_picture(&self, call: Call, down: &NetworkDown) -> String {
        // The picture's file and its entry go by one reading of the clock, so that both are of one day.
        let local = clock::local();
        let mut errand = Errand::new(call, local);
        let mut outcome = None;
        loop {
            let step = errand.next(outcome.take());
            if let Some(phase) = step.phase() {
                self.set_phase(phase);
            }
            outcome = Some(match step {
                Step::Draw(prompt) => Outcome::Drawn(self.draw(&prompt, down)),
                Step::Fetch(target) => {
                    let fetched = fetch(&target, down).inspect_err(|e| log!("chat: no picture is fetched: {e}"));
                    Outcome::Fetched(fetched.map_err(|e| e.to_string()))
                }
                Step::Keep { stem, extension, bytes } => {
                    let kept = self.job.data.save(CHAT_TALK, &stem, extension, &bytes);
                    Outcome::Kept(
                        kept.inspect_err(|e| log!("chat: a picture is not kept: {e}")).map_err(|e| e.to_string()),
                    )
                }
                Step::Done { answer, entry, line } => {
                    entry.iter().for_each(|(kind, text)| self.write_entry_at(local, *kind, text));
                    log!("{line}");
                    return answer;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::served::serve_answers;
    use crate::wifi::radio::tests::up;

    #[test]
    fn picture_fetched_or_asker_sent_on() {
        let answers = [
            "HTTP/1.1 302 Found\r\nLocation: /there.png\r\nContent-Length: 0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 1\r\n\r\nx",
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        ];
        let (target, receiver) =
            serve_answers("/here", answers.iter().map(|answer| answer.as_bytes().to_vec()).collect());
        let down = up();
        let Fetched::Redirect(next) = fetch(&target, &down).unwrap() else { panic!("sent on") };
        assert_eq!(next.path, "/there.png");
        assert_eq!(fetch(&next, &down).unwrap(), Fetched::Document(b"x".to_vec()), "a file of any kind is read");
        assert_eq!(fetch(&next, &down).map_err(|e| e.to_string()), Err("status 404".into()));
        let heads: Vec<String> = receiver.recv().unwrap().into_iter().map(|(_, head, _)| head).collect();
        assert!(
            heads[1].starts_with("GET /there.png HTTP/1.1\r\n") && heads[1].contains("\r\nAccept: image/jpeg, "),
            "asked for as a picture: {heads:?}"
        );
    }
}
