//! The translator's session with the live model over a WebSocket.

use super::models::VOICE;
use super::models::interpreter::{MODEL, RATE};
use super::money::cost_by_minute;
use crate::base::code::base64_onto;
use crate::base::json::{escape, items, number_at, text_at, value_at};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// What a minute costs each way, as the service names it.
const HEARD_MICROS_PER_MINUTE: u64 = 5_000;
const SPOKEN_MICROS_PER_MINUTE: u64 = 18_000;
// Thousandths of a dollar a million tokens: of text and of sound, in and out.
const TEXT_IN: u64 = 750;
const SOUND_IN: u64 = 3_000;
const TEXT_OUT: u64 = 4_500;
const SOUND_OUT: u64 = 12_000;
const RATE_UNIT: u64 = 1_000;
const TASK: &str = include_str!("../../assets/live/translator.txt");
const GREETING: &str = include_str!("../../assets/live/greeting.txt");
const SOUND_HEAD: &str = r#"{"realtimeInput":{"audio":{"mimeType":"audio/pcm;rate="#;
const SOUND_MIDDLE: &str = r#"","data":""#;
const SOUND_TAIL: &str = r#""}}}"#;

/// The message a session begins with: the model, its task and its voice, what is said both ways written down too, and the oldest of a long conversation let go of. The model is not cut short by a sound: while it speaks it is sent silence.
pub fn session_start() -> String {
    format!(
        r#"{{"setup":{{"model":"models/{MODEL}","generationConfig":{{"responseModalities":["AUDIO"],"speechConfig":{{"voiceConfig":{{"prebuiltVoiceConfig":{{"voiceName":"{VOICE}"}}}}}}}},"systemInstruction":{{"parts":[{{"text":"{}"}}]}},"realtimeInputConfig":{{"activityHandling":"NO_INTERRUPTION"}},"inputAudioTranscription":{{}},"outputAudioTranscription":{{}},"contextWindowCompression":{{"slidingWindow":{{}}}}}}}}"#,
        escape(TASK.trim())
    )
}

/// True for the message that says the session stands.
pub(crate) fn is_ready(message: &str) -> bool {
    value_at(message, &["setupComplete"]).is_some()
}

/// The message that has the model introduce itself, sent once the session stands.
pub fn greeting() -> String {
    format!(r#"{{"realtimeInput":{{"text":"{}"}}}}"#, escape(GREETING.trim()))
}

/// What a message says was used, in millionths of a dollar: a turn is paid for with all that was said before it.
pub(crate) fn usage_micros(message: &str) -> u64 {
    let cost = |details: &str, text: u64, sound: u64| {
        items(message, &["usageMetadata", details])
            .map(|part| {
                let tokens = number_at::<u64>(part, &["tokenCount"]).unwrap_or(0);
                let is_text = text_at(part, &["modality"]) == Some("TEXT");
                tokens.saturating_mul(if is_text { text } else { sound })
            })
            .fold(0, u64::saturating_add)
    };
    let (heard, said) =
        (cost("promptTokensDetails", TEXT_IN, SOUND_IN), cost("responseTokensDetails", TEXT_OUT, SOUND_OUT));
    heard.saturating_add(said).div_ceil(RATE_UNIT)
}

/// The least a session costs in millionths of a dollar that heard and spoke that many seconds.
pub(crate) const fn session_micros(heard: u64, spoken: u64) -> u64 {
    cost_by_minute(heard, HEARD_MICROS_PER_MINUTE).saturating_add(cost_by_minute(spoken, SPOKEN_MICROS_PER_MINUTE))
}

/// The messages that carry the microphone's sound, each written into what held the one before.
#[derive(Default)]
pub struct Uplink {
    bytes: Vec<u8>,
    message: String,
}

impl Uplink {
    /// The message for the next samples.
    pub fn encode(&mut self, samples: &[i16]) -> &str {
        self.bytes.clear();
        self.bytes.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        self.message.clear();
        self.message.push_str(SOUND_HEAD);
        self.message.push_str(&format!("{RATE}"));
        self.message.push_str(SOUND_MIDDLE);
        base64_onto(&self.bytes, &mut self.message);
        self.message.push_str(SOUND_TAIL);
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::json::unescape;
    use crate::base::time::SECONDS_PER_MINUTE;

    #[test]
    fn session_messages() {
        let start = session_start();
        assert!(
            start.starts_with(
                r#"{"setup":{"model":"models/gemini-live-1","generationConfig":{"responseModalities":["AUDIO"],"speechConfig":{"voiceConfig":{"prebuiltVoiceConfig":{"voiceName":"Sulafat"}}}},"systemInstruction":{"parts":[{"text":"INTERPRET ONLY. "#
            ),
            "{start}"
        );
        assert!(
            start.ends_with(
                r#""}]},"realtimeInputConfig":{"activityHandling":"NO_INTERRUPTION"},"inputAudioTranscription":{},"outputAudioTranscription":{},"contextWindowCompression":{"slidingWindow":{}}}}"#
            ),
            "{start}"
        );
        assert_eq!(
            text_at(&start, &["setup", "systemInstruction", "parts", "text"]).map(unescape).as_deref(),
            Some(TASK.trim())
        );
        assert!(
            TASK.contains("between two people who do not share a language") && TASK.contains("pocket device"),
            "the model knows where it runs and between whom"
        );
        assert!(
            TASK.contains("introduce themselves, each in their own language")
                && TASK.contains("The language the first of them speaks is one of the two languages"),
            "and takes its two languages from how the two introduce themselves"
        );
        assert!(
            TASK.contains("as a native speaker of it does") && TASK.contains("no trace of an accent"),
            "each of the two as its own speakers say it"
        );
        let greet = greeting();
        assert_eq!(text_at(&greet, &["realtimeInput", "text"]).map(unescape).as_deref(), Some(GREETING.trim()));
        assert!(
            GREETING.contains("introduce yourselves, one after the other, each in your own language"),
            "its first words ask the two for what tells it their languages"
        );
        assert!(!start.contains('\n') && !greet.contains('\n'), "nothing breaks out of its line");
        assert!(is_ready(r#"{"setupComplete":{}}"#) && !is_ready(r#"{"serverContent":{}}"#) && !is_ready("no"));
    }

    #[test]
    fn sound_up() {
        let mut uplink = Uplink::default();
        assert_eq!(
            uplink.encode(&[0, 1, -1, 256]),
            r#"{"realtimeInput":{"audio":{"mimeType":"audio/pcm;rate=24000","data":"AAABAP//AAE="}}}"#,
            "16 bits a sample, the low byte first"
        );
        let buffer = uplink.encode(&[0; 4]).as_ptr();
        assert_eq!(uplink.encode(&[7; 4]).as_ptr(), buffer, "the next message is written into what held the last");
    }

    #[test]
    fn costs() {
        let told = r#"{"serverContent":{"turnComplete":true},"usageMetadata":{"promptTokenCount":1500,"responseTokenCount":110,"promptTokensDetails":[{"modality":"TEXT","tokenCount":1000},{"modality":"AUDIO","tokenCount":500}],"responseTokensDetails":[{"modality":"AUDIO","tokenCount":100},{"modality":"TEXT","tokenCount":10}]}}"#;
        assert_eq!(usage_micros(told), 750 + 1_500 + 1_200 + 45, "each kind of token at its price");
        assert_eq!((usage_micros("{}"), usage_micros("no")), (0, 0));
        assert_eq!((session_micros(60, 0), session_micros(60, 60), session_micros(0, 0)), (5_000, 23_000, 0));
        assert_eq!(
            session_micros(u64::MAX, 0),
            u64::MAX / SECONDS_PER_MINUTE,
            "and the most there is for a count no session holds"
        );
    }
}
