//! Signal's hosts: their names, the roots a connection to one trusts, and a request over HTTPS to one.

use crate::base::code::base64;
use crate::net::tls::Purpose;
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Signal's two root certificates, as libsignal ships them: RSA, valid to 24 January 2032, and Ed25519, valid to 16 June 2036.
pub const ROOTS: [&[u8]; 2] =
    [include_bytes!("../../assets/signal/root-rsa.cer"), include_bytes!("../../assets/signal/root-ed25519.cer")];

const HOST: &str = "chat.signal.org";
const STORAGE_HOST: &str = "storage.signal.org";
const PROTOBUF: &str = "application/x-protobuf";
// The CDNs by their numbers, as Signal Desktop's production configuration has them (`cdn`); a number it does not know is the first's.
pub(super) const CDNS: [(u32, &str); 3] =
    [(0, "https://cdn.signal.org"), (2, "https://cdn2.signal.org"), (3, "https://cdn3.signal.org")];
// The header of the service's time, by which libsignal tells when a message was delivered (`TIMESTAMP_HEADER_NAME`) and Signal's own servers tell themselves.
pub(super) const TIMESTAMP_HEADER: &str = "x-signal-timestamp";
/// Why a request is not made.
pub const NO_URL: &str = "no URL";
const TOO_LARGE: &str = "an answer larger than the attachment it is for";

/// A request over HTTPS on a connection of its own, to the storage service, the groups server or a CDN, and the most of its answer's body that is taken.
#[derive(Clone, PartialEq, Eq)]
pub struct Request<'a> {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Cow<'a, [u8]>,
    pub(super) most: u64,
}

impl<'a> Request<'a> {
    /// A request whose answer's body is taken whole.
    pub const fn new(
        method: &'static str,
        url: String,
        headers: Vec<(String, String)>,
        body: Cow<'a, [u8]>,
    ) -> Request<'a> {
        Request { method, url, headers, body, most: u64::MAX }
    }

    /// Refuses an answer's body that grew past the most taken, by its length so far.
    pub const fn check_size(&self, bytes: usize) -> Result<(), &'static str> {
        if bytes as u64 > self.most { Err(TOO_LARGE) } else { Ok(()) }
    }
}

impl core::fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Request").field("method", &self.method).field("body", &self.body.len()).finish_non_exhaustive()
    }
}

/// The URL of a path on `HOST`.
pub fn url(path: &str) -> String {
    format!("https://{HOST}{path}")
}

pub(super) fn storage_url(path: &str) -> String {
    format!("https://{STORAGE_HOST}{path}")
}

// The storage service and the groups server, one host, take the same headers under an authorization.
pub(super) fn storage_headers(authorization: String) -> Vec<(String, String)> {
    alloc::vec![(String::from("Authorization"), authorization), (String::from("Content-Type"), String::from(PROTOBUF))]
}

// True for a host of Signal's, its CDNs among them, whatever the case of its letters.
fn is_pinned_host(host: &str) -> bool {
    let cdns = CDNS.iter().filter_map(|(_, base)| base.strip_prefix("https://"));
    [HOST, STORAGE_HOST].into_iter().chain(cdns).any(|pinned| host.eq_ignore_ascii_case(pinned))
}

/// The purpose of a TLS connection to `host`: Signal's for a host of Signal's, whoever makes it, so that it trusts Signal's roots alone; else the one asked for.
pub fn to_purpose(host: &str, purpose: Purpose) -> Purpose {
    if is_pinned_host(host) { Purpose::Signal } else { purpose }
}

pub(super) fn basic_auth(username: &str, password: &str) -> String {
    format!("Basic {}", base64(format!("{username}:{password}").as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_size_limit() {
        let whole = Request::new("PUT", "https://x".into(), Vec::new(), Cow::Borrowed(b"abc"));
        assert_eq!(whole.check_size(usize::MAX), Ok(()), "an answer taken whole");
        let request = Request { most: 9, ..whole };
        assert_eq!(
            (request.check_size(9), request.check_size(10)),
            (Ok(()), Err(TOO_LARGE)),
            "a body is taken up to the most and refused past it"
        );
        assert_eq!(format!("{request:?}"), "Request { method: \"PUT\", body: 3, .. }", "its place is not told");
    }

    #[test]
    fn basic_authorization() {
        assert_eq!(basic_auth("a", "b"), "Basic YTpi");
    }

    #[test]
    fn pinned_hosts() {
        assert!(
            is_pinned_host(HOST) && is_pinned_host(STORAGE_HOST) && is_pinned_host("Chat.Signal.Org"),
            "a name is no matter of case"
        );
        assert!(
            ["cdn.signal.org", "cdn2.signal.org", "CDN3.signal.org"].into_iter().all(is_pinned_host),
            "its CDNs, as Signal Desktop trusts them under its own roots alone"
        );
        assert!(
            !is_pinned_host("signal.org")
                && !is_pinned_host("chat.signal.org.example")
                && !is_pinned_host("api.anthropic.com")
                && !is_pinned_host("cdn4.signal.org")
                && !is_pinned_host("cdn.signal.org.example")
        );
        assert_eq!(
            [to_purpose("cdn2.signal.org", Purpose::Http), to_purpose("api.anthropic.com", Purpose::Http)],
            [Purpose::Signal, Purpose::Http],
            "a host of Signal's is reached under its roots, whoever asks; any other as asked"
        );
    }
}
