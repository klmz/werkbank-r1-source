use super::voice::{Voice, VoiceId};
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::dictation::Said;
use crate::domain::keyboard::{Order, Report, Stage, Standing};
use crate::domain::voice::Bid;
use crate::hw::bluetooth::keys::Key;
use crate::ui::Ui;
use crate::ui::touch::Column;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// What opens the form for feedback in HOFSTAD, the owner's game.
const FEEDBACK: Key = Key::Letter('b');
// How long the computer is kept behind a dark screen, which holds the device from its suspend.
pub(in crate::ui) const KEPT_NS: u64 = 30 * 60 * NANOS_PER_SECOND;

/// The computer the device is a keyboard of, and what is said for it.
#[derive(Default)]
pub(crate) struct Computer {
    // None until what is kept of it was read.
    pub(in crate::ui) standing: Option<Standing>,
    pub(in crate::ui) orders: Vec<Order>,
    pub(in crate::ui) voice: Voice,
    pub(in crate::ui) bids: Vec<Bid>,
    // It listens until a tap ends it, not as long as something is held.
    pub(in crate::ui) is_hands_free: bool,
    // What was said last, and whether it still waits to be typed.
    pub(in crate::ui) words: String,
    pub(in crate::ui) is_untyped: bool,
    // What was typed last ended in the middle of a text.
    is_within_text: bool,
    // Asleep, until when the computer is kept; none where it is not.
    pub(in crate::ui) kept_until_ns: Option<u64>,
}

impl Ui {
    pub(in crate::ui) fn computer_stage(&self) -> Stage {
        self.computer.standing.map_or(Stage::Off, |standing| standing.stage)
    }

    pub(in crate::ui) fn is_computer_paired(&self) -> bool {
        self.computer.standing.is_some_and(|standing| standing.is_paired)
    }

    /// True while the computer's page shows, or what was opened over it, and behind a dark screen as long as the computer is kept.
    pub fn is_keyboard_wanted(&self) -> bool {
        let is_up = self.is_awake() || self.computer.kept_until_ns.is_some();
        is_up && self.is_touch() && self.front_column() == Column::Computer
    }

    // Keeps the computer through a sleep that begins, where one is there or pairs.
    pub(in crate::ui) fn keep_computer(&mut self, now_ns: u64) {
        self.computer.kept_until_ns = Some(now_ns + KEPT_NS);
        self.let_go_kept(now_ns);
    }

    // Lets the computer go behind a dark screen once its time is over or it left.
    pub(in crate::ui) fn let_go_kept(&mut self, now_ns: u64) {
        let is_there = matches!(self.computer_stage(), Stage::Ready | Stage::Greeting | Stage::Pairing);
        self.computer.kept_until_ns = self.computer.kept_until_ns.filter(|until_ns| is_there && now_ns < *until_ns);
    }

    /// True while something may be said for the computer.
    pub fn is_dictation_wanted(&self) -> bool {
        self.is_awake() && self.is_keyboard_wanted() && self.is_computer_paired()
    }

    /// What the page asked of the keyboard since this was last asked.
    pub fn take_keyboard_orders(&mut self) -> Vec<Order> {
        core::mem::take(&mut self.computer.orders)
    }

    /// The bids of what is said for the computer since this was last taken.
    pub fn take_dictation_bids(&mut self) -> Vec<Bid> {
        core::mem::take(&mut self.computer.bids)
    }

    /// Takes how the keyboard stands; true if the screen changed.
    #[must_use]
    pub fn take_keyboard_report(&mut self, report: Report) -> bool {
        let has_changed = report.standing.is_some() && self.computer.standing != report.standing;
        if has_changed {
            self.computer.standing = report.standing;
        }
        has_changed && self.does_front_show()
    }

    /// Takes the phase of what is said for the computer, and the words written down, which are typed there.
    #[must_use]
    pub fn take_dictation(&mut self, said: Said, now_ns: u64) -> bool {
        let has_new_phase = self.take_phase(VoiceId::Computer, said.phase, now_ns);
        let has_words = !said.words.is_empty();
        for words in said.words {
            self.computer.words = words;
            self.type_words();
        }
        (has_new_phase || has_words) && self.does_front_show()
    }

    /// Types what was said last, where the computer takes it, else it waits for the owner.
    pub(in crate::ui) fn type_words(&mut self) {
        let is_ready = self.computer_stage() == Stage::Ready;
        self.computer.is_untyped = !is_ready;
        if is_ready {
            let words = &self.computer.words;
            let text = if self.computer.is_within_text { format!(" {words}") } else { words.clone() };
            self.computer.orders.push(Order::Type(text));
            self.computer.is_within_text = true;
        }
    }

    pub(in crate::ui) fn ask_keyboard(&mut self, order: Order) {
        if matches!(order, Order::Press(_)) {
            self.computer.is_within_text = false;
        }
        self.computer.orders.push(order);
    }

    /// Opens the form for feedback on the computer, and listens for what goes in it.
    pub(in crate::ui) fn begin_feedback(&mut self) {
        self.ask_keyboard(Order::Press(FEEDBACK));
        self.computer.is_hands_free = true;
        self.computer.voice.listen(&mut self.computer.bids);
    }

    pub(in crate::ui) fn let_go_computer(&mut self) {
        self.computer.is_hands_free = false;
        self.computer.voice.discard(&mut self.computer.bids);
    }
}
