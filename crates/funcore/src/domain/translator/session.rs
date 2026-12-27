//! A translator session in its thread.

use super::{BlockKind, classify_block};
use crate::ai::fault::{Ending, Fault};
use crate::ai::live::{session_micros, usage_micros};
use crate::ai::models::interpreter;
use crate::ai::money::dollars;
use crate::ai::refusal::parse_refusal;
use crate::ai::voice::Downlink;
use crate::base::json::{items, text_at, unescape, value_at};
use crate::base::time::span_of;
use crate::codec::aac;
use crate::domain::voice::Phase;
use crate::hw::sound::{card, fill, peak};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

const PIECE_SAMPLES: usize = 2 * aac::FRAME;
/// The service's time to take each send while a session stands.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(3);
const NETWORK_GONE: &str = "the network is gone";
/// The log line of a session whose network went.
pub const GONE_LINE: &str = "translator: the network is gone";

/// The ending of a session whose network went.
pub fn to_network_gone() -> Ending {
    Ending::Failed(Fault::Offline(NETWORK_GONE.into()))
}

/// The log line of a session that stands.
pub fn to_stood_line(round: u32, ms: u128) -> String {
    format!("translator: session {round} stands after {ms} ms")
}

/// The log line of a session that did not open in `ms`.
pub fn to_no_session_line(ms: u128, fault: &Fault) -> String {
    format!("translator: no session after {ms} ms: {fault}")
}

/// The log line of a session's cost and remarks.
pub fn to_session_line(round: u32, seconds: u64, micros: u64, remarks: usize) -> String {
    format!("translator: session {round}: {seconds} s for {}, {remarks} remarks", dollars(micros))
}

/// The log line of a stored conversation.
pub fn to_kept_line(stem: &str) -> String {
    format!("translator: the conversation is kept as {stem}")
}

/// What the thread does on a message of the service's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    // The voice taken goes to the speaker.
    PlayVoice,
    // More of what the model heard.
    AddSource(String),
    // More of what the model said.
    AddTranslation(String),
    // The model has said what it had to say.
    EndReply,
    End(Ending),
}

#[derive(Default)]
struct Counts {
    sent_samples: u64,
    silenced_samples: u64,
    loudest_sample: u16,
    messages: u64,
    max_queued_samples: usize,
}

/// The speaker's counts of a session, for the log.
#[derive(Clone, Copy, Default)]
pub struct Playout {
    voice_samples: u64,
    empty_samples: u64,
    silence_peak: u32,
}

/// The sound queues and the speaker's counts.
#[derive(Default)]
pub struct Lanes {
    pub up: VecDeque<i16>,
    pub down: VecDeque<i16>,
    pub echo_until_ns: u64,
    pub playout: Playout,
}

impl Lanes {
    /// Fills a speaker block at `now_ns`, with `pending` samples before it.
    pub fn fill_block(&mut self, block: &mut [i16], pending: usize, now_ns: u64) {
        fill(block, &mut self.down);
        match classify_block(block, pending) {
            BlockKind::Voice(echo) => {
                self.echo_until_ns = now_ns + echo.as_nanos() as u64;
                self.playout.voice_samples += block.len() as u64;
            }
            BlockKind::Empty => self.playout.empty_samples += block.len() as u64,
            BlockKind::Silence(loudest) => {
                self.playout.silence_peak = self.playout.silence_peak.max(u32::from(loudest));
            }
        }
    }
}

/// A session that stands.
#[derive(Default)]
pub struct Session {
    piece: Vec<i16>,
    is_echoing: bool,
    was_echoing: bool,
    downlink: Downlink,
    counted_micros: u64,
    counts: Counts,
}

impl Session {
    /// Sets whether the model's voice sounds at `now_ns`.
    pub fn set_echo(&mut self, now_ns: u64, echo_until_ns: u64) {
        self.is_echoing = now_ns < echo_until_ns;
    }

    /// Takes the next piece to send, silent while the voice sounds; false while less than a piece waits.
    pub fn take_piece(&mut self, queue: &mut VecDeque<i16>) -> bool {
        if queue.len() < PIECE_SAMPLES {
            return false;
        }
        let is_silent = self.is_echoing;
        self.piece.clear();
        self.piece.extend(queue.drain(..PIECE_SAMPLES).map(|sample| if is_silent { 0 } else { sample }));
        true
    }

    /// The last piece to send.
    pub fn piece(&self) -> &[i16] {
        &self.piece
    }

    /// Counts the last piece as sent.
    pub fn count_piece(&mut self) {
        let samples = self.piece.len() as u64;
        self.counts.sent_samples += samples;
        if self.is_echoing {
            self.counts.silenced_samples += samples;
        } else {
            self.counts.loudest_sample = self.counts.loudest_sample.max(peak(&self.piece));
        }
    }

    /// The new phase where the voice began or stopped sounding.
    pub fn take_phase_change(&mut self) -> Option<Phase> {
        let has_turned = self.was_echoing != self.is_echoing;
        self.was_echoing = self.is_echoing;
        has_turned.then_some(if self.is_echoing { Phase::Speaking } else { Phase::Listening })
    }

    /// What to do on a message, none meaning the service closed the socket, with its log line.
    pub fn take_message(&mut self, message: Option<&str>) -> (Vec<Action>, Option<String>) {
        let Some(message) = message else {
            return (Vec::from([Action::End(Ending::Done)]), Some("translator: the service ended the session".into()));
        };
        self.counts.messages += 1;
        self.counted_micros = self.counted_micros.saturating_add(usage_micros(message));
        self.downlink.clear_voice();
        let mut actions = Vec::new();
        let words = |name: &str| {
            text_at(message, &["serverContent", name, "text"]).map(unescape).filter(|words| !words.is_empty())
        };
        // What was heard goes before what is said of it, whatever their order in the message.
        actions.extend(words("inputTranscription").map(Action::AddSource));
        actions.extend(words("outputTranscription").map(Action::AddTranslation));
        for part in items(message, &["serverContent", "modelTurn", "parts"]) {
            if let Some(piece) = text_at(part, &["inlineData", "data"]) {
                self.downlink.take(piece);
            }
        }
        if !self.downlink.voice().is_empty() {
            actions.push(Action::PlayVoice);
        }
        if value_at(message, &["serverContent", "turnComplete"]) == Some("true") {
            actions.push(Action::EndReply);
        }
        let line = match text_at(message, &["goAway", "timeLeft"]) {
            Some(left) => Some(format!("translator: the service ends the session in {left}")),
            None => parse_refusal(message)
                .filter(|_| value_at(message, &["serverContent"]).is_none())
                .map(|refusal| format!("translator: the service says {}", refusal.to_log_line(None))),
        };
        (actions, line)
    }

    /// Queues the last message's voice for the speaker.
    pub fn queue_voice(&mut self, lane: &mut VecDeque<i16>) {
        self.counts.max_queued_samples = self.counts.max_queued_samples.max(lane.len());
        lane.extend(self.downlink.voice());
    }

    /// The session's last log lines, the seconds it heard and what it cost in millionths of a dollar: what the service counted, and at the least what so much sound costs.
    pub fn finish(&self, round: u32, duration: Duration, playout: Playout) -> ([String; 2], (u64, u64)) {
        let counts = &self.counts;
        let model_s = |samples| span_of(samples, interpreter::RATE).as_secs();
        let card_span = |samples| span_of(samples, card::RATE);
        let lines = [
            format!(
                "translator: session {round} over after {} s: {} s of the microphone went up, {} s of that as silence while the voice sounded, the largest sample of the rest {} of 32768",
                duration.as_secs(),
                model_s(counts.sent_samples),
                model_s(counts.silenced_samples),
                counts.loudest_sample
            ),
            format!(
                "translator: {} s of sound came down in {} messages; the speaker played {} s of the model's voice, {} s of nothing at all, and the rest no larger than {} of 32768; the most that waited to be played was {} ms",
                model_s(self.downlink.model_samples()),
                counts.messages,
                card_span(playout.voice_samples).as_secs(),
                card_span(playout.empty_samples).as_secs(),
                playout.silence_peak,
                card_span(counts.max_queued_samples as u64).as_millis()
            ),
        ];
        let heard = model_s(counts.sent_samples);
        let least = session_micros(heard, model_s(self.downlink.model_samples()));
        (lines, (heard, self.counted_micros.max(least)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn playout(voice_samples: u64, empty_samples: u64, silence_peak: u32) -> Playout {
        Playout { voice_samples, empty_samples, silence_peak }
    }

    #[test]
    fn lines_of_a_session() {
        assert_eq!(to_stood_line(3, 7), "translator: session 3 stands after 7 ms");
        assert_eq!(
            to_no_session_line(7, &Fault::Temporary("refused".into())),
            "translator: no session after 7 ms: refused"
        );
        assert_eq!(to_session_line(3, 60, 50_000, 9), "translator: session 3: 60 s for $0.05, 9 remarks");
        assert_eq!(to_kept_line("t"), "translator: the conversation is kept as t");
        assert_eq!(to_network_gone(), Ending::Failed(Fault::Offline("the network is gone".into())));
    }

    #[test]
    fn finish_lines() {
        let session = Session {
            counts: Counts {
                sent_samples: 90 * 24_000,
                silenced_samples: 30 * 24_000,
                loudest_sample: 9000,
                messages: 812,
                max_queued_samples: 72_000,
            },
            counted_micros: 94_000,
            ..Session::default()
        };
        assert_eq!(
            session.finish(3, Duration::from_secs(95), playout(33 * 48_000, 2 * 48_000, 12)),
            (
                [
                    "translator: session 3 over after 95 s: 90 s of the microphone went up, 30 s of that as silence while the voice sounded, the largest sample of the rest 9000 of 32768".into(),
                    "translator: 0 s of sound came down in 812 messages; the speaker played 33 s of the model's voice, 2 s of nothing at all, and the rest no larger than 12 of 32768; the most that waited to be played was 1500 ms".into()
                ],
                (90, 94_000)
            )
        );
    }

    #[test]
    fn speaker_blocks() {
        use crate::hw::sound::PEAK_FLOOR;
        let (loud, second) = (PEAK_FLOOR as i16, card::RATE as usize);
        let mut lanes = Lanes::default();
        lanes.down.extend([loud; 3]);
        let mut block = [9i16; 4];
        lanes.fill_block(&mut block, second - 4, 1_000);
        assert_eq!(block, [loud, loud, loud, 0], "filled from what waits, with silence past it");
        let echo_until_ns = 1_000 + (Duration::from_secs(1) + super::super::ECHO).as_nanos() as u64;
        assert_eq!(
            (lanes.echo_until_ns, lanes.playout.voice_samples),
            (echo_until_ns, 4),
            "the model's voice sounds until what waits before the block and the block are played, and a moment after"
        );
        lanes.fill_block(&mut block, 0, 2_000);
        assert_eq!((block, lanes.playout.empty_samples), ([0; 4], 4), "nothing waits: a block of nothing at all");
        lanes.down.extend([loud - 1, -3]);
        lanes.fill_block(&mut block, 0, 3_000);
        assert_eq!(
            (lanes.playout.silence_peak, lanes.playout.voice_samples, lanes.playout.empty_samples, lanes.echo_until_ns),
            (PEAK_FLOOR - 1, 4, 4, echo_until_ns),
            "the service's silence counts its peak alone, and moves the echo no further"
        );
    }

    #[test]
    fn echo_silences_uplink() {
        let mut session = Session::default();
        let mut queue: VecDeque<i16> = (0..PIECE_SAMPLES as i16 * 2 + 5).map(|at| at % 100 - 50).collect();
        session.set_echo(100, 50);
        assert!(session.take_piece(&mut queue));
        assert!(session.piece().len() == PIECE_SAMPLES && session.piece()[1] == -49);
        session.count_piece();
        assert_eq!(session.take_phase_change(), None);
        session.set_echo(100, 200);
        assert!(session.take_piece(&mut queue) && session.piece().iter().all(|&at| at == 0));
        session.count_piece();
        assert_eq!((session.take_phase_change(), session.take_phase_change()), (Some(Phase::Speaking), None));
        assert!(!session.take_piece(&mut queue) && queue.len() == 5);
        session.set_echo(300, 200);
        assert_eq!(session.take_phase_change(), Some(Phase::Listening));
        assert_eq!(
            (session.counts.sent_samples, session.counts.silenced_samples, session.counts.loudest_sample),
            (2 * PIECE_SAMPLES as u64, PIECE_SAMPLES as u64, 50)
        );
    }

    #[test]
    fn message_actions_and_cost() {
        let mut session = Session::default();
        session.take_piece(&mut VecDeque::from([0; PIECE_SAMPLES]));
        session.count_piece();
        let message = r#"{"serverContent":{"outputTranscription":{"text":"Where is"},"inputTranscription":{"text":"Wo ist \"der\"","languageCode":"de"},"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AAAB"}},{"inlineData":{"data":"AAABAA=="}},{"inlineData":{"data":"AAABAA=="}}]}}}"#;
        assert_eq!(
            session.take_message(Some(message)),
            (
                vec![
                    Action::AddSource("Wo ist \"der\"".into()),
                    Action::AddTranslation("Where is".into()),
                    Action::PlayVoice
                ],
                None
            ),
            "what was heard first, and what is no whole sample passed over"
        );
        let mut lane = VecDeque::from([9i16; 3]);
        session.queue_voice(&mut lane);
        assert_eq!(lane.len(), 3 + 2 * 4, "each piece of a message is played");
        let end = r#"{"serverContent":{"turnComplete":true}}"#;
        assert_eq!(session.take_message(Some(end)), (vec![Action::EndReply], None));
        for silent in
            [r#"{"serverContent":{"generationComplete":true}}"#, r#"{"sessionResumptionUpdate":{}}"#, "not json"]
        {
            assert_eq!(session.take_message(Some(silent)), (Vec::new(), None));
        }
        session.queue_voice(&mut lane);
        assert_eq!(lane.len(), 3 + 2 * 4, "and once");
        assert_eq!(
            session.take_message(Some(r#"{"goAway":{"timeLeft":"50s"}}"#)).1.as_deref(),
            Some("translator: the service ends the session in 50s")
        );
        assert_eq!(
            session.take_message(Some(r#"{"error":{"code":"invalid_value","message":"No."}}"#)),
            (Vec::new(), Some("translator: the service says invalid_value: No.".into()))
        );
        let told = r#"{"usageMetadata":{"responseTokensDetails":[{"modality":"AUDIO","tokenCount":100}]}}"#;
        session.take_message(Some(told));
        session.take_message(Some(told));
        assert_eq!(session.take_message(None).0, [Action::End(Ending::Done)]);
        assert_eq!(session.finish(4, Duration::ZERO, playout(1, 2, 3)).1, (0, 2_400), "each turn is paid for");
        let uncounted =
            Session { counts: Counts { sent_samples: 60 * 24_000, ..Counts::default() }, ..Session::default() };
        assert_eq!(
            uncounted.finish(1, Duration::ZERO, Playout::default()).1,
            (60, 5_000),
            "a session the service counted nothing of costs what so much sound does"
        );
    }
}
