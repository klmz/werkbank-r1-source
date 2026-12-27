//! A picture of Gemini's image model, a photo redrawn or one drawn of words: the request, its answer and what a picture costs.

use super::ledger::{Entry, Kind, Ledger};
use super::models::image::{MODEL, SIZE};
use super::refusal::{Refusal, is_temporary, parse_document};
use super::tokens::Picture;
use crate::ai::fault::Fault;
use crate::base::code;
use crate::base::json::{escape, items, text_at, unescape};
use crate::codec::http::OK;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const PROMPT: &str = include_str!("../../assets/magic/prompt.txt");
const BODY_SLACK: usize = 512;
const JPEG_START: [u8; 2] = [0xFF, 0xD8];

/// What the image model is asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Subject {
    // A photo redrawn as pixel art.
    Photo,
    // A picture drawn of words for the conversation.
    Drawing,
}

impl Subject {
    /// Books a picture asked for, as its kind is booked: one made, or one paid for and not had, as far as the service counted it; true if it was booked.
    pub fn book(self, ledger: &mut Ledger, (year, month): (u32, u8), usage: Picture, is_made: bool) -> bool {
        let is_booked = is_made || usage.is_counted();
        if is_booked {
            match self {
                Subject::Photo => ledger.add_picture(year, month, usage),
                Subject::Drawing => ledger.add(year, month, Entry::one(Kind::Drawing), usage.micros()),
            }
        }
        is_booked
    }
}

// The body of a request: the model, the prompt, the photo to redraw where there is one, and a square JPEG asked for, of which the service keeps nothing.
fn request(prompt: &str, photo: &str) -> String {
    format!(
        r#"{{"model":"{MODEL}","store":false,"input":[{{"type":"text","text":"{}"}}{photo}],"response_format":{{"type":"image","mime_type":"image/jpeg","aspect_ratio":"1:1","image_size":"{SIZE}"}}}}"#,
        escape(prompt.trim())
    )
}

/// The body of the request that has a JPEG photo redrawn.
pub fn photo_request(photo: &[u8]) -> String {
    let mut part = String::with_capacity(photo.len().div_ceil(3) * 4 + BODY_SLACK);
    part.push_str(r#",{"type":"image","mime_type":"image/jpeg","data":""#);
    code::base64_onto(photo, &mut part);
    part.push_str("\"}");
    request(PROMPT, &part)
}

/// The body of the request that has a picture drawn of `prompt`.
pub fn drawing_request(prompt: &str) -> String {
    request(prompt, "")
}

/// Why an answer holds no picture.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    Refused(Refusal),
    // Or one that is no JPEG file; the words the model gave in its place.
    NoPicture(String),
}

impl Error {
    /// The fault of an answer of that status, its log text telling what was `paid`: temporary where the status says asking later may come to something else, else refused, as asking again comes to the same at the same price.
    pub fn to_fault(&self, status: u16, paid: &str) -> Fault {
        let reason = format!("{}, {paid}", self.to_log_line(status));
        if is_temporary(status) { Fault::Temporary(reason) } else { Fault::Refused(reason) }
    }

    fn to_log_line(&self, status: u16) -> String {
        match self {
            Error::Refused(refusal) => refusal.to_log_line(Some(status)),
            Error::NoPicture(words) if words.is_empty() || status != OK => {
                format!("status {status}, no picture in the answer")
            }
            Error::NoPicture(words) => format!("status {status}, no picture in the answer: {words}"),
        }
    }
}

/// The model's answer: the JPEG picture and its usage.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Answer {
    pub picture: Vec<u8>,
    pub usage: Picture,
}

/// Reads an answer: the last picture among what the model put out, its thoughts passed over.
pub fn parse_answer(body: &[u8]) -> Result<Answer, Error> {
    let nothing = || Error::NoPicture(String::new());
    let document = parse_document(body).map_err(|refusal| refusal.map_or_else(nothing, Error::Refused))?;
    let is_output = |step: &&str| text_at(step, &["type"]) == Some("model_output");
    let blocks = || items(document, &["steps"]).filter(is_output).flat_map(|step| items(step, &["content"]));
    let picture = blocks()
        .filter(|block| text_at(block, &["type"]) == Some("image"))
        .last()
        .and_then(|block| text_at(block, &["data"]))
        // A writer of JSON may escape the stroke that base64 uses.
        .and_then(|data| if data.contains('\\') { code::unbase64(&unescape(data)) } else { code::unbase64(data) })
        .filter(|file| file.starts_with(&JPEG_START));
    match picture {
        Some(picture) => Ok(Answer { picture, usage: Picture::parse(document) }),
        None => {
            let words: Vec<String> = blocks().filter_map(|block| text_at(block, &["text"]).map(unescape)).collect();
            Err(Error::NoPicture(words.join(" ")))
        }
    }
}

/// The usage of an answer, with or without a picture; nothing for one that counts none.
pub fn paid_usage(body: &[u8]) -> Picture {
    core::str::from_utf8(body).map_or_else(|_| Picture::default(), Picture::parse)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::tokens::tests::PICTURE;

    #[test]
    fn request_bodies() {
        assert_eq!(
            drawing_request("A bowline knot,\nstep by \"step\"."),
            r#"{"model":"gemini-nano-banana-2.1","store":false,"input":[{"type":"text","text":"A bowline knot,\nstep by \"step\"."}],"response_format":{"type":"image","mime_type":"image/jpeg","aspect_ratio":"1:1","image_size":"1K"}}"#,
            "the words escaped, and a square JPEG asked for, of which nothing is kept"
        );
        let redrawn = photo_request(&[0xFF, 0xD8, 1, 2, 0xFF, 0xD9]);
        assert!(
            redrawn.contains(r#""},{"type":"image","mime_type":"image/jpeg","data":"/9gBAv/Z"}],"response_format""#),
            "{redrawn}"
        );
        assert_eq!(items(&redrawn, &["input"]).count(), 2);
        assert_eq!(text_at(&redrawn, &["input", "text"]).map(unescape).as_deref(), Some(PROMPT.trim()));
        assert!(PROMPT.contains("warm, cozy and vibrant"), "the look is in the words the model gets");
        assert!(
            PROMPT.contains("a matter of colour alone")
                && PROMPT.contains("Add nothing the photograph does not show")
                && PROMPT.contains("Night stays night"),
            "and so is what that look may not change: what the scene holds, and its time of day"
        );
    }

    fn answer_text(pictures: &[&[u8]]) -> String {
        let blocks: Vec<String> = pictures
            .iter()
            .map(|picture| format!(r#"{{"type":"image","mime_type":"image/jpeg","data":"{}"}}"#, code::base64(picture)))
            .collect();
        format!(
            r#"{{"id":"v1_x","status":"completed","steps":[{{"type":"thought","signature":"x","content":[{{"type":"image","data":"AAAA"}}]}},{{"type":"model_output","content":[{}]}}],"usage":{{"total_input_tokens":1450,"input_tokens_by_modality":[{{"modality":"text","tokens":426}},{{"modality":"image","tokens":1024}}],"total_output_tokens":1120,"total_thought_tokens":80,"total_tokens":2650}}}}"#,
            blocks.join(",")
        )
    }

    #[test]
    fn answers() {
        let (draft, file) = ([0xFF, 0xD8, 1], [0xFF, 0xD8, 0xFF, 0xE0, 5, 6, 0xFF, 0xD9]);
        let whole = answer_text(&[&draft, &file]);
        assert_eq!(
            parse_answer(whole.as_bytes()),
            Ok(Answer { picture: file.to_vec(), usage: PICTURE }),
            "the last picture, and what it counted"
        );
        let escaped = whole.replace('/', "\\/").replace("image\\/jpeg", "image/jpeg");
        assert_eq!(parse_answer(escaped.as_bytes()).map(|answer| answer.picture), Ok(file.to_vec()));
        let words = r#"{"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"I cannot \"draw\" that."}]}],"usage":{"total_input_tokens":9}}"#;
        let refusal = parse_answer(words.as_bytes()).unwrap_err();
        assert_eq!(refusal, Error::NoPicture("I cannot \"draw\" that.".into()));
        assert_eq!(
            refusal.to_fault(200, "$0.02 paid"),
            Fault::Refused("status 200, no picture in the answer: I cannot \"draw\" that., $0.02 paid".into()),
            "what the model says in place of a picture, told with what it cost"
        );
        let blocked = br#"{"error":{"code":400,"message":"Blocked.","status":"INVALID_ARGUMENT"}}"#;
        assert!(
            matches!(parse_answer(blocked).unwrap_err().to_fault(400, "$0.00 paid"), Fault::Refused(_)),
            "a photo the service will not redraw is not sent again"
        );
        let busy = br#"{"error":{"code":429,"message":"Slow down.","status":"RESOURCE_EXHAUSTED"}}"#;
        assert!(
            matches!(parse_answer(busy).unwrap_err().to_fault(429, ""), Fault::Temporary(_))
                && matches!(Error::NoPicture(String::new()).to_fault(502, ""), Fault::Temporary(_)),
            "a service too busy, or one in no state to answer, may draw it next time"
        );
        assert_eq!(
            [paid_usage(whole.as_bytes()), paid_usage(b"<html>502</html>"), paid_usage(&[0xFF, 0xFE])],
            [PICTURE, Picture::default(), Picture::default()]
        );
        let png = answer_text(&[&[0x89, b'P', b'N', b'G']]);
        for invalid in [&b""[..], b"{}", b"<html>502</html>", png.as_bytes(), &[0xFF, 0xFE]] {
            assert_eq!(parse_answer(invalid), Err(Error::NoPicture(String::new())));
        }
    }

    #[test]
    fn subjects_booked_as_counted() {
        let mut ledger = Ledger::default();
        for subject in [Subject::Photo, Subject::Drawing] {
            assert!(!subject.book(&mut ledger, (2026, 10), Picture::default(), false));
        }
        assert_eq!(ledger, Ledger::default(), "nothing made and nothing counted, nothing booked");
        for subject in [Subject::Photo, Subject::Drawing] {
            assert!(subject.book(&mut ledger, (2026, 10), PICTURE, false));
            assert!(subject.book(&mut ledger, (2026, 10), Picture::default(), true));
        }
        let paid = |kind: Kind| ledger.months[0].paid[kind as usize];
        assert_eq!(
            [paid(Kind::Picture), paid(Kind::Drawing)].map(|paid| (paid.count, paid.micros)),
            [(2, PICTURE.micros()), (2, PICTURE.micros())],
            "a picture paid for and not had is booked as the service counted it, and one that was made whatever it counted, each as its kind"
        );
        assert!(
            ledger.to_text().starts_with("2026-10 2 426 1024 1140 71300 "),
            "the line's head tells the tokens of the photos redrawn alone: {}",
            ledger.to_text()
        );
    }

    #[test]
    fn log_text() {
        let refusal = Refusal { code: "API_KEY_INVALID".into(), message: "API key not valid: AIza".into() };
        assert_eq!(
            Error::Refused(refusal).to_log_line(400),
            "status 400, the service does not know the key (API_KEY_INVALID)",
            "the service's words on a key never reach the log"
        );
        assert_eq!(Error::NoPicture(String::new()).to_log_line(200), "status 200, no picture in the answer");
    }
}
