//! The firmware's update over the network: the signed release the builds publish, what of it is fetched and checked before a partition is written, and when it is looked for.

use crate::base::code::{hex, unhex};
use crate::base::handoff::Orders;
use crate::codec::http::{Head, Target};
use crate::net::fetch::{self, Fault, MAX_HOPS, ResponseKind, check_head};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The partitions a release writes, by their names without a slot's suffix, in the order they are written.
pub(crate) const PARTITIONS: [&str; 3] = ["vbmeta", "dtbo", "boot"];
/// The headers of every request.
pub const HEADERS: [(&str, &str); 4] = fetch::headers("*/*");
const RELEASES: &str = "https://github.com/klmz/werkbank-r1-source/releases";
const RELEASE_FILE: &str = "update.txt";
// The public half of the key the builds sign with, in hex; all noughts where the firmware was built without one.
const KEY: &str = include_str!("../../assets/update/key.txt");
const KEY_BYTES: usize = 32;
const SIGNATURE_BYTES: usize = 64;
const SUM_DIGITS: usize = 64;
const SIGNATURE: &str = "signature ";
const FORMAT_LINE: &str = "werkbank-r1 update 1";
const BUILD: &str = "build ";
const MAX_RELEASE_BYTES: usize = 4096;
// `boot_a` and `boot_b`, the largest of the partitions, hold 32 MiB each.
const MAX_IMAGE_BYTES: usize = 32 << 20;
// How long after a look that ended the next one is due, and after one that failed.
const PERIOD_S: u64 = 6 * 3600;
const RETRY_S: u64 = 15 * 60;
const PERCENT_STEP: u8 = 5;

/// The log line of a firmware that takes no updates.
pub const NO_KEY_LINE: &str = "update: this firmware was built without a key, and takes no updates";

/// Why a look for an update came to nothing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Refusal {
    Unreadable,
    Unsigned,
    Fetch(Fault),
    TooManyRedirects,
    // The partition whose image is not the one signed.
    Damaged(&'static str),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unreadable => f.write_str("the release does not read"),
            Refusal::Unsigned => f.write_str("the release is not signed by the builds' key"),
            Refusal::Fetch(fault) => fault.fmt(f),
            Refusal::TooManyRedirects => f.write_str("sent on too often"),
            Refusal::Damaged(partition) => write!(f, "the image of {partition} is not the one signed"),
        }
    }
}

impl core::error::Error for Refusal {}

/// The key releases are signed with; none where the firmware was built without one.
pub fn key() -> Option<[u8; KEY_BYTES]> {
    parse_key(KEY)
}

// A key of noughts is a point anyone can sign for, so it counts as none.
fn parse_key(text: &str) -> Option<[u8; KEY_BYTES]> {
    unhex(text.trim())?.try_into().ok().filter(|key| *key != [0u8; KEY_BYTES])
}

/// The number of the build that runs, from the kernel's version text; none where it tells none.
pub fn parse_build(version: &str) -> Option<u32> {
    version.split_whitespace().find_map(|word| word.strip_prefix('#')?.parse().ok())
}

/// An image of a release: what is fetched, and what it must be.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Image {
    pub partition: &'static str,
    size: usize,
    sum: String,
}

impl Image {
    /// Refuses a read past the image's size.
    pub fn check_size(&self, bytes: usize) -> Result<(), Refusal> {
        if bytes > self.size { Err(Refusal::Damaged(self.partition)) } else { Ok(()) }
    }

    /// Refuses an image that is not the one signed, by its length and its SHA-256 in hex.
    pub fn check(&self, bytes: usize, sum: &str) -> Result<(), Refusal> {
        if bytes == self.size && sum == self.sum { Ok(()) } else { Err(Refusal::Damaged(self.partition)) }
    }
}

/// A release that read and is signed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Release {
    pub build: u32,
    pub images: Vec<Image>,
}

fn parse_image(line: &str, partition: &'static str) -> Option<Image> {
    let mut words = line.split(' ');
    let is_named = words.next() == Some(partition);
    let size = words.next()?.parse().ok().filter(|size| (1..=MAX_IMAGE_BYTES).contains(size))?;
    let sum =
        words.next().filter(|sum| sum.len() == SUM_DIGITS && unhex(sum).is_some_and(|bytes| hex(&bytes) == *sum))?;
    (is_named && words.next().is_none()).then(|| Image { partition, size, sum: sum.into() })
}

fn parse_body(body: &str) -> Option<Release> {
    let mut lines = body.lines();
    if lines.next() != Some(FORMAT_LINE) {
        return None;
    }
    let build = lines.next()?.strip_prefix(BUILD)?.parse().ok()?;
    let images =
        PARTITIONS.into_iter().map(|partition| parse_image(lines.next()?, partition)).collect::<Option<_>>()?;
    lines.next().is_none().then_some(Release { build, images })
}

/// Reads the release's file, whose first line signs all that follows it; `is_signed` is given the bytes signed and the signature, and nothing of the file is read before it says yes.
pub fn read_release(
    file: &[u8],
    is_signed: impl FnOnce(&[u8], &[u8; SIGNATURE_BYTES]) -> bool,
) -> Result<Release, Refusal> {
    let text = core::str::from_utf8(file).map_err(|_| Refusal::Unreadable)?;
    let (line, body) = text.split_once('\n').ok_or(Refusal::Unreadable)?;
    let signature = line.strip_prefix(SIGNATURE).and_then(unhex).and_then(|bytes| bytes.try_into().ok());
    let signature = signature.ok_or(Refusal::Unreadable)?;
    if !is_signed(body.as_bytes(), &signature) {
        return Err(Refusal::Unsigned);
    }
    parse_body(body).ok_or(Refusal::Unreadable)
}

impl Release {
    /// True where the release is newer than the build that runs; one as old or older is never taken, so that nobody hands the device back a fault it is rid of.
    pub const fn is_newer(&self, build: u32) -> bool {
        self.build > build
    }

    fn total(&self) -> usize {
        self.images.iter().map(|image| image.size).sum()
    }

    /// Where an image of the release is fetched.
    pub fn address(&self, image: &Image) -> String {
        format!("{RELEASES}/download/build-{}/{}.img", self.build, image.partition)
    }

    /// The log line of an update written to the slot not running.
    pub fn to_ready_line(&self) -> String {
        format!("update: build {} is written, and runs from the next start", self.build)
    }
}

/// Where the newest release's file is fetched.
pub fn release_address() -> String {
    format!("{RELEASES}/latest/download/{RELEASE_FILE}")
}

/// Refuses a read past what a release's file takes.
pub const fn check_release_size(bytes: usize) -> Result<(), Refusal> {
    if bytes > MAX_RELEASE_BYTES { Err(Refusal::Unreadable) } else { Ok(()) }
}

/// The addresses of one fetch, from the first to where the last redirect leads.
pub struct Trail {
    target: Target,
    hops: usize,
}

impl Trail {
    pub fn new(address: &str) -> Result<Trail, Refusal> {
        let target = Target::parse(address).ok_or(Refusal::Fetch(Fault::BadRedirect))?;
        Ok(Trail { target, hops: 0 })
    }

    pub const fn target(&self) -> &Target {
        &self.target
    }

    /// Reads an answer's head: true where its body is the file, false where the trail leads on.
    pub fn follow(&mut self, head: &Head) -> Result<bool, Refusal> {
        match check_head(head, &self.target).map_err(Refusal::Fetch)? {
            ResponseKind::Document => Ok(true),
            ResponseKind::Redirect(_) if self.hops == MAX_HOPS => Err(Refusal::TooManyRedirects),
            ResponseKind::Redirect(next) => {
                (self.target, self.hops) = (next, self.hops + 1);
                Ok(false)
            }
        }
    }
}

/// How the update stands.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Status {
    /// Not looked for since the start.
    #[default]
    Unknown,
    /// Built without a key.
    Closed,
    Checking,
    Current,
    /// Fetched so far, in percent.
    Fetching(u8),
    Writing,
    /// This build runs from the next start.
    Ready(u32),
    Failed,
}

/// The update's board: what the main loop wants, and what its thread tells.
#[derive(Default)]
pub struct State {
    /// The looks the thread takes up.
    pub orders: Orders<()>,
    is_busy: bool,
    due_s: u64,
    status: Status,
    news: Option<Status>,
}

impl State {
    fn set_status(&mut self, status: Status) -> bool {
        let is_new = self.status != status;
        if is_new {
            (self.status, self.news) = (status, Some(status));
        }
        is_new
    }

    /// Takes whether updates are wanted at `now_s` of the boot clock, the device awake; true where the thread has a look to take up. Switched off, the next switching on looks at once.
    pub fn want(&mut self, is_wanted: bool, now_s: u64) -> bool {
        if !is_wanted {
            self.due_s = 0;
            return false;
        }
        let is_open = !matches!(self.status, Status::Ready(_) | Status::Closed);
        let is_due = is_open && !self.is_busy && now_s >= self.due_s;
        if is_due {
            self.is_busy = true;
            self.orders.add(());
        }
        is_due
    }

    /// Notes what the thread is at; true where that is news.
    pub fn note(&mut self, status: Status) -> bool {
        self.set_status(status)
    }

    /// Notes `bytes` of the image at `index` fetched; true where the percentage shown changed.
    pub fn note_bytes(&mut self, release: &Release, index: usize, bytes: usize) -> bool {
        let before: usize = release.images.iter().take(index).map(|image| image.size).sum();
        let percent = ((before + bytes) * 100 / release.total().max(1)).min(100) as u8;
        self.set_status(Status::Fetching(percent - percent % PERCENT_STEP))
    }

    /// Ends the look at `now_s` with how it leaves the update.
    pub fn end(&mut self, status: Status, now_s: u64) {
        self.is_busy = false;
        self.due_s = now_s + if status == Status::Failed { RETRY_S } else { PERIOD_S };
        self.set_status(status);
    }

    /// Takes the status, where it changed.
    pub const fn take_report(&mut self) -> Option<Status> {
        self.news.take()
    }

    /// True while no look is under way.
    pub const fn is_off(&self) -> bool {
        !self.is_busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::handoff::Step;
    use alloc::string::ToString;

    const SUM: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn body(build: &str) -> String {
        format!("{FORMAT_LINE}\nbuild {build}\nvbmeta 4096 {SUM}\ndtbo 40794 {SUM}\nboot 20510720 {SUM}\n")
    }

    fn signed(body: &str) -> String {
        format!("signature {}\n{body}", "ab".repeat(SIGNATURE_BYTES))
    }

    fn head(text: &str) -> Head {
        Head::take(&mut text.as_bytes().to_vec()).unwrap().unwrap()
    }

    fn release() -> Release {
        read_release(signed(&body("126")).as_bytes(), |_, _| true).unwrap()
    }

    #[test]
    fn release_reads() {
        let file = signed(&body("126"));
        let read = read_release(file.as_bytes(), |bytes, signature| {
            assert_eq!(
                (bytes, signature),
                (body("126").as_bytes(), &[0xab; SIGNATURE_BYTES]),
                "all behind the first line"
            );
            true
        });
        let release = read.unwrap();
        assert_eq!((release.build, release.images.len(), release.total()), (126, 3, 4096 + 40794 + 20_510_720));
        assert_eq!(release.images.iter().map(|image| image.partition).collect::<Vec<_>>(), PARTITIONS);
        assert_eq!(
            release.address(&release.images[2]),
            "https://github.com/klmz/werkbank-r1-source/releases/download/build-126/boot.img"
        );
    }

    #[test]
    fn release_refusals() {
        assert_eq!(read_release(signed(&body("126")).as_bytes(), |_, _| false), Err(Refusal::Unsigned));
        assert_eq!(read_release(signed("nonsense").as_bytes(), |_, _| false), Err(Refusal::Unsigned), "unsigned first");
        let unreadable =
            |file: &str| assert_eq!(read_release(file.as_bytes(), |_, _| true), Err(Refusal::Unreadable), "{file}");
        for file in ["", "signature ab\n", &body("126"), &signed(""), &signed(&body("-1")), &signed(&body("1 2"))] {
            unreadable(file);
        }
        unreadable(&signed(&body("126").replace("update 1", "update 2")));
        unreadable(&signed(&body("126").replace("dtbo", "lk")));
        unreadable(&signed(&body("126").replace("40794", "0")));
        unreadable(&signed(&body("126").replace("20510720", "33554433")));
        unreadable(&signed(&body("126").replace("aabb", "AABB")));
        unreadable(&signed(&format!("{}more\n", body("126"))));
        assert_eq!(read_release(&[0xff, b'\n'], |_, _| true), Err(Refusal::Unreadable));
    }

    #[test]
    fn only_newer_builds() {
        let release = release();
        assert_eq!([125, 126, 127].map(|build| release.is_newer(build)), [true, false, false]);
    }

    #[test]
    fn image_checks() {
        let image = &release().images[1];
        assert_eq!(image.check(40794, SUM), Ok(()));
        assert_eq!(image.check(40793, SUM), Err(Refusal::Damaged("dtbo")));
        assert_eq!(image.check(40794, &SUM.replace('0', "1")), Err(Refusal::Damaged("dtbo")));
        assert_eq!((image.check_size(40794), image.check_size(40795)), (Ok(()), Err(Refusal::Damaged("dtbo"))));
        assert!(check_release_size(MAX_RELEASE_BYTES).is_ok() && check_release_size(MAX_RELEASE_BYTES + 1).is_err());
    }

    #[test]
    fn build_of_kernel() {
        let version = "Linux version 4.19.191 (r1metal@r1metal) (clang version 23.1.3) #125 SMP PREEMPT Sun Dec 27 09:38:00 UTC 2026";
        assert_eq!(parse_build(version), Some(125));
        assert_eq!(parse_build("Linux version 6.8.0-45-generic (buildd@x) #45~22.04 SMP"), None);
        assert_eq!(parse_build(""), None);
    }

    #[test]
    fn keys() {
        assert_eq!(parse_key(&"00".repeat(KEY_BYTES)), None, "none signs with the key of noughts");
        assert_eq!(parse_key(&format!("{}\n", "0a".repeat(KEY_BYTES))), Some([10; KEY_BYTES]));
        assert_eq!(parse_key("0a"), None);
        assert!(unhex(KEY.trim()).is_some_and(|key| key.len() == KEY_BYTES), "the kept file is a key's hex");
    }

    #[test]
    fn trail_of_redirects() {
        let moved = head("HTTP/1.1 302 Found\r\nLocation: https://objects.example.org/boot\r\n\r\n");
        let found = head("HTTP/1.1 200 OK\r\n\r\n");
        let mut trail = Trail::new(&release_address()).unwrap();
        assert_eq!(trail.target().host, "github.com");
        assert_eq!((trail.follow(&moved), trail.target().host.as_str()), (Ok(false), "objects.example.org"));
        assert_eq!(trail.follow(&found), Ok(true));
        for _ in 1..MAX_HOPS {
            assert_eq!(trail.follow(&moved), Ok(false));
        }
        assert_eq!(trail.follow(&moved), Err(Refusal::TooManyRedirects));
        let gone = head("HTTP/1.1 404 Not Found\r\n\r\n");
        assert_eq!(trail.follow(&gone), Err(Refusal::Fetch(Fault::Status(404))), "no release yet");
    }

    #[test]
    fn looks_in_time() {
        let mut state = State::default();
        assert!(!state.want(false, 5) && state.is_off());
        assert!(state.want(true, 5) && !state.is_off(), "switched on, it looks at once");
        assert_eq!(state.orders.next_step().map(|step| matches!(step, Step::Serve(()))), Some(true));
        assert!(!state.want(true, 6), "one look at a time");
        state.end(Status::Current, 10);
        assert!(!state.want(true, 9 + PERIOD_S) && state.want(true, 10 + PERIOD_S));
        state.end(Status::Failed, 20);
        assert!(!state.want(true, 19 + RETRY_S) && state.want(true, 20 + RETRY_S), "sooner after a failure");
        state.end(Status::Current, 30);
        assert!(!state.want(false, 31) && state.want(true, 32), "off and on again asks for a look");
        state.end(Status::Ready(126), 40);
        assert!(!state.want(true, u64::MAX), "nothing more until the start it waits for");
    }

    #[test]
    fn news_once() {
        let (mut state, release) = (State::default(), release());
        assert_eq!(state.take_report(), None);
        assert!(state.note(Status::Checking) && !state.note(Status::Checking));
        assert_eq!((state.take_report(), state.take_report()), (Some(Status::Checking), None));
        assert!(state.note_bytes(&release, 0, 10) && !state.note_bytes(&release, 1, 40794), "still nought percent");
        assert!(state.note_bytes(&release, 2, 10_255_360));
        assert_eq!(state.take_report(), Some(Status::Fetching(50)));
        assert!(state.note_bytes(&release, 2, 20_510_720));
        assert_eq!(state.take_report(), Some(Status::Fetching(100)));
    }

    #[test]
    fn refusal_words() {
        assert_eq!(Refusal::Damaged("boot").to_string(), "the image of boot is not the one signed");
        assert_eq!(Refusal::Fetch(Fault::Status(404)).to_string(), "status 404");
    }
}
