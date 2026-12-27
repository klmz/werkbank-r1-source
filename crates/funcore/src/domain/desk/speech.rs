// The service that writes down what is said to a thread: ElevenLabs' Scribe, which tells the language by itself.

use crate::base::json::{text_at, unescape};
use crate::codec::form::{Form, content_type};
use crate::codec::http::{OK, POST, Target};
use crate::net::call::Call;
use crate::openai::fault::Fault;
use alloc::format;
use alloc::string::String;
use core::time::Duration;

const ADDRESS: &str = "https://api.elevenlabs.io/v1/speech-to-text";
const MODEL: &str = "scribe_v2";
const FILE_NAME: &str = "said.m4a";
const FILE_KIND: &str = "audio/mp4";
const FORM_SLACK: usize = 768;
const TOO_MANY_REQUESTS: u16 = 429;
// The service answers once the whole recording is written down.
const SILENCE: Duration = Duration::from_secs(30);
/// How a recording's log line begins.
pub const WORK_LINE: &str = "desk: the words said to werkbank";

/// The request to write down a recording, an MP4 file of AAC sound, with the owner's key; `boundary` parts the form.
pub fn speech_call(key: &str, boundary: &str, recording: &[u8]) -> Option<Call> {
    // Laughter and footsteps are no words, and nothing here reads when a word was said.
    let form = Form::new(boundary, recording.len() + FORM_SLACK)
        .text("model_id", MODEL)
        .text("tag_audio_events", "false")
        .text("timestamps_granularity", "none")
        .file("file", FILE_NAME, FILE_KIND, recording);
    let call = Call::new(POST, Target::parse(ADDRESS)?, ("xi-api-key", key.into()), form.end());
    Some(call.of_kind(content_type(boundary)).patient(SILENCE))
}

/// The words of the service's answer, empty where nothing was said, or why there are none.
pub fn parse_words(status: u16, body: &[u8]) -> Result<String, Fault> {
    if status != OK {
        // Its words may hold a part of the key: the status alone is told.
        let reason = format!("status {status} of the speech service");
        let is_temporary = status == TOO_MANY_REQUESTS || status >= 500;
        return Err(if is_temporary { Fault::Temporary(reason) } else { Fault::Refused(reason) });
    }
    let text = core::str::from_utf8(body).ok().and_then(|body| text_at(body, &["text"])).map(unescape);
    text.map(|text| text.trim().into()).ok_or_else(|| Fault::Temporary("no words in the answer".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_form() {
        let call = speech_call("sk_abc", "XYZ", b"m4a").unwrap();
        assert_eq!((call.target.host.as_str(), call.target.path.as_str()), ("api.elevenlabs.io", "/v1/speech-to-text"));
        assert_eq!(call.headers()[0], ("xi-api-key", "sk_abc"));
        assert_eq!(call.headers()[2].1, "multipart/form-data; boundary=XYZ");
        let body = String::from_utf8(call.body.clone()).unwrap();
        assert!(body.contains("name=\"model_id\"\r\n\r\nscribe_v2\r\n"));
        assert!(body.contains("filename=\"said.m4a\"\r\nContent-Type: audio/mp4\r\n\r\nm4a\r\n--XYZ--"));
        assert!(!call.may_reuse(), "a recording is paid for once");
    }

    #[test]
    fn answers() {
        let words = br#"{"language_code":"nld","text":" Goedemorgen, werkbank. ","words":[]}"#;
        assert_eq!(parse_words(200, words).as_deref(), Ok("Goedemorgen, werkbank."));
        assert_eq!(parse_words(200, br#"{"text":""}"#).as_deref(), Ok(""));
        let refused = br#"{"detail":{"status":"invalid_api_key","message":"Invalid API key sk_1"}}"#;
        assert_eq!(parse_words(401, refused), Err(Fault::Refused("status 401 of the speech service".into())));
        assert!(matches!(parse_words(429, b""), Err(Fault::Temporary(_))));
        assert!(matches!(parse_words(200, b"{}"), Err(Fault::Temporary(_))));
    }
}
