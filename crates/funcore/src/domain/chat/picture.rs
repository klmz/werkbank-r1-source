//! A picture the robot shows: drawn by the image model or taken from the web, kept beside the day's words, and the errand of its call, one effect a step.

use super::transcript::{EntryKind, Origin, Pictured};
use crate::ai::fault::Fault;
use crate::base::json::{text_at, unescape};
use crate::base::markup::{Piece, Pieces, attribute};
use crate::base::time::stamp::to_stamp;
use crate::codec::http::Target;
use crate::domain::pictures::drawn_form;
use crate::domain::voice::Phase;
use crate::net::fetch::{self, Fetched, MAX_HOPS};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// The tool's function declaration.
pub(super) const FUNCTION: &str = r#"{"name":"show_picture","description":"Show the user a picture in the conversation, under your reply, where a picture answers what they ask better than words: how something looks, a riddle in a picture, a drawing they ask for. Give exactly one of the two and null for the other. prompt has the image model draw it: say in full what the picture shows, its style and any words in it; use it for what you make up. url takes it from the web: the https address of a JPEG or PNG file, or of a page, whose own picture (the one it shows where it is shared) is taken; use it for what is real, a person, a place, a product, a work, from a page your web search found. The answer says whether it shows; where it does not, take another address or draw it. A drawing takes a while and the user pays for each: one a request unless they ask for more. The picture is shown and never read aloud: say in a sentence what it shows.","input_schema":{"type":"object","properties":{"prompt":{"type":["string","null"]},"url":{"type":["string","null"]}},"required":["prompt","url"],"additionalProperties":false}}"#;
/// The headers of a fetch that asks for a picture, or for the page that names one.
pub const HEADERS: [(&str, &str); 4] = fetch::headers("image/jpeg, image/png;q=0.9, text/html;q=0.8, */*;q=0.1");
const META: &str = "meta";
const BODY: &str = "body";
// The property by which a page names the picture it shows where it is shared (the Open Graph protocol).
const PAGE_PICTURE: &str = "og:image";
const SHOWN: &str = "The picture shows under your reply. It is not read aloud: say in a sentence what it shows.";
const NO_ADDRESS: &str = "That is no address the device fetches: it takes an https address alone.";
const SENT_ON: &str = "The address sends on and on to others: take another.";
const NOT_DRAWN: &str = "What is at that address is no JPEG or PNG file the device draws, nor a page that names a picture of its own: take another address, or draw the picture with prompt.";
const PAGE_NOT_DRAWN: &str = "The page's own picture is of a kind the device does not draw (it draws JPEG and PNG, no WebP and no progressive JPEG): take another page, or draw the picture with prompt.";
const NO_FILE: &str = "The image model's answer held no picture the device draws.";
const DRAWN_LINE: &str = "chat: a picture drawn is shown";
const FETCHED_LINE: &str = "chat: a picture from the web is shown";
const NONE_LINE: &str = "chat: no picture is shown";

/// The log line of a picture the image model drew, with what it cost.
pub fn to_made_line(cost: &str) -> String {
    format!("chat: a picture is drawn: {cost}")
}

/// What the robot asks to be shown.
#[derive(Clone, PartialEq, Eq)]
pub enum Call {
    // A picture the image model draws of these words.
    Draw(String),
    // A picture from the web: its file's address, or a page's whose own picture is taken.
    Fetch(String),
}

// What is drawn and where a picture is from are told by no log.
impl core::fmt::Debug for Call {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Call::Draw(_) => "Draw",
            Call::Fetch(_) => "Fetch",
        })
    }
}

// The call of the tool's function: words to draw or an address, one of the two alone.
pub(super) fn parse_call(arguments: &str) -> Option<Call> {
    let field = |name: &str| text_at(arguments, &[name]).map(unescape).filter(|text| !text.trim().is_empty());
    match (field("prompt"), field("url")) {
        (Some(prompt), None) => Some(Call::Draw(prompt.trim().into())),
        (None, Some(address)) => Some(Call::Fetch(address.trim().into())),
        _ => None,
    }
}

/// What the errand's turn does next, one effect each.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    // Has the image model draw a picture of these words.
    Draw(String),
    // Fetches the address with `HEADERS`, under a fetch's limits.
    Fetch(Target),
    // Saves the file beside the day's words under that stem and extension.
    Keep { stem: String, extension: &'static str, bytes: Vec<u8> },
    // Ends the errand: the model's answer, the picture's entry of the day where one shows, and the log's line.
    Done { answer: String, entry: Option<(EntryKind, String)>, line: &'static str },
}

impl Step {
    /// What the screen tells the turn is at while the shell takes the step; none where it tells nothing new.
    pub const fn phase(&self) -> Option<Phase> {
        match self {
            Step::Draw(_) => Some(Phase::Drawing),
            Step::Fetch(_) => Some(Phase::Searching),
            Step::Keep { .. } | Step::Done { .. } => None,
        }
    }
}

/// What a step came to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    // The image model's picture, a JPEG file, or why it drew none.
    Drawn(Result<Vec<u8>, Fault>),
    // What the fetch gave, or why it gave nothing.
    Fetched(Result<Fetched, String>),
    // The name the file was saved under, or why it was not.
    Kept(Result<String, String>),
}

/// A call's errand, which hands its turn one step at a time and takes what each came to.
pub struct Errand {
    call: Call,
    // The local time the picture's file is named by.
    local: u64,
    // The address being fetched, and how often the asker was sent on.
    target: Option<(Target, usize)>,
    // The page whose own picture is fetched.
    page: Option<String>,
    size: (usize, usize),
}

fn done(answer: impl Into<String>) -> Step {
    Step::Done { answer: answer.into(), entry: None, line: NONE_LINE }
}

// The address of the picture a page names for itself in its head, from where the page was fetched.
fn page_picture(page: &str, from: &Target) -> Option<Target> {
    let mut pieces = Pieces::new(page);
    while let Some(piece) = pieces.next() {
        match piece {
            Piece::Open { name, attributes, .. } if name.eq_ignore_ascii_case(META) => {
                let is_picture = attribute(attributes, "property").is_some_and(|property| property == PAGE_PICTURE);
                if let Some(address) = attribute(attributes, "content").filter(|_| is_picture) {
                    return from.resolve(&address);
                }
            }
            Piece::Open { name, .. } if name.eq_ignore_ascii_case(BODY) => return None,
            Piece::Open { name, .. } if ["script", "style"].iter().any(|raw| name.eq_ignore_ascii_case(raw)) => {
                pieces.skip_element(name);
            }
            _ => {}
        }
    }
    None
}

fn to_fault_answer(fault: &Fault) -> String {
    match fault {
        Fault::Limit => String::from("The month's spending limit is reached, so nothing is drawn: say so."),
        Fault::Refused(_) => String::from("The image model refuses to draw that: say so, or ask for another picture."),
        Fault::NoKey(_) | Fault::Offline(_) | Fault::Temporary(_) => {
            format!("The picture could not be drawn this time: {fault}.")
        }
    }
}

impl Errand {
    /// The errand of `call` at the local time `local`.
    pub const fn new(call: Call, local: u64) -> Errand {
        Errand { call, local, target: None, page: None, size: (0, 0) }
    }

    /// The next step, given what the last one came to; none before the first.
    pub fn next(&mut self, outcome: Option<Outcome>) -> Step {
        match outcome {
            None => self.start(),
            Some(Outcome::Drawn(Ok(file))) => self.keep(file).unwrap_or_else(|_| done(NO_FILE)),
            Some(Outcome::Drawn(Err(fault))) => done(to_fault_answer(&fault)),
            Some(Outcome::Fetched(Ok(Fetched::Redirect(next)))) => match self.target.take() {
                Some((_, hops)) if hops < MAX_HOPS => self.fetch(next, hops + 1),
                _ => done(SENT_ON),
            },
            Some(Outcome::Fetched(Ok(Fetched::Document(file)))) => self.take_document(file),
            Some(Outcome::Fetched(Err(reason))) => done(format!("The address gave no picture: {reason}.")),
            Some(Outcome::Kept(Ok(file))) => self.end(file),
            Some(Outcome::Kept(Err(reason))) => done(format!("The device could not keep the picture: {reason}.")),
        }
    }

    fn start(&mut self) -> Step {
        match &self.call {
            Call::Draw(prompt) => Step::Draw(prompt.clone()),
            Call::Fetch(address) => match Target::parse(address) {
                Some(target) => self.fetch(target, 0),
                None => done(NO_ADDRESS),
            },
        }
    }

    fn fetch(&mut self, target: Target, hops: usize) -> Step {
        self.target = Some((target.clone(), hops));
        Step::Fetch(target)
    }

    // A file that is drawn is kept; any other is handed back.
    fn keep(&mut self, bytes: Vec<u8>) -> Result<Step, Vec<u8>> {
        let Some((extension, size)) = drawn_form(&bytes) else {
            return Err(bytes);
        };
        self.size = size;
        Ok(Step::Keep { stem: to_stamp(self.local), extension, bytes })
    }

    // A document that is a picture is kept; a page gives the picture it names for itself, once; anything else is none.
    fn take_document(&mut self, file: Vec<u8>) -> Step {
        let Some((from, _)) = self.target.take() else {
            return done(NOT_DRAWN);
        };
        let file = match self.keep(file) {
            Ok(step) => return step,
            Err(file) => file,
        };
        if self.page.is_some() {
            return done(PAGE_NOT_DRAWN);
        }
        match page_picture(&String::from_utf8_lossy(&file), &from) {
            Some(picture) => {
                self.page = Some(from.to_address());
                self.fetch(picture, 0)
            }
            None => done(NOT_DRAWN),
        }
    }

    // The picture's entry of the day: what it was drawn of, or the page or the address it came from.
    fn end(&mut self, file: String) -> Step {
        let (origin, caption, line) = match &self.call {
            Call::Draw(prompt) => (Origin::Drawn, prompt.clone(), DRAWN_LINE),
            Call::Fetch(address) => (Origin::Web, self.page.take().unwrap_or_else(|| address.clone()), FETCHED_LINE),
        };
        let pictured = Pictured { caption, file, size: self.size };
        Step::Done { answer: SHOWN.into(), entry: Some((EntryKind::Picture(origin), pictured.to_text())), line }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::png::samples::grey_png;

    const NOW: u64 = 1_792_159_320;
    const JPEG: &[u8] = include_bytes!("../../../assets/jpeg/colours_420.jpg");

    fn target(address: &str) -> Target {
        Target::parse(address).expect("an address")
    }

    fn document(file: &[u8]) -> Option<Outcome> {
        Some(Outcome::Fetched(Ok(Fetched::Document(file.to_vec()))))
    }

    #[test]
    fn calls_of_one_kind() {
        assert_eq!(
            parse_call(r#"{"prompt":" A bowline knot. ","url":null}"#),
            Some(Call::Draw("A bowline knot.".into()))
        );
        assert_eq!(
            parse_call(r#"{"prompt":null,"url":" https://a.example/x.jpg "}"#),
            Some(Call::Fetch("https://a.example/x.jpg".into()))
        );
        for none in [
            r#"{"prompt":"A knot.","url":"https://a.example/x.jpg"}"#,
            r#"{"prompt":null,"url":null}"#,
            r#"{"prompt":" ","url":""}"#,
            "{}",
        ] {
            assert_eq!(parse_call(none), None, "{none}: words to draw or an address, one of the two alone");
        }
        assert_eq!(
            [format!("{:?}", Call::Draw("A knot.".into())), format!("{:?}", Call::Fetch("https://a.example".into()))],
            ["Draw", "Fetch"],
            "formatted, a call tells its kind alone"
        );
    }

    #[test]
    fn drawn_picture_kept_and_entered() {
        let mut errand = Errand::new(Call::Draw("A bowline knot.".into()), NOW);
        let step = errand.next(None);
        assert_eq!((step.phase(), &step), (Some(Phase::Drawing), &Step::Draw("A bowline knot.".into())));
        let keep = errand.next(Some(Outcome::Drawn(Ok(JPEG.to_vec()))));
        assert_eq!(
            keep,
            Step::Keep { stem: "20261016_140200".into(), extension: "jpg", bytes: JPEG.to_vec() },
            "kept beside the day's words, by the time it came"
        );
        assert_eq!(keep.phase(), None);
        assert_eq!(
            errand.next(Some(Outcome::Kept(Ok("20261016_140200.jpg".into())))),
            Step::Done {
                answer: SHOWN.into(),
                entry: Some((
                    EntryKind::Picture(Origin::Drawn),
                    "![A bowline knot.](20261016_140200.jpg \"72x52\")".into()
                )),
                line: "chat: a picture drawn is shown"
            },
            "the day's entry tells what it was drawn of, its file and its size, and the log neither"
        );
    }

    #[test]
    fn made_line() {
        assert_eq!(to_made_line("439 out, $0.02"), "chat: a picture is drawn: 439 out, $0.02");
    }

    #[test]
    fn drawing_that_fails_is_told() {
        let answer = |outcome: Outcome| match Errand::new(Call::Draw("x".into()), NOW).next(Some(outcome)) {
            Step::Done { answer, entry: None, line: "chat: no picture is shown" } => answer,
            step => panic!("{step:?}"),
        };
        assert!(answer(Outcome::Drawn(Err(Fault::Limit))).contains("spending limit"));
        assert!(answer(Outcome::Drawn(Err(Fault::Refused("moderation_blocked".into())))).contains("refuses"));
        assert_eq!(
            answer(Outcome::Drawn(Err(Fault::Temporary("status 503".into())))),
            "The picture could not be drawn this time: status 503."
        );
        assert_eq!(answer(Outcome::Drawn(Ok(b"<html>".to_vec()))), NO_FILE);
        assert_eq!(answer(Outcome::Kept(Err("no room".into()))), "The device could not keep the picture: no room.");
    }

    #[test]
    fn file_fetched_or_its_page_followed() {
        let mut errand = Errand::new(Call::Fetch("https://a.example/wiki/Knot".into()), NOW);
        let step = errand.next(None);
        assert_eq!(
            (step.phase(), &step),
            (Some(Phase::Searching), &Step::Fetch(target("https://a.example/wiki/Knot")))
        );
        let moved = target("https://www.a.example/wiki/Knot");
        assert_eq!(
            errand.next(Some(Outcome::Fetched(Ok(Fetched::Redirect(moved.clone()))))),
            Step::Fetch(moved),
            "sent on, it is fetched there"
        );
        let page = b"<html><head><script>if (a<b) {}</script><meta content=\"/img/knot.png?w=640&amp;h=4\" property=\"og:image\"></head><body><meta property=\"og:image\" content=\"/late.png\"></body></html>";
        assert_eq!(
            errand.next(document(page)),
            Step::Fetch(target("https://www.a.example/img/knot.png?w=640&h=4")),
            "a page gives the picture it names for itself in its head, from where the page stood"
        );
        let keep = errand.next(document(&grey_png(10, 4)));
        assert!(matches!(&keep, Step::Keep { extension: "png", .. }), "{keep:?}");
        assert_eq!(
            errand.next(Some(Outcome::Kept(Ok("20261016_140200.png".into())))),
            Step::Done {
                answer: SHOWN.into(),
                entry: Some((
                    EntryKind::Picture(Origin::Web),
                    "![https://www.a.example/wiki/Knot](20261016_140200.png \"10x4\")".into()
                )),
                line: "chat: a picture from the web is shown"
            },
            "the day's entry tells the page it came from"
        );
        let mut direct = Errand::new(Call::Fetch("https://a.example/x.jpg".into()), NOW);
        direct.next(None);
        assert!(matches!(direct.next(document(JPEG)), Step::Keep { extension: "jpg", .. }));
        assert_eq!(
            direct.next(Some(Outcome::Kept(Ok("20261016_140200.jpg".into())))),
            Step::Done {
                answer: SHOWN.into(),
                entry: Some((
                    EntryKind::Picture(Origin::Web),
                    "![https://a.example/x.jpg](20261016_140200.jpg \"72x52\")".into()
                )),
                line: FETCHED_LINE
            },
            "a file's own address where no page led to it"
        );
    }

    #[test]
    fn what_is_no_picture_is_told() {
        let fetching = |address: &str| {
            let mut errand = Errand::new(Call::Fetch(address.into()), NOW);
            let first = errand.next(None);
            (errand, first)
        };
        assert_eq!(fetching("http://a.example/x.jpg").1, done(NO_ADDRESS), "nothing in the clear");
        let (mut errand, _) = fetching("https://a.example/page");
        assert_eq!(errand.next(document(b"<html><head></head><body>Words.</body></html>")), done(NOT_DRAWN));
        let (mut errand, _) = fetching("https://a.example/page");
        let page = b"<meta property=\"og:image\" content=\"https://cdn.example/x.webp\">";
        assert_eq!(errand.next(document(page)), Step::Fetch(target("https://cdn.example/x.webp")));
        assert_eq!(
            errand.next(document(b"RIFF0000WEBPVP8 ")),
            done(PAGE_NOT_DRAWN),
            "a page's picture of a kind that is not drawn is told as that, and no further page is followed"
        );
        let (mut errand, _) = fetching("https://a.example/x");
        for _ in 0..MAX_HOPS {
            let next = Outcome::Fetched(Ok(Fetched::Redirect(target("https://a.example/again"))));
            assert!(matches!(errand.next(Some(next)), Step::Fetch(_)));
        }
        let next = Outcome::Fetched(Ok(Fetched::Redirect(target("https://a.example/again"))));
        assert_eq!(errand.next(Some(next)), done(SENT_ON), "sent on as often as a fetch follows, and no more");
        let (mut errand, _) = fetching("https://a.example/x");
        assert_eq!(
            errand.next(Some(Outcome::Fetched(Err("status 403".into())))),
            done("The address gave no picture: status 403.")
        );
    }

    #[test]
    fn declared_strict_with_both_fields() {
        assert!(
            FUNCTION.contains("\"name\":\"show_picture\"") && FUNCTION.contains("\"required\":[\"prompt\",\"url\"]")
        );
        assert!(HEADERS[1].1.starts_with("image/jpeg, image/png"), "the kinds the device draws are asked for first");
    }
}
