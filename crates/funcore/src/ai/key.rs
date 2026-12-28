//! The keys to the services, one for each: their format, their files, the verdict of a check, and the keeper thread's state.

use super::refusal::parse_refusal_bytes;
use crate::base::handoff::{Orders, Ticket};
use crate::codec::http::{FORBIDDEN, OK, UNAUTHORIZED};
use crate::storage::AI;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

// Shorter than any key, and long enough that a beginning alone is none.
const MIN_KEY: usize = 12;
const CLAUDE_PREFIX: &str = "sk-ant-";
// Google writes its keys in two ways, the later one with a dot in it.
const GEMINI_PREFIXES: [&str; 2] = ["AIza", "AQ."];
const CLAUDE_CHECK: &str = "https://api.anthropic.com/v1/models?limit=1";
const GEMINI_CHECK: &str = "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1";
// The version of Claude's service the requests are written for, and what of it is asked for by name: the folding of a long thread.
const CLAUDE_VERSION: &str = "2026-10-21";
const CLAUDE_BETA: &str = "compact-2026-01-12";

/// A service the device asks, each with a key of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Service {
    // Claude thinks and writes.
    Claude,
    // Gemini listens, speaks, interprets and draws.
    Gemini,
}

impl Service {
    pub const ALL: [Service; 2] = [Service::Claude, Service::Gemini];

    pub const fn to_name(self) -> &'static str {
        match self {
            Service::Claude => "Claude",
            Service::Gemini => "Gemini",
        }
    }

    /// The file of its key, in `storage::AI`.
    pub const fn to_file(self) -> &'static str {
        match self {
            Service::Claude => "claude",
            Service::Gemini => "gemini",
        }
    }

    /// Where a key proves itself: listing the models costs nothing.
    pub const fn check_address(self) -> &'static str {
        match self {
            Service::Claude => CLAUDE_CHECK,
            Service::Gemini => GEMINI_CHECK,
        }
    }

    /// The service a key opens, by how it begins.
    pub fn of_key(key: &str) -> Option<Service> {
        if key.starts_with(CLAUDE_PREFIX) {
            return Some(Service::Claude);
        }
        GEMINI_PREFIXES.iter().any(|prefix| key.starts_with(prefix)).then_some(Service::Gemini)
    }

    // The headers that carry its key.
    pub(super) fn to_headers(self, key: &str) -> Vec<(&'static str, &str)> {
        match self {
            Service::Claude => {
                vec![("x-api-key", key), ("anthropic-version", CLAUDE_VERSION), ("anthropic-beta", CLAUDE_BETA)]
            }
            Service::Gemini => vec![("x-goog-api-key", key)],
        }
    }
}

/// The services whose key is stored.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Kept([bool; Service::ALL.len()]);

impl Kept {
    #[must_use]
    pub const fn with(mut self, service: Service) -> Kept {
        self.0[service as usize] = true;
        self
    }

    #[must_use]
    pub(crate) const fn has(self, service: Service) -> bool {
        self.0[service as usize]
    }

    /// The first service whose key is lacking; none once each has one.
    pub fn missing(self) -> Option<Service> {
        Service::ALL.into_iter().find(|service| !self.0[*service as usize])
    }

    pub(crate) fn is_whole(self) -> bool {
        self.missing().is_none()
    }
}

pub const SCANNED_KEY: &str = "a key read off a code";
pub const STORED_KEY: &str = "the kept key";
pub const REFUSED_LINE: &str = "ai: the service refuses the kept key, which is kept no more";

pub fn to_checked_line(name: &str, status: u16, verdict: Verdict) -> String {
    format!("ai: {name} was checked: status {status}, {}", verdict.to_word())
}

/// Where a stored key came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Check,
    Flash,
    Console,
}

impl Source {
    /// The log line of a key stored.
    pub fn to_log_line(self, service: Service) -> String {
        let key = match self {
            Source::Check => "the service knows the key, which is",
            Source::Flash => "the key the flash gave is",
            Source::Console => "a key the console handed over is",
        };
        format!("ai: {key} kept in {AI}/{}", service.to_file())
    }
}

/// The trimmed key of a file's text; none for a file that holds none.
pub fn parse_file(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|key| !key.is_empty())
}

/// The file's text of a key: trimmed, as a line of its own.
pub fn to_file_text(key: &str) -> String {
    format!("{}\n", key.trim())
}

/// The service's verdict on a checked key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Works,
    // The service knows the key and does not let it list the models, as a key without that scope: it may work for the rest.
    Known,
    // The service does not know the key: asking again comes to the same.
    Refused,
    // The service said nothing of the key this time.
    Unanswered,
}

impl Verdict {
    // Its word in the log's line of a check.
    const fn to_word(self) -> &'static str {
        match self {
            Verdict::Works => "Works",
            Verdict::Known => "Known",
            Verdict::Refused => "Refused",
            Verdict::Unanswered => "Unanswered",
        }
    }

    /// True if a scanned key is stored: the service knows it.
    pub const fn should_store(self) -> bool {
        matches!(self, Verdict::Works | Verdict::Known)
    }

    /// True if the stored key is removed: the service does not know it.
    pub const fn should_remove(self) -> bool {
        matches!(self, Verdict::Refused)
    }

    /// The window's result of a check; `is_stored` is whether the key was stored.
    pub const fn to_check_result(self, is_stored: bool) -> CheckResult {
        match self {
            Verdict::Works | Verdict::Known if is_stored => CheckResult::Stored,
            Verdict::Works | Verdict::Known => CheckResult::NotStored,
            Verdict::Refused => CheckResult::Refused,
            Verdict::Unanswered => CheckResult::Unanswered,
        }
    }
}

/// The verdict of an answer of that status and body to the check.
pub fn parse_verdict(status: u16, body: &[u8]) -> Verdict {
    match (status, parse_refusal_bytes(body)) {
        (OK, _) => Verdict::Works,
        (status, Some(refusal)) if refusal.is_of_unknown_key(Some(status)) => Verdict::Refused,
        (UNAUTHORIZED | FORBIDDEN, Some(_)) => Verdict::Known,
        _ => Verdict::Unanswered,
    }
}

fn is_unknown_in(status: u16, body: &[u8]) -> bool {
    parse_verdict(status, body) == Verdict::Refused
}

/// True if an answer of that status says the service does not know the stored key; `body` none where it could not be read, `is_stored` false for a key under check.
pub fn is_stored_unknown(is_stored: bool, status: u16, body: Option<&[u8]>) -> bool {
    is_stored && body.is_some_and(|body| is_unknown_in(status, body))
}

/// The outcome of a key's check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckResult {
    // The service knows the key, which replaced any stored before.
    Stored,
    // The service does not know the key.
    Refused,
    // The device is in no network.
    Offline,
    // The service said nothing of the key this time.
    Unanswered,
    // The service knows the key, which could not be stored.
    NotStored,
}

/// The report of the key's keeper.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Report {
    /// The services whose key is stored, once that is known anew.
    pub kept: Option<Kept>,
    /// The outcome of the last check, by its number.
    pub check: Option<(u32, CheckResult)>,
    /// The outcome of storing a key from the console, with the reason it failed.
    pub store: Option<Result<(), String>>,
    /// True if the service refused the stored key again, which is removed.
    pub is_refused: bool,
    /// True if the flash's keys are stored: the flash's choice is taken whole, and its stamp may be stored.
    pub is_flashed: bool,
}

impl Report {
    /// The report at the keeper's start; `kept` none where the partition cannot tell, which counts as no key so that the window asks for one.
    pub fn with_start(kept: Option<Kept>, is_flashed: bool) -> Report {
        Report { kept: Some(kept.unwrap_or_default()), is_flashed, ..Report::default() }
    }

    /// The report of a check, with the keys stored after it.
    pub fn from_check(number: u32, result: CheckResult, kept: Option<Kept>) -> Report {
        Report { kept, check: Some((number, result)), ..Report::default() }
    }

    /// The report of storing a key from the console, with the keys stored after it.
    pub fn from_handover(result: Result<(), String>, kept: Option<Kept>) -> Report {
        Report { kept, store: Some(result), ..Report::default() }
    }

    /// The report of the stored keys' new check, with those stored after it: one its service refused is removed.
    pub fn from_recheck(is_refused: bool, kept: Option<Kept>) -> Report {
        Report { kept, is_refused, ..Report::default() }
    }

    fn merge(self, newer: Report) -> Report {
        Report {
            kept: newer.kept.or(self.kept),
            check: newer.check.or(self.check),
            store: newer.store.or(self.store),
            is_refused: newer.is_refused || self.is_refused,
            is_flashed: newer.is_flashed || self.is_flashed,
        }
    }
}

/// An order to the key's keeper, done in order.
pub enum Order {
    Begin(Vec<String>),
    Check(u32, String),
    Keep(String),
    Recheck,
}

/// The state the key's keeper and the main loop share.
#[derive(Default)]
pub struct State {
    pub report: Report,
    pub orders: Orders<Order>,
    check: Ticket,
}

impl State {
    /// Queues the check of a scanned key, once for every check the window waits for; true if one was queued.
    pub fn ask_check(&mut self, request: Option<(u32, &str)>) -> bool {
        let Some((number, key)) = request.filter(|(number, _)| self.check.want(Some(*number))) else {
            return false;
        };
        self.orders.add(Order::Check(number, key.into()));
        true
    }

    /// Merges an order's report into the waiting one.
    pub fn add_report(&mut self, report: Report) {
        self.report = core::mem::take(&mut self.report).merge(report);
    }

    /// Takes the report; a check that ended may be asked for again.
    pub fn take_report(&mut self) -> Report {
        let report = core::mem::take(&mut self.report);
        report.check.iter().for_each(|(number, _)| self.check.answer(*number));
        report
    }
}

/// The trimmed key of a text, if it looks like one of a service's: its beginning, then letters, digits, hyphens, underscores and dots alone.
pub fn parse_key(text: &str) -> Option<&str> {
    let key = text.trim();
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.');
    let is_valid = key.len() >= MIN_KEY && key.bytes().all(is_plain);
    Service::of_key(key).filter(|_| is_valid).map(|_| key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_KEY: &str = "sk-ant-api03-Fake0Key_-9";
    const GEMINI_KEY: &str = "AIzaFake0Key_-9";
    const BOTH: Kept = Kept([true; Service::ALL.len()]);

    #[test]
    fn key_format() {
        assert_eq!(parse_key(" sk-ant-api03-Fake0Key_-9\n"), Some(CLAUDE_KEY), "the blanks about it go");
        assert_eq!([GEMINI_KEY, "AQ.Ab8Fake_-9"].map(parse_key), [Some(GEMINI_KEY), Some("AQ.Ab8Fake_-9")]);
        assert_eq!(
            [CLAUDE_KEY, GEMINI_KEY, "AQ.Ab8Fake_-9", "sk-proj-Fake0Key_-9"].map(Service::of_key),
            [Some(Service::Claude), Some(Service::Gemini), Some(Service::Gemini), None],
            "each by how it begins"
        );
        for invalid in [
            "",
            "sk-ant-",
            "AIza",
            "sk-proj-Fake0Key_-9",
            "sk-ant-api03 Fake0Key",
            "sk-ant-api03\nFake0Key",
            "sk-ant-api03-Fake+",
            "https://example.org/sk-ant-a",
            "sk-ant-api03-\u{E4}",
        ] {
            assert_eq!(parse_key(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn services() {
        assert_eq!(
            Service::ALL.map(|service| (service.to_name(), service.to_file())),
            [("Claude", "claude"), ("Gemini", "gemini")]
        );
        assert_eq!(
            Service::Claude.to_headers("k"),
            [("x-api-key", "k"), ("anthropic-version", "2026-10-21"), ("anthropic-beta", "compact-2026-01-12")]
        );
        assert_eq!(Service::Gemini.to_headers("k"), [("x-goog-api-key", "k")]);
        let targets = Service::ALL.map(|service| crate::codec::http::Target::parse(service.check_address()));
        assert_eq!(
            targets.map(|target| target.map(|target| target.path)),
            [Some("/v1/models?limit=1".into()), Some("/v1beta/models?pageSize=1".into())]
        );
        let none = Kept::default();
        assert_eq!(
            [none, none.with(Service::Claude), none.with(Service::Gemini), BOTH]
                .map(|kept| (kept.missing(), kept.is_whole())),
            [
                (Some(Service::Claude), false),
                (Some(Service::Gemini), false),
                (Some(Service::Claude), false),
                (None, true)
            ],
            "Claude's key is asked for first"
        );
    }

    #[test]
    fn verdicts() {
        let claude = |kind: &str| format!("{{\"type\":\"error\",\"error\":{{\"type\":\"{kind}\",\"message\":\"x\"}}}}");
        let gemini = |code: u16, status: &str, reason: &str| {
            format!(
                "{{\"error\":{{\"code\":{code},\"message\":\"x\",\"status\":\"{status}\",\"details\":[{{\"reason\":\"{reason}\"}}]}}}}"
            )
        };
        let unknown = claude("authentication_error");
        assert_eq!(parse_verdict(200, b"{\"data\": []}"), Verdict::Works);
        assert_eq!(parse_verdict(401, unknown.as_bytes()), Verdict::Refused, "a key mistyped, deleted or revoked");
        assert_eq!(
            parse_verdict(400, gemini(400, "INVALID_ARGUMENT", "API_KEY_INVALID").as_bytes()),
            Verdict::Refused,
            "Gemini says so with another status"
        );
        assert_eq!(
            [
                parse_verdict(403, claude("permission_error").as_bytes()),
                parse_verdict(403, gemini(403, "PERMISSION_DENIED", "API_KEY_SERVICE_BLOCKED").as_bytes())
            ],
            [Verdict::Known; 2],
            "a key that may not list the models is one the service knows"
        );
        assert_eq!(
            [
                parse_verdict(401, b""),
                parse_verdict(401, b"<html>401</html>"),
                parse_verdict(429, claude("rate_limit_error").as_bytes()),
                parse_verdict(400, gemini(400, "INVALID_ARGUMENT", "OTHER").as_bytes()),
                parse_verdict(500, b"")
            ],
            [Verdict::Unanswered; 5],
            "a refusal that is none of the service's, and any other status, tell nothing of the key"
        );
        assert!(is_stored_unknown(true, 401, Some(unknown.as_bytes())));
        assert!(!is_stored_unknown(false, 401, Some(unknown.as_bytes())) && !is_stored_unknown(true, 401, None));
    }

    #[test]
    fn log_lines() {
        assert_eq!(
            [
                Source::Check.to_log_line(Service::Claude),
                Source::Flash.to_log_line(Service::Gemini),
                Source::Console.to_log_line(Service::Claude)
            ],
            [
                "ai: the service knows the key, which is kept in .r1metal/ai/claude",
                "ai: the key the flash gave is kept in .r1metal/ai/gemini",
                "ai: a key the console handed over is kept in .r1metal/ai/claude",
            ]
        );
        assert_eq!(
            to_checked_line(STORED_KEY, 401, Verdict::Refused),
            "ai: the kept key was checked: status 401, Refused"
        );
        assert_eq!(
            [Verdict::Works, Verdict::Known, Verdict::Refused, Verdict::Unanswered].map(Verdict::to_word),
            ["Works", "Known", "Refused", "Unanswered"],
            "the words the log has had for each verdict"
        );
    }

    #[test]
    fn file_text() {
        assert_eq!(
            (to_file_text(" sk-a1 \n"), parse_file("sk-a1\n"), parse_file(" \n"), parse_file("")),
            ("sk-a1\n".into(), Some("sk-a1"), None, None)
        );
    }

    #[test]
    fn verdict_actions() {
        assert_eq!(
            [Verdict::Works, Verdict::Known, Verdict::Refused, Verdict::Unanswered].map(Verdict::should_store),
            [true, true, false, false]
        );
        assert_eq!(
            [Verdict::Works, Verdict::Known, Verdict::Refused, Verdict::Unanswered].map(Verdict::should_remove),
            [false, false, true, false],
            "only a key the service does not know is taken away"
        );
        assert_eq!(
            [
                Verdict::Works.to_check_result(true),
                Verdict::Known.to_check_result(false),
                Verdict::Refused.to_check_result(false)
            ],
            [CheckResult::Stored, CheckResult::NotStored, CheckResult::Refused]
        );
        assert_eq!(Verdict::Unanswered.to_check_result(false), CheckResult::Unanswered);
    }

    #[test]
    fn reports() {
        let kept = Some(Kept::default().with(Service::Claude));
        assert_eq!(
            [Report::with_start(kept, true), Report::with_start(None, false)],
            [
                Report { kept, is_flashed: true, ..Report::default() },
                Report { kept: Some(Kept::default()), ..Report::default() }
            ],
            "a partition that cannot tell counts as no key"
        );
        assert_eq!(
            [
                Report::from_check(3, CheckResult::Stored, kept),
                Report::from_handover(Ok(()), kept),
                Report::from_recheck(true, kept)
            ],
            [
                Report { kept, check: Some((3, CheckResult::Stored)), ..Report::default() },
                Report { kept, store: Some(Ok(())), ..Report::default() },
                Report { kept, is_refused: true, ..Report::default() }
            ]
        );
    }

    #[test]
    fn check_asked_once() {
        use crate::base::handoff::Step;
        let mut state = State::default();
        assert!(!state.ask_check(None), "no check waited for, none queued");
        assert!(
            state.ask_check(Some((4, "sk-a"))) && !state.ask_check(Some((4, "sk-a"))),
            "the check the window waits for is queued once"
        );
        assert!(
            matches!(state.orders.next_step(), Some(Step::Serve(Order::Check(4, key))) if key == "sk-a")
                && state.orders.next_step().is_none(),
            "by its number, with its key"
        );
        state.add_report(Report::from_check(4, CheckResult::Unanswered, None));
        assert!(!state.ask_check(Some((4, "sk-a"))), "nor again while its report waits to be taken");
        assert_eq!(state.take_report().check, Some((4, CheckResult::Unanswered)));
        assert!(state.ask_check(Some((4, "sk-a"))), "its report taken, the same check may be asked for again");
    }

    #[test]
    fn merged_reports() {
        let earlier = Report {
            kept: Some(Kept::default()),
            check: Some((1, CheckResult::Refused)),
            store: None,
            is_refused: true,
            is_flashed: true,
        };
        let later = Report { kept: Some(BOTH), check: None, store: Some(Ok(())), is_refused: false, is_flashed: false };
        assert_eq!(
            earlier.merge(later),
            Report {
                kept: Some(BOTH),
                check: Some((1, CheckResult::Refused)),
                store: Some(Ok(())),
                is_refused: true,
                is_flashed: true
            },
            "a refusal and a flash's key kept that were not taken yet are kept too"
        );
    }
}
