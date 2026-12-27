mod talk;

pub use talk::Talk;

use crate::log;
use crate::net::call::Caller;
use crate::storage::Data;
use crate::sync::Board;
use crate::sys;
use crate::wifi::radio::{NetworkDown, Online};
use r1_funcore::domain::desk::{
    Access, DIRECTORY, FILE, FORGOTTEN_LINE, Fault, Found, Look, Next, Order, Piece, Place, Report, State, Task,
    check_answer, pairing_call,
};
use r1_funcore::net::call::Call;
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::thread;

struct Worker {
    board: Arc<Board<State>>,
    data: Data,
    online: Online,
    caller: Caller,
}

fn read_access(data: &Data) -> Access {
    let text = data.text(DIRECTORY, FILE).inspect_err(|e| log!("desk: reading what is kept: {e}"));
    text.ok().flatten().as_deref().map(Access::parse).unwrap_or_default()
}

fn log_fault<T>(result: Result<T, Fault>) -> Result<T, Fault> {
    result.inspect_err(|fault| log!("{}", fault.to_line()))
}

impl Worker {
    fn ask(&self, call: &Call, down: &NetworkDown) -> Result<Vec<u8>, Fault> {
        let (status, body) = self.caller.ask(call, down).map_err(|e| {
            log!("desk: {call:?}: {e}");
            Fault::NoAnswer
        })?;
        check_answer(status, &body).map(|()| body)
    }

    fn ask_alone(&self, call: &Call) -> Result<Vec<u8>, Fault> {
        let hold = self.online.hold().map_err(|_| Fault::Offline)?;
        self.ask(call, hold.down())
    }

    fn look(&self, look: &Look) -> Result<Found, Fault> {
        let hold = self.online.hold().map_err(|_| Fault::Offline)?;
        let answers = look.calls.iter().map(|call| self.ask(call, hold.down())).collect::<Result<Vec<_>, Fault>>()?;
        look.read(&answers).ok_or(Fault::NoAnswer)
    }

    fn keep(&self, piece: Piece) -> Result<Access, Fault> {
        let kept = self.board.lock().access();
        let access = match piece {
            Piece::Pairing { door, code } => {
                let call = pairing_call(&door, &code).ok_or(Fault::NoAnswer)?;
                kept.with_pairing(&door, &self.ask_alone(&call)?).ok_or(Fault::NoAnswer)?
            }
            Piece::Voice(key) => kept.with_voice(key),
        };
        self.data.put(DIRECTORY, FILE, access.to_text().as_bytes()).map_err(|e| {
            log!("desk: keeping what was handed over: {e}");
            Fault::NoAnswer
        })?;
        Ok(access)
    }

    fn forget(&self) -> io::Result<()> {
        self.data.remove(DIRECTORY, FILE)?;
        log!("{FORGOTTEN_LINE}");
        Ok(())
    }

    fn serve(&self, task: Task) {
        match task {
            Task::Read => {
                self.data.wait_settled();
                let access = read_access(&self.data);
                self.board.lock().end_read(access);
            }
            Task::Keep(piece) => {
                let result = log_fault(self.keep(piece));
                self.board.lock().end_keep(result);
            }
            Task::Forget => {
                let is_forgotten = self.forget().inspect_err(|e| log!("desk: forgetting: {e}")).is_ok();
                self.board.lock().end_forget(is_forgotten);
            }
            Task::Say(call) => {
                let result = log_fault(self.ask_alone(&call).map(drop));
                self.board.lock().end_say(result);
            }
            Task::Approve(call) => {
                let result = log_fault(self.ask_alone(&call).map(drop));
                self.board.lock().end_approve(result);
            }
            Task::Look(look) => {
                let result = log_fault(self.look(&look));
                self.board.lock().end_look(result, sys::boottime_seconds());
            }
        }
        self.board.raise();
    }

    fn run(&self) {
        let mut state = self.board.lock();
        loop {
            state = match state.next(sys::boottime_seconds()) {
                Next::Do(task) => {
                    drop(state);
                    self.serve(task);
                    self.board.lock()
                }
                Next::Wait(None) => self.board.sleep(state),
                Next::Wait(Some(limit)) => self.board.sleep_within(state, limit),
                Next::End => return,
            };
        }
    }
}

/// The main loop's handle of the thread that asks werkbank for what shows of it and hands it the owner's words.
pub struct Desk {
    board: Arc<Board<State>>,
}

impl Desk {
    /// Starts the thread, which reads what is kept once the partition is ready.
    pub fn start(data: Data, online: Online) -> io::Result<Desk> {
        let board = Arc::new(Board::new(State::default())?);
        let worker = Worker { board: Arc::clone(&board), data, online, caller: Caller::default() };
        thread::Builder::new().name("desk".into()).spawn(move || worker.run())?;
        Ok(Desk { board })
    }

    /// Readable when there is something to report.
    pub fn fd(&self) -> RawFd {
        self.board.fd()
    }

    /// Sets what of werkbank shows; none asks for nothing.
    pub fn want(&self, place: Option<Place>) {
        if self.board.lock().want(place) {
            self.board.notify();
        }
    }

    pub fn ask(&self, order: Order) {
        self.board.lock().order(order);
        self.board.notify();
    }

    pub fn latest(&self) -> Report {
        self.board.take(State::take_report)
    }

    /// True while nothing is under way or ordered.
    pub fn is_off(&self) -> bool {
        self.board.lock().is_off()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.board.lock().close();
        self.board.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::served::serve_answers;
    use crate::sync::tests::wait_until;
    use crate::wifi::radio::tests::{up, without_networks};

    fn answer(status: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    fn root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("r1-desk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn token() -> String {
        format!(r#"{{"token":"wbr_{}"}}"#, "a".repeat(43))
    }

    #[test]
    fn asked_over_one_connection() {
        let projects = r#"{"projects":[{"id":"app-a","name":"A","waiting":{"reviews":0,"questions":0}}]}"#;
        let answers = vec![
            answer("200 OK", &token()),
            answer("200 OK", projects),
            answer("200 OK", projects),
            answer("403 Forbidden", r#"{"error":"Wrong PIN, 4 tries left."}"#),
        ];
        let (target, requests) = serve_answers("/", answers);
        let root = root("asked");
        let board = Arc::new(Board::new(State::default()).unwrap());
        let (data, online) = (Data::with_root(&root), without_networks().online());
        let worker = Worker { board, data, online, caller: Caller::default() };
        let (door, down) = (format!("https://{}:{}/r1", target.host, target.port), up());
        let paired = worker.ask(&pairing_call(&door, "wbp_x").unwrap(), &down).unwrap();
        let mut state = State::default();
        state.end_read(Access::default().with_pairing(&door, &paired).unwrap());
        state.want(Some(Place::Projects));
        let Next::Do(Task::Look(look)) = state.next(0) else { panic!("what shows is asked for") };
        for _ in 0..2 {
            assert!(look.read(&[worker.ask(&look.calls[0], &down).unwrap()]).is_some());
        }
        state.order(Order::Approve { project: "app-a".into(), id: 1, revision: 0, pin: "000000".into() });
        let Next::Do(Task::Approve(call)) = state.next(0) else { panic!("an order goes first") };
        assert_eq!(worker.ask(&call, &down), Err(Fault::Told("Wrong PIN, 4 tries left.".into())));
        let requests = requests.recv().unwrap();
        assert!(requests[0].1.starts_with("POST /r1/pair ") && !requests[0].1.contains("Authorization"));
        assert!(requests[1].1.starts_with("POST /r1 ") && requests[1].1.contains("Bearer wbr_"));
        assert_eq!(requests[1].0, requests[2].0, "looks go over one connection");
        assert_ne!(requests[2].0, requests[3].0, "an approval over one of its own");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn kept_read_and_forgotten() {
        let root = root("kept");
        let data = Data::with_root(&root);
        let access = Access::default().with_pairing("https://desk.example.org/r1", token().as_bytes()).unwrap();
        data.put(DIRECTORY, FILE, access.to_text().as_bytes()).unwrap();
        let desk = Desk::start(data, without_networks().online()).unwrap();
        let key = format!("sk_{}", "a".repeat(48));
        desk.ask(Order::Keep(Piece::parse(&key).unwrap()));
        let file = root.join(DIRECTORY).join(FILE);
        wait_until(|| std::fs::read_to_string(&file).is_ok_and(|text| text.contains(&key) && text.contains("wbr_")));
        desk.ask(Order::Forget);
        wait_until(|| !file.exists());
        drop(desk);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
