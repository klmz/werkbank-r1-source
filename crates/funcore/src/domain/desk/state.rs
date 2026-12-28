use super::{
    Access, Ask, Contents, Fault, Message, Pairing, Place, Progress, Project, Proposal, Standing, read_contents,
    read_messages, read_progress, read_projects, read_proposal,
};
use crate::net::call::Call;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

// How long after a look the next is due: on a thread, where an answer comes, on a list, and after one that failed.
const THREAD_S: u64 = 4;
const LIST_S: u64 = 20;
const RETRY_S: u64 = 30;
// How old what stands in a project may grow while nothing new waits there.
const STALE_S: u64 = 300;

/// An order of the owner's.
#[derive(Clone, PartialEq, Eq)]
pub enum Order {
    Keep(Pairing),
    Forget,
    Say { project: String, thread: u64, text: String },
    Approve { project: String, id: u64, revision: u64, pin: String },
}

/// What a look asks, in its order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Look {
    pub place: Place,
    pub calls: Vec<Call>,
}

/// What the thread does next, one job each.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Task {
    // Reads what is kept.
    Read,
    Keep(Pairing),
    Forget,
    Say(Call),
    Approve(Call),
    Look(Look),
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
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Found {
    pub(super) place: Place,
    pub(super) content: Content,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Content {
    Projects(Vec<Project>),
    Project(Contents),
    // The messages newer than those told before; all of them where `is_whole`.
    Messages { is_whole: bool, messages: Vec<Message>, progress: Progress },
    Proposal(Proposal),
}

impl Look {
    /// Reads the answers of its calls, in their order.
    pub fn read(&self, answers: &[Vec<u8>]) -> Option<Found> {
        let text = |at: usize| core::str::from_utf8(answers.get(at)?).ok();
        let content = match &self.place {
            Place::Projects | Place::Everything => Content::Projects(read_projects(text(0)?)?),
            Place::Project(_) => Content::Project(read_contents(text(0)?, text(1)?)?),
            Place::Thread { .. } => {
                let (messages, progress) = (read_messages(text(0)?)?, read_progress(text(0)?));
                Content::Messages { is_whole: false, messages, progress }
            }
            Place::Proposal { .. } => Content::Proposal(read_proposal(text(0)?)?),
        };
        Some(Found { place: self.place.clone(), content })
    }
}

// The projects read one at a time, for the lists that span them all.
#[derive(Default)]
struct Round {
    due: VecDeque<(String, u64)>,
    // What waited in each when it was read, and when that was.
    read: Vec<(String, u64, u64)>,
}

impl Round {
    fn plan(&mut self, projects: &[Project], now_s: u64) {
        self.read.retain(|(id, ..)| projects.iter().any(|project| project.id == *id));
        let is_due = |project: &&Project| {
            let read = self.read.iter().find(|(id, ..)| *id == project.id);
            read.is_none_or(|(_, waited, at_s)| *waited != project.reviews || now_s >= at_s + STALE_S)
        };
        let mut due: Vec<_> =
            projects.iter().filter(is_due).map(|project| (project.id.clone(), project.reviews)).collect();
        // What waits for the owner comes first.
        due.sort_by_key(|(_, reviews)| *reviews == 0);
        self.due = due.into();
    }

    fn end(&mut self, now_s: u64) {
        if let Some((id, reviews)) = self.due.pop_front() {
            self.read.retain(|(known, ..)| *known != id);
            self.read.push((id, reviews, now_s));
        }
    }
}

/// What the main loop is told.
#[derive(Default)]
pub struct Report {
    pub(crate) standing: Option<Standing>,
    pub(crate) found: Vec<Found>,
    /// What keeping the piece handed over came to.
    pub(crate) kept: Option<Result<(), Fault>>,
    /// What saying the oldest message not yet answered came to.
    pub(crate) said: Vec<Result<(), Fault>>,
    pub(crate) approved: Option<Result<(), Fault>>,
    /// Why the last look came to nothing, or that it did not, where that changed.
    pub(crate) fault: Option<Option<Fault>>,
}

/// The state the thread and the main loop share.
#[derive(Default)]
pub struct State {
    access: Access,
    is_read: bool,
    is_closed: bool,
    is_busy: bool,
    orders: VecDeque<Order>,
    // What shows of werkbank while the device is awake: nothing else is asked for.
    place: Option<Place>,
    // When the last look at it was, by the boot clock.
    looked_s: Option<u64>,
    has_failed: bool,
    // The newest message told of the thread that shows.
    newest: u64,
    round: Round,
    fault: Option<Fault>,
    report: Report,
}

impl State {
    /// Takes what of werkbank shows; true where that is news.
    pub fn want(&mut self, place: Option<Place>) -> bool {
        if self.place == place {
            return false;
        }
        (self.place, self.looked_s, self.has_failed, self.newest) = (place, None, false, 0);
        true
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push_back(order);
    }

    /// Ends the thread.
    pub const fn close(&mut self) {
        self.is_closed = true;
    }

    /// True while nothing is under way or ordered, so that the device may suspend.
    pub fn is_off(&self) -> bool {
        !self.is_busy && self.orders.is_empty()
    }

    // What is looked at next: of every project, the first that is due.
    fn target(&self) -> Option<Place> {
        match self.place.as_ref()? {
            Place::Everything => {
                Some(self.round.due.front().map_or(Place::Projects, |(id, _)| Place::Project(id.clone())))
            }
            place => Some(place.clone()),
        }
    }

    fn look(&self) -> Option<Look> {
        let place = self.target()?;
        let asks = match &place {
            Place::Projects | Place::Everything => alloc::vec![Ask::Projects],
            Place::Project(id) => alloc::vec![Ask::Board(id.clone()), Ask::Threads(id.clone())],
            Place::Thread { project, thread } => {
                alloc::vec![Ask::Messages { project: project.clone(), thread: *thread, after: self.newest }]
            }
            Place::Proposal { project, id } => alloc::vec![Ask::Proposal { project: project.clone(), id: *id }],
        };
        let calls = asks.iter().map(|ask| self.access.call(ask)).collect::<Option<Vec<Call>>>()?;
        Some(Look { place, calls })
    }

    fn take_order(&mut self, order: Order) -> Option<Task> {
        match order {
            Order::Keep(piece) => Some(Task::Keep(piece)),
            Order::Forget => Some(Task::Forget),
            Order::Say { project, thread, text } => {
                self.access.call(&Ask::Say { project, thread, text }).map(Task::Say)
            }
            Order::Approve { project, id, revision, pin } => {
                self.access.call(&Ask::Approve { project, id, revision, pin }).map(Task::Approve)
            }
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
        let period = match (&look.place, self.has_failed) {
            (_, true) => RETRY_S,
            // A proposal is read as it was opened: an approval is of the revision that was read.
            (Place::Proposal { .. }, false) if self.looked_s.is_some() => return Err(None),
            (Place::Thread { .. }, false) => THREAD_S,
            (Place::Project(_), false) if self.place == Some(Place::Everything) => 0,
            _ => LIST_S,
        };
        match self.looked_s.map_or(0, |looked_s| (looked_s + period).saturating_sub(now_s)) {
            0 => Ok(Task::Look(look)),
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

    fn set_access(&mut self, access: Access) {
        self.report.standing = Some(access.standing());
        (self.access, self.is_read, self.looked_s, self.has_failed) = (access, true, None, false);
        self.round = Round::default();
        self.set_fault(None);
    }

    fn set_fault(&mut self, fault: Option<Fault>) {
        if self.fault != fault {
            self.fault.clone_from(&fault);
            self.report.fault = Some(fault);
        }
    }

    /// Ends the reading of what is kept.
    pub fn end_read(&mut self, access: Access) {
        self.is_busy = false;
        self.set_access(access);
    }

    /// Ends the keeping of a piece, with what is kept now.
    pub fn end_keep(&mut self, result: Result<Access, Fault>) {
        self.is_busy = false;
        self.report.kept = Some(result.map(|access| self.set_access(access)));
    }

    /// Ends the forgetting; one that failed leaves what is kept.
    pub fn end_forget(&mut self, is_forgotten: bool) {
        self.is_busy = false;
        if is_forgotten {
            self.set_access(Access::default());
        }
    }

    /// Ends the saying of a message; the thread is looked at anew at once.
    pub fn end_say(&mut self, result: Result<(), Fault>) {
        (self.is_busy, self.looked_s, self.has_failed) = (false, None, false);
        self.report.said.push(result);
    }

    /// Ends an approval.
    pub fn end_approve(&mut self, result: Result<(), Fault>) {
        self.is_busy = false;
        self.report.approved = Some(result);
    }

    /// Ends a look at `now_s` of the boot clock; what it found of a place that shows no more is let go.
    pub fn end_look(&mut self, result: Result<Found, Fault>, now_s: u64) {
        self.is_busy = false;
        match result {
            Ok(mut found) => {
                if self.target().as_ref() != Some(&found.place) {
                    return;
                }
                if self.place == Some(Place::Everything) {
                    match &found.content {
                        Content::Projects(projects) => self.round.plan(projects, now_s),
                        _ => self.round.end(now_s),
                    }
                }
                if let Content::Messages { is_whole, messages, .. } = &mut found.content {
                    *is_whole = self.newest == 0;
                    self.newest = messages.iter().map(|message| message.seq).max().unwrap_or(0).max(self.newest);
                }
                (self.looked_s, self.has_failed) = (Some(now_s), false);
                self.set_fault(None);
                self.report.found.push(found);
            }
            // One project werkbank does not tell of keeps none of the others back.
            Err(Fault::Told(_)) if !self.round.due.is_empty() && self.place == Some(Place::Everything) => {
                self.round.end(now_s);
            }
            Err(fault) => {
                (self.looked_s, self.has_failed) = (Some(now_s), true);
                self.round.due.clear();
                self.set_fault(Some(fault));
            }
        }
    }

    pub fn take_report(&mut self) -> Report {
        core::mem::take(&mut self.report)
    }
}

#[cfg(test)]
pub(in crate::domain::desk) mod tests {
    use super::*;
    use crate::domain::desk::check_answer;
    use alloc::format;

    pub(in crate::domain::desk) fn paired() -> Access {
        let token = format!(r#"{{"token":"wbr_{}","name":"Rabbit R1"}}"#, "a".repeat(43));
        Access::from_pairing("https://desk.example.org/r1", token.as_bytes()).unwrap()
    }

    fn ready() -> State {
        let mut state = State::default();
        assert_eq!(state.next(0), Next::Do(Task::Read));
        state.end_read(paired());
        state
    }

    fn body(call: &Call) -> &str {
        core::str::from_utf8(&call.body).unwrap()
    }

    fn look(state: &mut State, now_s: u64) -> Look {
        match state.next(now_s) {
            Next::Do(Task::Look(look)) => look,
            other => panic!("{other:?}"),
        }
    }

    fn thread() -> Place {
        Place::Thread { project: "app-a".into(), thread: 3 }
    }

    #[test]
    fn nothing_is_asked_unseen() {
        let mut state = ready();
        assert_eq!(state.next(0), Next::Wait(None), "no page shows: the radio rests");
        assert!(state.is_off() && state.want(Some(Place::Projects)) && !state.want(Some(Place::Projects)));
        assert_eq!(body(&look(&mut state, 0).calls[0]), r#"{"call":"projects"}"#);
        assert!(!state.is_off());
        state.end_look(Err(Fault::NoAnswer), 0);
        assert_eq!(state.take_report().fault, Some(Some(Fault::NoAnswer)));
        assert_eq!(state.next(1), Next::Wait(Some(Duration::from_secs(29))));
        assert!(state.want(None));
        assert_eq!(state.next(100), Next::Wait(None));
        state.close();
        assert_eq!(state.next(100), Next::End);
        let mut unpaired = State::default();
        unpaired.end_read(Access::default());
        unpaired.want(Some(Place::Projects));
        assert_eq!(unpaired.next(0), Next::Wait(None), "nothing is asked before the device is paired");
    }

    #[test]
    fn every_project_is_read_in_its_turn() {
        let mut state = ready();
        state.want(Some(Place::Everything));
        let projects = |waiting: u64| {
            let projects =
                r#"{"projects":[{"id":"a","name":"A"},{"id":"b","name":"B","waiting":{"reviews":N,"questions":0}}]}"#;
            [projects.replace('N', &format!("{waiting}")).into_bytes()]
        };
        let contents = [br#"{"reviews":[],"tickets":[]}"#.to_vec(), br#"{"threads":[]}"#.to_vec()];
        let turn = |state: &mut State, now_s: u64, answers: &[Vec<u8>]| {
            let look = look(state, now_s);
            let place = look.place.clone();
            state.end_look(Ok(look.read(answers).unwrap()), now_s);
            place
        };
        assert_eq!(turn(&mut state, 0, &projects(1)), Place::Projects);
        assert_eq!(turn(&mut state, 0, &contents), Place::Project("b".into()), "where a proposal waits comes first");
        let refused = look(&mut state, 0);
        assert_eq!(refused.place, Place::Project("a".into()));
        state.end_look(Err(Fault::Told("No.".into())), 0);
        assert_eq!(state.next(0), Next::Wait(Some(Duration::from_secs(LIST_S))), "one that refuses holds nothing up");
        assert_eq!(state.take_report().found.len(), 2);
        assert_eq!(turn(&mut state, LIST_S, &projects(1)), Place::Projects);
        assert!(matches!(state.next(LIST_S), Next::Wait(_)), "nothing new waits");
        assert_eq!(turn(&mut state, 2 * LIST_S, &projects(2)), Place::Projects);
        assert_eq!(turn(&mut state, 2 * LIST_S, &contents), Place::Project("b".into()), "something new does");
        assert_eq!(turn(&mut state, STALE_S, &projects(2)), Place::Projects);
        assert_eq!(
            turn(&mut state, STALE_S, &contents),
            Place::Project("a".into()),
            "and one that grew old is read anew"
        );
    }

    #[test]
    fn thread_reads_what_is_newer() {
        let mut state = ready();
        state.want(Some(thread()));
        let first = look(&mut state, 10);
        assert!(body(&first.calls[0]).ends_with(r#""thread":3,"after":0}"#) && first.calls[0].may_reuse());
        let answer = br#"{"messages":[{"seq":7,"from":"Claude","mine":false,"text":"Hi","at":1}]}"#.to_vec();
        state.end_look(Ok(first.read(core::slice::from_ref(&answer)).unwrap()), 10);
        assert_eq!(state.next(10), Next::Wait(Some(Duration::from_secs(THREAD_S))));
        state.order(Order::Say { project: "app-a".into(), thread: 3, text: "Yes \"now\"".into() });
        let Next::Do(Task::Say(call)) = state.next(10) else { panic!("what is said goes at once") };
        assert!(body(&call).contains(r#""text":"Yes \"now\"""#) && !call.may_reuse(), "said once");
        state.end_say(Ok(()));
        let second = look(&mut state, 10);
        assert!(body(&second.calls[0]).ends_with(r#""after":7}"#), "the answer is looked for at once");
        state.want(Some(Place::Projects));
        state.take_report();
        state.end_look(Ok(second.read(&[answer]).unwrap()), 11);
        assert!(state.take_report().found.is_empty(), "a page that was left meanwhile takes nothing");
    }

    #[test]
    fn proposal_is_read_once() {
        let mut state = ready();
        state.want(Some(Place::Proposal { project: "app-a".into(), id: 72 }));
        let first = look(&mut state, 0);
        let answer =
            br#"{"id":72,"title":"T","summary":"s","status":"review","revision":2,"body":"b","needsPage":false}"#;
        state.end_look(Ok(first.read(&[answer.to_vec()]).unwrap()), 0);
        assert_eq!(state.next(1000), Next::Wait(None));
        state.order(Order::Approve { project: "app-a".into(), id: 72, revision: 2, pin: "123456".into() });
        let Next::Do(Task::Approve(call)) = state.next(1000) else { panic!() };
        assert!(body(&call).ends_with(r#""id":72,"revision":2,"pin":"123456"}"#) && !call.may_reuse());
        assert_eq!(format!("{call:?}"), "POST /r1", "no log tells the PIN");
        let told = check_answer(403, br#"{"error":"Wrong PIN, 4 tries left."}"#);
        state.end_approve(told.clone());
        assert_eq!(state.take_report().approved, Some(told));
    }

    #[test]
    fn pieces_kept_and_forgotten() {
        let mut state = State::default();
        state.end_read(Access::default());
        let code = format!("https://desk.example.org/r1 wbp_{}", "b".repeat(43));
        state.order(Order::Keep(Pairing::parse(&code).unwrap()));
        assert!(matches!(state.next(0), Next::Do(Task::Keep(Pairing { .. }))));
        state.end_keep(Err(Fault::Told("Too old.".into())));
        let report = state.take_report();
        assert_eq!(report.kept, Some(Err(Fault::Told("Too old.".into()))));
        state.end_keep(Ok(paired()));
        let report = state.take_report();
        assert_eq!(report.standing, Some(Standing { is_paired: true }));
        state.end_forget(false);
        assert_eq!(state.access, paired());
        state.end_forget(true);
        assert_eq!(state.take_report().standing, Some(Standing::default()));
    }
}
