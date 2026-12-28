use super::voice::{Voice, VoiceId};
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::dictation::Said;
use crate::domain::keyboard::{Order, Program, Programs, Report, Sequence, Stage, Standing};
use crate::domain::voice::Bid;
use crate::hw::bluetooth::keys::Chord;
use crate::ui::Ui;
use crate::ui::touch::Column;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// How long the computer is kept behind a dark screen, which holds the device from its suspend.
pub(in crate::ui) const KEPT_NS: u64 = 30 * 60 * NANOS_PER_SECOND;
// How long it may be away meanwhile: a connection that breaks is back in seconds.
pub(in crate::ui) const AWAY_NS: u64 = 3 * 60 * NANOS_PER_SECOND;
// How long what was said waits to be typed by itself, before the cursor may well stand elsewhere.
pub(in crate::ui) const LATE_NS: u64 = 30 * NANOS_PER_SECOND;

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
    // Since when a hold talks, when what comes before it is pressed: a press too short for one presses nothing.
    pub(in crate::ui) before_due_ns: Option<u64>,
    // Asleep, until when the computer is kept; none where it is not.
    pub(in crate::ui) kept_until_ns: Option<u64>,
    // Since when the one that is kept is away.
    away_ns: Option<u64>,
    // When the words were written down that still wait.
    said_ns: u64,
    // What comes before the words found no computer to be pressed on.
    is_before_owed: bool,
}

impl Ui {
    pub(in crate::ui) fn computer_stage(&self) -> Stage {
        self.computer.standing.as_ref().map_or(Stage::Off, |standing| standing.stage)
    }

    pub(in crate::ui) fn is_computer_paired(&self) -> bool {
        self.computer.standing.as_ref().is_some_and(|standing| standing.is_paired)
    }

    /// True while the computer's page shows, or what was opened over it, and behind a dark screen as long as the computer is kept.
    pub fn is_keyboard_wanted(&self) -> bool {
        let is_up = self.is_awake() || self.computer.kept_until_ns.is_some();
        is_up && self.is_touch() && self.front_column() == Column::Computer
    }

    // Keeps the computer through a sleep that begins, where one is there or pairs.
    pub(in crate::ui) fn keep_computer(&mut self, now_ns: u64) {
        self.computer.kept_until_ns = self.is_computer_there().then_some(now_ns + KEPT_NS);
        self.computer.away_ns = None;
    }

    fn is_computer_there(&self) -> bool {
        matches!(self.computer_stage(), Stage::Ready | Stage::Greeting | Stage::Pairing)
    }

    // Lets the computer go behind a dark screen once its time is over or it stays away.
    pub(in crate::ui) fn let_go_kept(&mut self, now_ns: u64) {
        let away_ns = if self.is_computer_there() { None } else { self.computer.away_ns.or(Some(now_ns)) };
        self.computer.away_ns = away_ns;
        let is_near = away_ns.is_none_or(|away_ns| now_ns < away_ns + AWAY_NS);
        self.computer.kept_until_ns = self.computer.kept_until_ns.filter(|until_ns| is_near && now_ns < *until_ns);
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
            (self.computer.words, self.computer.is_untyped, self.computer.said_ns) = (words, true, now_ns);
            self.type_words();
        }
        (has_new_phase || has_words) && self.does_front_show()
    }

    /// Types what was said last, where the computer takes it, else it waits for the owner.
    pub(in crate::ui) fn type_words(&mut self) {
        if self.computer_stage() == Stage::Ready {
            if core::mem::take(&mut self.computer.is_before_owed) {
                self.press_keys(|program| &program.before);
            }
            let is_new = core::mem::take(&mut self.computer.is_untyped);
            let words = &self.computer.words;
            let text = if self.computer.is_within_text { format!(" {words}") } else { words.clone() };
            self.computer.orders.push(Order::Type(text));
            self.computer.is_within_text = true;
            if is_new {
                self.press_keys(|program| &program.after);
            }
        }
    }

    /// Types what was said while the computer was away, once it is back soon enough.
    pub(in crate::ui) fn type_late(&mut self, now_ns: u64) {
        if self.computer.is_untyped && self.computer_stage() == Stage::Ready && now_ns < self.computer.said_ns + LATE_NS
        {
            self.type_words();
        }
    }

    /// The programs the owner types in.
    pub(in crate::ui) fn programs(&self) -> &Programs {
        static NONE: Programs = Programs::none();
        self.computer.standing.as_ref().map_or(&NONE, |standing| &standing.programs)
    }

    fn press_keys(&mut self, of: fn(&Program) -> &Sequence) {
        let chords: Vec<Chord> = self.programs().chosen().map_or(Vec::new(), |program| of(program).chords().collect());
        chords.into_iter().for_each(|chord| self.ask_keyboard(Order::Press(chord)));
    }

    /// Listens for as long as something is held, which is a hold from `due_ns` on.
    pub(in crate::ui) fn begin_computer_talk(&mut self, due_ns: u64, now_ns: u64) {
        self.computer.voice.listen(&mut self.computer.bids);
        self.computer.before_due_ns = Some(due_ns);
        self.press_before(now_ns);
    }

    /// Presses what comes before the words, once it is due.
    pub(in crate::ui) fn press_before(&mut self, now_ns: u64) {
        if self.computer.before_due_ns.take_if(|due_ns| now_ns >= *due_ns).is_some() {
            self.computer.is_before_owed = self.computer_stage() != Stage::Ready;
            if !self.computer.is_before_owed {
                self.press_keys(|program| &program.before);
            }
        }
    }

    pub(in crate::ui) fn ask_keyboard(&mut self, order: Order) {
        if matches!(order, Order::Press(_)) {
            self.computer.is_within_text = false;
        }
        self.computer.orders.push(order);
    }

    /// Listens until a tap ends it.
    pub(in crate::ui) fn begin_hands_free(&mut self, now_ns: u64) {
        self.computer.is_hands_free = true;
        self.begin_computer_talk(now_ns, now_ns);
    }

    pub(in crate::ui) fn let_go_computer(&mut self) {
        (self.computer.is_hands_free, self.computer.before_due_ns) = (false, None);
        self.computer.voice.discard(&mut self.computer.bids);
    }
}
