use crate::crypto::{self, Sum};
use crate::log;
use crate::net::web;
use crate::storage::slots;
use crate::sync::Board;
use crate::sys;
use crate::wifi::radio::{NetworkDown, Online};
use r1_funcore::base::handoff::Step;
use r1_funcore::codec::http::GET;
use r1_funcore::domain::update::{
    HEADERS, NO_KEY_LINE, Refusal, Release, State, Status, Trail, check_release_size, key, parse_build, read_release,
    release_address,
};
use r1_funcore::net::tls::Purpose;
use std::error::Error;
use std::io;
use std::os::fd::RawFd;
use std::sync::Arc;
use std::thread;

fn fetch(
    address: &str,
    down: &NetworkDown,
    mut check: impl FnMut(usize) -> Result<(), Refusal>,
) -> io::Result<Vec<u8>> {
    let mut trail = Trail::new(address).map_err(io::Error::other)?;
    loop {
        let target = trail.target().clone();
        let stream = web::reach(&target, Purpose::Http, down)?;
        let file = web::ask_once(stream, (GET, &target), (&HEADERS, &[]), |answer| {
            if !trail.follow(&answer.head).map_err(io::Error::other)? {
                return Ok(None);
            }
            answer.read_checked(|bytes| check(bytes).map_err(io::Error::other)).map(Some)
        })?;
        if let Some(file) = file {
            return Ok(file);
        }
    }
}

fn fetch_images(board: &Board<State>, release: &Release, down: &NetworkDown) -> io::Result<Vec<Vec<u8>>> {
    let mut images = Vec::new();
    for (index, image) in release.images.iter().enumerate() {
        let bytes = fetch(&release.address(image), down, |bytes| {
            board.tell(|state| state.note_bytes(release, index, bytes));
            image.check_size(bytes)
        })?;
        let mut sum = Sum::new();
        sum.add(&bytes);
        image.check(bytes.len(), &sum.hex()).map_err(io::Error::other)?;
        images.push(bytes);
    }
    Ok(images)
}

fn look(board: &Board<State>, online: &Online, key: &[u8; 32]) -> Result<Status, Box<dyn Error>> {
    board.tell(|state| state.note(Status::Checking));
    let version = sys::read_kernel_text(sys::KERNEL_VERSION)?;
    let build = parse_build(&version).ok_or("the kernel tells no number of its build")?;
    let hold = online.hold().map_err(|fault| fault.to_string())?;
    let file = fetch(&release_address(), hold.down(), check_release_size)?;
    let release = read_release(&file, |bytes, signature| crypto::is_ed25519_signed(key, bytes, signature))?;
    if !release.is_newer(build) {
        return Ok(Status::Current);
    }
    let images = fetch_images(board, &release, hold.down())?;
    drop(hold);
    board.tell(|state| state.note(Status::Writing));
    let named: Vec<(&str, &[u8])> =
        release.images.iter().zip(&images).map(|(image, bytes)| (image.partition, &bytes[..])).collect();
    slots::write_spare(&sys::read_kernel_text(sys::CMDLINE)?, &named)?;
    log!("{}", release.to_ready_line());
    Ok(Status::Ready(release.build))
}

fn work(board: &Board<State>, online: &Online) {
    sys::set_background_priority();
    while let Step::Serve(()) = board.wait(|state| state.orders.next_step()) {
        let status = match key() {
            None => {
                log!("{NO_KEY_LINE}");
                Status::Closed
            }
            Some(key) => look(board, online, &key).unwrap_or_else(|e| {
                log!("update: {e}");
                Status::Failed
            }),
        };
        board.lock().end(status, sys::boottime_seconds());
        board.raise();
    }
}

/// The main loop's handle of the thread that fetches newer firmware and writes it to the slot not running.
pub struct Updater {
    board: Arc<Board<State>>,
}

impl Updater {
    /// Starts the thread, which holds the network through `online` while it looks.
    pub fn start(online: Online) -> io::Result<Updater> {
        let board = Arc::new(Board::new(State::default())?);
        let worker = Arc::clone(&board);
        thread::Builder::new().name("update".into()).spawn(move || work(&worker, &online))?;
        Ok(Updater { board })
    }

    /// Readable when the status changed.
    pub fn fd(&self) -> RawFd {
        self.board.fd()
    }

    /// Sets whether newer firmware is looked for; the thread looks when that is due.
    pub fn want(&self, is_wanted: bool) {
        if self.board.lock().want(is_wanted, sys::boottime_seconds()) {
            self.board.notify();
        }
    }

    /// Takes the status, where it changed.
    pub fn latest(&self) -> Option<Status> {
        self.board.take(State::take_report)
    }

    /// True while no look is under way.
    pub fn is_off(&self) -> bool {
        self.board.lock().is_off()
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.board.lock().orders.close();
        self.board.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::served::serve_answers;
    use crate::sync::tests::wait_until;
    use crate::wifi::radio::tests::{up, without_networks};

    #[test]
    fn no_network_ends_the_look() {
        let radio = without_networks();
        let updater = Updater::start(radio.online()).unwrap();
        assert!(updater.is_off() && updater.latest().is_none());
        updater.want(false);
        assert!(updater.is_off(), "switched off, nothing is looked for");
        updater.want(true);
        let mut last = None;
        wait_until(|| {
            last = updater.latest().or(last);
            matches!(last, Some(Status::Failed | Status::Closed))
        });
        assert!(updater.is_off(), "and the look is over");
    }

    #[test]
    fn fetch_follows_and_stops_at_its_limit() {
        const MOVED: &str =
            "HTTP/1.1 302 Found\r\nLocation: /objects/update\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let found = |length: usize| {
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            [head.into_bytes(), vec![b'a'; length]].concat()
        };
        let fetched = |answers: Vec<Vec<u8>>| {
            let (target, requests) = serve_answers("/update.txt", answers);
            let address = format!("https://{}:{}{}", target.host, target.port, target.path);
            let file = fetch(&address, &up(), check_release_size).map_err(|e| e.to_string());
            (file, requests.recv().unwrap().into_iter().map(|(_, request, _)| request).collect::<Vec<_>>())
        };
        let (file, requests) = fetched(vec![MOVED.into(), found(300)]);
        assert_eq!(file, Ok(vec![b'a'; 300]));
        assert!(requests[0].starts_with("GET /update.txt ") && requests[1].starts_with("GET /objects/update "));
        assert_eq!(fetched(vec![found(5000)]).0, Err(Refusal::Unreadable.to_string()));
    }
}
