use super::http;
use super::pool::Pool;
use super::tls::Stream;
use super::web;
use crate::wifi::radio::NetworkDown;
use r1_funcore::net::call::Call;
use r1_funcore::net::tls::Purpose;
use std::io;
use std::time::Instant;

/// Asks calls, each over a connection an earlier one left open where the call may be asked twice.
#[derive(Default)]
pub struct Caller {
    pool: Pool,
}

impl Caller {
    // Asks one call over a connection, which is left open for the next where it may be.
    fn exchange(&self, mut stream: Stream, call: &Call) -> io::Result<(u16, Vec<u8>)> {
        let start = Instant::now();
        stream.set_fetch_start(start);
        call.silence.into_iter().for_each(|silence| stream.set_timeout(silence));
        http::send(&mut stream, call.method, &call.target, &call.headers(), &call.body)?;
        let mut answer = http::answer(&mut stream, call.method)?;
        let body = answer.read_document(start)?;
        let (status, is_reusable) = (answer.head.status, answer.is_reusable());
        if is_reusable {
            self.pool.put(&call.target, stream);
        } else {
            stream.close();
        }
        Ok((status, body))
    }

    /// Asks a call in the stay `down`; returns its answer's status and body.
    pub fn ask(&self, call: &Call, down: &NetworkDown) -> io::Result<(u16, Vec<u8>)> {
        let idle = if call.may_reuse() { self.pool.take(&call.target, down) } else { None };
        match idle.and_then(|stream| self.exchange(stream, call).ok()) {
            Some(answered) => Ok(answered),
            None => self.exchange(web::reach(&call.target, Purpose::Http, down)?, call),
        }
    }
}
