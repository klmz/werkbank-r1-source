//! The voice browser: what was asked resolved to where it leads, and the language model's step for what the device cannot resolve or open itself.

pub mod page;
pub mod state;
pub mod visit;

use crate::ai::background;
use crate::ai::chat::request::Location;
use crate::ai::models::Thinking;
use crate::codec::http::{SCHEME, Target};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use page::{MARK_START, Page, to_plain};

// The model's task: to resolve what was asked, and to write the page the device could not open.
const TASK: &str = include_str!("../../../assets/web/browse.txt");
const PLAIN_SCHEME: &str = "http://";
// How the model writes the same mark's beginning.
const WRITTEN_MARK_START: &str = " **[";
const BACK_WORD: &str = "BACK";
const LINK_WORD: &str = "LINK";
const OPEN_WORD: &str = "OPEN";
const LINKS_WORD: &str = "LINKS";
const BACK_WORDS: [&str; 2] = ["back", "go back"];
// The words a link's number is said among, which name no link themselves.
const FILLERS: [&str; 9] = ["the", "link", "number", "open", "go", "to", "one", "please", "result"];
const NUMBERS: [(&str, &str); 20] = [
    ("one", "first"),
    ("two", "second"),
    ("three", "third"),
    ("four", "fourth"),
    ("five", "fifth"),
    ("six", "sixth"),
    ("seven", "seventh"),
    ("eight", "eighth"),
    ("nine", "ninth"),
    ("ten", "tenth"),
    ("eleven", "eleventh"),
    ("twelve", "twelfth"),
    ("thirteen", "thirteenth"),
    ("fourteen", "fourteenth"),
    ("fifteen", "fifteenth"),
    ("sixteen", "sixteenth"),
    ("seventeen", "seventeenth"),
    ("eighteen", "eighteenth"),
    ("nineteen", "nineteenth"),
    ("twenty", "twentieth"),
];

// What was asked of the browser, as far as the device tells it without the model.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Request {
    Back,
    // The link of that number on the page that shows.
    Link(usize),
    Address(String),
    // Anything else, in the asker's words.
    Ask(String),
}

fn number_of(word: &str) -> Option<usize> {
    if let Ok(number) = word.parse::<usize>() {
        return Some(number);
    }
    NUMBERS.iter().position(|(cardinal, ordinal)| word == *cardinal || word == *ordinal).map(|at| at + 1)
}

// An address written or said as one: one word under a scheme, whatever `Target` takes there, or one without that holds a dot between letters or digits and ends in letters, as `example.org/news` does.
fn address_of(text: &str) -> Option<String> {
    if text.contains(char::is_whitespace) {
        return None;
    }
    let schemed = text.strip_prefix(SCHEME).or_else(|| text.strip_prefix(PLAIN_SCHEME));
    let bare = schemed.unwrap_or(text);
    let host = bare.split(['/', '?', '#']).next().unwrap_or_default();
    let is_named = |(name, ending): (&str, &str)| {
        !name.is_empty()
            && ending.len() > 1
            && ending.chars().all(|letter| letter.is_ascii_alphabetic())
            && host.chars().all(|sign| sign.is_alphanumeric() || matches!(sign, '.' | '-'))
    };
    let is_host = schemed.is_some() || host.rsplit_once('.').is_some_and(is_named);
    let address = format!("{SCHEME}{bare}");
    (is_host && Target::parse(&address).is_some()).then_some(address)
}

// What a request said or typed asks, on a page of `link_count` links: back, a link by its number alone or among the words it is said with, an address, or what only the model resolves.
fn parse(said: &str, link_count: usize) -> Request {
    let text = said.trim().trim_end_matches(['.', '!', '?']).trim();
    let lower = text.to_lowercase();
    if BACK_WORDS.contains(&lower.as_str()) {
        return Request::Back;
    }
    if let Some(address) = address_of(text) {
        return Request::Address(address);
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let mut numbers =
        words.iter().filter(|word| !FILLERS.contains(word) || words.len() == 1).map(|word| number_of(word));
    match (numbers.next(), numbers.next()) {
        (Some(Some(number)), None) if (1..=link_count).contains(&number) => Request::Link(number),
        _ => Request::Ask(text.into()),
    }
}

// What the model answered a request with.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Reply {
    Back,
    Link(usize),
    Open(String),
    Page(Page),
}

// Reads the model's answer: `BACK`, `LINK` and a number, `OPEN` and an address, or a page in Markdown whose last lines, under `LINKS`, give each numbered link's address; a page numbers its links from 1, so a number past its marks' count names no link.
fn read_reply(reply: &str) -> Reply {
    let text = reply.trim();
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let is_one_line = !text.contains('\n');
    if is_one_line && text == BACK_WORD {
        return Reply::Back;
    }
    if is_one_line
        && word == LINK_WORD
        && let Ok(number) = rest.trim().parse()
    {
        return Reply::Link(number);
    }
    if is_one_line
        && word == OPEN_WORD
        && let Some(address) = address_of(rest.trim())
    {
        return Reply::Open(address);
    }
    let lines: Vec<&str> = text.lines().collect();
    let list_at = lines.iter().rposition(|line| line.trim() == LINKS_WORD);
    let (body, list) = list_at.map_or((&lines[..], &[][..]), |at| (&lines[..at], &lines[at + 1..]));
    let text = body.join("\n").trim().replace(WRITTEN_MARK_START, MARK_START);
    let marks = text.matches(MARK_START).count();
    let mut links: Vec<String> = Vec::new();
    for line in list {
        let Some((number, address)) = line.trim().split_once(char::is_whitespace) else { continue };
        let number = number.trim_end_matches(['.', ')', ':']).parse::<usize>().ok();
        let number = number.filter(|number| (1..=marks).contains(number));
        let address = Some(address.trim()).filter(|address| Target::parse(address).is_some());
        if let (Some(number), Some(address)) = (number, address) {
            if links.len() < number {
                links.resize(number, String::new());
            }
            links[number - 1] = address.into();
        }
    }
    let title = text.lines().find_map(|line| line.strip_prefix("# ")).map(to_plain).unwrap_or_default();
    Reply::Page(Page { address: String::new(), title, text, links })
}

// What the model is told of a request: the words, and the page that shows as the screen has it, each link's number behind its words, so that it can tell which is meant.
fn to_input(said: &str, page: Option<&Page>) -> String {
    let mut input = format!("Request: {}\n", said.trim());
    let Some(page) = page else {
        input.push_str("No page shows.\n");
        return input;
    };
    if !page.address.is_empty() {
        let _ = writeln!(input, "The address of the page that shows: {}", page.address);
    }
    let _ = writeln!(input, "The page that shows:\n{}", page.text);
    input
}

// What the model is told to write a page of an address the device could not read.
fn to_page_input(address: &str) -> String {
    format!("Request: write the page at {address} as a page, never as BACK, LINK or OPEN.\n")
}

/// The request that has the model take its step on that input, free to search the web from `location`.
pub fn to_request(thinking: Thinking, input: &str, location: Option<&Location>) -> String {
    background::search_request(thinking, TASK, input, location)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        assert_eq!([parse("Back.", 3), parse(" go back ", 0)], [Request::Back, Request::Back]);
        assert_eq!(
            [
                parse("3", 5),
                parse("the third link", 5),
                parse("Link number two.", 5),
                parse("open twenty", 20),
                parse("one", 2)
            ],
            [Request::Link(3), Request::Link(3), Request::Link(2), Request::Link(20), Request::Link(1)]
        );
        assert_eq!(
            [parse("6", 5), parse("three or four", 5), parse("the one about batteries", 5), parse("0", 5)],
            [
                Request::Ask("6".into()),
                Request::Ask("three or four".into()),
                Request::Ask("the one about batteries".into()),
                Request::Ask("0".into())
            ],
            "a number the page has no link of, two numbers, and words that name none are the model's"
        );
        assert_eq!(
            [
                parse("example.org", 0),
                parse("https://Example.org/a?b=1", 0),
                parse("http://example.org/x", 0),
                parse("en.wikipedia.org/wiki/Rust", 9)
            ],
            [
                Request::Address("https://example.org".into()),
                Request::Address("https://Example.org/a?b=1".into()),
                Request::Address("https://example.org/x".into()),
                Request::Address("https://en.wikipedia.org/wiki/Rust".into())
            ],
            "an address goes under TLS, whatever scheme it was written under"
        );
        assert_eq!(
            [
                parse("https://example.org:8443/x", 0),
                parse("https://192.0.2.7/", 0),
                parse("http://[2001:db8::1]/", 0),
                parse("https://example.xn--p1ai/", 0)
            ],
            [
                Request::Address("https://example.org:8443/x".into()),
                Request::Address("https://192.0.2.7/".into()),
                Request::Address("https://[2001:db8::1]/".into()),
                Request::Address("https://example.xn--p1ai/".into())
            ],
            "under a scheme, whatever names a server: a port, an address of numbers, a coded ending"
        );
        assert_eq!(
            [
                parse("the guardian", 0),
                parse("3.5", 9),
                parse("example.", 0),
                parse("a.b c.d", 0),
                parse("user@example.org", 0)
            ],
            [
                Request::Ask("the guardian".into()),
                Request::Ask("3.5".into()),
                Request::Ask("example".into()),
                Request::Ask("a.b c.d".into()),
                Request::Ask("user@example.org".into())
            ]
        );
    }

    #[test]
    fn model_replies() {
        assert_eq!(
            [read_reply(" BACK\n"), read_reply("LINK 4"), read_reply("OPEN https://www.example.org/news")],
            [Reply::Back, Reply::Link(4), Reply::Open("https://www.example.org/news".into())]
        );
        assert_eq!(
            read_reply("OPEN https://example.org:8443/x"),
            Reply::Open("https://example.org:8443/x".into()),
            "an address of a port of its own is opened, never shown as a page"
        );
        let written = "# Battery news\n\nA new cell **[1]** holds more.\n\n- Second story **[2]**\n\nLINKS\n1 https://a.example/cell\n2. https://b.example/story\n3 not an address\n";
        assert_eq!(
            read_reply(written),
            Reply::Page(Page {
                address: String::new(),
                title: "Battery news".into(),
                text: "# Battery news\n\nA new cell **\\[1]** holds more.\n\n- Second story **\\[2]**".into(),
                links: alloc::vec!["https://a.example/cell".into(), "https://b.example/story".into()],
            }),
            "a page with its links' addresses, a number marked as the device marks one"
        );
        let unmarked = "# Two\n\nOne **[1]** and two **[2]**.\n\nLINKS\n1 https://a.example/\n3 https://c.example/\n100000000 https://far.example/\n";
        let Reply::Page(page) = read_reply(unmarked) else { panic!("a page") };
        assert_eq!(page.links, ["https://a.example/"], "a number past the count of the page's marks names no link");
        let Reply::Page(page) = read_reply("LINK four\nand more") else { panic!("a page") };
        assert_eq!((page.title.as_str(), page.links.len()), ("", 0), "what is none of the words is a page as written");
        assert_eq!(read_reply("OPEN nowhere"), Reply::Page(Page { text: "OPEN nowhere".into(), ..Page::default() }));
    }

    #[test]
    fn model_input() {
        let page = Page {
            address: "https://news.example/today".into(),
            text: "# News\n\nOne **\\[1]**".into(),
            ..Page::default()
        };
        assert_eq!(
            to_input(" the second one ", Some(&page)),
            "Request: the second one\nThe address of the page that shows: https://news.example/today\nThe page that shows:\n# News\n\nOne **\\[1]**\n"
        );
        assert_eq!(
            to_input("one", Some(&Page { address: String::new(), ..page })),
            "Request: one\nThe page that shows:\n# News\n\nOne **\\[1]**\n",
            "a page the model wrote has no address"
        );
        assert_eq!(to_input("the guardian", None), "Request: the guardian\nNo page shows.\n");
        assert!(to_page_input("https://a.example/x").contains("https://a.example/x"));
        assert!(TASK.contains("BACK") && TASK.contains("LINKS"));
    }
}
