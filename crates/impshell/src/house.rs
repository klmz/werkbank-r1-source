use crate::crypto;
use crate::log;
use crate::net::pool::Pool;
use crate::net::tls::Stream;
use crate::net::{http, web};
use crate::storage::Data;
use crate::sync::Board;
use crate::sys;
use crate::wifi::radio::{self, NetworkDown, Online};
use r1_funcore::domain::house::{
    Access, DIRECTORY, FILE, FORGOTTEN_LINE, Fault, Found, Look, Next, Order, Piece, Report, Request, State, Task,
    check_status, read_cards, read_state,
};
use r1_funcore::net::tls::Purpose;
use std::error::Error;
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

struct Worker {
    board: Arc<Board<State>>,
    data: Data,
    online: Online,
    pool: Pool,
}

fn failed(effect: &str, e: impl std::fmt::Display) -> Fault {
    log!("house: {effect}: {e}");
    Fault::NoAnswer
}

impl Worker {
    // Asks one request over a connection, which is left open for the next where it may be.
    fn exchange(&self, mut stream: Stream, request: &Request) -> io::Result<(u16, Vec<u8>)> {
        let start = Instant::now();
        stream.set_fetch_start(start);
        http::send(&mut stream, request.method, &request.target, &request.headers(), &request.body)?;
        let mut answer = http::answer(&mut stream, request.method)?;
        let body = answer.read_document(start)?;
        let (status, is_reusable) = (answer.head.status, answer.is_reusable());
        if is_reusable {
            self.pool.put(&request.target, stream);
        } else {
            stream.close();
        }
        Ok((status, body))
    }

    fn ask(&self, request: &Request, down: &NetworkDown) -> Result<Vec<u8>, Fault> {
        let idle = if request.may_reuse() { self.pool.take(&request.target, down) } else { None };
        let reused = idle.and_then(|stream| self.exchange(stream, request).ok());
        let (status, body) = match reused {
            Some(answered) => answered,
            None => web::reach(&request.target, Purpose::Http, down)
                .and_then(|stream| self.exchange(stream, request))
                .map_err(|e| failed(&format!("{request:?}"), e))?,
        };
        check_status(status).map(|()| body)
    }

    fn hold(&self) -> Result<radio::Hold, Fault> {
        self.online.hold_quietly().map_err(|_| Fault::Offline)
    }

    fn look(&self, look: &Look) -> Result<Found, Fault> {
        let hold = self.hold()?;
        if let Some(registration) = &look.registration {
            self.ask(registration, hold.down())?;
        }
        let cards = read_cards(&self.ask(&look.cards, hold.down())?).ok_or(Fault::NoAnswer)?;
        let mut states = Vec::new();
        for (id, request) in &look.entities {
            let state = self.ask(request, hold.down()).ok().and_then(|answer| read_state(&answer));
            states.extend(state.map(|state| (id.clone(), state)));
        }
        Ok(Found { cards, states })
    }

    fn read(&self) -> Option<Access> {
        self.data.wait_settled();
        let text =
            self.data.text(DIRECTORY, FILE).inspect_err(|e| log!("house: reading the connection: {e}")).ok()??;
        Access::parse(&text)
    }

    fn keep(&self, piece: Piece) -> Result<Access, Box<dyn Error>> {
        let kept = self.board.lock().access();
        let access = match kept {
            Some(access) => access,
            None => Access::new(&crypto::random().ok_or("no random bytes")?),
        };
        let access = access.with(piece);
        self.data.put(DIRECTORY, FILE, access.to_text().as_bytes())?;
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
                let access = self.read();
                self.board.lock().end_read(access);
            }
            Task::Keep(piece) => {
                let access = self.keep(piece).inspect_err(|e| log!("house: keeping the connection: {e}")).ok();
                self.board.lock().end_keep(access);
            }
            Task::Forget => {
                let is_forgotten = self.forget().inspect_err(|e| log!("house: forgetting: {e}")).is_ok();
                self.board.lock().end_forget(is_forgotten);
            }
            Task::Press(request) => {
                let result = self.hold().and_then(|hold| self.ask(&request, hold.down())).map(drop);
                let result = result.inspect_err(|fault| log!("{}", fault.to_line()));
                self.board.lock().end_press(result);
            }
            Task::Look(look) => {
                let result = self.look(&look).inspect_err(|fault| log!("{}", fault.to_line()));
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

/// The main loop's handle of the thread that asks Home Assistant for its cards and hands it the owner's presses.
pub struct House {
    board: Arc<Board<State>>,
}

impl House {
    /// Starts the thread, which reads the kept connection once the partition is ready.
    pub fn start(data: Data, online: Online) -> io::Result<House> {
        let board = Arc::new(Board::new(State::default())?);
        let worker = Worker { board: Arc::clone(&board), data, online, pool: Pool::default() };
        thread::Builder::new().name("house".into()).spawn(move || worker.run())?;
        Ok(House { board })
    }

    /// Readable when there is something to report.
    pub fn fd(&self) -> RawFd {
        self.board.fd()
    }

    /// Sets whether the device is awake, and the entities whose states show while the cards do.
    pub fn want(&self, is_awake: bool, entities: Option<Vec<String>>) {
        if self.board.lock().want(is_awake, entities, sys::realtime_seconds()) {
            self.board.notify();
        }
    }

    pub fn ask(&self, order: Order) {
        self.board.lock().order(order);
        self.board.notify();
    }

    /// When a sleeping device is to be woken for a look, by UTC.
    pub fn next_alarm_s(&self) -> Option<u64> {
        self.board.lock().next_alarm_s()
    }

    /// Takes the alarm, whose look then waits for the radio.
    pub fn take_alarm(&self) {
        self.board.lock().take_alarm(sys::realtime_seconds());
    }

    /// Has the look the alarm asked for begin, the radio off its rest.
    pub fn grant_radio(&self, _: &radio::Grant) {
        if self.board.lock().grant_radio() {
            self.board.notify();
        }
    }

    pub fn latest(&self) -> Report {
        self.board.take(State::take_report)
    }

    /// True while nothing is under way or owed.
    pub fn is_off(&self) -> bool {
        self.board.lock().is_off()
    }
}

impl Drop for House {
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
    use r1_funcore::domain::house::check_status;

    const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJhYmMifQ.c2lnbmF0dXJl-_x";
    const CARDS: &str = r#"{"cards": [{"id": "a", "title": "Hello", "updated_at": 5}]}"#;

    fn answer(status: &str, body: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    fn root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("r1-house-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn worker(root: &std::path::Path) -> Worker {
        let board = Arc::new(Board::new(State::default()).unwrap());
        Worker { board, data: Data::with_root(root), online: without_networks().online(), pool: Pool::default() }
    }

    fn next(worker: &Worker) -> Task {
        match worker.board.lock().next(0) {
            Next::Do(task) => task,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn connection_kept_and_asked() {
        let answers = vec![
            answer("200 OK", r#"{"ok": true}"#),
            answer("200 OK", CARDS),
            answer("200 OK", CARDS),
            answer("401 Unauthorized", "401: Unauthorized"),
        ];
        let (target, requests) = serve_answers("/", answers);
        let root = root("kept");
        let worker = worker(&root);
        worker.serve(next(&worker));
        let code = format!("https://{}:{} {TOKEN}", target.host, target.port);
        worker.board.lock().order(Order::Keep(Piece::parse(&code).unwrap()));
        worker.serve(next(&worker));
        worker.board.lock().want(true, None, 0);
        let Task::Look(look) = next(&worker) else { panic!("a connection that is whole is looked over") };
        let down = up();
        worker.ask(look.registration.as_ref().unwrap(), &down).unwrap();
        for _ in 0..2 {
            assert_eq!(read_cards(&worker.ask(&look.cards, &down).unwrap()).unwrap().len(), 1);
        }
        assert_eq!(worker.ask(&look.cards, &down), Err(Fault::Refused));
        let requests = requests.recv().unwrap();
        assert!(requests[0].1.starts_with("POST /api/miniem/register ") && requests[0].1.contains(TOKEN));
        assert!(requests[1].1.starts_with("GET /api/miniem/cards?device_id="));
        assert_eq!(requests[1].0, requests[2].0, "looks go over one connection");
        let again = self::worker(&root);
        again.serve(next(&again));
        again.board.lock().want(true, None, 0);
        assert!(matches!(next(&again), Task::Look(_)), "the next start reads it");
        again.board.lock().order(Order::Forget);
        again.serve(next(&again));
        assert!(!root.join(DIRECTORY).join(FILE).exists());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(check_status(200), Ok(()));
    }

    #[test]
    fn no_network_is_told_and_the_thread_ends() {
        let root = root("offline");
        let access = Access::new(&[7; 16]).with(Piece::parse(&format!("https://ha.example.org {TOKEN}")).unwrap());
        let data = Data::with_root(&root);
        data.put(DIRECTORY, FILE, access.to_text().as_bytes()).unwrap();
        let house = House::start(data, without_networks().online()).unwrap();
        house.want(true, None);
        wait_until(|| house.latest().fault == Some(Some(Fault::Offline)));
        assert!(house.next_alarm_s().is_none());
        drop(house);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
