//! The refusals of the services and their log text.

use super::live::is_ready;
use crate::base::json::text_at;
use crate::base::json::unescape;
use crate::base::json::value_at;
use crate::codec::http::{SERVER_ERROR, TOO_MANY_REQUESTS, UNAUTHORIZED};
use alloc::format;
use alloc::string::String;
use core::fmt;

const UNKNOWN_KEY: &str = "the service does not know the key";
// How Claude refuses a key it does not know, and how Gemini does.
const CLAUDE_UNKNOWN: &str = "authentication_error";
const GEMINI_UNKNOWN: &str = "API_KEY_INVALID";
// Refusals of Claude's that pass, told inside an answer that began well.
const PASSING: [&str; 4] = ["overloaded_error", "api_error", "rate_limit_error", "timeout_error"];
pub const NO_SESSION: &str = "the service closed before the session stood";

pub(super) const fn is_temporary(status: u16) -> bool {
    status == TOO_MANY_REQUESTS || status >= SERVER_ERROR
}

// The words of a 401 may show part of the key.
const fn may_show_key(status: u16) -> bool {
    status == UNAUTHORIZED
}

/// A service's refusal: its code, where it gives one, and its words.
#[derive(Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub message: String,
}

// The words may show part of the key: formatted, a refusal tells their size alone.
impl fmt::Debug for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Refusal").field("code", &self.code).field("message_bytes", &self.message.len()).finish()
    }
}

impl Refusal {
    /// True if the refusal, of that status, says the service does not know the key; a refusal with no status says nothing of the key.
    pub fn is_of_unknown_key(&self, status: Option<u16>) -> bool {
        match status {
            Some(UNAUTHORIZED) => self.code == CLAUDE_UNKNOWN,
            Some(_) => self.code == GEMINI_UNKNOWN,
            None => false,
        }
    }

    // True where asking again later may come to something else.
    pub(super) fn is_passing(&self) -> bool {
        PASSING.contains(&self.code.as_str())
    }

    // A service's words on a key never reach the log.
    pub(crate) fn to_log_line(&self, status: Option<u16>) -> String {
        let Refusal { code, message } = self;
        match status {
            Some(status) if self.is_of_unknown_key(Some(status)) => format!("status {status}, {UNKNOWN_KEY} ({code})"),
            Some(status) if may_show_key(status) => format!("status {status}, {code}, its words left out"),
            Some(status) => format!("status {status}, {code}: {message}"),
            None => format!("{code}: {message}"),
        }
    }
}

/// The refusal of an answer, if it is one: an object with its code and words, or words alone, as the refusal of a key that lacks a permission comes.
pub fn parse_refusal(document: &str) -> Option<Refusal> {
    let error = value_at(document, &["error"])?;
    if error.starts_with('"') {
        let message = text_at(document, &["error"]).map(unescape).unwrap_or_default();
        return Some(Refusal { code: String::new(), message });
    }
    let field = |name: &str| text_at(document, &["error", name]).map(unescape).unwrap_or_default();
    // Claude names a refusal by its type, Gemini by its status and, for a key, by the reason among its details.
    let code = || {
        if error.contains(GEMINI_UNKNOWN) {
            return GEMINI_UNKNOWN.into();
        }
        ["code", "type", "status"].map(field).into_iter().find(|code| !code.is_empty()).unwrap_or_default()
    };
    error.starts_with('{').then(|| Refusal { code: code(), message: field("message") })
}

/// The status a message gives a session: standing, refused, or none yet.
pub fn session_status(message: &str) -> Option<Result<(), Refusal>> {
    parse_refusal(message).map(Err).or_else(|| is_ready(message).then_some(Ok(())))
}

pub(super) fn parse_refusal_bytes(body: &[u8]) -> Option<Refusal> {
    core::str::from_utf8(body).ok().and_then(parse_refusal)
}

pub(super) fn parse_document(body: &[u8]) -> Result<&str, Option<Refusal>> {
    let document = core::str::from_utf8(body).map_err(|_| None)?;
    parse_refusal(document).map_or(Ok(document), |refusal| Err(Some(refusal)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsed_refusals() {
        let busy = r#"{"error": {"message": "Rate limit reached", "type": "requests", "param": null, "code": "rate_limit_exceeded"}}"#;
        assert_eq!(
            parse_refusal(busy),
            Some(Refusal { code: "rate_limit_exceeded".into(), message: "Rate limit reached".into() })
        );
        assert_eq!(
            parse_refusal(r#"{"error": {"message": "Server error", "code": null}}"#),
            Some(Refusal { code: String::new(), message: "Server error".into() }),
            "a refusal without a code is still told by its words"
        );
        assert_eq!(
            parse_refusal(r#"{"error": {"code": "invalid_value", "message": null}}"#),
            Some(Refusal { code: "invalid_value".into(), message: String::new() }),
            "and one without words by its code"
        );
        assert_eq!(
            parse_refusal(r#"{"error": {"message": "The \"prompt\" is too long.\nShorten it.", "code": "x"}}"#)
                .map(|refusal| refusal.message),
            Some("The \"prompt\" is too long.\nShorten it.".into()),
            "its words as they were meant"
        );
        assert_eq!(
            parse_refusal(
                r#"{"error":"You have insufficient permissions for this operation. Missing scopes: api.model.read."}"#
            ),
            Some(Refusal {
                code: String::new(),
                message: "You have insufficient permissions for this operation. Missing scopes: api.model.read.".into()
            }),
            "a key that lacks a permission is refused in words alone"
        );
        for document in [r#"{"status": "completed", "error": null}"#, r#"{"text": "error"}"#, "<html>502</html>", ""] {
            assert_eq!(parse_refusal(document), None, "{document:?}");
        }
        assert_eq!(
            [400, 401, 403, 404, 429, 500, 503].map(is_temporary),
            [false, false, false, false, true, true, true],
            "too many askings and a fault of the service's own pass"
        );
    }

    #[test]
    fn session_statuses() {
        assert_eq!(session_status(r#"{"setupComplete":{}}"#), Some(Ok(())));
        assert_eq!(
            session_status(r#"{"error":{"code":"invalid_model","message":"No."}}"#),
            Some(Err(Refusal { code: "invalid_model".into(), message: "No.".into() }))
        );
        assert_eq!(session_status(r#"{"serverContent":{}}"#), None, "anything else tells nothing yet");
    }

    #[test]
    fn key_words_stay_out_of_log() {
        let refusal = |code: &str, message: &str| Refusal { code: code.into(), message: message.into() };
        assert_eq!(
            refusal("authentication_error", "Incorrect API key provided: sk-...abcd").to_log_line(Some(401)),
            "status 401, the service does not know the key (authentication_error)"
        );
        assert_eq!(
            refusal("permission_error", "You have insufficient permissions for this operation.").to_log_line(Some(401)),
            "status 401, permission_error, its words left out",
            "a key the service knows may be named in a 401's words too"
        );
        assert_eq!(
            refusal("rate_limit_error", "Slow down").to_log_line(Some(429)),
            "status 429, rate_limit_error: Slow down"
        );
        assert_eq!(
            refusal("invalid_value", "No.").to_log_line(None),
            "invalid_value: No.",
            "within a session that stands there is no status, and the key is known"
        );
        assert!(may_show_key(401) && !may_show_key(403), "the words of a 401 may show part of the key");
    }

    #[test]
    fn told_without_words() {
        let key = Refusal { code: "invalid_api_key".into(), message: "Incorrect API key provided: sk-...abcd".into() };
        assert_eq!(
            format!("{key:?}"),
            "Refusal { code: \"invalid_api_key\", message_bytes: 38 }",
            "formatted, a refusal tells the size of its words alone"
        );
    }

    #[test]
    fn unknown_key_refusals() {
        let refusal = |code: &str, message: &str| Refusal { code: code.into(), message: message.into() };
        let unknown = refusal("authentication_error", "x");
        assert!(
            unknown.is_of_unknown_key(Some(401))
                && !refusal("permission_error", "x").is_of_unknown_key(Some(401))
                && !unknown.is_of_unknown_key(Some(403))
                && !unknown.is_of_unknown_key(None)
                && refusal("API_KEY_INVALID", "x").is_of_unknown_key(Some(400)),
            "a refusal without a status says nothing of the key"
        );
    }
}
