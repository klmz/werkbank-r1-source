mod gather;
pub mod request;

use crate::ai::Account;
use crate::ai::write;
use crate::power::alarm::Alarm;
use crate::storage::Data;
use crate::sync::Mailbox;
use crate::sys::{self, Epoll};
use crate::wifi::radio::{self, NetworkDown};
use crate::{log, pool};
use r1_funcore::ai::background::Text;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::Service;
use r1_funcore::base::time::Moment;
use r1_funcore::base::time::offset::to_local;
use r1_funcore::domain::news::editor::{self, EditionResult, Schedule, Step};
use r1_funcore::domain::news::rundowns;
use r1_funcore::domain::news::silent::{self, Silent};
use r1_funcore::domain::news::state::{EditionRequest, Report, State};
use r1_funcore::domain::news::stories::{TopicStories, sources_line};
use r1_funcore::domain::news::topics::{Topic, Topics};
use r1_funcore::domain::news::{self, Edition, NO_PARTITION_LINE, fetch};
use r1_funcore::domain::paper::names;
use r1_funcore::domain::paper::pages::to_pages;
use r1_funcore::domain::paper::sheet::{self, Subject};
use r1_funcore::gfx::palette::Roles;
use r1_funcore::hw::power::alarm::Reason;
use std::convert::identity;
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::Instant;

const ALARM: u64 = 0;
const NUDGE: u64 = 1;

struct Shared {
    mailbox: Mailbox<State>,
    data: Data,
    account: Account,
}

// A rundown's name, and whether it was made.
type TopicOutcome = (String, Result<(), Fault>);

fn add_outcomes(result: &mut EditionResult, outcomes: Vec<TopicOutcome>) {
    for (topic, outcome) in outcomes {
        if let Err(fault) = &outcome {
            log!("{}", rundowns::to_unwritten_line(&topic, fault));
        }
        result.add(&outcome);
    }
}

// Sets the alarm to the next edition's hour, or clears it where there is none; returns that hour.
fn arm(alarm: &Alarm, (offset, edition): (i16, Edition)) -> Option<u64> {
    loop {
        let due = edition.next_due(sys::realtime_seconds(), offset);
        match alarm.arm(due) {
            Ok(true) => return due,
            // The clocks were set meanwhile: the time is worked out anew.
            Ok(false) => {}
            Err(e) => {
                log!("news: the alarm for the next edition is not set: {e}");
                return None;
            }
        }
    }
}

impl Shared {
    fn topics(&self) -> Topics {
        self.mailbox.board.lock().topics()
    }

    fn missing(&self, now: u64, edition: Edition, is_forced: bool) -> io::Result<Vec<Topic>> {
        rundowns::to_missing(&self.data, now, (edition, is_forced), &self.topics())
    }

    fn resume(&self) {
        match self.data.text(news::STATE_DIR, silent::FILE) {
            Ok(Some(text)) => {
                self.mailbox.board.lock().set_silent(Silent::parse(&text));
                self.mailbox.board.raise();
            }
            Ok(None) => {}
            Err(e) => log!("news: the feeds that gave no story cannot be read: {e}"),
        }
    }

    // Keeps the feeds a gathering found silent, where that is news, and tells the screens.
    fn note_silent(&self, topics: &[Topic], stories: &[TopicStories]) {
        let found = topics.iter().zip(stories).map(|(topic, stories)| (topic.name.as_str(), &stories.silent[..]));
        let Some(text) = self.mailbox.board.lock().note_silent(found) else {
            return;
        };
        self.mailbox.board.raise();
        if let Err(e) = self.data.put(news::STATE_DIR, silent::FILE, text.as_bytes()) {
            log!("news: the feeds that gave no story cannot be kept: {e}");
        }
    }

    // True where the tried file took the note of a try, which is made only then.
    fn note(&self, note: impl FnOnce(Option<&str>) -> Option<String>) -> bool {
        match self.data.text(news::STATE_DIR, editor::TRIED_FILE) {
            Ok(text) => match note(text.as_deref()) {
                Some(noted) => {
                    let result = self.data.put(news::STATE_DIR, editor::TRIED_FILE, noted.as_bytes());
                    result.inspect_err(|e| log!("news: the day's try cannot be noted, and is not made: {e}")).is_ok()
                }
                None => false,
            },
            Err(e) => {
                log!("news: whether the day's edition was tried cannot be read, and it is not: {e}");
                false
            }
        }
    }

    fn begin(&self) {
        let board = &self.mailbox.board;
        board.lock().begin();
        board.raise();
        board.wait(|state| state.has_radio().then_some(()));
    }

    fn set_stage(&self, gathering_day: Option<&str>, writing_day: Option<&str>) {
        let board = &self.mailbox.board;
        let mut state = board.lock();
        (state.gathering_day, state.writing_day) = (gathering_day.map(String::from), writing_day.map(String::from));
        drop(state);
        board.raise();
    }

    fn note_written(&self) {
        self.mailbox.board.lock().report.has_changed = true;
        self.mailbox.board.raise();
    }

    fn end(&self, result: &EditionResult) {
        self.mailbox.board.lock().end(result);
        self.mailbox.board.raise();
    }

    fn write_rundown(&self, day: &str, topic: &str, sources: &str, text: &Text, offset: i16) -> Result<(), Fault> {
        let subject = Subject::Rundown(day, topic, sources);
        let (place, created) = (names::edition_folder(day), Some((to_local(sys::realtime_seconds(), offset), offset)));
        let file = sheet::to_summary_file(subject, &text.text, text.usage.model);
        // The Markdown first, as soon as the answer is read: it is what was paid for, and what says the rundown is made.
        self.data.put(&place, &names::rundown_file(day, topic), file.as_bytes())?;
        self.note_written();
        let roles = self.mailbox.board.lock().roles;
        let pages = to_pages(subject, &text.text, created, &roles);
        let result = self.data.put(&place, &names::rundown_pages_file(day, topic), &pages);
        if let Err(e) = result {
            log!("news: the day's {topic} is kept as Markdown, its pages are not: {e}");
        }
        Ok(())
    }

    fn make_rundown(
        &self,
        topic: &Topic,
        now: u64,
        offset: i16,
        stories: &TopicStories,
        down: &NetworkDown,
    ) -> Result<(), Fault> {
        let report = stories.to_report()?;
        let today = Moment::from_seconds(now);
        let (day, sources, name) = (today.to_compact_date(), sources_line(&report), topic.name.as_str());
        let text = write::write_rundown(&self.account, down, (name, &report), |thinking| {
            topic.to_request(thinking, &today.to_iso_date(), &report)
        })?;
        self.write_rundown(&day, name, sources, &text, offset)
    }

    fn ask(&self, topics: &[Topic], (now, offset): (u64, i16), down: &NetworkDown) -> Vec<TopicOutcome> {
        let day = Moment::from_seconds(now).to_compact_date();
        self.set_stage(Some(&day), None);
        let stories = gather::stories(topics, down);
        self.note_silent(topics, &stories);
        self.set_stage(None, Some(&day));
        // The rundowns in turns of as many as funcore has at once, as their feeds are read (`gather::fetch_all`).
        let turns = topics.chunks(fetch::most_at_once()).zip(stories.chunks(fetch::most_at_once()));
        let results = turns.flat_map(|(topics, stories)| {
            let jobs = topics
                .iter()
                .zip(stories)
                .map(|(topic, stories)| move || self.make_rundown(topic, now, offset, stories, down));
            pool::run_all("rundown", "the thread that had it written died", jobs)
        });
        topics
            .iter()
            .zip(results)
            .map(|(topic, result)| (topic.name.clone(), result.map_err(Fault::from).and_then(identity)))
            .collect()
    }

    fn make_rundowns(&self, request: EditionRequest) -> Result<Vec<TopicOutcome>, Fault> {
        let offset = request.offset;
        // The network is held while the feeds are read and the model is asked, and let go of then.
        let hold = self.account.hold(Service::Claude)?;
        // The day is read off the clock once the network is held: in the first stay since the start the clocks are set before whoever holds it goes on.
        let now = to_local(sys::realtime_seconds(), offset);
        let missing = self.missing(now, request.edition, request.is_forced)?;
        if missing.is_empty() {
            return Ok(Vec::new());
        }
        Ok(self.ask(&missing, (now, offset), hold.down()))
    }

    fn run_edition(&self, request: EditionRequest) {
        let now = to_local(sys::realtime_seconds(), request.offset);
        // An edition that is whole, or whose hour has not come, has nothing asked of the radio.
        if self.missing(now, request.edition, request.is_forced).is_ok_and(|missing| missing.is_empty()) {
            return;
        }
        let day = Moment::from_seconds(now).to_compact_date();
        if request.is_noted() && !self.note(|text| editor::note_try(text, &day)) {
            return;
        }
        self.begin();
        let (start, mut result) = (Instant::now(), EditionResult::default());
        match self.make_rundowns(request) {
            Ok(outcomes) => add_outcomes(&mut result, outcomes),
            Err(fault) => {
                log!("news: no edition is made: {fault}");
                result.add_fault(&fault);
            }
        }
        log!("{}", result.to_made_line(start.elapsed().as_millis()));
        self.end(&result);
    }
}

fn work(shared: &Shared, alarm: &Alarm, epoll: &mut Epoll) {
    // The partition is waited for however late it appears; without one there is nowhere to keep an edition, and none is made.
    let has_partition = shared.data.wait_decided();
    if has_partition {
        shared.resume();
    } else {
        log!("{NO_PARTITION_LINE}");
    }
    // An edition that was due while the device was off is made when it starts.
    let mut schedule = Schedule::default();
    loop {
        let request = shared.mailbox.take(State::take_request);
        schedule.begin_pass(request.filter(|_| has_partition), sys::realtime_seconds());
        loop {
            match schedule.next_step() {
                Step::Try(request) => shared.run_edition(request),
                Step::Arm(request) => {
                    let next = arm(alarm, (request.offset, request.edition));
                    if let Some(due) = schedule.set_due(next) {
                        log!("{}", news::to_due_line(due, request.offset, alarm.can_wake));
                    }
                }
                Step::Wait => break,
            }
        }
        if let Err(e) = epoll.wait(None) {
            return log!("news: waiting: {e}");
        }
        alarm.acknowledge();
    }
}

/// The main loop's handle of the thread that makes each day's edition.
pub struct Editor {
    shared: Arc<Shared>,
}

impl Editor {
    /// Starts the thread and its alarm, with editions on `data` and the model services through `account`.
    pub fn start(data: Data, account: Account) -> io::Result<Editor> {
        let alarm = Alarm::new(Reason::DailyNews)?;
        let shared = Arc::new(Shared { mailbox: Mailbox::new(State::default())?, data, account });
        let mut epoll = Epoll::new()?;
        epoll.add_wakeup(alarm.fd(), ALARM)?;
        epoll.add(shared.mailbox.nudge_fd(), NUDGE)?;
        let worker = Arc::clone(&shared);
        sys::spawn_background("news", move || {
            work(&worker, &alarm, &mut epoll);
            worker.mailbox.board.lock().end_thread();
            worker.mailbox.board.raise();
        })?;
        Ok(Editor { shared })
    }

    /// Readable when the making of an edition begins, moves on or ends.
    pub fn fd(&self) -> RawFd {
        self.shared.mailbox.board.fd()
    }

    /// Sets the screen clock's lead on UTC in minutes and the edition the owner set, which set an edition's hour; none is made before they are known.
    pub fn set_schedule(&self, schedule: Option<(i16, Edition)>) {
        self.shared.mailbox.tell(|state| state.set_schedule(schedule));
    }

    /// Sets the rundowns the owner keeps, which an edition makes; none is made before they are known.
    pub fn set_topics(&self, topics: Topics) {
        self.shared.mailbox.tell(|state| state.set_topics(topics));
    }

    /// Sets the colours of an edition's pages.
    pub fn set_roles(&self, roles: Roles) {
        self.shared.mailbox.board.lock().roles = roles;
    }

    /// Sets whether a news screen shows; one that opens retries an edition that is due and lacks something.
    pub fn want(&self, is_wanted: bool) {
        self.shared.mailbox.tell(|state| state.set_wanted(is_wanted));
    }

    /// Has the day's edition made anew, whatever the hour and the files: the console's order.
    pub fn make_edition(&self) {
        self.shared.mailbox.tell(State::force);
    }

    /// True while there is no edition to make, so neither a sleep nor the radio's rest waits for one.
    pub fn is_off(&self) -> bool {
        self.shared.mailbox.board.lock().is_off()
    }

    /// Hands the thread the radio's grant for the edition it has to make.
    pub fn grant_radio(&self, _: &radio::Grant) {
        let board = &self.shared.mailbox.board;
        if board.lock().grant_radio() {
            board.notify();
        }
    }

    /// Takes the report for the main loop.
    pub fn latest(&self) -> Report {
        self.shared.mailbox.board.take(State::take_report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::radio::Radio;
    use crate::wifi::radio::tests::without_networks;
    use r1_funcore::domain::cause::Cause;
    use std::thread;
    use std::time::Duration;

    fn editor() -> (Editor, Radio, Epoll) {
        let radio = without_networks();
        let editor = Editor::start(Data::unusable(), Account::new(Data::unusable(), radio.online())).unwrap();
        let epoll = Epoll::with_fd(editor.fd());
        (editor, radio, epoll)
    }

    fn next_report(editor: &Editor, epoll: &mut Epoll, grant: &radio::Grant) -> Report {
        assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7], "the thread tells of what it does");
        let report = editor.latest();
        editor.grant_radio(grant);
        report
    }

    #[test]
    fn edition_waits_for_radio_grant() {
        let (editor, radio, mut epoll) = editor();
        let grant = radio.set_resting(false).expect("awake the radio does not rest");
        assert!(editor.is_off() && editor.latest() == Report::default());
        editor.grant_radio(&grant);
        assert!(!editor.shared.mailbox.board.lock().has_radio(), "leave nobody asked for is none");
        let shared = Arc::clone(&editor.shared);
        let thread = thread::spawn(move || {
            shared.begin();
            shared.set_stage(Some("20261013"), None);
            shared.set_stage(None, Some("20261013"));
            shared.note_written();
            shared.end(&EditionResult { kept_count: 1, ..EditionResult::default() });
        });
        assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7], "it tells before it does anything");
        assert!(!editor.is_off(), "from then on the device does not sleep, and the radio does not rest");
        assert_eq!(editor.latest(), Report::default(), "nothing is gathered before the leave is given");
        assert!(!thread.is_finished());
        editor.grant_radio(&grant);
        thread.join().unwrap();
        assert_eq!(
            (editor.is_off(), editor.latest(), editor.latest()),
            (true, Report { has_changed: true, kept_count: 1, ..Report::default() }, Report::default()),
            "made: a file was written and a rundown kept, told once, and the device may sleep again"
        );
        assert!(!editor.shared.mailbox.board.lock().has_radio(), "the leave was for that one making");
    }

    fn request(is_forced: bool, is_asked: bool) -> EditionRequest {
        EditionRequest { offset: 120, edition: Edition::default(), is_forced, is_asked }
    }

    fn first_edition() -> u64 {
        Edition::default().next_after(0).unwrap()
    }

    #[test]
    fn no_partition_no_edition() {
        let (editor, radio, mut epoll) = editor();
        let grant = radio.set_resting(false).expect("awake the radio does not rest");
        editor.set_schedule(Some((120, Edition::default())));
        editor.set_schedule(None);
        editor.want(true);
        editor.want(true);
        editor.make_edition();
        assert_eq!(epoll.wait(Some(Duration::from_millis(50))).unwrap(), Vec::<u64>::new(), "its thread makes nothing");
        assert!(editor.is_off());
        let (hour, edition) = (first_edition(), Edition::default());
        assert!(
            editor.shared.missing(hour, edition, false).is_err(),
            "what a day lacks is not known without the partition"
        );
        assert_eq!(
            editor.shared.missing(hour, edition, true).ok(),
            Some(Topics::default().all().to_vec()),
            "an edition made anew lacks every rundown, the two a new device has while none are told"
        );
        editor.set_topics(Topics::parse("rundown news off\nrundown tech on\nfeed tech https://a.example/rss\n"));
        assert_eq!(
            editor.shared.missing(hour, edition, true).ok().map(|missing| missing[0].name.clone()),
            Some("tech".into()),
            "and of those the owner keeps the ones that are made"
        );
        assert!(!editor.shared.note(|text| editor::note_try(text, "20261013")), "nor whether the day was tried");
        editor.shared.run_edition(request(true, false));
        assert!(
            editor.is_off() && epoll.wait(Some(Duration::ZERO)).unwrap().is_empty(),
            "by itself the thread begins no try that it cannot note: nothing is asked, and nobody is told"
        );
        let shared = Arc::clone(&editor.shared);
        let thread = thread::spawn(move || shared.run_edition(request(true, true)));
        let mut cause = None;
        while cause.is_none() {
            cause = next_report(&editor, &mut epoll, &grant).cause;
        }
        thread.join().unwrap();
        assert_eq!(
            cause,
            Some(Cause::NotWritten),
            "the key cannot be read: nothing is asked of the network or of a model"
        );
        assert!(editor.is_off() && editor.latest() == Report::default());
    }

    #[test]
    fn alarm_set_to_edition_hour() {
        let alarm = Alarm::new(Reason::DailyNews).unwrap();
        let evening = Edition { hour: Some(19) };
        for offset in [0, 120, -210, 840, -660] {
            let start = sys::realtime_seconds();
            let (armed, end) = (arm(&alarm, (offset, evening)), sys::realtime_seconds());
            let due = armed.expect("an edition is due");
            let moment = Moment::from_seconds(to_local(due, offset));
            assert_eq!((moment.hour, moment.minute, moment.second), (19, 0, 0), "at {offset} minutes from UTC");
            assert!(due > start && due <= end + 24 * 3600, "the next one, within a day: {due} at {start}");
        }
        let off = Edition { hour: None };
        assert_eq!(arm(&alarm, (0, off)), None, "with no daily edition the alarm is cleared");
    }
}
