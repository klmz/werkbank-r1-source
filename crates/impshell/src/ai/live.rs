use super::{Account, Session};
use crate::wifi::radio::NetworkDown;
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::live::{self, Uplink};
use r1_funcore::ai::models::interpreter::{ADDRESS, TIMEOUT};
use r1_funcore::net::websocket::Kind;
use std::io;

/// A translator's session: the microphone's sound up, the live model's voice and words down.
pub type Interpreter = Session<Uplink>;

impl Interpreter {
    /// Opens a session in the stay `down` and starts it.
    pub fn open(account: &Account, down: &NetworkDown) -> Result<Interpreter, Fault> {
        Session::reach(account, ADDRESS, down, TIMEOUT, Uplink::default())?.begin(&live::session_start())
    }

    /// Has the model introduce itself.
    pub fn greet(&mut self) -> io::Result<()> {
        self.send(&live::greeting())
    }

    pub fn send_samples(&mut self, samples: &[i16]) -> io::Result<()> {
        self.socket.send(Kind::Text, self.context.encode(samples).as_bytes())
    }
}

/// Books a session at `micros` millionths of a dollar, where it cost anything.
pub fn book_session(account: &Account, micros: u64) {
    account.add(|ledger, year, month| ledger.add_session(year, month, micros));
}
