mod ports;
mod talk;

pub use talk::Talk;

use crate::log;
use crate::storage::Data;
use crate::sync::Mailbox;
use crate::sys::{self, Epoll};
use ports::Ports;
use r1_funcore::domain::keyboard::{
    BOND_FILE, DIRECTORY, LAYOUT_FILE, Order, PROGRAMS_FILE, Port, Report, Session, State, Step,
};
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

// After the ports' own tokens.
const WISH: u64 = Port::ALL.len() as u64;
const DOOR: u64 = WISH + 1;

struct Worker {
    shared: Arc<Mailbox<State>>,
    data: Data,
    epoll: Epoll,
    ports: Option<Ports>,
    session: Session,
}

fn read_kept(data: &Data, file: &str) -> String {
    let text = data.text(DIRECTORY, file).inspect_err(|e| log!("keyboard: reading {file}: {e}"));
    text.ok().flatten().unwrap_or_default()
}

impl Worker {
    fn new(shared: Arc<Mailbox<State>>, data: Data) -> io::Result<Worker> {
        let mut epoll = Epoll::new()?;
        epoll.add(shared.nudge_fd(), WISH)?;
        Ok(Worker { shared, data, epoll, ports: None, session: Session::new("", "", "") })
    }

    fn unwatch(&mut self, fd: RawFd) {
        if let Err(e) = self.epoll.remove(fd) {
            log!("keyboard: ending a watch: {e}");
        }
    }

    fn open(&mut self) {
        let result = Ports::open().and_then(|ports| {
            for (fd, port) in ports.fds() {
                self.epoll.add(fd, port.to_token())?;
            }
            self.epoll.add(ports.door_fd(), DOOR)?;
            Ok(ports)
        });
        let address = ports::read_address().inspect_err(|e| log!("keyboard: the factory's address: {e}")).ok();
        self.ports = result.inspect_err(|e| log!("keyboard: opening: {e}")).ok();
        self.session.end_open(self.ports.is_some(), address, sys::boottime_ns());
    }

    fn hang_up(&mut self) {
        if let Some(fd) = self.ports.as_ref().and_then(Ports::computer_fd) {
            self.unwatch(fd);
        }
        self.ports.iter_mut().for_each(Ports::hang_up);
    }

    fn close(&mut self) {
        self.hang_up();
        if let Some(ports) = self.ports.take() {
            ports.fds().into_iter().for_each(|(fd, _)| self.unwatch(fd));
            self.unwatch(ports.door_fd());
        }
    }

    fn write(&mut self, port: Port, bytes: &[u8]) {
        let Some(ports) = &self.ports else { return };
        match (ports.write(port, bytes), port) {
            (Ok(()), _) => {}
            (Err(e), Port::Computer) if e.kind() == io::ErrorKind::WouldBlock => {
                self.session.put_back(sys::boottime_ns());
            }
            (Err(e), Port::Computer) => {
                log!("keyboard: telling the computer: {e}");
                self.session.lose_computer();
            }
            // The kernel takes no packet for a controller without power, as one still on its way when it goes off.
            (Err(e), Port::Host) => log!("keyboard: a packet the kernel does not take: {e}"),
            (Err(e), _) => {
                log!("keyboard: writing to {port:?}: {e}");
                self.session.fail("a port takes nothing");
            }
        }
    }

    fn keep(&self, file: &str, text: Option<&str>) {
        let result = match text {
            Some(text) => self.data.put(DIRECTORY, file, text.as_bytes()),
            None => self.data.remove(DIRECTORY, file),
        };
        if let Err(e) = result {
            log!("keyboard: keeping {file}: {e}");
        }
    }

    fn greet(&mut self) {
        self.hang_up();
        let Some(ports) = &mut self.ports else { return };
        match ports.greet().and_then(|fd| self.epoll.add(fd, Port::Computer.to_token())) {
            Ok(()) => self.session.greet(),
            Err(e) => log!("keyboard: a computer's connection: {e}"),
        }
    }

    fn hear(&mut self, port: Port) {
        let Some(ports) = &self.ports else { return };
        match (ports.read(port), port) {
            (Ok(bytes), _) => bytes.iter().for_each(|bytes| self.session.hear(port, bytes, sys::boottime_ns())),
            (Err(_), Port::Computer) => self.session.lose_computer(),
            (Err(e), _) => {
                log!("keyboard: reading from {port:?}: {e}");
                self.session.fail("a port has ended");
            }
        }
    }

    fn look_at_level(&mut self) {
        self.ports.iter().filter_map(Ports::level).for_each(|level| self.session.set_level(level));
    }

    fn wait(&mut self, limit: Option<Duration>) -> io::Result<()> {
        for token in self.epoll.wait(limit)? {
            self.look_at_level();
            match token {
                WISH => {
                    let wish = self.shared.take(State::take_wish);
                    self.session.take_wish(wish, sys::boottime_ns());
                }
                DOOR => self.greet(),
                token => self.hear(Port::ALL[token as usize]),
            }
        }
        self.look_at_level();
        Ok(())
    }

    fn tell(&self) {
        let (standing, is_on) = (self.session.standing(), self.session.is_on());
        if self.shared.board.lock().stand(standing, is_on) {
            self.shared.board.raise();
        }
    }

    fn run(&mut self) {
        self.data.wait_settled();
        let [bond, layout, programs] = [BOND_FILE, LAYOUT_FILE, PROGRAMS_FILE].map(|file| read_kept(&self.data, file));
        self.session = Session::new(&bond, &layout, &programs);
        loop {
            let step = self.session.next_step(sys::boottime_ns());
            self.tell();
            match step {
                Step::Open => self.open(),
                Step::Write(port, bytes) => self.write(port, &bytes),
                Step::HangUp => self.hang_up(),
                Step::Close => self.close(),
                Step::Keep(file, text) => self.keep(file, text.as_deref()),
                Step::Log(line) => log!("{line}"),
                Step::Wait(limit) => {
                    if let Err(e) = self.wait(limit) {
                        return log!("keyboard: waiting: {e}");
                    }
                }
                Step::End => return,
            }
        }
    }
}

/// The main loop's handle of the thread that is a computer's keyboard.
pub struct Keyboard {
    shared: Arc<Mailbox<State>>,
}

impl Keyboard {
    /// Starts the thread, which leaves the chip off until it is wanted.
    pub fn start(data: Data) -> io::Result<Keyboard> {
        let shared = Arc::new(Mailbox::new(State::default())?);
        let mut worker = Worker::new(Arc::clone(&shared), data)?;
        thread::Builder::new().name("keyboard".into()).spawn(move || worker.run())?;
        Ok(Keyboard { shared })
    }

    /// Readable when there is something to report.
    pub fn fd(&self) -> RawFd {
        self.shared.board.fd()
    }

    /// Sets whether the computer's keyboard is on.
    pub fn want(&self, is_wanted: bool) {
        self.shared.tell(|state| state.want(is_wanted));
    }

    pub fn ask(&self, order: Order) {
        self.shared.hand(|state| state.order(order));
    }

    pub fn latest(&self) -> Report {
        self.shared.board.take(State::take_report)
    }

    /// True while the chip is off and stays so.
    pub fn is_off(&self) -> bool {
        self.shared.board.lock().is_off()
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        self.shared.hand(State::close);
    }
}
