//! A recording's words from the speech model: the request, its answer, and its cost.

use super::ledger::{Entry, Kind, Ledger};
use super::money::cost_by_minute;
use super::refusal::{Refusal, parse_document};
use crate::ai::fault::Fault;
use crate::base::code::base64_onto;
use crate::base::json::{escape, items, text_at, unescape};
use crate::codec::aac;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// What the service names as the price of a minute, the sound in and the words out together.
const MICROS_PER_MINUTE: u64 = 3200;
// The most sound a request takes: in base64 it stays under the 20 megabytes of one.
pub(crate) const MAX_BYTES: u64 = 14_000_000;
const MIN_SAMPLES: usize = aac::RATE as usize / 10;
const SOUND_KIND: &str = "audio/m4a";
const BODY_SLACK: usize = 512;

/// What a recording written down is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Subject {
    // A message said to the robot.
    Conversation,
    // A note's sound, whole or a piece of it.
    Note,
    // A message said for Signal.
    Message,
    // A name said to the Pokédex.
    PokedexName,
    // A request said to the browser.
    WebRequest,
    // A request said to the bell.
    BellRequest,
    // A request said for the rundowns.
    RundownsRequest,
    // Something said to a thread of werkbank's.
    Desk,
    // What is typed into a computer.
    Keyboard,
    // What Home Assistant is to do.
    House,
}

impl Subject {
    const fn to_name(self) -> &'static str {
        match self {
            Subject::Conversation => "the conversation's sound",
            Subject::Note => "sound",
            Subject::Message => "a message said",
            Subject::PokedexName => "a name said to the Pokédex",
            Subject::WebRequest => "a request said to the browser",
            Subject::BellRequest => "a request said to the bell",
            Subject::RundownsRequest => "a request said for the rundowns",
            Subject::Desk => "something said to werkbank",
            Subject::Keyboard => "words to type into a computer",
            Subject::House => "something said to Home Assistant",
        }
    }

    /// Books `seconds` of it, written down for `micros` millionths of a dollar, as its kind is booked.
    pub fn book(self, ledger: &mut Ledger, (year, month): (u32, u8), seconds: u64, micros: u64) {
        let entry = match self {
            Subject::Note => return ledger.add_sound(year, month, seconds, micros),
            Subject::Conversation => Entry::work(Kind::Chat),
            // werkbank has no kind of its own in the ledger: its words are of the conversation.
            Subject::Desk => Entry::work(Kind::Chat),
            Subject::Message | Subject::Keyboard | Subject::House => Entry::one(Kind::Dictation),
            Subject::PokedexName => Entry::one(Kind::Pokedex),
            Subject::WebRequest => Entry::work(Kind::Web),
            Subject::BellRequest => Entry::work(Kind::Bell),
            Subject::RundownsRequest => Entry::work(Kind::Rundown),
        };
        ledger.add(year, month, entry, micros);
    }
}

/// The seconds of a recording of that many packets, a second begun counted whole, where it holds sound enough to be written down.
pub fn recording_seconds(packets: usize) -> Option<u64> {
    ((packets * aac::FRAME).saturating_sub(aac::DELAY) >= MIN_SAMPLES)
        .then(|| aac::seconds(packets, aac::DELAY, aac::RATE))
}

/// The request's body: the recording, an MP4 file of AAC sound, and the `vocabulary`, words to write as they are written.
pub fn request(recording: &[u8], vocabulary: &[String]) -> String {
    let told = vocabulary.iter().map(String::len).sum::<usize>();
    let mut body = String::with_capacity(recording.len().div_ceil(3) * 4 + 2 * told + BODY_SLACK);
    body.push_str(r#"{"contents":[{"role":"user","parts":[{"inlineData":{"mimeType":""#);
    body.push_str(SOUND_KIND);
    body.push_str(r#"","data":""#);
    base64_onto(recording, &mut body);
    body.push_str("\"}}]}]");
    if !vocabulary.is_empty() {
        let words: Vec<String> = vocabulary.iter().map(|word| format!("\"{}\"", escape(word))).collect();
        let words = words.join(",");
        body.push_str(&format!(
            r#","generationConfig":{{"audioTranscriptionConfig":{{"customVocabulary":[{words}]}}}}"#
        ));
    }
    body.push('}');
    body
}

/// The log line of `bytes` of a recording of `subject` written down as `words` in `ms` milliseconds, `seconds` paid for.
pub fn to_log_line(words: &str, bytes: usize, subject: Subject, ms: u128, seconds: u64) -> String {
    format!(
        "ai: {bytes} bytes of {} written down as {} characters in {ms} ms, {seconds} s paid for",
        subject.to_name(),
        words.chars().count()
    )
}

/// Why an answer holds no words.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    Refused(Refusal),
    NoWords,
}

impl Error {
    pub fn to_fault(self, status: u16) -> Fault {
        match self {
            Error::Refused(refusal) => Fault::from_refusal(Some(status), &refusal),
            Error::NoWords => Fault::Temporary(format!("status {status}, no words in the answer")),
        }
    }
}

/// The words of an answer; a recording in which nothing was said has none and is an answer all the same.
pub fn parse_answer(body: &[u8]) -> Result<String, Error> {
    let document = parse_document(body).map_err(|refusal| refusal.map_or(Error::NoWords, Error::Refused))?;
    if let Some(reason) = text_at(document, &["promptFeedback", "blockReason"]) {
        return Err(Error::Refused(Refusal { code: reason.into(), message: "the sound is not written down".into() }));
    }
    let candidate = items(document, &["candidates"]).next().ok_or(Error::NoWords)?;
    let parts = items(candidate, &["content", "parts"]).filter_map(|part| text_at(part, &["text"]).map(unescape));
    Ok(parts.collect::<String>().trim().into())
}

/// The cost of that many seconds of sound in millionths of a dollar; more seconds than any recording has cost the most there is.
pub const fn sound_micros(seconds: u64) -> u64 {
    cost_by_minute(seconds, MICROS_PER_MINUTE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::ledger::Paid;
    use crate::base::time::SECONDS_PER_MINUTE;

    #[test]
    fn request_body() {
        assert_eq!(
            request(b"m4a", &[]),
            r#"{"contents":[{"role":"user","parts":[{"inlineData":{"mimeType":"audio/m4a","data":"bTRh"}}]}]}"#
        );
        let body = request(b"m4a", &["man".into(), "J\"rg".into()]);
        assert!(
            body.ends_with(
                r#"}]}],"generationConfig":{"audioTranscriptionConfig":{"customVocabulary":["man","J\"rg"]}}}"#
            ),
            "the words to write as they are written: {body}"
        );
        assert!(MAX_BYTES.div_ceil(3) * 4 < 20_000_000 - 1_000_000, "a whole piece in base64 fits a request");
        assert_eq!(
            [recording_seconds(0), recording_seconds(5), recording_seconds(6)],
            [None, None, Some(1)],
            "five packets past the lead are 4096 samples, under a tenth of a second at 48 kHz, and six 5120, a second begun"
        );
        assert_eq!(recording_seconds(48), Some(2), "47 packets past the lead are 48128 samples, past a second");
    }

    #[test]
    fn answers() {
        let body = br#"{"candidates":[{"content":{"parts":[{"text":" Bonjour, \"pouvez\"-vous "},{"text":"m'entendre ?\n"}],"role":"model"},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":80}}"#;
        assert_eq!(
            parse_answer(body),
            Ok("Bonjour, \"pouvez\"-vous m'entendre ?".into()),
            "its parts together, without the escapes of the answer and the blanks about them"
        );
        for silence in [
            &br#"{"candidates":[{"finishReason":"STOP"}]}"#[..],
            br#"{"candidates":[{"content":{"parts":[{"text":""}]}}]}"#,
        ] {
            assert_eq!(parse_answer(silence), Ok(String::new()), "silence is written down as nothing");
        }
        let blocked = parse_answer(br#"{"promptFeedback":{"blockReason":"PROHIBITED_CONTENT"}}"#).unwrap_err();
        assert_eq!(
            blocked.to_fault(200),
            Fault::Refused("status 200, PROHIBITED_CONTENT: the sound is not written down".into())
        );
        for body in [&b""[..], b"{}", b"<html>502</html>", b"{\"candidates\": []}", &[0xFF, 0xFE]] {
            assert_eq!(parse_answer(body), Err(Error::NoWords), "{:?}", core::str::from_utf8(body));
        }
        let unknown = br#"{"error":{"code":400,"message":"API key not valid: AIza","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#;
        assert_eq!(
            parse_answer(unknown).unwrap_err().to_fault(400),
            Fault::Refused("status 400, the service does not know the key (API_KEY_INVALID)".into()),
            "refused, and the service's words on a key never reach the log"
        );
        assert!(
            matches!(Error::NoWords.to_fault(200), Fault::Temporary(reason) if reason == "status 200, no words in the answer")
        );
    }

    #[test]
    fn subjects() {
        let names = [Subject::Conversation, Subject::Note, Subject::Message, Subject::PokedexName]
            .map(|subject| to_log_line("Wie wird", 900, subject, 120, 4));
        assert_eq!(
            names,
            [
                "ai: 900 bytes of the conversation's sound written down as 8 characters in 120 ms, 4 s paid for",
                "ai: 900 bytes of sound written down as 8 characters in 120 ms, 4 s paid for",
                "ai: 900 bytes of a message said written down as 8 characters in 120 ms, 4 s paid for",
                "ai: 900 bytes of a name said to the Pokédex written down as 8 characters in 120 ms, 4 s paid for",
            ]
        );
        let booked = |subject: Subject, kind: Kind| {
            let mut ledger = Ledger::default();
            subject.book(&mut ledger, (2026, 10), 4, 300);
            (ledger.months[0].paid[kind as usize], ledger.months[0].seconds)
        };
        assert_eq!(
            booked(Subject::Conversation, Kind::Chat),
            (Paid { count: 0, micros: 300 }, 0),
            "a message's words add to the conversation's cost and count no turn"
        );
        assert_eq!(
            booked(Subject::Note, Kind::Note),
            (Paid { count: 0, micros: 300 }, 4),
            "a note's sound adds its seconds and its cost, and counts no note"
        );
        assert_eq!(booked(Subject::Message, Kind::Dictation), (Paid { count: 1, micros: 300 }, 0));
        assert_eq!(booked(Subject::PokedexName, Kind::Pokedex), (Paid { count: 1, micros: 300 }, 0));
        assert_eq!(
            [
                booked(Subject::WebRequest, Kind::Web),
                booked(Subject::BellRequest, Kind::Bell),
                booked(Subject::RundownsRequest, Kind::Rundown)
            ],
            [(Paid { count: 0, micros: 300 }, 0); 3],
            "a request said adds its writing down to the step that reads it, and counts none"
        );
    }

    #[test]
    fn sound_cost() {
        assert_eq!((sound_micros(60), sound_micros(1), sound_micros(0), sound_micros(3600)), (3200, 53, 0, 192_000));
        assert_eq!(
            sound_micros(u64::MAX),
            u64::MAX / SECONDS_PER_MINUTE,
            "a count no answer could hold, the most there is"
        );
    }
}
