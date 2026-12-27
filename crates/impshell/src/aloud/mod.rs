use crate::ai::aloud::ReadingSession;
use crate::ai::{self, Account};
use crate::log;
use crate::sound::{self, SoundStream};
use crate::sync::Board;
use crate::sys::{self, PiMutex, Wake};
use crate::wifi::radio::Hold;
use r1_funcore::ai::aloud::News;
use r1_funcore::ai::fault::{self, Fault};
use r1_funcore::ai::key::Service;
use r1_funcore::domain::aloud::reading::{self, Lane, MessageOutcome, Reading, SessionStats, Step};
use r1_funcore::domain::aloud::state::{ReadingRequest, Report, State};
use r1_funcore::domain::aloud::{ReadingSource, Script};
use std::io;
use std::mem;
use std::ops::ControlFlow;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Shared {
    board: Board<State>,
    stop: Wake,
    account: Account,
}

impl Shared {
    fn is_wanted(&self, reading: (u32, ReadingSource)) -> bool {
        self.board.lock().is_wanted(reading)
    }
}

struct Connection {
    session: ReadingSession,
    hold: Hold,
    start: Instant,
}

impl Connection {
    fn end(self, sessions: &mut SessionStats) {
        sessions.note_ended(self.start.elapsed());
    }
}

fn connect(shared: &Shared, is_repeat: bool, task: &str) -> Result<Connection, Fault> {
    let start = Instant::now();
    let result =
        if is_repeat { shared.account.hold_quietly(Service::Gemini) } else { shared.account.hold(Service::Gemini) };
    let hold = result.inspect_err(|fault| log!("aloud: {fault}"))?;
    let session = ReadingSession::open(&shared.account, hold.down(), task)
        .inspect_err(|fault| log!("{}", reading::to_no_session_line(start.elapsed().as_millis(), fault)))?;
    log!("{}", reading::to_session_line(start.elapsed().as_millis()));
    Ok(Connection { session, hold, start })
}

// What a reading shares with its speaker's thread: the voice on its way, under a lock that lends its holder that thread's priority, as this thread has the lowest; and the flag the speaker raises as it goes off.
fn share_lane() -> io::Result<(Arc<PiMutex<Lane>>, Arc<Wake>)> {
    let lane = PiMutex::new(Lane::default()).inspect_err(|e| log!("aloud: no lock for the voice: {e}"))?;
    let speaker_end = Wake::new().inspect_err(|e| log!("aloud: no flag for the speaker to raise: {e}"))?;
    Ok((Arc::new(lane), Arc::new(speaker_end)))
}

fn speak(lane: &Arc<PiMutex<Lane>>, speaker_end: &Arc<Wake>) -> io::Result<SoundStream> {
    let (lane, speaker_end) = (Arc::clone(lane), Arc::clone(speaker_end));
    sound::play_live("aloud", move |block, _| lane.lock().fill_block(block), move || speaker_end.raise())
}

fn take_news(reading: &mut Reading, news: News, lane: &PiMutex<Lane>) -> MessageOutcome {
    let (outcome, line) = reading.take_news(news, sys::monotonic());
    // The lane is taken only for news that brought voice: the speaker's thread waits on it.
    if !reading.voice().is_empty() {
        lane.lock().add_voice(reading.voice());
    }
    if let Some(line) = line {
        log!("{line}");
    }
    outcome
}

// Asks for the reading's next passage over its session.
fn ask(reading: &mut Reading, connection: &Connection) -> ControlFlow<fault::Ending> {
    if let Err(e) = connection.session.ask(reading.next_passage().1) {
        log!("aloud: asking for a passage: {e}");
        return ControlFlow::Break(fault::Ending::Failed(e.into()));
    }
    reading.mark_asked(sys::monotonic());
    ControlFlow::Continue(())
}

struct ReadingRun<'a> {
    shared: &'a Shared,
    round: u32,
    source: ReadingSource,
    task: String,
    lane: Arc<PiMutex<Lane>>,
    speaker_end: Arc<Wake>,
    reading: Reading,
    connection: Option<Connection>,
    speaker: Option<SoundStream>,
    sessions: SessionStats,
    start: Instant,
}

impl ReadingRun<'_> {
    fn step(&mut self) -> ControlFlow<fault::Ending> {
        let hold_state = self.shared.board.lock().follow((self.round, self.source), &mut self.reading);
        self.post_heard();
        let line = self.reading.begin_pass(hold_state, &mut self.lane.lock());
        if let Some(line) = line {
            log!("{line}");
        }
        loop {
            let (is_playing, has_link) = (self.speaker.is_some(), self.connection.is_some());
            match self.reading.next_step(is_playing, has_link, sys::monotonic()) {
                Step::End(ending) => return ControlFlow::Break(ending),
                Step::Speak => match speak(&self.lane, &self.speaker_end) {
                    Ok(speaker) => self.speaker = Some(speaker),
                    Err(e) => {
                        log!("aloud: the speaker: {e}");
                        return ControlFlow::Break(fault::Ending::Failed(e.into()));
                    }
                },
                Step::Close(line) => {
                    if let Some(connection) = self.connection.take() {
                        connection.end(&mut self.sessions);
                    }
                    if let Some(line) = line {
                        log!("{line}");
                    }
                }
                Step::Connect(limit) => {
                    if let Err(fault) = self.connect()
                        && let Some(ending) = self.reading.fail_connecting(fault, limit, sys::monotonic())
                    {
                        return ControlFlow::Break(ending);
                    }
                }
                Step::Ask => {
                    // A passage is asked for only over a session that stands, which `has_link` told.
                    if let Some(connection) = self.connection.as_ref() {
                        ask(&mut self.reading, connection)?;
                    }
                }
                Step::Wait(limit) => self.wait(limit)?,
                Step::Read => {
                    if let Some(ending) = self.read_news() {
                        return ControlFlow::Break(ending);
                    }
                }
                Step::Pass => return ControlFlow::Continue(()),
            }
        }
    }

    fn post_heard(&self) {
        let count = self.reading.heard_count(self.lane.lock().played_samples());
        self.shared.board.tell(|state| state.set_heard((self.round, self.source), count));
    }

    fn connect(&mut self) -> Result<(), Fault> {
        let start = Instant::now();
        let connection = connect(self.shared, self.sessions.is_repeat(), &self.task)?;
        self.reading.mark_connected(start.elapsed());
        self.sessions.note_opened();
        self.connection = Some(connection);
        Ok(())
    }

    fn wait(&mut self, limit: Option<Duration>) -> ControlFlow<fault::Ending> {
        let mut fds = [
            sys::readable(self.shared.stop.fd()),
            sys::readable(self.speaker_end.fd()),
            sys::readable(self.connection.as_ref().map_or(-1, |connection| connection.session.fd())),
            sys::readable(self.connection.as_ref().map_or(-1, |connection| connection.hold.down().fd())),
        ];
        // Nothing wakes the wait when the voice runs short, or when the service falls silent over a passage: those moments are waited for by the clock.
        let now = Instant::now();
        if let Err(e) = sys::poll(&mut fds, limit.map(|limit| now + limit)) {
            log!("aloud: waiting: {e}");
            return ControlFlow::Break(fault::Ending::Failed(e.into()));
        }
        let [is_stopped, is_speaker_end, _, is_down] = fds.map(|fd| fd.revents != 0);
        if is_stopped {
            self.shared.stop.clear();
        }
        if is_speaker_end {
            // The speaker has gone off: held, or with the last of the voice played.
            self.speaker_end.clear();
            self.speaker = None;
        }
        if is_down {
            let is_wanted = self.shared.is_wanted((self.round, self.source));
            log!("{}", reading::to_gone_line(is_wanted));
            return ControlFlow::Break(self.reading.end_offline(is_wanted));
        }
        ControlFlow::Continue(())
    }

    fn read_news(&mut self) -> Option<fault::Ending> {
        let connection = self.connection.as_ref()?;
        for news in connection.session.take_news() {
            let outcome = take_news(&mut self.reading, news, &self.lane);
            if outcome == MessageOutcome::Began {
                self.shared.board.tell(|state| state.note_voice((self.round, self.source)));
            }
            if let Some(ending) = outcome.into_ending() {
                return Some(ending);
            }
        }
        let (ending, line) = self.reading.check_stall(sys::monotonic())?;
        log!("{line}");
        Some(ending)
    }

    fn finish(mut self, ending: fault::Ending) -> (fault::Ending, Option<u64>) {
        self.lane.lock().is_held = true;
        drop(self.speaker.take());
        self.post_heard();
        if let Some(connection) = self.connection.take() {
            connection.end(&mut self.sessions);
        }
        let silence = self.lane.lock().silence();
        let (line, micros) = self.reading.finish(self.round, self.start.elapsed(), silence, &self.sessions);
        log!("{line}");
        (ending, micros)
    }
}

fn run_reading(shared: &Shared, (round, source): (u32, ReadingSource), script: Script) -> (fault::Ending, Option<u64>) {
    // A reading without a key fails at once, before anything of it is begun.
    if let Err(fault) = shared.account.check_key(Service::Gemini) {
        log!("aloud: {fault}");
        return (fault::Ending::Failed(fault), None);
    }
    let (lane, speaker_end) = match share_lane() {
        Ok(shared) => shared,
        Err(e) => return (fault::Ending::Failed(e.into()), None),
    };
    let Script { passages, is_growing, task } = script;
    let mut run = ReadingRun {
        shared,
        round,
        source,
        task,
        lane,
        speaker_end,
        reading: Reading::new(passages, is_growing, sys::monotonic()),
        connection: None,
        speaker: None,
        sessions: SessionStats::default(),
        start: Instant::now(),
    };
    let ending = loop {
        if let ControlFlow::Break(ending) = run.step() {
            break ending;
        }
    };
    run.finish(ending)
}

fn work(shared: &Shared) -> ! {
    loop {
        let ((round, source), script) = shared.board.wait(|state| state.next_reading());
        shared.stop.clear();
        shared.board.tell(|state| state.begin((round, source)));
        log!("{}", source.to_begun_line(round, script.passages.len()));
        let (ending, micros) = run_reading(shared, (round, source), script);
        if let Some(micros) = micros {
            ai::aloud::book_reading(&shared.account, source.ledger_kind(), micros);
        }
        shared.board.tell(|state| state.end((round, source), &ending));
    }
}

/// The main loop's handle of the reader's thread.
pub struct Reader {
    shared: Arc<Shared>,
}

impl Reader {
    /// Starts the thread, idle until a reading is wanted; `account` has the key, the ledger and the network.
    pub fn start(account: Account) -> io::Result<Reader> {
        let shared = Arc::new(Shared { board: Board::new(State::default())?, stop: Wake::new()?, account });
        let worker = Arc::clone(&shared);
        sys::spawn_background("aloud", move || work(&worker))?;
        Ok(Reader { shared })
    }

    /// Readable when a reading has got on.
    pub fn fd(&self) -> RawFd {
        self.shared.board.fd()
    }

    /// Sets which reading is wanted, held or not, or that none is; a running one ends when another or none is wanted.
    pub fn want(&self, request: Option<ReadingRequest>) {
        if self.shared.board.lock().set_wanted(request) {
            self.shared.stop.raise();
            self.shared.board.notify();
        }
    }

    /// Hands over the reply of `round` as far as it is written.
    pub fn set_reply(&self, round: u32, script: Script) {
        if self.shared.board.lock().set_reply(round, script) {
            self.shared.stop.raise();
            self.shared.board.notify();
        }
    }

    /// True while no reading runs on the thread or waits to begin.
    pub fn is_off(&self) -> bool {
        self.shared.board.lock().is_off()
    }

    /// Takes the report on the readings of a text, of the conversation's reply and of Signal's messages.
    pub fn latest(&self) -> Report {
        self.shared.board.take(|state| mem::take(&mut state.report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Data;
    use crate::sync::tests::wait_until;
    use crate::sys::Epoll;
    use crate::wifi::radio::tests::without_networks;
    use r1_funcore::domain::aloud::Words;
    use r1_funcore::domain::cause::Cause;
    use r1_funcore::domain::shelf::Shelf;
    use r1_funcore::domain::voice::Phase;
    use std::thread;

    #[test]
    fn failed_reading_phase() {
        let radio = without_networks();
        let reader = Reader::start(Account::new(Data::unusable(), radio.online())).unwrap();
        let mut epoll = Epoll::with_fd(reader.fd());
        assert!(reader.is_off() && reader.latest() == Report::default());
        reader.set_reply(4, Script::for_reply("Say it.".into()));
        let reply = || Some(ReadingRequest { round: 4, source: ReadingSource::Reply, is_held: false, words: None });
        reader.want(reply());
        reader.want(reply());
        let mut phases = || {
            let mut phases: Vec<(u32, ReadingSource, Phase)> = Vec::new();
            while phases.last().is_none_or(|(.., phase)| *phase == Phase::Connecting) {
                assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7]);
                let Report { text, reply, .. } = reader.latest();
                phases.extend([text, reply].into_iter().flatten());
            }
            phases
        };
        let reply_phases = phases();
        assert!(
            reply_phases.iter().all(|(_, source, _)| *source == ReadingSource::Reply)
                && reply_phases.last() == Some(&(4, ReadingSource::Reply, Phase::Failed(Cause::SessionFailed))),
            "without a partition there is no key to ask the service with: the reply is told so as a reply's, and no screen of a text hears of it"
        );
        let news = ReadingSource::Text(Shelf::News);
        let passages = [String::from("A passage.")];
        let words = Some(Words::Arrived(&passages));
        let text = |is_held, words| Some(ReadingRequest { round: 4, source: news, is_held, words });
        reader.want(text(false, words));
        reader.want(text(false, Some(Words::Arrived(&[]))));
        assert_eq!(
            phases().last(),
            Some(&(4, news, Phase::Failed(Cause::SessionFailed))),
            "a text of the number a reply had is another reading, told under its number"
        );
        reader.want(None);
        wait_until(|| reader.is_off());
        reader.want(text(true, Some(Words::Arrived(&[]))));
        thread::yield_now();
        assert_eq!(reader.latest(), Report::default(), "a reading that was held and has ended is not begun again");
    }

    fn passages() -> Vec<String> {
        vec!["First.".into(), "Second.".into()]
    }

    #[test]
    fn voice_lane_while_read() {
        let (mut reading, lane) =
            (Reading::new(passages(), false, sys::monotonic()), PiMutex::new(Lane::default()).unwrap());
        reading.mark_asked(sys::monotonic());
        let voice =
            || News::Event(r#"{"candidates":[{"content":{"parts":[{"inlineData":{"data":"AAABAA=="}}]}}]}"#.into());
        assert_eq!(take_news(&mut reading, voice(), &lane), MessageOutcome::Began);
        assert_eq!(take_news(&mut reading, voice(), &lane), MessageOutcome::Nothing);
        assert_eq!(lane.lock().pending_samples(), 8, "four samples at the service's rate are eight at the card's");
        assert_eq!(take_news(&mut reading, News::End(Ok(())), &lane), MessageOutcome::Done);
        assert_eq!(lane.lock().pending_samples(), 8, "the end brings none");
    }

    #[test]
    fn growing_reply_raises_stop() {
        let radio = without_networks();
        let (board, stop) = (Board::new(State::default()).unwrap(), Wake::new().unwrap());
        let account = Account::new(Data::unusable(), radio.online());
        let reader = Reader { shared: Arc::new(Shared { board, stop, account }) };
        let mut epoll = Epoll::with_fd(reader.shared.stop.fd());
        reader.set_reply(4, Script::for_reply("Say it.".into()));
        assert!(epoll.wait(Some(Duration::ZERO)).unwrap().is_empty(), "nothing reads it");
        reader.want(Some(ReadingRequest { round: 4, source: ReadingSource::Reply, is_held: false, words: None }));
        reader.shared.stop.clear();
        assert!(epoll.wait(Some(Duration::ZERO)).unwrap().is_empty(), "nothing has grown");
        reader.set_reply(4, Script { passages: passages(), ..Script::for_reply("Say it.".into()) });
        assert_eq!(epoll.wait(Some(Duration::ZERO)).unwrap(), vec![7], "the reading is woken for what is new");
    }
}
