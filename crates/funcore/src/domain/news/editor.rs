//! The edition's schedule and the result of making one.

use super::state::EditionRequest;
use crate::ai::fault::Fault;
use crate::domain::cause::Cause;
use crate::domain::shelf::Shelf;
use alloc::format;
use alloc::string::String;

/// The file of the last day the thread tried unasked.
pub const TRIED_FILE: &str = "tried";

/// True while a news screen shows, so a due and incomplete edition is tried again.
pub fn is_wanted(shelf: Option<Shelf>) -> bool {
    shelf == Some(Shelf::News)
}

/// The next step of the editor's thread, each with the pass's request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Try(EditionRequest),
    // Sets the alarm.
    Arm(EditionRequest),
    Wait,
}

/// When the thread tries an edition unasked: at its start and at its alarm.
pub struct Schedule {
    is_starting: bool,
    due_s: Option<u64>,
    next: Step,
}

impl Default for Schedule {
    fn default() -> Schedule {
        Schedule { is_starting: true, due_s: None, next: Step::Wait }
    }
}

impl Schedule {
    fn is_due(&mut self, utc: u64) -> bool {
        let is_start = core::mem::take(&mut self.is_starting);
        is_start || self.due_s.is_some_and(|due_s| utc >= due_s)
    }

    /// Begins a pass with the thread's request, none where it can do nothing.
    pub fn begin_pass(&mut self, request: Option<EditionRequest>, utc: u64) {
        self.next = match request {
            Some(request) if request.should_try(self.is_due(utc)) => Step::Try(request),
            Some(request) => Step::Arm(request),
            None => Step::Wait,
        };
    }

    pub const fn next_step(&mut self) -> Step {
        let step = self.next;
        self.next = match step {
            Step::Try(request) => Step::Arm(request),
            Step::Arm(_) | Step::Wait => Step::Wait,
        };
        step
    }

    /// Sets the alarm's time; returns it if it changed, for the log.
    pub fn set_due(&mut self, next_s: Option<u64>) -> Option<u64> {
        let is_new = next_s != self.due_s;
        self.due_s = next_s;
        next_s.filter(|_| is_new)
    }
}

/// The result of making an edition.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EditionResult {
    pub kept_count: u32,
    pub cause: Option<Cause>,
}

impl EditionResult {
    /// Counts a rundown's outcome.
    pub fn add(&mut self, outcome: &Result<(), Fault>) {
        match outcome {
            Ok(()) => self.kept_count += 1,
            Err(fault) => self.add_fault(fault),
        }
    }

    /// Notes a failed rundown; the first cause stays.
    pub fn add_fault(&mut self, fault: &Fault) {
        self.cause = self.cause.or(Some(Cause::from_fault(fault, Cause::NotWritten)));
    }

    /// The log line of a making that took `ms`.
    pub fn to_made_line(&self, ms: u128) -> String {
        format!("news: {} rundowns kept, {ms} ms after the making began", self.kept_count)
    }
}

/// The tried file's text with the day's unasked try noted, none where it tells of that try already; another day's goes.
pub fn note_try(text: Option<&str>, day: &str) -> Option<String> {
    let is_tried = text.unwrap_or_default().lines().any(|line| line.trim() == day);
    (!is_tried).then(|| format!("{day}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::key::Service;
    use crate::ai::refusal::Refusal;

    #[test]
    fn wanted_on_news_shelf() {
        assert_eq!(
            [Some(Shelf::Notes), Some(Shelf::Talks), Some(Shelf::News), None].map(is_wanted),
            [false, false, true, false]
        );
    }

    #[test]
    fn due_at_start_and_alarm() {
        let mut schedule = Schedule::default();
        assert!(schedule.is_due(0) && !schedule.is_due(0));
        assert_eq!((schedule.set_due(Some(1000)), schedule.set_due(Some(1000))), (Some(1000), None));
        assert!(!schedule.is_due(999) && schedule.is_due(1000) && schedule.is_due(5000));
        assert_eq!((schedule.set_due(None), schedule.set_due(Some(2000))), (None, Some(2000)));
        assert!(!schedule.is_due(1999));
    }

    #[test]
    fn tried_file_notes() {
        let day = "20261013";
        assert_eq!(note_try(None, day).as_deref(), Some("20261013\n"));
        assert_eq!(
            [note_try(Some("20261013"), day), note_try(Some("20261013\n"), day)],
            [None, None],
            "tried, as an earlier firmware wrote it and as this one does"
        );
        assert_eq!(
            note_try(Some("20261012\n20261012 news\n"), day).as_deref(),
            Some("20261013\n"),
            "another day's lines go"
        );
    }

    #[test]
    fn pass_steps() {
        let edition = crate::domain::news::Edition::default();
        let unasked = EditionRequest { offset: 60, edition, is_forced: false, is_asked: false };
        let mut schedule = Schedule::default();
        schedule.begin_pass(None, 0);
        assert_eq!(schedule.next_step(), Step::Wait, "nothing is asked");
        assert!(schedule.is_starting, "and the start stands");
        schedule.begin_pass(Some(unasked), 0);
        assert_eq!(
            [schedule.next_step(), schedule.next_step(), schedule.next_step()],
            [Step::Try(unasked), Step::Arm(unasked), Step::Wait],
            "as it starts"
        );
        schedule.begin_pass(Some(unasked), 0);
        assert_eq!((schedule.next_step(), schedule.next_step()), (Step::Arm(unasked), Step::Wait), "not due");
        let asked = EditionRequest { is_asked: true, ..unasked };
        schedule.begin_pass(Some(asked), 0);
        assert_eq!(schedule.next_step(), Step::Try(asked));
    }

    #[test]
    fn made_line() {
        let result = EditionResult { kept_count: 1, cause: None };
        assert_eq!(result.to_made_line(7), "news: 1 rundowns kept, 7 ms after the making began");
    }

    #[test]
    fn result_counts_and_first_cause() {
        let mut result = EditionResult::default();
        result.add(&Ok(()));
        result.add(&Err(Fault::Offline("asleep".into())));
        result.add(&Err(Fault::NoKey(Service::Claude)));
        result.add_fault(&Fault::Temporary("gone".into()));
        assert_eq!(result, EditionResult { kept_count: 1, cause: Some(Cause::NoNetwork) });
        let refusal = Refusal { code: "server_error".into(), message: "Later.".into() };
        let mut busy = EditionResult::default();
        busy.add(&Err(Fault::from_refusal(Some(503), &refusal)));
        assert_eq!(busy.cause, Some(Cause::NotWritten));
    }
}
