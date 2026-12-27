use crate::ai::live::Interpreter;
use crate::ai::{self, Account};
use crate::log;
use crate::sound::{self, Capture, SoundStream};
use crate::storage::{Data, InDirectory, stem_now};
use crate::sync::Board;
use crate::sys::{self, PiMutex, Wake};
use crate::wifi::radio::Hold;
use r1_funcore::ai::fault::{Ending, Fault};
use r1_funcore::ai::key::Service;
use r1_funcore::ai::ledger::SummaryKind;
use r1_funcore::ai::models::interpreter;
use r1_funcore::domain::dialogue::Turn;
use r1_funcore::domain::paper::names::{self, folder};
use r1_funcore::domain::paper::sheet;
use r1_funcore::domain::translator::Uplink;
use r1_funcore::domain::translator::session::{self, Action, GONE_LINE, Lanes, SEND_TIMEOUT, Session};
use r1_funcore::domain::translator::state::{Report, State};
use r1_funcore::hw::sound::to_lost_line;
use r1_funcore::storage::TALKS;
use std::io;
use std::ops::ControlFlow;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::Instant;

const TAG: &str = "translator";

struct Shared {
    board: Board<State>,
    stop: Wake,
    data: Data,
    account: Account,
}

// What a session shares with the card's threads: the sound on its way up and down, under a lock that lends its holder the priority of a sound thread that waits for it, as this thread has the lowest; and the flag the microphone raises.
fn share_lanes() -> io::Result<(Arc<PiMutex<Lanes>>, Arc<Wake>)> {
    let lanes = PiMutex::new(Lanes::default()).inspect_err(|e| log!("translator: no lock for the sound: {e}"))?;
    let flag = Wake::new().inspect_err(|e| log!("translator: no flag for the microphone to raise: {e}"))?;
    Ok((Arc::new(lanes), Arc::new(flag)))
}

fn microphone(lanes: &Arc<PiMutex<Lanes>>, capture_flag: &Arc<Wake>) -> io::Result<SoundStream> {
    let (lanes, flag, mut uplink) = (Arc::clone(lanes), Arc::clone(capture_flag), Uplink::default());
    sound::capture(interpreter::RATE, move |capture| match capture {
        Capture::Samples(samples, _) => {
            uplink.add_samples(samples, &mut lanes.lock().up);
            flag.raise();
        }
        Capture::Gap(samples) => {
            log!("{}", to_lost_line(samples as u64));
            Uplink::add_lost(samples, &mut lanes.lock().up);
        }
        Capture::Start(_) => sound::prioritize(TAG, "the microphone's"),
        Capture::End => {}
    })
}

fn speaker(lanes: &Arc<PiMutex<Lanes>>) -> io::Result<SoundStream> {
    let lanes = Arc::clone(lanes);
    sound::play_live(
        TAG,
        move |block, ahead| {
            lanes.lock().fill_block(block, ahead, sys::monotonic_ns());
            true
        },
        || {},
    )
}

struct SessionRun<'a> {
    shared: &'a Shared,
    round: u32,
    interpreter: Interpreter,
    hold: Hold,
    microphone: SoundStream,
    speaker: SoundStream,
    lanes: Arc<PiMutex<Lanes>>,
    capture_flag: Arc<Wake>,
    session: Session,
    start: Instant,
}

impl SessionRun<'_> {
    fn run(&mut self) -> Ending {
        loop {
            if let ControlFlow::Break(ending) = self.step() {
                return ending;
            }
        }
    }

    fn step(&mut self) -> ControlFlow<Ending> {
        self.wait()?;
        self.read_messages()
    }

    fn wait(&mut self) -> ControlFlow<Ending> {
        let mut fds = [
            sys::readable(self.interpreter.fd()),
            sys::readable(self.capture_flag.fd()),
            sys::readable(self.shared.stop.fd()),
            sys::readable(self.hold.down().fd()),
        ];
        // One wait for all of it: the microphone's blocks wake it often enough for what goes by the time.
        if let Err(e) = sys::poll(&mut fds, None) {
            log!("translator: waiting: {e}");
            return ControlFlow::Break(Ending::Failed(e.into()));
        }
        let [_, has_sound, should_stop, is_down] = fds.map(|fd| fd.revents != 0);
        if is_down {
            log!("{GONE_LINE}");
            return ControlFlow::Break(session::to_network_gone());
        }
        if should_stop {
            self.shared.stop.clear();
            // A session the screen let go of ends as its socket closes: no failure.
            if !self.shared.board.lock().is_wanted(self.round) {
                return ControlFlow::Break(Ending::Done);
            }
        }
        if has_sound {
            self.send_sound()?;
        }
        ControlFlow::Continue(())
    }

    fn send_sound(&mut self) -> ControlFlow<Ending> {
        self.capture_flag.clear();
        // While the speaker sounds the model's voice, and a moment after, silence goes up in the microphone's place: the model must not hear itself.
        self.session.set_echo(sys::monotonic_ns(), self.lanes.lock().echo_until_ns);
        while self.session.take_piece(&mut self.lanes.lock().up) {
            if let Err(e) = self.interpreter.send_samples(self.session.piece()) {
                log!("translator: sending the microphone's sound: {e}");
                return ControlFlow::Break(Ending::Failed(e.into()));
            }
            self.session.count_piece();
        }
        if let Some(phase) = self.session.take_phase_change() {
            self.shared.board.tell(|state| state.set_session(self.round, phase));
        }
        ControlFlow::Continue(())
    }

    fn read_messages(&mut self) -> ControlFlow<Ending> {
        loop {
            let (actions, line) = match self.interpreter.read_message(|message| self.session.take_message(message)) {
                Ok(Some(step)) => step,
                Ok(None) => return ControlFlow::Continue(()),
                Err(e) => {
                    log!("translator: the session broke: {e}");
                    return ControlFlow::Break(Ending::Failed(e.into()));
                }
            };
            if let Some(line) = line {
                log!("{line}");
            }
            for action in actions {
                match action {
                    Action::PlayVoice => self.session.queue_voice(&mut self.lanes.lock().down),
                    Action::AddSource(words) => self.shared.board.lock().add_source(&words),
                    Action::AddTranslation(words) => self.shared.board.lock().add_translation(&words),
                    Action::EndReply => self.shared.board.lock().end_reply(),
                    Action::End(ending) => return ControlFlow::Break(ending),
                }
                self.shared.board.raise();
            }
        }
    }

    fn finish(self, ending: Ending) -> (Ending, (u64, u64)) {
        drop((self.microphone, self.speaker));
        self.interpreter.close();
        drop(self.hold);
        let playout = self.lanes.lock().playout;
        let (lines, paid) = self.session.finish(self.round, self.start.elapsed(), playout);
        lines.iter().for_each(|line| log!("{line}"));
        (ending, paid)
    }
}

// How a session went, with the seconds it heard and what it cost.
fn run_session(shared: &Shared, round: u32) -> (Ending, (u64, u64)) {
    let start = Instant::now();
    let to_failure = |line: String, fault: Fault| {
        log!("translator: {line}");
        (Ending::Failed(fault), (0, 0))
    };
    let hold = match shared.account.hold(Service::Gemini) {
        Ok(hold) => hold,
        Err(fault) => return to_failure(fault.to_string(), fault),
    };
    // The network may take long to come up: a screen left meanwhile has no session opened, which is paid by its seconds.
    if !shared.board.lock().is_wanted(round) {
        return (Ending::Done, (0, 0));
    }
    let mut interpreter = match Interpreter::open(&shared.account, hold.down()) {
        Ok(interpreter) => interpreter,
        Err(fault) => {
            log!("{}", session::to_no_session_line(start.elapsed().as_millis(), &fault));
            return (Ending::Failed(fault), (0, 0));
        }
    };
    let connect_time = start.elapsed();
    let (lanes, capture_flag) = match share_lanes() {
        Ok(shared) => shared,
        Err(e) => {
            interpreter.close();
            return (Ending::Failed(e.into()), (0, 0));
        }
    };
    let (microphone, speaker) = match (microphone(&lanes, &capture_flag), speaker(&lanes)) {
        (Ok(microphone), Ok(speaker)) => (microphone, speaker),
        (microphone, speaker) => {
            interpreter.close();
            let reason = microphone.err().or(speaker.err()).map_or_else(String::new, |e| e.to_string());
            return to_failure(format!("no sound for the session: {reason}"), Fault::Temporary(reason));
        }
    };
    interpreter.set_timeout(SEND_TIMEOUT);
    let result = interpreter.greet().inspect_err(|e| log!("translator: asking the model to introduce itself: {e}"));
    shared.board.tell(|state| state.stand(round));
    log!("{}", session::to_stood_line(round, connect_time.as_millis()));
    let session = Session::default();
    let mut run =
        SessionRun { shared, round, interpreter, hold, microphone, speaker, lanes, capture_flag, session, start };
    let ending = match result {
        Ok(()) => run.run(),
        Err(e) => Ending::Failed(e.into()),
    };
    run.finish(ending)
}

fn write_talk(shared: &Shared, seconds: u64, turns: &[Turn]) -> io::Result<String> {
    let stem = stem_now(InDirectory(&shared.data, TALKS))?;
    let (place, name) = (folder(SummaryKind::Talk, &stem), names::words_file(SummaryKind::Talk, &stem));
    shared.data.put(&place, &name, sheet::to_remarks_file(&stem, seconds, turns).as_bytes())?;
    Ok(stem)
}

fn work(shared: &Shared) -> ! {
    loop {
        let round = shared.board.wait(State::next_session);
        shared.stop.clear();
        shared.board.tell(|state| state.begin(round));
        let (ending, (seconds, micros)) = run_session(shared, round);
        ai::live::book_session(&shared.account, micros);
        let (turns, has_speech) = {
            let state = shared.board.lock();
            (state.dialogue().turns.clone(), state.dialogue().has_speech())
        };
        log!("{}", session::to_session_line(round, seconds, micros, turns.len()));
        if has_speech {
            match write_talk(shared, seconds, &turns) {
                Ok(stem) => {
                    log!("{}", session::to_kept_line(&stem));
                    shared.board.lock().note_kept(stem);
                    shared.board.raise();
                }
                Err(e) => log!("translator: the conversation is not kept: {e}"),
            }
        }
        // A session the screen let go of, a sleep's stop included, is no failure, whether its stop or the network's end came first.
        shared.board.tell(|state| state.end(round, &ending));
    }
}

/// The main loop's handle of the translator's thread.
pub struct Translator {
    shared: Arc<Shared>,
}

impl Translator {
    /// Starts the thread, idle until a session is wanted, with conversations on `data` and the model service through `account`.
    pub fn start(data: Data, account: Account) -> io::Result<Translator> {
        let shared = Arc::new(Shared { board: Board::new(State::default())?, stop: Wake::new()?, data, account });
        let worker = Arc::clone(&shared);
        sys::spawn_background("translator", move || work(&worker))?;
        Ok(Translator { shared })
    }

    /// Readable when a session or its conversation moves on.
    pub fn fd(&self) -> RawFd {
        self.shared.board.fd()
    }

    /// Sets the number of the session wanted, none for no session; one that is held ends when another or none is wanted.
    pub fn want(&self, round: Option<u32>) {
        if self.shared.board.lock().set_wanted(round) {
            self.shared.stop.raise();
            self.shared.board.notify();
        }
    }

    /// True while no session runs on the thread or waits to begin.
    pub fn is_off(&self) -> bool {
        self.shared.board.lock().is_off()
    }

    /// Takes the report for the screen.
    pub fn latest(&self) -> Report {
        self.shared.board.take(State::take_report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::tests::wait_until;
    use crate::sys::Epoll;
    use crate::wifi::radio::tests::without_networks;
    use r1_funcore::domain::cause::Cause;
    use r1_funcore::domain::voice::Phase;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn failed_session_reported_thread_rests() {
        let radio = without_networks();
        let translator = Translator::start(Data::unusable(), Account::new(Data::unusable(), radio.online())).unwrap();
        let mut epoll = Epoll::with_fd(translator.fd());
        assert!(translator.is_off() && translator.latest() == Report::default(), "no conversation yet");
        translator.want(Some(4));
        let mut phases = Vec::new();
        while phases.last().is_none_or(|(_, session)| *session == Phase::Connecting) {
            assert_eq!(epoll.wait(Some(Duration::from_secs(10))).unwrap(), vec![7]);
            let report = translator.latest();
            assert_eq!(report.remarks, None, "nobody has spoken");
            phases.extend(report.session);
        }
        assert_eq!(
            phases.last(),
            Some(&(4, Phase::Failed(Cause::SessionFailed))),
            "without a partition there is no key to ask the service with, and the screen is told so under the session's number"
        );
        translator.want(None);
        wait_until(|| translator.is_off());
        translator.want(Some(4));
        thread::yield_now();
        assert_eq!(translator.latest().session, None, "a session that was held and has ended is not begun again");
    }
}
