//! werkbank: how the device is paired with it, what it asks there, and the words said to one of its threads.

mod book;
mod speech;
mod state;
mod talk;

pub(crate) use book::{Book, Entry};
pub use speech::{WORK_LINE, parse_words, speech_call};
pub use state::{Found, Look, Next, Order, Report, State, Task};
pub use talk::{Said, Talk};

use crate::base::json::{escape, items, number_at, text_at, unescape, value_at};
use crate::base::lines::value;
use crate::codec::http::{OK, POST, Target, UNAUTHORIZED};
use crate::net::call::Call;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub const DIRECTORY: &str = ".r1metal/desk";
pub const FILE: &str = "access";
/// The log line of a pairing forgotten.
pub const FORGOTTEN_LINE: &str = "desk: the pairing with werkbank is forgotten";
const KEY_DOOR: &str = "door";
const KEY_TOKEN: &str = "token";
const KEY_VOICE: &str = "voice";
const SECURE: &str = "https://";
const NAME: &str = "Rabbit R1";
const CODE_PREFIX: &str = "wbp_";
const TOKEN_PREFIX: &str = "wbr_";
// 32 random bytes in base64url.
const SECRET_CHARS: usize = 43;
const VOICE_PREFIX: &str = "sk_";
const VOICE_CHARS: core::ops::RangeInclusive<usize> = 20..=200;
const MAX_DOOR: usize = 253;
/// The digits of the PIN an approval takes.
pub(crate) const PIN_DIGITS: usize = 6;

/// The most characters a key to the speech service has, as the keys take them.
pub(crate) const MAX_VOICE_KEY: usize = 203;

fn is_secret(word: &str, prefix: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    word.strip_prefix(prefix).is_some_and(|rest| rest.len() == SECRET_CHARS && rest.bytes().all(is_plain))
}

fn is_voice_key(word: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric();
    word.strip_prefix(VOICE_PREFIX).is_some_and(|rest| VOICE_CHARS.contains(&rest.len()) && rest.bytes().all(is_plain))
}

// werkbank's door for the device, as a code names it: under TLS alone, as the token goes with every request.
fn read_door(word: &str) -> Option<String> {
    let door = word.trim_end_matches('/');
    let is_plain = door.starts_with(SECURE) && door.len() <= MAX_DOOR && !door.contains(['?', '#', '@']);
    Target::parse(door).filter(|target| is_plain && target.host.contains('.')).map(|_| door.to_string())
}

/// What a scanned code or the keys gave.
#[derive(Clone, PartialEq, Eq)]
pub enum Piece {
    // werkbank's door with the code to pair by, good once.
    Pairing { door: String, code: String },
    // The key to the service that writes down what is said.
    Voice(String),
}

// No secret is told by a log.
impl core::fmt::Debug for Piece {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Piece::Pairing { .. } => "Pairing",
            Piece::Voice(_) => "Voice",
        })
    }
}

impl Piece {
    /// Reads a scanned code or a typed text: the door and the code werkbank's page shows, or a key to the speech service.
    pub fn parse(text: &str) -> Option<Piece> {
        let words: Vec<&str> = text.split_whitespace().collect();
        match words[..] {
            [key] if is_voice_key(key) => Some(Piece::Voice(key.into())),
            [door, code] if is_secret(code, CODE_PREFIX) => {
                Some(Piece::Pairing { door: read_door(door)?, code: code.into() })
            }
            _ => None,
        }
    }
}

/// What the device keeps: werkbank's door with the token it knows the device by, and the key to the speech service.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Access {
    paired: Option<(String, String)>,
    voice: Option<String>,
}

impl core::fmt::Debug for Access {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Access(paired: {}, voice: {})", self.paired.is_some(), self.voice.is_some())
    }
}

impl Access {
    /// What a kept file holds.
    pub fn parse(text: &str) -> Access {
        let word = |key| value(text, key).map(str::trim).filter(|word| !word.is_empty()).map(String::from);
        Access { paired: word(KEY_DOOR).zip(word(KEY_TOKEN)), voice: word(KEY_VOICE) }
    }

    /// The text of the kept file.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if let Some((door, token)) = &self.paired {
            text = format!("{KEY_DOOR} {door}\n{KEY_TOKEN} {token}\n");
        }
        if let Some(voice) = &self.voice {
            text.push_str(&format!("{KEY_VOICE} {voice}\n"));
        }
        text
    }

    /// With the token werkbank's answer to a pairing holds; none where it holds none.
    pub fn with_pairing(self, door: &str, answer: &[u8]) -> Option<Access> {
        let token = unescape(text_at(core::str::from_utf8(answer).ok()?, &["token"])?);
        is_secret(&token, TOKEN_PREFIX).then(|| Access { paired: Some((door.into(), token)), ..self })
    }

    pub fn with_voice(self, key: String) -> Access {
        Access { voice: Some(key), ..self }
    }

    /// The key to the speech service.
    pub fn voice(&self) -> Option<&str> {
        self.voice.as_deref()
    }

    fn standing(&self) -> Standing {
        Standing { is_paired: self.paired.is_some(), has_voice: self.voice.is_some() }
    }

    fn call(&self, ask: &Ask) -> Option<Call> {
        let (door, token) = self.paired.as_ref()?;
        let secret = ("Authorization", format!("Bearer {token}"));
        let call = Call::new(POST, Target::parse(door)?, secret, ask.to_body().into_bytes());
        Some(call.repeatable(ask.is_look()))
    }
}

/// The request that trades a pairing's code for the device's token.
pub fn pairing_call(door: &str, code: &str) -> Option<Call> {
    let body = format!(r#"{{"code":{},"name":"{NAME}"}}"#, quote(code));
    Some(Call::unknown(POST, Target::parse(&format!("{door}/pair"))?, body.into_bytes()))
}

/// What the screens are told of the pairing.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Standing {
    pub(crate) is_paired: bool,
    pub(crate) has_voice: bool,
}

/// What of werkbank a screen shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Place {
    Projects,
    Project(String),
    Thread { project: String, thread: u64 },
    Proposal { project: String, id: u64 },
}

// A question to werkbank, or something to do there.
#[derive(Clone, PartialEq, Eq)]
enum Ask {
    Projects,
    Board(String),
    Threads(String),
    Messages { project: String, thread: u64, after: u64 },
    Proposal { project: String, id: u64 },
    Say { project: String, thread: u64, text: String },
    Approve { project: String, id: u64, revision: u64, pin: String },
}

impl Ask {
    const fn is_look(&self) -> bool {
        !matches!(self, Ask::Say { .. } | Ask::Approve { .. })
    }

    fn to_body(&self) -> String {
        match self {
            Ask::Projects => r#"{"call":"projects"}"#.into(),
            Ask::Board(project) => format!(r#"{{"call":"board","project":{}}}"#, quote(project)),
            Ask::Threads(project) => format!(r#"{{"call":"threads","project":{}}}"#, quote(project)),
            Ask::Messages { project, thread, after } => {
                format!(r#"{{"call":"messages","project":{},"thread":{thread},"after":{after}}}"#, quote(project))
            }
            Ask::Proposal { project, id } => {
                format!(r#"{{"call":"proposal","project":{},"id":{id}}}"#, quote(project))
            }
            Ask::Say { project, thread, text } => {
                format!(r#"{{"call":"say","project":{},"thread":{thread},"text":{}}}"#, quote(project), quote(text))
            }
            Ask::Approve { project, id, revision, pin } => format!(
                r#"{{"call":"approve","project":{},"id":{id},"revision":{revision},"pin":{}}}"#,
                quote(project),
                quote(pin)
            ),
        }
    }
}

/// Why werkbank did not do what it was asked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Fault {
    Offline,
    NoAnswer,
    // It knows the device no more.
    Unpaired,
    // Its own words for why not.
    Told(String),
}

impl Fault {
    /// The log line.
    pub fn to_line(&self) -> String {
        let why = match self {
            Fault::Offline => "the device is in no network",
            Fault::NoAnswer => "no answer that reads",
            Fault::Unpaired => "werkbank knows the device no more",
            Fault::Told(_) => "werkbank says no",
        };
        format!("desk: {why}")
    }
}

/// Checks an answer: its status, and werkbank's own words where it says no.
pub fn check_answer(status: u16, body: &[u8]) -> Result<(), Fault> {
    match status {
        OK => Ok(()),
        UNAUTHORIZED => Err(Fault::Unpaired),
        _ => Err(core::str::from_utf8(body)
            .ok()
            .and_then(|text| line(text, "error"))
            .map_or(Fault::NoAnswer, Fault::Told)),
    }
}

// A project of the owner's, with what waits for them there.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Project {
    id: String,
    name: String,
    reviews: u64,
    questions: u64,
}

// A proposal that waits for the owner's word.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Review {
    id: u64,
    title: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Ticket {
    proposal: u64,
    number: u64,
    title: String,
    column: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Thread {
    id: u64,
    title: String,
}

// What stands in a project: its proposals to review, its threads and its open tickets.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
struct Contents {
    reviews: Vec<Review>,
    threads: Vec<Thread>,
    tickets: Vec<Ticket>,
}

// A message of a thread.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Message {
    seq: u64,
    from: String,
    is_mine: bool,
    text: String,
}

// A proposal as the owner reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Proposal {
    id: u64,
    title: String,
    summary: String,
    status: String,
    revision: u64,
    body: String,
    // It is approved on werkbank's own page alone.
    needs_page: bool,
}

fn quote(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

// A text that stands on one line; none where there is none.
fn line(json: &str, name: &str) -> Option<String> {
    let text = unescape(text_at(json, &[name])?).split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn text(json: &str, name: &str) -> String {
    text_at(json, &[name]).map(unescape).unwrap_or_default()
}

fn number(json: &str, name: &str) -> Option<u64> {
    number_at(json, &[name])
}

fn read_projects(json: &str) -> Option<Vec<Project>> {
    value_at(json, &["projects"])?;
    let read = |json: &str| {
        Some(Project {
            id: text_at(json, &["id"]).map(unescape)?,
            name: line(json, "name")?,
            reviews: number_at(json, &["waiting", "reviews"]).unwrap_or(0),
            questions: number_at(json, &["waiting", "questions"]).unwrap_or(0),
        })
    };
    Some(items(json, &["projects"]).filter_map(read).collect())
}

fn read_contents(board: &str, threads: &str) -> Option<Contents> {
    value_at(board, &["reviews"])?;
    value_at(threads, &["threads"])?;
    let review = |json: &str| Some(Review { id: number(json, "id")?, title: line(json, "title")? });
    let thread = |json: &str| Some(Thread { id: number(json, "id")?, title: line(json, "title")? });
    let ticket = |json: &str| {
        Some(Ticket {
            proposal: number(json, "proposal")?,
            number: number(json, "ticket")?,
            title: line(json, "title")?,
            column: line(json, "column")?,
        })
    };
    Some(Contents {
        reviews: items(board, &["reviews"]).filter_map(review).collect(),
        threads: items(threads, &["threads"]).filter_map(thread).collect(),
        tickets: items(board, &["tickets"]).filter_map(ticket).collect(),
    })
}

fn read_messages(json: &str) -> Option<Vec<Message>> {
    value_at(json, &["messages"])?;
    let read = |json: &str| {
        Some(Message {
            seq: number(json, "seq")?,
            from: line(json, "from").unwrap_or_default(),
            is_mine: value_at(json, &["mine"]) == Some("true"),
            text: text(json, "text"),
        })
    };
    Some(items(json, &["messages"]).filter_map(read).collect())
}

fn read_proposal(json: &str) -> Option<Proposal> {
    Some(Proposal {
        id: number(json, "id")?,
        title: line(json, "title")?,
        summary: text(json, "summary"),
        status: line(json, "status")?,
        revision: number(json, "revision")?,
        body: text(json, "body"),
        // An answer that does not say so is not taken for leave.
        needs_page: value_at(json, &["needsPage"]) != Some("false"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_of_a_code() {
        let code = format!("wbp_{}", "A-_9".repeat(10) + "abc");
        let paired = Piece::parse(&format!("https://desk.example.org/r1 {code}")).unwrap();
        assert_eq!(paired, Piece::Pairing { door: "https://desk.example.org/r1".into(), code: code.clone() });
        let key = format!("sk_{}", "0a".repeat(24));
        assert_eq!(Piece::parse(&format!(" {key}\n")), Some(Piece::Voice(key)));
        let refused =
            [code.clone(), format!("http://desk.example.org/r1 {code}"), "https://desk.example.org/r1".into()];
        for text in refused.iter().map(String::as_str).chain(["sk-proj-abcdefghijklmnopqrstuvwxyz", "sk_short", ""]) {
            assert_eq!(Piece::parse(text), None, "{text}");
        }
        assert_eq!(format!("{paired:?}"), "Pairing", "no log tells the code");
        let call = pairing_call("https://desk.example.org/r1", &code).unwrap();
        assert_eq!((call.target.path.as_str(), call.headers().len()), ("/r1/pair", 2));
    }

    #[test]
    fn access_kept_and_read() {
        let paired = state::tests::paired();
        assert_eq!(Access::parse(&paired.to_text()), paired);
        let whole = paired.clone().with_voice("sk_abc".into());
        assert_eq!((Access::parse(&whole.to_text()), whole.voice()), (whole.clone(), Some("sk_abc")));
        assert_eq!(Access::parse("door https://x.org/r1\n"), Access::default(), "a door without its token");
        assert_eq!(Access::default().with_pairing("https://x.org/r1", br#"{"token":"nonsense"}"#), None);
        assert_eq!(format!("{whole:?}"), "Access(paired: true, voice: true)");
    }

    #[test]
    fn answers() {
        assert_eq!(check_answer(200, b"{}"), Ok(()));
        assert_eq!(check_answer(401, br#"{"error":"This R1 is not paired."}"#), Err(Fault::Unpaired));
        assert_eq!(check_answer(404, br#"{"error":"No."}"#), Err(Fault::Told("No.".into())));
        assert_eq!(check_answer(502, b"<html>"), Err(Fault::NoAnswer));
        assert_eq!(read_projects("{}"), None);
        assert_eq!(read_messages("<html>"), None);
        assert!(!Fault::Told("secret".into()).to_line().contains("secret"));
    }
}
