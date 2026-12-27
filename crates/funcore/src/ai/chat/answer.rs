//! Claude's answer: the stream's events put together, the finished answer and its cost.

use crate::ai::fault::Fault;
use crate::ai::ledger::{Entry, Kind, Ledger};
use crate::ai::refusal::{Refusal, parse_refusal, parse_refusal_bytes};
use crate::ai::tokens::Usage;
use crate::base::json::{escape, items, members, text_at, unescape, value_at};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const COMPACTION: &str = "compaction";
const TEXT: &str = "text";
const THINKING: &str = "thinking";
const FUNCTION_CALL: &str = "tool_use";
const SERVICE_CALL: &str = "server_tool_use";
const SEARCH_RESULT: &str = "web_search_tool_result";
// The ends of an answer the model finished: its last word, or calls to answer.
const FINISHED: [&str; 3] = ["end_turn", "tool_use", "stop_sequence"];
const PAUSED: &str = "pause_turn";
const REFUSED: &str = "refusal";
// What a web search of the model's costs, in millionths of a dollar, beside the tokens of its answer.
pub(in crate::ai) const SEARCH_MICROS: u64 = 10_000;

fn block_type(block: &str) -> &str {
    text_at(block, &["type"]).unwrap_or_default()
}

pub(super) fn role(item: &str) -> &str {
    text_at(item, &["role"]).unwrap_or_default()
}

// The blocks of a message as they stand in it.
pub(super) fn content(item: &str) -> &str {
    let list = value_at(item, &["content"]).unwrap_or_default();
    list.strip_prefix('[').and_then(|list| list.strip_suffix(']')).unwrap_or_default().trim()
}

fn ids(blocks: &str, kind: &str, name: &str) -> Vec<String> {
    let list = format!("[{blocks}]");
    items(&list, &[])
        .filter(|block| block_type(block) == kind)
        .filter_map(|block| text_at(block, &[name]).map(unescape))
        .collect()
}

// The ids of the calls among blocks.
pub(super) fn call_ids(blocks: &str) -> Vec<String> {
    ids(blocks, FUNCTION_CALL, "id")
}

// The ids of the calls the results among blocks answer.
pub(super) fn result_ids(blocks: &str) -> Vec<String> {
    ids(blocks, "tool_result", "tool_use_id")
}

/// True for an item of a thread as Claude takes them: a message of the user's or of the model's with its blocks.
pub(crate) fn is_message(item: &str) -> bool {
    matches!(role(item), "user" | "assistant")
        && text_at(item, &["type"]).is_none()
        && value_at(item, &["content"]).is_some_and(|content| content.starts_with('['))
}

/// True for an answer in which the service folded the thread before it.
pub(crate) fn is_compaction(item: &str) -> bool {
    items(item, &["content"]).any(|block| block_type(block) == COMPACTION && text_at(block, &["content"]).is_some())
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Source {
    pub(crate) title: String,
    pub(crate) url: String,
}

/// A function call of the model: the function's name, the call's id, and the arguments as JSON.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Call {
    pub name: String,
    pub id: String,
    pub arguments: String,
}

/// A finished answer: why it ended, its blocks as they go back with the next turn, and its usage.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Answer {
    pub(crate) stop: String,
    pub(crate) blocks: Vec<String>,
    pub usage: Usage,
}

impl Answer {
    /// True if the model finished the answer.
    pub fn is_complete(&self) -> bool {
        FINISHED.contains(&self.stop.as_str())
    }

    /// True where the service paused a long answer, which goes on once it is sent back.
    pub(crate) fn is_paused(&self) -> bool {
        self.stop == PAUSED
    }

    pub(crate) fn cut_reason(&self) -> Option<&str> {
        (!self.is_complete() && !self.is_paused()).then_some(self.stop.as_str())
    }

    /// The thread's item of the answer; none where it holds nothing, which the service would refuse.
    pub fn to_item(&self) -> Option<String> {
        (!self.blocks.is_empty()).then(|| format!(r#"{{"role":"assistant","content":[{}]}}"#, self.blocks.join(",")))
    }

    fn blocks_of_type<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a String> + 'a {
        self.blocks.iter().filter(move |block| block_type(block) == kind)
    }

    /// The text of the answer: a sentence that cites is a block of its own, and those that follow one another are one text.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut follows_text = false;
        for block in &self.blocks {
            let is_text = block_type(block) == TEXT;
            if is_text {
                if !follows_text && !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&text_at(block, &[TEXT]).map(unescape).unwrap_or_default());
            }
            follows_text = is_text;
        }
        text.trim().replace("\r\n", "\n")
    }

    pub(crate) fn search_terms(&self) -> Vec<String> {
        self.blocks_of_type(SERVICE_CALL)
            .filter_map(|block| text_at(block, &["input", "query"]).map(unescape))
            .filter(|term| !term.trim().is_empty())
            .collect()
    }

    // The pages the answer cites, else those its searches found.
    pub(crate) fn sources(&self) -> Vec<Source> {
        let mut sources: Vec<Source> = Vec::new();
        let mut add = |found: &str| {
            let field = |name: &str| text_at(found, &[name]).map(unescape).unwrap_or_default();
            let url = field("url");
            if !url.is_empty() && !sources.iter().any(|source| source.url == url) {
                sources.push(Source { title: field("title"), url });
            }
        };
        self.blocks_of_type(TEXT).flat_map(|block| items(block, &["citations"])).for_each(&mut add);
        if sources.is_empty() {
            let mut add = |found: &str| {
                let url = text_at(found, &["url"]).map(unescape).unwrap_or_default();
                if !url.is_empty() && !sources.iter().any(|source| source.url == url) {
                    sources.push(Source { title: String::new(), url });
                }
            };
            self.blocks_of_type(SEARCH_RESULT).flat_map(|block| items(block, &["content"])).for_each(&mut add);
        }
        sources
    }

    // What the answer cost in millionths of a dollar beside its tokens.
    pub(in crate::ai) const fn search_micros(&self) -> u64 {
        self.usage.searches.saturating_mul(SEARCH_MICROS)
    }

    /// Adds the answer's cost and web searches to the ledger in that month, as a turn of its own where it is the turn's first.
    pub fn add_to_ledger(&self, ledger: &mut Ledger, year: u32, month: u8, is_first: bool) {
        ledger.add(year, month, Entry::of(Kind::Chat, u64::from(is_first)), self.usage.micros());
        let searches = self.usage.searches;
        if searches > 0 {
            ledger.add(year, month, Entry::of(Kind::Search, searches), self.search_micros());
        }
    }

    /// Adds the cost of a failed answer to the ledger as far as the service counted it; true if it was added.
    pub fn add_failed_to_ledger(&self, ledger: &mut Ledger, year: u32, month: u8, is_first: bool) -> bool {
        let is_counted = self.usage.is_counted();
        if is_counted {
            self.add_to_ledger(ledger, year, month, is_first);
        }
        is_counted
    }

    /// The log line of an answer to a thread of `items`, `ms` after its turn began.
    pub fn to_turn_line(&self, items: usize, ms: u128) -> String {
        format!(
            "claude: a turn of the conversation answered, {items} items sent, in {ms} ms, {}, {}, {} searches",
            self.stop,
            self.usage.to_log_line(),
            self.usage.searches
        )
    }

    pub fn to_failed_line(&self) -> String {
        format!(
            "claude: a turn of the conversation failed, {}, {} searches",
            self.usage.to_log_line(),
            self.usage.searches
        )
    }

    /// The answer's function calls, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.blocks_of_type(FUNCTION_CALL)
            .filter_map(|block| {
                Some(Call {
                    name: text_at(block, &["name"])?.into(),
                    id: text_at(block, &["id"])?.into(),
                    arguments: value_at(block, &["input"])?.into(),
                })
            })
            .collect()
    }
}

/// What an event of the stream tells the screen.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    Text(String),
    // The model searches the web.
    Searching,
    Other,
}

// A block as its events bring it: as it began, and what its deltas add.
#[derive(Default)]
struct Block {
    start: String,
    text: String,
    signature: String,
    citations: Vec<String>,
}

impl Block {
    fn take(&mut self, delta: &str) -> Event {
        let added = |name: &str| text_at(delta, &[name]).map(unescape).unwrap_or_default();
        match block_type(delta) {
            "text_delta" => {
                let text = added(TEXT);
                self.text.push_str(&text);
                return Event::Text(text);
            }
            "thinking_delta" => self.text.push_str(&added(THINKING)),
            "input_json_delta" => self.text.push_str(&added("partial_json")),
            "compaction_delta" => self.text.push_str(&added("content")),
            "signature_delta" => self.signature.push_str(&added("signature")),
            "citations_delta" => self.citations.extend(value_at(delta, &["citation"]).map(String::from)),
            _ => {}
        }
        Event::Other
    }

    // The block as it goes back to the service: every member it began with, those its deltas brought in their place, on one line. None for a text without a character, which the service refuses.
    fn finish(self) -> Option<String> {
        let kind = String::from(block_type(&self.start));
        let quoted = |text: &str| format!("\"{}\"", escape(text));
        let mut brought: Vec<(&str, String)> = Vec::new();
        match kind.as_str() {
            TEXT => {
                let text = text_at(&self.start, &[TEXT]).map(unescape).unwrap_or_default() + &self.text;
                if text.trim().is_empty() {
                    return None;
                }
                brought.push((TEXT, quoted(&text)));
                let citations = items(&self.start, &["citations"]).map(String::from).chain(self.citations);
                let citations: Vec<String> = citations.collect();
                if !citations.is_empty() {
                    brought.push(("citations", format!("[{}]", citations.join(","))));
                }
            }
            THINKING => {
                brought.push((THINKING, quoted(&self.text)));
                brought.push(("signature", quoted(&self.signature)));
            }
            FUNCTION_CALL | SERVICE_CALL => {
                let input = self.text.trim();
                // The arguments of a call the answer was cut short in.
                if !input.is_empty() && value_at(input, &[]).is_none_or(|value| value.len() != input.len()) {
                    return None;
                }
                if !input.is_empty() {
                    brought.push(("input", input.into()));
                }
            }
            COMPACTION if !self.text.is_empty() => brought.push(("content", quoted(&self.text))),
            _ => {}
        }
        let is_brought = |name: &str| brought.iter().any(|(known, _)| *known == name);
        let kept = members(&self.start, &[])
            .filter(|(name, value)| !is_brought(name) && (*name != "citations" || *value != "null"));
        let kept = kept.map(|(name, value)| format!("\"{name}\":{value}"));
        let fields: Vec<String> = kept.collect();
        let fields: Vec<String> =
            fields.into_iter().chain(brought.iter().map(|(name, value)| format!("\"{name}\":{value}"))).collect();
        Some(format!("{{{}}}", fields.join(",")).replace(['\n', '\r'], " "))
    }
}

/// An answer as its events come: the blocks so far, and how it ended.
#[derive(Default)]
pub struct Stream {
    answer: Answer,
    open: Option<Block>,
    refusal: Option<Refusal>,
    is_ended: bool,
}

/// Why there is no answer, and what of it was paid for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Failure {
    pub fault: Fault,
    pub paid: Box<Answer>,
}

impl Stream {
    /// Takes an event's data; what it tells the screen.
    pub fn take(&mut self, data: &str) -> Event {
        match block_type(data) {
            "message_start" => self.answer.usage = Usage::parse(value_at(data, &["message"]).unwrap_or_default()),
            "content_block_start" => {
                let start = String::from(value_at(data, &["content_block"]).unwrap_or_default());
                let is_search = block_type(&start) == SERVICE_CALL;
                self.open = Some(Block { start, ..Block::default() });
                if is_search {
                    return Event::Searching;
                }
            }
            "content_block_delta" => {
                if let (Some(block), Some(delta)) = (&mut self.open, value_at(data, &["delta"])) {
                    return block.take(delta);
                }
            }
            "content_block_stop" => self.answer.blocks.extend(self.open.take().and_then(Block::finish)),
            "message_delta" => {
                if let Some(stop) = text_at(data, &["delta", "stop_reason"]) {
                    self.answer.stop = stop.into();
                }
                self.answer.usage = self.answer.usage.with_later(Usage::parse(data));
            }
            "message_stop" => self.is_ended = true,
            "error" => self.refusal = parse_refusal(data),
            _ => {}
        }
        Event::Other
    }

    /// True once the answer's end has come.
    pub const fn has_end(&self) -> bool {
        self.is_ended
    }

    /// What was paid for of an answer whose connection broke, as far as the service had counted it.
    pub fn into_paid(self) -> Answer {
        self.answer
    }

    /// The answer once its stream, of that status and with that `body` where it did not stream, has ended; or why there is none.
    pub fn finish(self, status: u16, body: &[u8]) -> Result<Answer, Failure> {
        let fault = match (self.refusal, self.is_ended) {
            // An answer that broke off comes with no status of its own.
            (Some(refusal), _) if refusal.is_passing() => Fault::Temporary(refusal.to_log_line(None)),
            (Some(refusal), _) => Fault::from_refusal(None, &refusal),
            (None, true) if self.answer.stop == REFUSED => Fault::Refused("the model declined to answer".into()),
            (None, true) => return Ok(self.answer),
            (None, false) => match parse_refusal_bytes(body) {
                Some(refusal) => Fault::from_refusal(Some(status), &refusal),
                None => Fault::Temporary(format!("status {status}, the answer ended before its end")),
            },
        };
        Err(Failure { fault, paid: Box::new(self.answer) })
    }
}

#[cfg(test)]
pub(in crate::ai) mod tests {
    use super::*;
    use crate::ai::ledger::Paid;
    use crate::ai::models::Model;
    use alloc::vec;

    // An answer with a thought, a search, a cited text and a call, as its events bring it.
    pub(in crate::ai) const SEARCHED: [&str; 24] = [
        r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","content":[],"model":"claude-sonnet-5-6","stop_reason":null,"usage":{"input_tokens":234,"cache_read_input_tokens":50000,"cache_creation_input_tokens":1000,"cache_creation":{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":1000},"output_tokens":1}}}"#,
        r#"{"type":"ping"}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Rain?\n"}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQB=="}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{}}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\": \"weer "}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"Voorburg\"}"}}"#,
        r#"{"type":"content_block_stop","index":1}"#,
        r#"{"type":"content_block_start","index":2,"content_block":{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[{"type":"web_search_result","url":"https://a.example/","title":"A","encrypted_content":"x"},{"type":"web_search_result","url":"https://b.example/","title":"B","encrypted_content":"y"}]}}"#,
        r#"{"type":"content_block_stop","index":2}"#,
        r#"{"type":"content_block_start","index":3,"content_block":{"type":"text","text":"","citations":null}}"#,
        r#"{"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"Rain from "}}"#,
        r#"{"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"noon, \"wet\"."}}"#,
        r#"{"type":"content_block_delta","index":3,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://a.example/","title":"A","encrypted_index":"z","cited_text":"Rain"}}}"#,
        r#"{"type":"content_block_stop","index":3}"#,
        r#"{"type":"content_block_start","index":4,"content_block":{"type":"text","text":" Take a coat."}}"#,
        r#"{"type":"content_block_stop","index":4}"#,
        r#"{"type":"content_block_start","index":5,"content_block":{"type":"tool_use","id":"toolu_1","name":"save_memory","input":{}}}"#,
        r#"{"type":"content_block_delta","index":5,"delta":{"type":"input_json_delta","partial_json":"{\"core\":true}"}}"#,
        r#"{"type":"content_block_stop","index":5}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":2100,"server_tool_use":{"web_search_requests":1}}}"#,
        r#"{"type":"message_stop"}"#,
    ];

    fn stream(events: &[&str]) -> (Stream, Vec<Event>) {
        let mut stream = Stream::default();
        let told = events.iter().map(|event| stream.take(event)).filter(|event| *event != Event::Other).collect();
        (stream, told)
    }

    fn end(stop: &str) -> String {
        format!(r#"{{"type":"message_delta","delta":{{"stop_reason":"{stop}"}},"usage":{{"output_tokens":5}}}}"#)
    }

    #[test]
    fn answer_put_together() {
        let (stream, told) = stream(&SEARCHED);
        assert_eq!(told, [Event::Searching, Event::Text("Rain from ".into()), Event::Text("noon, \"wet\".".into())]);
        assert!(stream.has_end());
        let answer = stream.finish(200, b"").unwrap();
        assert!(answer.is_complete() && !answer.is_paused() && answer.cut_reason().is_none());
        assert_eq!(answer.text(), "Rain from noon, \"wet\". Take a coat.");
        assert_eq!(answer.search_terms(), ["weer Voorburg"]);
        assert_eq!(answer.sources(), [Source { title: "A".into(), url: "https://a.example/".into() }]);
        let call = Call { name: "save_memory".into(), id: "toolu_1".into(), arguments: r#"{"core":true}"#.into() };
        assert_eq!(answer.calls(), [call]);
        assert_eq!(answer.blocks[0], r#"{"type":"thinking","thinking":"Rain?\n","signature":"EqQB=="}"#);
        assert_eq!(
            answer.blocks[1],
            r#"{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{"query": "weer Voorburg"}}"#
        );
        assert!(answer.blocks[2].contains(r#""encrypted_content":"y""#), "what the search found goes back as it came");
        assert!(answer.blocks[3].ends_with(r#""cited_text":"Rain"}]}"#));
        let item = answer.to_item().unwrap();
        assert!(is_message(&item) && role(&item) == "assistant" && !item.contains('\n') && !is_compaction(&item));
        assert_eq!((call_ids(content(&item)), items(&item, &["content"]).count()), (vec!["toolu_1".into()], 6));
        assert_eq!((answer.usage.input, answer.usage.searches, answer.usage.model), (51_234, 1, Model::Sonnet));
    }

    #[test]
    fn blocks_the_service_refuses() {
        let cut = [
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t","name":"a","input":{}}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"a\": [1"}}"#,
            r#"{"type":"content_block_stop","index":1}"#,
            &end("max_tokens"),
            r#"{"type":"message_stop"}"#,
        ];
        let answer = stream(&cut).0.finish(200, b"").unwrap();
        assert_eq!((answer.to_item(), answer.cut_reason()), (None, Some("max_tokens")));
        let bare = [
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"a","input":{}}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            &end("pause_turn"),
            r#"{"type":"message_stop"}"#,
        ];
        let answer = stream(&bare).0.finish(200, b"").unwrap();
        assert_eq!((answer.calls()[0].arguments.as_str(), answer.is_paused(), answer.cut_reason()), ("{}", true, None));
    }

    #[test]
    fn folded_thread() {
        let folded = [
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"compaction","content":null}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"compaction_delta","content":"They \"talked\"."}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            &end("end_turn"),
            r#"{"type":"message_stop"}"#,
        ];
        let item = stream(&folded).0.finish(200, b"").unwrap().to_item().unwrap();
        assert_eq!(item, r#"{"role":"assistant","content":[{"type":"compaction","content":"They \"talked\"."}]}"#);
        assert!(is_compaction(&item));
        let failed = r#"{"role":"assistant","content":[{"type":"compaction","content":null}]}"#;
        assert!(!is_compaction(failed), "a fold that failed folds nothing");
    }

    #[test]
    fn items_of_another_service() {
        for foreign in [
            r#"{"type":"message","role":"user","content":[{"type":"input_text","text":"Hi"}]}"#,
            r#"{"type":"function_call_output","call_id":"c","output":""}"#,
            r#"{"type":"compaction","encrypted_content":"x"}"#,
            r#"{"role":"user","content":"Hi"}"#,
        ] {
            assert!(!is_message(foreign), "{foreign}");
        }
    }

    #[test]
    fn answers_that_fail() {
        let fault = |events: &[&str], status, body: &[u8]| stream(events).0.finish(status, body).unwrap_err();
        let overloaded = r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let broken = fault(&[SEARCHED[0], overloaded], 200, b"");
        assert!(matches!(broken.fault, Fault::Temporary(_)) && broken.paid.usage.is_counted());
        let refused = br#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert!(matches!(fault(&[], 401, refused).fault, Fault::Refused(_)));
        assert!(matches!(fault(&[], 529, b"<html>").fault, Fault::Temporary(_)));
        assert!(matches!(fault(&SEARCHED[..5], 200, b"").fault, Fault::Temporary(_)), "a stream that broke off");
        let declined = fault(&[&end("refusal"), r#"{"type":"message_stop"}"#], 200, b"");
        assert!(matches!(declined.fault, Fault::Refused(_)));
    }

    #[test]
    fn ledger_entries() {
        let answer = stream(&SEARCHED).0.finish(200, b"").unwrap();
        let mut ledger = Ledger::default();
        answer.add_to_ledger(&mut ledger, 2026, 10, true);
        answer.add_to_ledger(&mut ledger, 2026, 10, false);
        let october = ledger.months[0];
        let micros = 234 * 2 + 5_000 + 4_000 + 21_000;
        assert_eq!(answer.usage.micros(), micros, "at $2 a million in, $0.10 read, $4 written for an hour, $10 out");
        assert_eq!(
            (october.paid[Kind::Chat as usize], october.paid[Kind::Search as usize]),
            (Paid { count: 1, micros: 2 * micros }, Paid { count: 2, micros: 2 * SEARCH_MICROS })
        );
        let mut empty = Ledger::default();
        assert!(!Answer::default().add_failed_to_ledger(&mut empty, 2026, 10, true) && empty == Ledger::default());
        assert!(answer.add_failed_to_ledger(&mut empty, 2026, 10, true));
        assert!(answer.to_turn_line(3, 9).starts_with("claude: a turn of the conversation answered, 3 items sent"));
        assert!(answer.to_failed_line().ends_with("1 searches"));
    }
}
