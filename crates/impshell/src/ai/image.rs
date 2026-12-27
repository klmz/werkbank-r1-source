use super::Account;
use crate::wifi::radio::NetworkDown;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::image::{self, Subject};
use r1_funcore::ai::key::Service;
use r1_funcore::ai::models::image::ADDRESS;
use r1_funcore::ai::request::{JSON, Step, parse_target};
use r1_funcore::codec::http::POST;

// Asks the image model for a picture of `subject` in the stay `down`, telling `on_step` how far the request has got, and books what the service counted; returns the JPEG picture and its cost for the log. Refused where asking again would come to the same at the same price.
fn ask(
    account: &Account,
    down: &NetworkDown,
    subject: Subject,
    request: &str,
    on_step: impl FnMut(Step),
) -> Result<(Vec<u8>, String), Fault> {
    let (key, target) = (account.paying(Service::Gemini)?, parse_target(ADDRESS)?);
    let (status, answer) = key.ask((&target, down), POST, Some(JSON), request.as_bytes(), on_step)?;
    match image::parse_answer(&answer) {
        Ok(image) => {
            // What was drawn was paid for, whatever becomes of it here.
            account.add(|ledger, year, month| subject.book(ledger, (year, month), image.usage, true));
            Ok((image.picture, image.usage.to_log_line()))
        }
        Err(error) => Err(error.to_fault(status, &book_failed(account, subject, &answer))),
    }
}

fn book_failed(account: &Account, subject: Subject, answer: &[u8]) -> String {
    let usage = image::paid_usage(answer);
    account.add(|ledger, year, month| subject.book(ledger, (year, month), usage, false));
    usage.to_paid_text()
}

/// Has the image model redraw a JPEG photo in the stay `down`, telling `on_step` how far the request has got; returns the picture and its cost for the log.
pub fn redraw(
    account: &Account,
    down: &NetworkDown,
    photo: &[u8],
    on_step: impl FnMut(Step),
) -> Result<(Vec<u8>, String), Fault> {
    ask(account, down, Subject::Photo, &image::photo_request(photo), on_step)
}

/// Has the image model draw a picture of `prompt` in the stay `down`; returns the picture and its cost for the log.
pub fn draw(account: &Account, down: &NetworkDown, prompt: &str) -> Result<(Vec<u8>, String), Fault> {
    ask(account, down, Subject::Drawing, &image::drawing_request(prompt), |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_picture_booked_as_counted() {
        let account = crate::ai::tests::unusable();
        for subject in [Subject::Photo, Subject::Drawing] {
            assert_eq!(
                book_failed(&account, subject, b"{}"),
                "$0.00 paid",
                "an answer that counts nothing cost nothing"
            );
        }
        let down = crate::wifi::radio::tests::up();
        assert!(matches!(redraw(&account, &down, b"photo", |_| {}), Err(Fault::Temporary(_))), "nothing without a key");
        assert!(matches!(draw(&account, &down, "A knot."), Err(Fault::Temporary(_))), "nor a picture of words");
    }
}
