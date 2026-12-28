mod talk;

pub use talk::Talk as Speech;

use crate::log;
use crate::net::websocket::{Incoming, Socket};
use crate::storage::Data;
use crate::sync::Mailbox;
use crate::sys::{self, Epoll};
use crate::wifi::radio::{Hold, Online};
use r1_funcore::codec::http::Target;
use r1_funcore::domain::house::{Access, DIRECTORY, Fault};
use r1_funcore::domain::remote::{FILE, Next, Order, Report, State, Talk, read_choice, to_choice_text};
use r1_funcore::net::tls::Purpose;
use r1_funcore::net::websocket::{Kind, Message};
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(15);
const SOCKET: u64 = 0;
const NUDGE: u64 = 1;

struct Worker {
    mailbox: Arc<Mailbox<State>>,
    data: Data,
    online: Online,
}

fn failed(effect: &str, e: impl std::fmt::Display) -> Fault {
    log!("remote: {effect}: {e}");
    Fault::NoAnswer
}

impl Worker {
    fn read(&self) -> Option<String> {
        self.data.wait_settled();
        let text = self.data.text(DIRECTORY, FILE).inspect_err(|e| log!("remote: reading the choice: {e}")).ok()??;
        read_choice(&text)
    }

    fn keep(&self, path: &str) {
        if let Err(e) = self.data.put(DIRECTORY, FILE, to_choice_text(path).as_bytes()) {
            log!("remote: keeping the choice: {e}");
        }
    }

    fn hold(&self) -> Result<Hold, Fault> {
        self.online.hold_quietly().map_err(|_| Fault::Offline)
    }

    fn converse(&self, epoll: &mut Epoll, socket: &mut Socket, talk: &mut Talk) -> Result<(), Fault> {
        epoll.add(socket.fd(), SOCKET).map_err(|e| failed("waiting", e))?;
        loop {
            loop {
                match socket.next_message(false, Message::into_text).map_err(|e| failed("reading", e))? {
                    Incoming::Message(text) => {
                        talk.take(&text, sys::boottime_ms())?;
                        socket.give_back(text.into_bytes());
                    }
                    Incoming::Nothing => break,
                    Incoming::Closed => return Err(failed("reading", "closed")),
                }
            }
            let exchange = |state: &mut State| (state.exchange(talk, sys::boottime_ms()), state.take_unkept());
            let (limit, unkept) = self.mailbox.take(exchange);
            self.mailbox.board.raise();
            for frame in talk.take_frames() {
                socket.send(Kind::Text, frame.as_bytes()).map_err(|e| failed("sending", e))?;
            }
            unkept.iter().for_each(|path| self.keep(path));
            let Some(limit) = limit? else {
                return Ok(());
            };
            epoll.wait(Some(limit)).map_err(|e| failed("waiting", e))?;
        }
    }

    fn talk(&self, epoll: &mut Epoll, target: &Target, talk: &mut Talk) -> Result<(), Fault> {
        let hold = self.hold()?;
        let socket = Socket::reach(target, Purpose::Http, &[], TIMEOUT, hold.down());
        let mut socket = socket.map_err(|e| failed("the socket", e))?;
        let result = self.converse(epoll, &mut socket, talk);
        socket.close();
        result
    }

    fn run(&self, mut epoll: Epoll) {
        loop {
            let next = self.mailbox.take(|state| state.next(sys::boottime_ms()));
            self.mailbox.board.raise();
            match next {
                Next::Read => {
                    let choice = self.read();
                    self.mailbox.board.lock().end_read(choice);
                }
                Next::Keep(path) => self.keep(&path),
                Next::Talk(target, mut talk) => {
                    let result = self.talk(&mut epoll, &target, &mut talk);
                    let result = result.inspect_err(|fault| log!("{}", fault.to_line()));
                    self.mailbox.board.lock().end_talk(result, sys::boottime_ms());
                }
                Next::Wait(limit) => {
                    if let Err(e) = epoll.wait(limit) {
                        return log!("remote: waiting: {e}");
                    }
                }
                Next::End => return,
            }
        }
    }
}

/// The main loop's handle of the thread that has the dashboard and its states from Home Assistant while it shows, and hands it what the owner sets there.
pub struct Remote {
    mailbox: Arc<Mailbox<State>>,
}

impl Remote {
    /// Starts the thread, which reads the kept choice of a dashboard once the partition is ready.
    pub fn start(data: Data, online: Online) -> io::Result<Remote> {
        let mailbox = Arc::new(Mailbox::new(State::default())?);
        let worker = Worker { mailbox: Arc::clone(&mailbox), data, online };
        let mut epoll = Epoll::new()?;
        epoll.add(mailbox.nudge_fd(), NUDGE)?;
        thread::Builder::new().name("remote".into()).spawn(move || worker.run(epoll))?;
        Ok(Remote { mailbox })
    }

    /// Readable when there is something to report.
    pub fn fd(&self) -> RawFd {
        self.mailbox.board.fd()
    }

    /// Takes the connection to Home Assistant as it is kept now.
    pub fn set_access(&self, access: Option<Access>) {
        self.mailbox.hand(|state| state.set_access(access));
    }

    /// Sets whether the dashboard shows.
    pub fn want(&self, is_wanted: bool) {
        self.mailbox.tell(|state| state.want(is_wanted));
    }

    pub fn ask(&self, order: Order) {
        self.mailbox.hand(|state| state.order(order));
    }

    pub fn latest(&self) -> Report {
        self.mailbox.board.take(State::take_report)
    }

    /// True while no conversation goes on.
    pub fn is_off(&self) -> bool {
        self.mailbox.board.lock().is_off()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.mailbox.hand(State::close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::served::{Peer, serve};
    use crate::sync::tests::wait_until;
    use crate::wifi::radio::tests::{up, without_networks};
    use r1_funcore::domain::house::Piece;
    use std::sync::atomic::{AtomicBool, Ordering};

    const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJhYmMifQ.c2lnbmF0dXJl-_x";

    fn root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("r1-remote-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn access(address: &str) -> Access {
        Access::new(&[7; 16]).with(Piece::parse(&format!("{address} {TOKEN}")).unwrap())
    }

    #[test]
    fn chosen_dashboard_asked_and_kept() {
        const ASKED: &str = r#""lovelace/config","url_path":"r1-remote""#;
        let is_asked = Arc::new(AtomicBool::new(false));
        let does_ask = Arc::clone(&is_asked);
        let (target, server) = serve("/", move |connection| {
            let mut peer = Peer(connection);
            let request = peer.greet();
            peer.write_text(r#"{"type":"auth_required"}"#);
            let auth = peer.read_text().unwrap();
            peer.write_text(r#"{"type":"auth_ok"}"#);
            let mut asked = Vec::new();
            while let Some(text) = peer.read_text() {
                does_ask.fetch_or(text.contains(ASKED), Ordering::Relaxed);
                asked.push(text);
            }
            (request, auth, asked)
        });
        let root = root("found");
        let mailbox = Arc::new(Mailbox::new(State::default()).unwrap());
        let online = without_networks().online();
        let worker = Worker { mailbox: Arc::clone(&mailbox), data: Data::with_root(&root), online };
        let mut epoll = Epoll::with_fd(mailbox.nudge_fd());
        let next = || mailbox.take(|state| state.next(sys::boottime_ms()));
        assert!(matches!(next(), Next::Read));
        mailbox.board.lock().end_read(worker.read());
        mailbox.hand(|state| state.set_access(Some(access(&format!("https://{}:{}", target.host, target.port)))));
        mailbox.tell(|state| state.want(true));
        let Next::Talk(target, mut talk) = next() else { panic!("a dashboard that shows is asked for") };
        assert_eq!(target.path, "/api/websocket");
        let mut socket = Socket::reach(&target, Purpose::Http, &[], TIMEOUT, &up()).unwrap();
        thread::scope(|scope| {
            let conversation = scope.spawn(|| {
                let result = worker.converse(&mut epoll, &mut socket, &mut talk);
                socket.close();
                result
            });
            mailbox.hand(|state| state.order(Order::Choose("r1-remote".into())));
            wait_until(|| worker.read().is_some() && is_asked.load(Ordering::Relaxed));
            mailbox.tell(|state| state.want(false));
            assert_eq!(conversation.join().unwrap(), Ok(()), "it ends with the screen");
        });
        assert_eq!(worker.read().as_deref(), Some("r1-remote"), "the next start shows it");
        let (request, auth, asked) = server.join().unwrap();
        assert!(!request.contains(TOKEN) && auth.contains(TOKEN));
        assert!(asked.iter().any(|text| text.contains(ASKED)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn thread_ends_without_network() {
        let root = root("offline");
        let remote = Remote::start(Data::with_root(&root), without_networks().online()).unwrap();
        remote.set_access(Some(access("https://ha.example.org")));
        remote.want(true);
        let board = Arc::clone(&remote.mailbox);
        drop(remote);
        wait_until(|| Arc::strong_count(&board) == 1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
