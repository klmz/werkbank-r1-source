use super::Board;
use super::control::Call;
use super::entity::Change;
use super::plan::Plan;
use super::talk::{Answer, Talk};
use crate::codec::http::Target;
use crate::domain::house::{Access, Fault};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

// How long after a value was set the next of the same turn goes: often enough to be seen, seldom enough for a lamp to follow.
const SET_GAP_MS: u64 = 300;
// How long after a conversation that failed the next begins, by how many failed one after another.
const RETRIES_MS: [u64; 4] = [2_000, 5_000, 15_000, 60_000];
// A refused token stays refused, and Home Assistant bans who asks too often.
const REFUSED_MS: u64 = 10 * 60 * 1_000;

/// An order of the owner's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Order {
    // Shows the dashboard of that path from now on.
    Choose(String),
    Call(Call),
    // Sets a value of that entity, in place of one that waits still.
    Set(String, Call),
    // Has Home Assistant's own assistant do what these words ask.
    Say(String),
}

/// How the conversation with Home Assistant stands.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum Link {
    #[default]
    Off,
    Connecting,
    // The dashboard and its entities are as Home Assistant has them.
    Live,
    Failed(Fault),
}

/// The thread's next step.
#[derive(Debug)]
pub enum Next {
    // Reads the kept choice.
    Read,
    // Writes the path of the dashboard chosen.
    Keep(String),
    // Opens a WebSocket there and has the conversation on it.
    Talk(Target, Box<Talk>),
    // Sleeps until it is nudged, for that long at most where it says so.
    Wait(Option<Duration>),
    End,
}

/// What the main loop is told.
#[derive(Default)]
pub struct Report {
    pub(super) boards: Option<Vec<Board>>,
    pub(super) choice: Option<Option<String>>,
    pub(super) plan: Option<Plan>,
    pub(super) changes: Vec<Change>,
    pub(super) link: Option<Link>,
    // Home Assistant did not do what a press asked, or was not reached with it.
    pub(super) is_refused: bool,
    // One for each `Order::Say`, in their order.
    pub(super) answers: Vec<Answer>,
}

/// The state the thread and the main loop share.
#[derive(Default)]
pub struct State {
    access: Option<Access>,
    choice: Option<String>,
    is_read: bool,
    is_unkept: bool,
    is_wanted: bool,
    is_closed: bool,
    // The conversation is to end, as another connection was set.
    is_moved: bool,
    is_talking: bool,
    orders: VecDeque<Order>,
    // The last value of each entity being turned, and when one was sent last.
    sets: Vec<(String, Call)>,
    set_ms: Option<u64>,
    // How much of what was said the conversation has not answered yet.
    unanswered: usize,
    failures: usize,
    retry_ms: Option<u64>,
    link: Link,
    report: Report,
}

impl State {
    /// Takes the connection as it is kept now.
    pub fn set_access(&mut self, access: Option<Access>) {
        if self.access != access {
            self.access = access;
            (self.is_moved, self.failures, self.retry_ms) = (true, 0, None);
        }
    }

    /// Sets whether the dashboard shows; true where that is news.
    pub fn want(&mut self, is_wanted: bool) -> bool {
        let is_new = self.is_wanted != is_wanted;
        if is_new {
            (self.is_wanted, self.failures) = (is_wanted, 0);
            if self.link != Link::Failed(Fault::Refused) {
                self.retry_ms = None;
            }
        }
        is_new
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push_back(order);
    }

    /// Ends the thread.
    pub const fn close(&mut self) {
        self.is_closed = true;
    }

    /// True while no conversation goes on, so that the device may suspend.
    pub const fn is_off(&self) -> bool {
        !self.is_talking
    }

    const fn set_link(&mut self, link: Link) {
        self.link = link;
        self.report.link = Some(link);
    }

    fn choose(&mut self, path: String) {
        (self.choice, self.is_unkept) = (Some(path.clone()), true);
        self.report.choice = Some(Some(path));
        // What an earlier dashboard brought and was not taken yet is not this one's.
        (self.report.plan, self.report.changes) = (None, Vec::new());
    }

    // Takes the choices among the orders; the calls wait for a conversation.
    fn take_choice(&mut self) -> Option<String> {
        let mut chosen = None;
        self.orders.retain(|order| match order {
            Order::Choose(path) => {
                chosen = Some(path.clone());
                false
            }
            Order::Call(_) | Order::Set(..) | Order::Say(_) => true,
        });
        chosen
    }

    /// The path of a dashboard chosen and not kept yet, once.
    pub fn take_unkept(&mut self) -> Option<String> {
        let choice = self.choice.clone().filter(|_| self.is_unkept);
        self.is_unkept = false;
        choice
    }

    /// The thread's next step at `now_ms` of the boot clock.
    pub fn next(&mut self, now_ms: u64) -> Next {
        if self.is_closed {
            return Next::End;
        }
        if !self.is_read {
            return Next::Read;
        }
        if let Some(path) = self.take_choice() {
            self.choose(path);
        }
        if let Some(path) = self.take_unkept() {
            return Next::Keep(path);
        }
        self.is_moved = false;
        let Some((target, token)) = self.access.as_ref().and_then(Access::socket).filter(|_| self.is_wanted) else {
            self.drop_orders();
            if self.link != Link::Off {
                self.set_link(Link::Off);
            }
            return Next::Wait(None);
        };
        if let Some(wait_ms) = self.retry_ms.map(|retry_ms| retry_ms.saturating_sub(now_ms)).filter(|wait| *wait > 0) {
            self.drop_orders();
            return Next::Wait(Some(Duration::from_millis(wait_ms)));
        }
        self.is_talking = true;
        self.set_link(Link::Connecting);
        Next::Talk(target, Box::new(Talk::new(token, self.choice.clone(), now_ms)))
    }

    // Lets go of what cannot be sent: a press must not act long after it was made.
    fn drop_orders(&mut self) {
        let said = self.orders.iter().filter(|order| matches!(order, Order::Say(_))).count();
        self.report.answers.extend((0..said).map(|_| Answer::default()));
        self.report.is_refused |= self.orders.len() > said || !self.sets.is_empty();
        self.orders.clear();
        self.sets.clear();
    }

    /// Ends the reading of the kept choice.
    pub fn end_read(&mut self, choice: Option<String>) {
        self.is_read = true;
        if self.choice.is_none() {
            self.report.choice = Some(choice.clone());
            self.choice = choice;
        }
    }

    // The values turned that are due, and how long the others wait.
    fn send_sets(&mut self, talk: &mut Talk, now_ms: u64) -> Option<u64> {
        let due_ms = self.set_ms.map_or(0, |set_ms| (set_ms + SET_GAP_MS).saturating_sub(now_ms));
        if self.sets.is_empty() || due_ms > 0 {
            return (!self.sets.is_empty()).then_some(due_ms);
        }
        core::mem::take(&mut self.sets).iter().for_each(|(_, call)| talk.call(call));
        self.set_ms = Some(now_ms);
        None
    }

    /// Hands the conversation what the owner ordered, and the main loop what it brought; how long it may wait for more, none where it is to end.
    pub fn exchange(&mut self, talk: &mut Talk, now_ms: u64) -> Result<Option<Duration>, Fault> {
        if self.is_closed || !self.is_wanted || self.is_moved {
            return Ok(None);
        }
        if let Some(path) = self.take_choice() {
            talk.choose(&path);
            // What was said is answered whichever dashboard shows.
            let answers = talk.take_news().answers;
            self.unanswered -= answers.len();
            self.report.answers.extend(answers);
            self.choose(path);
        }
        let news = talk.take_news();
        if news.choice.is_some() {
            self.choice.clone_from(&news.choice);
            self.report.choice = Some(news.choice);
        }
        self.report.boards = news.boards.or(self.report.boards.take());
        self.report.plan = news.plan.or(self.report.plan.take());
        self.report.changes.extend(news.changes);
        self.report.is_refused |= news.is_refused;
        self.unanswered -= news.answers.len();
        self.report.answers.extend(news.answers);
        if news.is_live && self.link != Link::Live {
            self.failures = 0;
            self.set_link(Link::Live);
        }
        let mut wait_ms = talk.tick(now_ms)?;
        if talk.is_let_in() {
            while let Some(order) = self.orders.pop_front() {
                match order {
                    Order::Choose(_) => {}
                    Order::Call(call) => talk.call(&call),
                    Order::Set(entity, call) => {
                        self.sets.retain(|set| set.0 != entity);
                        self.sets.push((entity, call));
                    }
                    Order::Say(words) => {
                        self.unanswered += 1;
                        talk.say(words);
                    }
                }
            }
            wait_ms = self.send_sets(talk, now_ms).map_or(wait_ms, |set_ms| wait_ms.min(set_ms));
        }
        Ok(Some(Duration::from_millis(wait_ms)))
    }

    /// Ends the conversation, with why where it failed.
    pub fn end_talk(&mut self, result: Result<(), Fault>, now_ms: u64) {
        self.is_talking = false;
        let unanswered = core::mem::take(&mut self.unanswered);
        self.report.answers.extend((0..unanswered).map(|_| Answer::default()));
        self.drop_orders();
        let Err(fault) = result else {
            return self.set_link(Link::Off);
        };
        let wait_ms = match fault {
            Fault::Refused => REFUSED_MS,
            _ => RETRIES_MS[self.failures.min(RETRIES_MS.len() - 1)],
        };
        (self.failures, self.retry_ms) = (self.failures + 1, Some(now_ms + wait_ms));
        self.set_link(Link::Failed(fault));
    }

    pub fn take_report(&mut self) -> Report {
        core::mem::take(&mut self.report)
    }
}

#[cfg(test)]
mod tests {
    use super::super::talk::tests::BOARDS;
    use super::*;
    use crate::domain::house::tests::access;
    use alloc::vec;

    fn call(service: &str) -> Call {
        Call { domain: "light".into(), service: service.into(), data: None, target: None }
    }

    fn ready(choice: Option<&str>) -> State {
        let mut state = State::default();
        assert!(matches!(state.next(0), Next::Read));
        state.end_read(choice.map(String::from));
        state.set_access(Some(access()));
        assert!(state.want(true) && !state.want(true));
        state
    }

    fn talk(state: &mut State, now_ms: u64) -> Box<Talk> {
        match state.next(now_ms) {
            Next::Talk(target, talk) => {
                assert_eq!((target.host.as_str(), target.path.as_str()), ("ha.example.org", "/api/websocket"));
                talk
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn talks_only_while_shown() {
        let mut state = ready(None);
        state.want(false);
        assert!(matches!(state.next(0), Next::Wait(None)) && state.is_off());
        state.want(true);
        let mut talk = talk(&mut state, 0);
        assert!(!state.is_off() && state.take_report().link == Some(Link::Connecting));
        assert!(matches!(state.exchange(&mut talk, 0), Ok(Some(_))));
        state.want(false);
        assert_eq!(state.exchange(&mut talk, 0), Ok(None));
        state.end_talk(Ok(()), 0);
        assert!(state.is_off() && matches!(state.next(0), Next::Wait(None)));
        state.set_access(None);
        state.want(true);
        assert!(matches!(state.next(0), Next::Wait(None)), "without a connection there is nobody to talk to");
        state.close();
        assert!(matches!(state.next(0), Next::End));
    }

    #[test]
    fn orders_sent_in_time() {
        let mut state = ready(Some("r1-remote"));
        let mut talk = talk(&mut state, 0);
        state.order(Order::Call(call("toggle")));
        state.exchange(&mut talk, 0).unwrap();
        assert!(talk.take_frames().is_empty(), "a press waits until the device is let in");
        talk.take(r#"{"type":"auth_ok"}"#, 0).unwrap();
        talk.take_frames();
        state.exchange(&mut talk, 0).unwrap();
        assert_eq!(talk.take_frames().len(), 1);
        for (service, entity) in [("one", "light.a"), ("two", "light.a"), ("three", "light.b")] {
            state.order(Order::Set(entity.into(), call(service)));
        }
        state.exchange(&mut talk, 1_000).unwrap();
        let frames = talk.take_frames();
        assert!(frames.len() == 2 && frames[0].contains("two"), "the last value of each: {frames:?}");
        state.order(Order::Set("light.a".into(), call("four")));
        assert_eq!(state.exchange(&mut talk, 1_100), Ok(Some(Duration::from_millis(200))));
        assert!(talk.take_frames().is_empty());
        state.exchange(&mut talk, 1_300).unwrap();
        assert_eq!(talk.take_frames().len(), 1);
    }

    #[test]
    fn all_that_is_said_is_answered() {
        let mut state = ready(Some("r1-remote"));
        let mut talk = talk(&mut state, 0);
        talk.take(r#"{"type":"auth_ok"}"#, 0).unwrap();
        for words in ["one", "two"] {
            state.order(Order::Say(words.into()));
        }
        state.exchange(&mut talk, 0).unwrap();
        assert!(state.take_report().answers.is_empty() && !talk.take_frames().is_empty());
        state.order(Order::Say("three".into()));
        state.end_talk(Err(Fault::NoAnswer), 0);
        let report = state.take_report();
        assert_eq!(report.answers, vec![Answer::default(); 3], "what was sent, and what was not");
        assert!(!report.is_refused, "no press was lost");
        state.order(Order::Say("four".into()));
        state.next(100);
        assert_eq!(state.take_report().answers.len(), 1, "it is not done once Home Assistant is back");
    }

    #[test]
    fn failures_wait_longer() {
        let mut state = ready(None);
        talk(&mut state, 0);
        state.order(Order::Call(call("toggle")));
        state.end_talk(Err(Fault::NoAnswer), 0);
        let report = state.take_report();
        assert!(report.is_refused && report.link == Some(Link::Failed(Fault::NoAnswer)), "a press is not made later");
        assert!(matches!(state.next(500), Next::Wait(Some(wait)) if wait == Duration::from_millis(1_500)));
        talk(&mut state, 2_000);
        state.end_talk(Err(Fault::NoAnswer), 2_000);
        assert!(matches!(state.next(2_000), Next::Wait(Some(wait)) if wait == Duration::from_secs(5)));
        state.want(false);
        state.want(true);
        talk(&mut state, 2_000);
        state.end_talk(Err(Fault::Refused), 2_000);
        state.next(2_000);
        state.want(false);
        state.want(true);
        assert!(matches!(state.next(3_000), Next::Wait(Some(_))), "a refused token is not tried again at once");
        state.set_access(Some(access().with(crate::domain::house::Piece::parse("https://other.example.org").unwrap())));
        assert!(matches!(state.next(3_000), Next::Wait(None)), "the other server's token is missing");
    }

    #[test]
    fn choice_kept() {
        let mut state = ready(None);
        assert_eq!(state.take_report().choice, Some(None));
        let mut talk = talk(&mut state, 0);
        talk.take(r#"{"type":"auth_ok"}"#, 0).unwrap();
        talk.take(BOARDS, 0).unwrap();
        state.exchange(&mut talk, 0).unwrap();
        let report = state.take_report();
        assert_eq!(
            (report.choice, report.boards.map(|boards| boards.len())),
            (Some(Some("r1-remote".into())), Some(3))
        );
        assert_eq!(state.take_unkept(), None, "one found by itself is found again");
        state.order(Order::Choose("dashboard-cast".into()));
        talk.take_frames();
        state.exchange(&mut talk, 0).unwrap();
        assert!(talk.take_frames()[0].contains("dashboard-cast"));
        assert_eq!(state.take_unkept().as_deref(), Some("dashboard-cast"));
        assert_eq!((state.take_unkept(), state.take_report().choice), (None, Some(Some("dashboard-cast".into()))));
        state.end_talk(Ok(()), 0);
        state.order(Order::Choose(String::new()));
        assert!(matches!(state.next(0), Next::Keep(path) if path.is_empty()));
    }
}
