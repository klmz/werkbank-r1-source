//! A text read aloud by the speech model, passage by passage.

use super::models::VOICE;
use super::models::reader::RATE;
use super::refusal::parse_refusal_bytes;
use crate::ai::fault::Fault;
use crate::base::json::{escape, items, number_at, text_at};
use crate::codec::http::OK;
use alloc::format;
use alloc::string::String;

/// How the model reads a text.
pub(crate) const STYLE: &str = include_str!("../../assets/aloud/reader.txt");
// Millionths of a dollar a token, as they are from 2027 on: the text costs less than one, which counts as one.
const TEXT_IN: u64 = 1;
const SOUND_OUT: u64 = 12;
const TOKENS_PER_SECOND: u64 = 25;

/// The request's body of a passage: its words, said in `style`, as a voice that streams.
pub fn request(style: &str, words: &str) -> String {
    format!(
        r#"{{"contents":[{{"role":"user","parts":[{{"text":"{}","speech_metadata":{{"style":"{}"}}}}]}}],"generationConfig":{{"responseModalities":["AUDIO"],"speechConfig":{{"voiceConfig":{{"voice":"{VOICE}"}}}}}}}}"#,
        escape(words.trim()),
        escape(style.trim())
    )
}

/// What a passage on its way brings.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum News {
    // An event of the answer's stream, as it came.
    Event(String),
    // The answer is whole, or why it is not.
    End(Result<(), Fault>),
}

/// Whether an answer that ended was one: its status, and the `body` of one that did not stream.
pub fn check_end(status: u16, body: &[u8]) -> Result<(), Fault> {
    if status == OK {
        return Ok(());
    }
    Err(match parse_refusal_bytes(body) {
        Some(refusal) => Fault::from_refusal(Some(status), &refusal),
        None => Fault::Temporary(format!("status {status} of the speech model")),
    })
}

// The pieces of voice an event brings, in base64.
pub(crate) fn pieces(event: &str) -> impl Iterator<Item = &str> {
    items(event, &["candidates", "content", "parts"]).filter_map(|part| text_at(part, &["inlineData", "data"]))
}

/// What a passage used: the tokens of its text and of its voice.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Usage {
    text: u64,
    sound: u64,
}

impl Usage {
    // Takes what an event counts, which is of the whole passage so far.
    pub(crate) fn take(&mut self, event: &str) {
        let count = |name: &str| number_at::<u64>(event, &["usageMetadata", name]).unwrap_or(0);
        self.text = self.text.max(count("promptTokenCount"));
        self.sound = self.sound.max(count("candidatesTokenCount"));
    }

    // With at least the tokens of the voice that came, which a passage let go of was not counted to the end for.
    pub(crate) fn at_least(self, samples: u64) -> Usage {
        let tokens = samples.saturating_mul(TOKENS_PER_SECOND).div_ceil(RATE as u64);
        Usage { sound: self.sound.max(tokens), ..self }
    }

    pub(crate) const fn micros(self) -> u64 {
        self.text.saturating_mul(TEXT_IN).saturating_add(self.sound.saturating_mul(SOUND_OUT))
    }

    pub(crate) fn to_log_text(self) -> String {
        format!(
            "{} tokens of text in, {} tokens of sound, {} millionths of a dollar",
            self.text,
            self.sound,
            self.micros()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::json::unescape;

    #[test]
    fn request_body() {
        let body = request(" Calm.\n", "He said \"no\".\nThen: 5 %. ");
        assert_eq!(
            body,
            r#"{"contents":[{"role":"user","parts":[{"text":"He said \"no\".\nThen: 5 %.","speech_metadata":{"style":"Calm."}}]}],"generationConfig":{"responseModalities":["AUDIO"],"speechConfig":{"voiceConfig":{"voice":"Sulafat"}}}}"#
        );
        assert_eq!(
            text_at(&body, &["contents", "parts", "text"]).map(unescape).as_deref(),
            Some("He said \"no\".\nThen: 5 %."),
            "the words alone are what is said"
        );
        assert!(STYLE.contains("news reader") && STYLE.contains("nothing added"));
    }

    #[test]
    fn ends() {
        assert_eq!(check_end(200, b""), Ok(()));
        let refusal = br#"{"error":{"code":400,"message":"No.","status":"INVALID_ARGUMENT"}}"#;
        assert_eq!(check_end(400, refusal), Err(Fault::Refused("status 400, INVALID_ARGUMENT: No.".into())));
        assert_eq!(check_end(502, b"<html>"), Err(Fault::Temporary("status 502 of the speech model".into())));
    }

    #[test]
    fn events() {
        let event = r#"{"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"audio/L16;codec=pcm;rate=24000","data":"AAAB"}},{"inlineData":{"data":"AA=="}}],"role":"model"}}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":50}}"#;
        assert_eq!(pieces(event).collect::<alloc::vec::Vec<_>>(), ["AAAB", "AA=="]);
        assert_eq!((pieces("{}").count(), pieces("no").count()), (0, 0));
        let mut usage = Usage::default();
        usage.take(event);
        usage.take(r#"{"candidates":[{"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":250}}"#);
        usage.take("{}");
        assert_eq!(usage, Usage { text: 12, sound: 250 }, "each count is of the whole so far");
        assert_eq!(usage.micros(), 3_012, "three tenths of a cent for ten seconds of voice");
        assert_eq!(usage.to_log_text(), "12 tokens of text in, 250 tokens of sound, 3012 millionths of a dollar");
        assert_eq!(
            [Usage::default().at_least(24_000), usage.at_least(24_000), Usage::default().at_least(0)],
            [Usage { text: 0, sound: 25 }, usage, Usage::default()],
            "what came is paid for, whether or not the service got to count it"
        );
    }
}
