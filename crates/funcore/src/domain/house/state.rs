use super::cards::Card;
use super::{Access, Fault, Piece, Press, Standing};
use crate::net::call::Call;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

// How long after a look the next is due: while the cards show, otherwise awake, and after one that failed.
const SHOWN_S: u64 = 5;
const AWAKE_S: u64 = 20;
const RETRY_S: u64 = 60;
// How long the device sleeps between two looks.
const ASLEEP_S: u64 = 15 * 60;

/// An order of the owner's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Order {
    Keep(Piece),
    Forget,
    Press(Press),
}

/// What a look asks, in its order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Look {
    /// Where the device is not known there yet.
    pub registration: Option<Call>,
    pub cards: Call,
    pub entities: Vec<(String, Call)>,
}

/// What the thread does next, one job each.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Task {
    // Reads the kept connection.
    Read,
    // Takes a piece into the connection, which is written.
    Keep(Piece),
    Forget,
    Press(Call),
    Look(Box<Look>),
}

/// The thread's next step.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Next {
    Do(Task),
    // Sleeps until the board changes, for that long at most where it says so.
    Wait(Option<Duration>),
    End,
}

/// What a look found.
pub struct Found {
    pub cards: Vec<Card>,
    pub states: Vec<(String, String)>,
}

/// What the main loop is told.
#[derive(Default)]
pub struct Report {
    /// The connection as it is kept, where that changed.
    pub access: Option<Option<Access>>,
    pub(crate) standing: Option<Standing>,
    pub(crate) cards: Option<Vec<Card>>,
    pub(crate) states: Option<Vec<(String, String)>>,
    /// A card came that was not there before, or came anew.
    pub(crate) has_news: bool,
    /// Whether the piece handed over is kept.
    pub(crate) is_kept: Option<bool>,
    /// Why the last thing asked came to nothing, or that nothing did, where that changed.
    pub fault: Option<Option<Fault>>,
}

/// The state the thread and the main loop share.
#[derive(Default)]
pub struct State {
    access: Option<Access>,
    is_read: bool,
    is_closed: bool,
    is_registered: bool,
    is_busy: bool,
    orders: VecDeque<Order>,
    is_awake: bool,
    is_shown: bool,
    entities: Vec<String>,
    // When the next look is due by the boot clock, counted from the last.
    looked_s: Option<u64>,
    has_failed: bool,
    // The sleeping device's next look by UTC, and whether it is due and has the radio.
    alarm_s: Option<u64>,
    is_owed: bool,
    has_radio: bool,
    // When the newest card seen was put; none before the first look, whose cards are no news.
    newest_ms: Option<u64>,
    // The cards the screens were told last; none where they are to be told anew.
    cards: Option<Vec<Card>>,
    fault: Option<Fault>,
    report: Report,
}

impl State {
    /// Takes what the screens want at `utc_s`; true where the thread has to look anew at what is due.
    pub fn want(&mut self, is_awake: bool, entities: Option<Vec<String>>, utc_s: u64) -> bool {
        let (is_shown, entities) = (entities.is_some(), entities.unwrap_or_default());
        let has_changed = (self.is_awake, self.is_shown) != (is_awake, is_shown) || self.entities != entities;
        if is_awake {
            (self.alarm_s, self.is_owed, self.has_radio) = (None, false, false);
        } else if self.alarm_s.is_none() && self.is_ready() {
            self.alarm_s = Some(utc_s + ASLEEP_S);
        }
        (self.is_awake, self.is_shown, self.entities) = (is_awake, is_shown, entities);
        has_changed
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push_back(order);
    }

    /// Ends the thread.
    pub const fn close(&mut self) {
        self.is_closed = true;
    }

    fn is_ready(&self) -> bool {
        self.access.as_ref().is_some_and(Access::is_ready)
    }

    /// When the sleeping device is to be woken for a look, by UTC.
    pub const fn next_alarm_s(&self) -> Option<u64> {
        self.alarm_s
    }

    /// Takes the alarm at `utc_s`; a look is owed where it is due.
    pub fn take_alarm(&mut self, utc_s: u64) {
        if self.alarm_s.is_some_and(|alarm_s| utc_s >= alarm_s) {
            (self.alarm_s, self.is_owed) = (Some(utc_s + ASLEEP_S), true);
        }
    }

    /// Lets the owed look begin, the radio off its rest; true where the thread waits for it.
    pub const fn grant_radio(&mut self) -> bool {
        let is_news = self.is_owed && !self.has_radio;
        self.has_radio |= is_news;
        is_news
    }

    /// True while nothing is under way or owed, so that the device may suspend.
    pub fn is_off(&self) -> bool {
        !self.is_busy && !self.is_owed && self.orders.is_empty()
    }

    fn look(&self) -> Option<Look> {
        let access = self.access.as_ref()?;
        let entity = |id: &String| Some((id.clone(), access.entity(id)?));
        Some(Look {
            registration: if self.is_registered { None } else { access.registration() },
            cards: access.cards()?,
            entities: self.entities.iter().filter_map(entity).collect(),
        })
    }

    fn take_order(&mut self, order: Order) -> Option<Task> {
        match order {
            Order::Keep(piece) => Some(Task::Keep(piece)),
            Order::Forget => Some(Task::Forget),
            Order::Press(press) => self.access.as_ref()?.press(&press).map(Task::Press),
        }
    }

    fn next_task(&mut self, now_s: u64) -> Result<Task, Option<Duration>> {
        if !self.is_read {
            return Ok(Task::Read);
        }
        while let Some(order) = self.orders.pop_front() {
            if let Some(task) = self.take_order(order) {
                return Ok(task);
            }
        }
        let look = self.look().ok_or(None)?;
        if !self.is_awake {
            return if self.is_owed && self.has_radio { Ok(Task::Look(Box::new(look))) } else { Err(None) };
        }
        let period = match (self.has_failed, self.is_shown) {
            (true, _) => RETRY_S,
            (false, true) => SHOWN_S,
            (false, false) => AWAKE_S,
        };
        match self.looked_s.map_or(0, |looked_s| (looked_s + period).saturating_sub(now_s)) {
            0 => Ok(Task::Look(Box::new(look))),
            wait_s => Err(Some(Duration::from_secs(wait_s))),
        }
    }

    /// The thread's next step at `now_s` of the boot clock.
    pub fn next(&mut self, now_s: u64) -> Next {
        if self.is_closed {
            return Next::End;
        }
        match self.next_task(now_s) {
            Ok(task) => {
                self.is_busy = true;
                Next::Do(task)
            }
            Err(wait) => Next::Wait(wait),
        }
    }

    /// The connection as it is kept, for a piece to be taken in.
    pub fn access(&self) -> Option<Access> {
        self.access.clone()
    }

    fn set_access(&mut self, access: Option<Access>) {
        self.report.standing = Some(access.as_ref().map(Access::standing).unwrap_or_default());
        self.report.access = Some(access.clone());
        self.access = access;
        (self.is_read, self.is_registered, self.looked_s, self.newest_ms) = (true, false, None, None);
        (self.has_failed, self.is_busy) = (false, false);
        (self.cards, self.report.cards) = (None, Some(Vec::new()));
        self.set_fault(None);
    }

    fn set_fault(&mut self, fault: Option<Fault>) {
        if core::mem::replace(&mut self.fault, fault) != fault {
            self.report.fault = Some(fault);
        }
    }

    /// Ends the reading of what is kept.
    pub fn end_read(&mut self, access: Option<Access>) {
        self.set_access(access);
    }

    /// Ends the keeping of a piece, with the connection it made; none where it could not be written.
    pub fn end_keep(&mut self, access: Option<Access>) {
        self.is_busy = false;
        self.report.is_kept = Some(access.is_some());
        if access.is_some() {
            self.set_access(access);
        }
    }

    /// Ends the forgetting; one that failed leaves the connection.
    pub fn end_forget(&mut self, is_forgotten: bool) {
        self.is_busy = false;
        if is_forgotten {
            self.set_access(None);
        }
    }

    /// Ends a press; the cards are looked at anew at once, as an automation may have answered it.
    pub fn end_press(&mut self, result: Result<(), Fault>) {
        (self.is_busy, self.looked_s, self.has_failed) = (false, None, false);
        self.set_fault(result.err());
        // A card the press took away goes, and one taken away here before the press failed comes back.
        self.cards = None;
    }

    /// Ends a look at `now_s` of the boot clock.
    pub fn end_look(&mut self, result: Result<Found, Fault>, now_s: u64) {
        (self.is_busy, self.is_owed, self.has_radio, self.looked_s) = (false, false, false, Some(now_s));
        self.has_failed = result.is_err();
        self.set_fault(result.as_ref().err().copied());
        let Ok(Found { cards, states }) = result else {
            // Home Assistant may have forgotten the device meanwhile.
            self.is_registered = false;
            return;
        };
        self.is_registered = true;
        let newest_ms = cards.iter().map(|card| card.updated_ms).max().unwrap_or(0);
        self.report.has_news |= self.newest_ms.is_some_and(|seen_ms| newest_ms > seen_ms);
        self.newest_ms = Some(newest_ms.max(self.newest_ms.unwrap_or(0)));
        if self.cards.as_ref() != Some(&cards) {
            self.report.cards = Some(cards.clone());
            self.cards = Some(cards);
        }
        self.report.states = Some(states);
    }

    pub fn take_report(&mut self) -> Report {
        core::mem::take(&mut self.report)
    }
}

#[cfg(test)]
mod tests {
    use super::super::read_cards;
    use super::super::tests::access;
    use super::*;
    use alloc::format;

    fn found(updated_ms: u64) -> Result<Found, Fault> {
        let json = format!(r#"{{"cards": [{{"id": "a", "title": "A", "updated_at": {updated_ms}}}]}}"#);
        Ok(Found { cards: read_cards(json.as_bytes()).unwrap(), states: Vec::new() })
    }

    fn ready() -> State {
        let mut state = State::default();
        assert_eq!(state.next(0), Next::Do(Task::Read));
        state.end_read(Some(access()));
        state.want(true, None, 1_000);
        state
    }

    fn look(next: Next) -> Look {
        match next {
            Next::Do(Task::Look(look)) => *look,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nothing_asked_before_it_is_set_up() {
        let mut state = State::default();
        assert_eq!(state.next(0), Next::Do(Task::Read));
        assert!(!state.is_off());
        state.end_read(None);
        state.want(true, None, 0);
        assert_eq!((state.next(0), state.is_off()), (Next::Wait(None), true));
        assert_eq!(state.take_report().standing, Some(Standing::default()));
        state.want(false, None, 0);
        assert_eq!(state.next_alarm_s(), None, "a device without a connection sleeps on");
        state.close();
        assert_eq!(state.next(0), Next::End);
    }

    #[test]
    fn looks_in_time() {
        let mut state = ready();
        assert!(look(state.next(10)).registration.is_some(), "at once, making itself known");
        state.end_look(found(5), 10);
        assert_eq!(state.next(11), Next::Wait(Some(Duration::from_secs(AWAKE_S - 1))));
        assert!(
            state.want(true, Some(alloc::vec!["light.hall".into()]), 0)
                && !state.want(true, Some(alloc::vec!["light.hall".into()]), 0)
        );
        assert_eq!(state.next(11), Next::Wait(Some(Duration::from_secs(SHOWN_S - 1))));
        let shown = look(state.next(15));
        assert!(shown.registration.is_none() && shown.entities.len() == 1);
        state.end_look(Err(Fault::NoAnswer), 15);
        assert_eq!(state.next(16), Next::Wait(Some(Duration::from_secs(RETRY_S - 1))));
        assert_eq!(state.take_report().fault, Some(Some(Fault::NoAnswer)));
        assert!(look(state.next(75)).registration.is_some());
        state.end_look(found(5), 75);
        assert_eq!(state.take_report().fault, Some(None), "and the fault goes");
    }

    #[test]
    fn news_of_cards() {
        let mut state = ready();
        let mut told = |updated_ms| {
            state.end_look(found(updated_ms), 0);
            let report = state.take_report();
            (report.has_news, report.cards.is_some_and(|cards| !cards.is_empty()))
        };
        assert_eq!(told(5), (false, true), "what was there at the start is no news");
        assert_eq!(told(5), (false, false), "nor is the same again");
        assert_eq!(told(6), (true, true));
        assert_eq!(told(4), (false, true), "a newer one taken away is no news");
        assert_eq!(told(6), (false, true));
    }

    #[test]
    fn looks_asleep() {
        let mut state = ready();
        state.end_look(found(5), 0);
        state.want(false, None, 1_000);
        assert_eq!((state.next(9_000), state.is_off()), (Next::Wait(None), true), "asleep it asks nothing by itself");
        assert_eq!(state.next_alarm_s(), Some(1_000 + ASLEEP_S));
        state.take_alarm(1_000);
        assert!(state.is_off() && !state.grant_radio(), "too early, as where the clocks were set");
        state.take_alarm(1_000 + ASLEEP_S);
        assert!(!state.is_off() && state.next(9_000) == Next::Wait(None), "it waits for the radio");
        assert!(state.grant_radio() && !state.grant_radio());
        look(state.next(9_000));
        state.end_look(found(8), 9_001);
        assert!(state.is_off() && state.take_report().has_news);
        assert_eq!(state.next_alarm_s(), Some(1_000 + 2 * ASLEEP_S));
        state.want(true, None, 5_000);
        assert_eq!(state.next_alarm_s(), None);
    }

    #[test]
    fn orders() {
        let mut state = ready();
        state.end_look(found(5), 100);
        state.order(Order::Press(super::super::Panel::default().press_of_test()));
        assert!(matches!(state.next(100), Next::Do(Task::Press(_))));
        state.end_press(Ok(()));
        look(state.next(100));
        state.end_look(Ok(Found { cards: Vec::new(), states: Vec::new() }), 100);
        assert_eq!(state.take_report().cards, Some(Vec::new()), "the last card gone is told");
        state.order(Order::Keep(Piece::typed("other.example.org").unwrap()));
        assert!(matches!(state.next(100), Next::Do(Task::Keep(_))));
        state.end_keep(None);
        let report = state.take_report();
        assert_eq!(
            (report.is_kept, state.is_ready()),
            (Some(false), true),
            "what could not be written changes nothing"
        );
        state.order(Order::Forget);
        assert_eq!(state.next(100), Next::Do(Task::Forget));
        state.end_forget(true);
        let report = state.take_report();
        assert_eq!((report.standing, report.cards.map(|cards| cards.len())), (Some(Standing::default()), Some(0)));
        assert_eq!(state.next(100), Next::Wait(None));
    }
}
