//! What Claude writes beside the conversation: its request, its text and its cost.

use super::chat::answer::{Answer, Failure};
use super::chat::request::{Location, build_tools, writing_request};
use super::ledger::{Entry, Kind, Ledger, SummaryKind};
use super::models::{Task, Thinking};
use super::request::with_modules;
use super::tokens::Usage;
use crate::ai::fault::Fault;
use alloc::format;
use alloc::string::String;

const RECOLLECTION: &str = "a day recollected";
const AUTO_REPLY: &str = "a message of auto mode written";
const WEB_PAGE: &str = "a step of the browser's taken";
const BELL_REQUEST: &str = "a request to the bell read";
const RUNDOWNS_REQUEST: &str = "a request for the rundowns read";
/// The use whose model writes a day's rundown, and what the ledger books one as.
pub const RUNDOWN: (Task, Entry) = (Task::News, Entry::one(Kind::Rundown));

/// What a piece of background work waited for is of: by it the work is named in the log, takes its use's model, and is booked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    Summary(SummaryKind),
    Recollection,
    AutoReply,
    Page,
    BellCalls,
    RundownLines,
}

impl Work {
    /// Its name in the log, a summary's by the count of the characters of its `input`.
    pub fn to_name(self, input: &str) -> String {
        match self {
            Work::Summary(_) => format!("{} characters summarized", input.chars().count()),
            Work::Recollection => RECOLLECTION.into(),
            Work::AutoReply => AUTO_REPLY.into(),
            Work::Page => WEB_PAGE.into(),
            Work::BellCalls => BELL_REQUEST.into(),
            Work::RundownLines => RUNDOWNS_REQUEST.into(),
        }
    }

    /// The use whose model and effort write it.
    pub const fn task(self) -> Task {
        match self {
            Work::Summary(_) => Task::Summary,
            Work::Recollection => Task::Recollect,
            Work::AutoReply => Task::Auto,
            Work::Page => Task::Web,
            Work::BellCalls => Task::Bell,
            Work::RundownLines => Task::Rundowns,
        }
    }

    /// What the ledger books it as: one of its kind, or, for a recollection and a request for the rundowns, work that counts none.
    pub const fn entry(self) -> Entry {
        match self {
            Work::Summary(kind) => Entry::summary(kind),
            Work::Recollection => Entry::work(Kind::Chat),
            Work::AutoReply => Entry::one(Kind::Auto),
            Work::Page => Entry::one(Kind::Web),
            Work::BellCalls => Entry::one(Kind::Bell),
            Work::RundownLines => Entry::work(Kind::Rundown),
        }
    }
}

// A request's body: the model and its effort, the `task`, and the `input`.
pub(crate) fn request(thinking: Thinking, task: &str, input: &str) -> String {
    writing_request(thinking, &with_modules(task), input, None)
}

// A request's body as `request` writes it, the model free to search the web from the device's `location`.
pub(crate) fn search_request(thinking: Thinking, task: &str, input: &str, location: Option<&Location>) -> String {
    writing_request(thinking, &with_modules(task), input, Some(&build_tools(location, true, "")))
}

// A request's body under those instructions alone.
pub(crate) fn bare_request(thinking: Thinking, instructions: &str, input: &str) -> String {
    writing_request(thinking, instructions, input, None)
}

/// What the work wrote, as Markdown, with its usage.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Text {
    pub text: String,
    pub usage: Usage,
}

impl Text {
    /// The log line of `work` written in `ms` milliseconds.
    pub fn to_written_line(&self, work: &str, ms: u128) -> String {
        format!("claude: {work} in {} characters in {ms} ms, {}", self.text.chars().count(), self.usage.to_log_line())
    }

    /// The log line of a day's rundown of that name, written of a report of that many characters.
    pub fn to_rundown_line(&self, topic: &str, report_chars: usize, ms: u128) -> String {
        self.to_written_line(&format!("the day's {topic}, of {report_chars} characters,"), ms)
    }
}

/// What a piece of writing came to: its text or why there is none, and what of it is booked.
pub struct Written {
    pub text: Result<Text, Fault>,
    cost: Cost,
}

// What an answer cost: writing that is done, or that came to nothing and is paid for as far as the service counted it.
struct Cost {
    is_done: bool,
    usage: Usage,
    search_micros: u64,
}

impl Written {
    /// Reads the end of an answer: one cut short, or without a word, wrote nothing.
    pub fn new(answer: Result<Answer, Failure>) -> Written {
        let (text, paid) = match answer {
            Ok(answer) => {
                let words = answer.text();
                let text = match answer.cut_reason() {
                    Some(reason) => Err(Fault::Refused(format!("the model's work ended as {reason}"))),
                    None if words.is_empty() => Err(Fault::Temporary("nothing written in the answer".into())),
                    None => Ok(Text { text: words, usage: answer.usage }),
                };
                (text, answer)
            }
            Err(failure) => (Err(failure.fault), *failure.paid),
        };
        let cost = Cost { is_done: text.is_ok(), usage: paid.usage, search_micros: paid.search_micros() };
        Written { text, cost }
    }

    /// Adds what it cost to the ledger in that month as `entry` tells; true if anything was added, which failed work that counted nothing is not.
    pub fn book(&self, ledger: &mut Ledger, year: u32, month: u8, entry: Entry) -> bool {
        let Cost { is_done, usage, search_micros } = &self.cost;
        if *is_done {
            ledger.add(year, month, entry, usage.micros().saturating_add(*search_micros));
            return true;
        }
        ledger.add_failed_work(year, month, entry, (*usage, *search_micros))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::chat::answer::Stream;
    use crate::ai::chat::answer::tests::SEARCHED;
    use crate::ai::models::{Effort, Model};
    use crate::base::json::{items, text_at, unescape};

    #[test]
    fn request_body() {
        let task = "Sum it up.";
        let body = request(Thinking::new(Model::Opus, Effort::Low), task, "He said \"yes\".");
        assert!(body.starts_with(r#"{"model":"claude-opus-5-6""#) && body.contains(r#""effort":"low""#));
        let system = items(&body, &["system"]).next().and_then(|block| text_at(block, &["text"])).map(unescape);
        assert_eq!(system, Some(with_modules(task)), "the task, with the reasoning modules");
        assert!(search_request(Thinking::STANDARD, task, "x", None).contains("web_search"));
        assert!(!bare_request(Thinking::STANDARD, task, "x").contains("tools"));
    }

    fn written(events: &[&str]) -> Written {
        let mut stream = Stream::default();
        events.iter().for_each(|event| drop(stream.take(event)));
        Written::new(stream.finish(200, b""))
    }

    #[test]
    fn writing_booked_once() {
        let (entry, mut ledger) = (Entry::one(Kind::Web), Ledger::default());
        let done = written(&SEARCHED);
        assert_eq!(done.text.as_ref().unwrap().text, "Rain from noon, \"wet\". Take a coat.");
        assert!(done.book(&mut ledger, 2026, 10, entry));
        let paid = ledger.months[0].paid[Kind::Web as usize];
        assert_eq!((paid.count, paid.micros), (1, 30_468 + 10_000), "its tokens and its search");
        let broken = written(&SEARCHED[..5]);
        assert!(broken.text.is_err() && broken.book(&mut ledger, 2026, 10, entry), "what the service counted is paid");
        let mut empty = Ledger::default();
        let nothing = written(&[]);
        assert!(nothing.text.is_err() && !nothing.book(&mut empty, 2026, 10, entry) && empty == Ledger::default());
    }

    #[test]
    fn cut_and_empty_writing() {
        let cut = SEARCHED.map(|event| event.replace("tool_use\",\"stop_sequence", "max_tokens\",\"stop_sequence"));
        let cut: alloc::vec::Vec<&str> = cut.iter().map(String::as_str).collect();
        assert_eq!(written(&cut).text, Err(Fault::Refused("the model's work ended as max_tokens".into())));
        let end = [r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#, r#"{"type":"message_stop"}"#];
        assert!(matches!(written(&end).text, Err(Fault::Temporary(_))));
    }

    #[test]
    fn works() {
        let works = [
            Work::Summary(SummaryKind::Note),
            Work::Summary(SummaryKind::Talk),
            Work::Recollection,
            Work::AutoReply,
            Work::Page,
            Work::BellCalls,
            Work::RundownLines,
        ];
        assert_eq!(
            works.map(|work| work.to_name("Gr\u{FC}\u{DF}e")),
            [
                "5 characters summarized",
                "5 characters summarized",
                "a day recollected",
                "a message of auto mode written",
                "a step of the browser's taken",
                "a request to the bell read",
                "a request for the rundowns read"
            ],
            "each by its name in the log, a summary by its input's characters, not bytes"
        );
        assert_eq!(
            works.map(Work::task),
            [Task::Summary, Task::Summary, Task::Recollect, Task::Auto, Task::Web, Task::Bell, Task::Rundowns],
            "each written by the model of its own use"
        );
        assert_eq!(
            works.map(Work::entry),
            [
                Entry::one(Kind::NoteSummary),
                Entry::one(Kind::TalkSummary),
                Entry::work(Kind::Chat),
                Entry::one(Kind::Auto),
                Entry::one(Kind::Web),
                Entry::one(Kind::Bell),
                Entry::work(Kind::Rundown)
            ],
            "a recollection adds to the conversation's cost and a request to the rundowns', and each counts none; any other is one of its kind"
        );
        assert_eq!(RUNDOWN, (Task::News, Entry::one(Kind::Rundown)), "a day's rundown, by the news' model");
    }

    #[test]
    fn log_lines() {
        let text = Text { text: "Gr\u{FC}\u{DF}e".into(), usage: Usage::default() };
        let usage = Usage::default().to_log_line();
        assert_eq!(
            text.to_written_line(&Work::Recollection.to_name(""), 900),
            format!("claude: a day recollected in 5 characters in 900 ms, {usage}")
        );
        assert_eq!(
            text.to_rundown_line("news", 3, 12),
            format!("claude: the day's news, of 3 characters, in 5 characters in 12 ms, {usage}")
        );
    }
}
