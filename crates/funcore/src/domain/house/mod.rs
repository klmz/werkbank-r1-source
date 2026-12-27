//! Home Assistant: the address and the token the owner gave, the requests to its Miniem integration, and the cards its automations put on the device.

mod cards;
mod panel;
mod state;

pub(crate) use cards::Style;
pub use cards::{Card, read_cards};
pub(crate) use panel::Press;
pub(crate) use panel::{Click, Line, Panel, Typing};
pub use state::{Found, Look, Next, Order, Report, State, Task};

use crate::base::code::hex;
use crate::base::json::{escape, text_at, unescape};
use crate::base::lines::value;
use crate::codec::http::{FORBIDDEN, GET, OK, POST, Target, UNAUTHORIZED};
use crate::domain::device::FIRMWARE;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const DIRECTORY: &str = ".r1metal/house";
pub const FILE: &str = "access";
/// The log line of a connection forgotten.
pub const FORGOTTEN_LINE: &str = "house: the connection to Home Assistant is forgotten";
const KEY_ADDRESS: &str = "address";
const KEY_TOKEN: &str = "token";
const KEY_DEVICE: &str = "device";
const SECURE: &str = "https://";
const DEVICE_BYTES: usize = 16;
// A long-lived access token is a JSON web token: three parts of base64url between dots (RFC 7519, 3).
const TOKEN_DOTS: usize = 2;
const TOKEN_CHARS: core::ops::RangeInclusive<usize> = 40..=1024;
const MAX_ADDRESS: usize = 253;
const NAME: &str = "Rabbit R1";

/// What a scanned code or the keys gave of the connection.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Piece {
    address: Option<String>,
    token: Option<String>,
}

// The token is told by no log.
impl core::fmt::Debug for Piece {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Piece(address: {}, token: {})", self.address.is_some(), self.token.is_some())
    }
}

fn is_token(word: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.');
    TOKEN_CHARS.contains(&word.len()) && word.bytes().all(is_plain) && word.matches('.').count() == TOKEN_DOTS
}

// The server an address names, without its path; none for one that is not under TLS, as the token goes with every request.
fn read_address(word: &str) -> Option<String> {
    let url = if word.contains("://") { word.to_string() } else { format!("{SECURE}{word}") };
    let target = Target::parse(&url).filter(|target| target.host.contains('.') || target.host.contains(':'))?;
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let is_plain = authority.len() <= MAX_ADDRESS && url[..SECURE.len()].eq_ignore_ascii_case(SECURE);
    (is_plain && !target.host.starts_with('.')).then(|| authority.to_ascii_lowercase())
}

impl Piece {
    /// Reads a scanned code: an address, a token, or both with a blank or a line's end between; none where a word of it is neither.
    pub fn parse(text: &str) -> Option<Piece> {
        let mut piece = Piece::default();
        for word in text.split_whitespace() {
            if is_token(word) {
                piece.token = Some(word.into());
            } else {
                piece.address = Some(read_address(word)?);
            }
        }
        (piece != Piece::default()).then_some(piece)
    }

    /// Reads an address the owner typed.
    pub(crate) fn typed(text: &str) -> Option<Piece> {
        let word = text.trim();
        (!word.contains(char::is_whitespace)).then_some(())?;
        Some(Piece { address: Some(read_address(word)?), token: None })
    }
}

/// The connection the device keeps: where Home Assistant is, the token it takes, and the device's own name there.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    address: Option<String>,
    token: Option<String>,
    device: String,
}

// The token is told by no log.
impl core::fmt::Debug for Access {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Access(address: {}, token: {})", self.address.is_some(), self.token.is_some())
    }
}

impl Access {
    /// A connection with nothing given yet, for a device known there by those random bytes.
    pub fn new(device: &[u8; DEVICE_BYTES]) -> Access {
        Access { address: None, token: None, device: hex(device) }
    }

    /// The connection a kept file holds; none where it names no device.
    pub fn parse(text: &str) -> Option<Access> {
        let word = |key| value(text, key).map(str::trim).filter(|word| !word.is_empty()).map(String::from);
        Some(Access { address: word(KEY_ADDRESS), token: word(KEY_TOKEN), device: word(KEY_DEVICE)? })
    }

    /// The text of the kept file.
    pub fn to_text(&self) -> String {
        let line = |key: &str, word: &Option<String>| word.as_ref().map(|word| format!("{key} {word}\n"));
        let lines = [line(KEY_ADDRESS, &self.address), line(KEY_TOKEN, &self.token)];
        lines.into_iter().flatten().chain([format!("{KEY_DEVICE} {}\n", self.device)]).collect()
    }

    /// The connection with a piece taken in; a token kept for another address goes, so that no server is sent one meant for another.
    pub fn with(mut self, piece: Piece) -> Access {
        if let Some(address) = piece.address {
            if self.address.as_ref().is_some_and(|kept| *kept != address) {
                self.token = None;
            }
            self.address = Some(address);
        }
        self.token = piece.token.or(self.token);
        self
    }

    fn is_ready(&self) -> bool {
        self.address.is_some() && self.token.is_some()
    }

    fn standing(&self) -> Standing {
        Standing { address: self.address.clone(), has_token: self.token.is_some() }
    }

    fn request(&self, method: &'static str, path: &str, body: String) -> Option<Request> {
        let target = Target::parse(&format!("{SECURE}{}{path}", self.address.as_ref()?))?;
        Some(Request { method, target, bearer: format!("Bearer {}", self.token.as_ref()?), body: body.into_bytes() })
    }

    // Tells the integration of the device; without a push token, as the device asks by itself.
    fn registration(&self) -> Option<Request> {
        let body = format!(
            r#"{{"device_id":"{}","name":"{NAME}","push_token":null,"app_version":"{FIRMWARE} {}","schema":1}}"#,
            self.device,
            crate::VERSION
        );
        self.request(POST, "/api/miniem/register", body)
    }

    fn cards(&self) -> Option<Request> {
        self.request(GET, &format!("/api/miniem/cards?device_id={}", self.device), String::new())
    }

    fn entity(&self, id: &str) -> Option<Request> {
        self.request(GET, &format!("/api/states/{id}"), String::new())
    }

    fn press(&self, press: &Press) -> Option<Request> {
        self.request(POST, "/api/miniem/action", press.to_body(&self.device))
    }
}

/// What the screens are told of the connection.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Standing {
    pub(crate) address: Option<String>,
    pub(crate) has_token: bool,
}

impl Standing {
    pub(crate) const fn is_ready(&self) -> bool {
        self.address.is_some() && self.has_token
    }
}

/// A request to Home Assistant.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub target: Target,
    bearer: String,
    pub body: Vec<u8>,
}

// The token is told by no log.
impl core::fmt::Debug for Request {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{} {}", self.method, self.target.path)
    }
}

impl Request {
    pub fn headers(&self) -> Vec<(&str, &str)> {
        let kind = (!self.body.is_empty()).then_some(("Content-Type", "application/json"));
        [("Authorization", self.bearer.as_str()), ("Accept", "application/json")].into_iter().chain(kind).collect()
    }

    /// True where it may go over a connection an earlier one left open: one that changes nothing, and so may be asked twice.
    pub fn may_reuse(&self) -> bool {
        self.method == GET
    }
}

/// Why Home Assistant did not do what it was asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    Offline,
    NoAnswer,
    // The token is not one it takes.
    Refused,
    // It answers, without the Miniem integration.
    Missing,
}

impl Fault {
    /// The log line.
    pub fn to_line(self) -> String {
        let why = match self {
            Fault::Offline => "the device is in no network",
            Fault::NoAnswer => "no answer that reads",
            Fault::Refused => "the token is refused",
            Fault::Missing => "the Miniem integration is not there",
        };
        format!("house: {why}")
    }
}

/// Checks an answer's status.
pub const fn check_status(status: u16) -> Result<(), Fault> {
    match status {
        OK => Ok(()),
        UNAUTHORIZED | FORBIDDEN => Err(Fault::Refused),
        404 | 503 => Err(Fault::Missing),
        _ => Err(Fault::NoAnswer),
    }
}

/// An entity's state as Home Assistant tells it, with its unit.
pub fn read_state(answer: &[u8]) -> Option<String> {
    let text = core::str::from_utf8(answer).ok()?;
    let state = text_at(text, &["state"]).map(unescape)?;
    let unit = text_at(text, &["attributes", "unit_of_measurement"]).map(unescape);
    Some(unit.map_or_else(|| state.clone(), |unit| format!("{state} {unit}")))
}

fn quote(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(super) const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJhYmMifQ.c2lnbmF0dXJl-_x";

    pub(super) fn access() -> Access {
        Access::new(&[7; DEVICE_BYTES]).with(Piece::parse(&format!("https://ha.example.org {TOKEN}")).unwrap())
    }

    #[test]
    fn pieces_of_a_code() {
        let address = |text: &str| Piece::parse(text).and_then(|piece| piece.address);
        assert_eq!(address("https://HA.example.org:8123/lovelace/0?x=1").as_deref(), Some("ha.example.org:8123"));
        assert_eq!(address("ha.example.org").as_deref(), Some("ha.example.org"), "typed or shown without its scheme");
        for refused in ["http://ha.example.org", "https://ha", "wss://ha.example.org", "https://a@ha.example.org", ""] {
            assert_eq!(Piece::parse(refused), None, "{refused}");
        }
        let token = Piece::parse(TOKEN).unwrap();
        assert_eq!((token.address, token.token.as_deref()), (None, Some(TOKEN)));
        let both = Piece::parse(&format!("https://ha.example.org\n{TOKEN}\n")).unwrap();
        assert!(both.address.is_some() && both.token.is_some());
        assert_eq!(Piece::parse(&format!("{TOKEN} nonsense")), None, "a word that is neither");
        assert_eq!(Piece::typed("ha.example.org x"), None);
        assert_eq!(format!("{both:?}"), "Piece(address: true, token: true)", "no log tells them");
    }

    #[test]
    fn access_kept_and_read() {
        let access = access();
        assert!(access.is_ready());
        assert_eq!(Access::parse(&access.to_text()), Some(access.clone()));
        assert_eq!(Access::parse("address ha.example.org\n"), None, "a file without the device's name");
        let empty = Access::new(&[7; DEVICE_BYTES]);
        assert_eq!(Access::parse(&empty.to_text()), Some(empty.clone()));
        assert!(!empty.is_ready() && empty.cards().is_none(), "nothing is asked before both are there");
        let same = access.clone().with(Piece::typed("ha.example.org").unwrap());
        assert!(same.is_ready(), "the same address again keeps the token");
        let moved = access.with(Piece::typed("other.example.org").unwrap());
        assert!(!moved.is_ready() && moved.address.is_some(), "another server is not sent this one's token");
    }

    #[test]
    fn requests() {
        let access = access();
        let cards = access.cards().unwrap();
        assert_eq!((cards.target.host.as_str(), cards.target.port), ("ha.example.org", 443));
        assert_eq!(format!("{cards:?}"), "GET /api/miniem/cards?device_id=07070707070707070707070707070707");
        assert_eq!(cards.headers()[0].1, format!("Bearer {TOKEN}"));
        assert!(cards.may_reuse() && !access.registration().unwrap().may_reuse());
        let body = String::from_utf8(access.registration().unwrap().body).unwrap();
        assert_eq!(text_at(&body, &["name"]), Some(NAME));
        assert_eq!(access.entity("light.hall").unwrap().target.path, "/api/states/light.hall");
    }

    #[test]
    fn answers() {
        assert_eq!(
            [200, 401, 403, 404, 503, 500].map(|status| check_status(status).err()),
            [
                None,
                Some(Fault::Refused),
                Some(Fault::Refused),
                Some(Fault::Missing),
                Some(Fault::Missing),
                Some(Fault::NoAnswer)
            ]
        );
        let state = r#"{"entity_id":"sensor.t","state":"21.5","attributes":{"unit_of_measurement":"\u00b0C"}}"#;
        assert_eq!(read_state(state.as_bytes()).as_deref(), Some("21.5 °C"));
        assert_eq!(read_state(br#"{"state":"on","attributes":{}}"#).as_deref(), Some("on"));
        assert_eq!(read_state(b"{}"), None);
    }
}
