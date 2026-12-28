use crate::base::time::NANOS_PER_SECOND;
use crate::domain::dictation::Said;
use crate::domain::remote::{Answer, Order};
use crate::domain::voice::{Bid, Phase};
use crate::ui::Ui;
use crate::ui::screen::Screen;
use crate::ui::screen::voice::{Voice, VoiceId};
use alloc::string::String;
use alloc::vec::Vec;

// How long an answer stands.
const ANSWER_NS: u64 = 10 * NANOS_PER_SECOND;

/// What is said to Home Assistant, and what became of it.
#[derive(Default)]
pub(in crate::ui) struct Speech {
    pub(in crate::ui) voice: Voice,
    bids: Vec<Bid>,
    // What was said last.
    pub(in crate::ui) words: String,
    // How much of what was said has no answer yet.
    unanswered: usize,
    // The last answer, since when.
    pub(in crate::ui) answer: Option<(Answer, u64)>,
}

impl Speech {
    // True from the end of what is said to its answer.
    pub(super) const fn is_under_way(&self) -> bool {
        self.unanswered > 0 || !self.voice.is_talking && !matches!(self.voice.phase, Phase::Idle | Phase::Failed(_))
    }

    pub(super) fn due(&self) -> Option<u64> {
        self.answer.as_ref().map(|(_, at_ns)| at_ns + ANSWER_NS)
    }
}

impl Ui {
    /// True while Home Assistant's page takes what is said.
    pub(in crate::ui) fn does_house_hear(&self) -> bool {
        self.is_touch() && self.screen == Some(Screen::Remote) && self.is_house_ready()
    }

    /// True while something may be said to Home Assistant, or what was said is still to be written down.
    pub fn is_house_talk_wanted(&self) -> bool {
        self.is_touch() && self.is_remote_wanted()
    }

    /// The bids of what is said to Home Assistant since this was last taken.
    pub fn take_house_bids(&mut self) -> Vec<Bid> {
        core::mem::take(&mut self.remote.speech.bids)
    }

    pub(in crate::ui) fn begin_house_talk(&mut self) {
        let speech = &mut self.remote.speech;
        speech.answer = None;
        speech.voice.listen(&mut speech.bids);
    }

    /// Ends what is said to Home Assistant, which does it where `is_sent`.
    pub(in crate::ui) fn end_house_talk(&mut self, is_sent: bool) {
        let speech = &mut self.remote.speech;
        if is_sent {
            speech.voice.send(&mut speech.bids);
        } else {
            speech.voice.discard(&mut speech.bids);
        }
    }

    /// Takes the phase of what is said to Home Assistant, and the words written down, which go there.
    #[must_use]
    pub fn take_house_said(&mut self, said: Said, now_ns: u64) -> bool {
        let has_words = !said.words.is_empty();
        for words in said.words {
            self.remote.speech.words.clone_from(&words);
            (self.remote.speech.unanswered, self.remote.speech.answer) = (self.remote.speech.unanswered + 1, None);
            self.remote.orders.push(Order::Say(words));
        }
        let is_waiting = said.phase == Phase::Idle && self.remote.speech.unanswered > 0;
        let phase = if is_waiting { Phase::Thinking } else { said.phase };
        let has_new_phase = self.take_phase(VoiceId::House, phase, now_ns);
        (has_new_phase || has_words) && self.does_front_show()
    }

    pub(super) fn take_house_answers(&mut self, answers: Vec<Answer>, now_ns: u64) {
        let speech = &mut self.remote.speech;
        speech.unanswered = speech.unanswered.saturating_sub(answers.len());
        let is_last = speech.unanswered == 0;
        if let Some(answer) = answers.into_iter().next_back().filter(|_| is_last) {
            speech.answer = Some((answer, now_ns));
            if speech.voice.phase == Phase::Thinking {
                self.take_phase(VoiceId::House, Phase::Idle, now_ns);
            }
        }
    }

    pub(super) fn tick_house_answer(&mut self, now_ns: u64) {
        if self.remote.speech.due().is_some_and(|due| now_ns >= due) {
            self.remote.speech.answer = None;
            self.motions.stir_at(now_ns);
        }
    }
}
