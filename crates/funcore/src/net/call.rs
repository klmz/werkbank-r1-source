//! A request with a secret in its headers, to a server the owner named: what is sent, and how.

use crate::codec::http::Target;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

// The Content-Type of a request that sends JSON.
const JSON: &str = "application/json";

/// A request to a server that knows the device by a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Call {
    pub method: &'static str,
    pub target: Target,
    secret: Option<(&'static str, String)>,
    kind: String,
    pub body: Vec<u8>,
    // It changes nothing there, so that it may be asked twice.
    is_repeatable: bool,
    /// How long the server may be silent, where that is longer than any other may.
    pub silence: Option<Duration>,
}

// The secret is told by no log.
impl core::fmt::Debug for Call {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{} {}", self.method, self.target.path)
    }
}

impl Call {
    /// A request of `method` whose `secret` is a header's name and value, with a body of JSON where there is one.
    pub(crate) fn new(method: &'static str, target: Target, secret: (&'static str, String), body: Vec<u8>) -> Call {
        Call { method, target, secret: Some(secret), kind: JSON.into(), body, is_repeatable: false, silence: None }
    }

    /// A request to a server that does not know the device yet, with a body of JSON.
    pub(crate) fn unknown(method: &'static str, target: Target, body: Vec<u8>) -> Call {
        Call { secret: None, ..Call::new(method, target, ("", String::new()), body) }
    }

    /// The request, whose server may be silent for that long as it works.
    pub(crate) fn patient(self, silence: Duration) -> Call {
        Call { silence: Some(silence), ..self }
    }

    /// The request, its body of another kind.
    pub(crate) fn of_kind(self, kind: String) -> Call {
        Call { kind, ..self }
    }

    /// The request, which may be asked twice where `is_repeatable`.
    pub(crate) fn repeatable(self, is_repeatable: bool) -> Call {
        Call { is_repeatable, ..self }
    }

    pub fn headers(&self) -> Vec<(&str, &str)> {
        let kind = (!self.body.is_empty()).then_some(("Content-Type", self.kind.as_str()));
        let secret = self.secret.as_ref().map(|(name, value)| (*name, value.as_str()));
        secret.into_iter().chain([("Accept", JSON)]).chain(kind).collect()
    }

    /// True where it may go over a connection an earlier one left open: one that changes nothing, and so may be asked twice.
    pub fn may_reuse(&self) -> bool {
        self.is_repeatable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::http::{GET, POST};

    #[test]
    fn headers_and_secret() {
        let target = || Target::parse("https://example.org/a").unwrap();
        let get = Call::new(GET, target(), ("Authorization", "Bearer x1".into()), Vec::new()).repeatable(true);
        assert_eq!(get.headers(), [("Authorization", "Bearer x1"), ("Accept", JSON)]);
        assert!(get.may_reuse());
        let post = Call::new(POST, target(), ("xi-api-key", "x1".into()), b"{}".to_vec());
        assert_eq!(post.headers()[2], ("Content-Type", JSON));
        assert_eq!(post.clone().of_kind("text/plain".into()).headers()[2].1, "text/plain");
        assert!(!post.may_reuse() && post.silence.is_none());
        let unknown = Call::unknown(POST, target(), b"{}".to_vec()).patient(Duration::from_secs(30));
        assert_eq!((unknown.headers().len(), unknown.silence), (2, Some(Duration::from_secs(30))));
        assert_eq!(alloc::format!("{post:?}"), "POST /a", "no log tells the secret");
    }
}
