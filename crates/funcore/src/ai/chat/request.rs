//! A request to Claude: its tools, its messages and its body.

use super::answer::{call_ids, content, result_ids, role};
use crate::ai::models::Thinking;
use crate::ai::models::chat::COMPACT_THRESHOLD;
use crate::base::code::base64_onto;
use crate::base::json::escape;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const BODY_SLACK: usize = 512;
// The most an answer may write, its thought among it: what no answer asked for here comes near.
const MAX_TOKENS: u32 = 32_000;
// Kept an hour, so that a conversation taken up again after a pause is read from the cache.
const CACHE: &str = r#""cache_control":{"type":"ephemeral","ttl":"1h"}"#;
const USER: &str = "user";
const FOLDED: &str = r#"{"type":"text","text":"What was said before is folded."}"#;
const INTERRUPTED: &str = "The device was interrupted before this was done.";
/// The output of a function call where nothing of what was asked exists.
pub const NOTHING: &str = "Nothing.";

/// The device's location for a web search.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Location {
    pub(crate) country: String,
    pub(crate) region: String,
    pub city: String,
    pub(crate) zone: String,
}

/// The tools of every turn: the web search with the location where `has_search`, then the robot's functions, in a fixed order so that the service's cache holds.
pub fn build_tools(location: Option<&Location>, has_search: bool, functions: &str) -> String {
    let list = functions.trim();
    let inner = list.strip_prefix('[').and_then(|inner| inner.strip_suffix(']')).map(str::trim).unwrap_or_default();
    if !has_search {
        return format!("[{inner}]");
    }
    let mut search = String::from(r#"{"type":"web_search_20250305","name":"web_search""#);
    let fields = location.map(|place| {
        [("country", &place.country), ("region", &place.region), ("city", &place.city), ("timezone", &place.zone)]
    });
    let told = |(_, value): &(&str, &String)| !value.trim().is_empty();
    let fields: Vec<(&str, &String)> = fields.into_iter().flatten().filter(told).collect();
    // A location that tells nothing is refused.
    if !fields.is_empty() {
        search.push_str(r#","user_location":{"type":"approximate""#);
        for (name, value) in fields {
            let _ = write!(search, ",\"{name}\":\"{}\"", escape(value.trim()));
        }
        search.push('}');
    }
    search.push('}');
    if inner.is_empty() { format!("[{search}]") } else { format!("[{search},{inner}]") }
}

fn to_message(role: &str, blocks: &str) -> String {
    format!(r#"{{"role":"{role}","content":[{blocks}]}}"#)
}

// The items as the messages of a request: those of one role after another as one, since the results of an answer's calls belong in a single message, and a result for each call a cut of the power left without one, which would have the thread refused for good.
fn to_messages(items: &[&str]) -> String {
    let mut messages: Vec<(&str, Vec<&str>)> = Vec::new();
    // A thread begins with a message of the user's; one the service folded begins with its own, and lets go of what stands before it.
    if items.first().is_some_and(|item| role(item) != USER) {
        messages.push((USER, Vec::from([FOLDED])));
    }
    for item in items {
        match messages.last_mut() {
            Some((last, blocks)) if *last == role(item) => blocks.push(content(item)),
            _ => messages.push((role(item), Vec::from([content(item)]))),
        }
    }
    let mut texts: Vec<String> = Vec::with_capacity(messages.len());
    let mut open: Vec<String> = Vec::new();
    for (role, blocks) in messages {
        let blocks = blocks.join(",");
        let answered = result_ids(&blocks);
        let results = open.drain(..).filter(|id| !answered.contains(id)).map(|id| to_result(&id, INTERRUPTED));
        let lost = results.collect::<Vec<_>>().join(",");
        let blocks = if lost.is_empty() { blocks } else { format!("{lost},{blocks}") };
        open = if role == USER { Vec::new() } else { call_ids(&blocks) };
        texts.push(to_message(role, &blocks));
    }
    texts.join(",")
}

/// The body of a turn of the conversation, streamed: its instructions, the thread's items and the tools, all kept in the service's cache, the thread folded by the service once it is long.
pub fn turn_request(thinking: Thinking, instructions: &str, items: &[&str], tools: &str) -> String {
    let edits =
        format!(r#"{{"type":"compact_20260112","trigger":{{"type":"input_tokens","value":{COMPACT_THRESHOLD}}}}}"#);
    let extra = format!(r#","tools":{tools},{CACHE},"context_management":{{"edits":[{edits}]}}"#);
    // The instructions are kept by themselves too, so that a fold of the thread leaves them in the cache.
    body(thinking, instructions, &format!(",{CACHE}"), &to_messages(items), &extra)
}

/// The body of a piece of writing, streamed: its `instructions`, its `input`, and `tools` where it has any.
pub(in crate::ai) fn writing_request(
    thinking: Thinking,
    instructions: &str,
    input: &str,
    tools: Option<&str>,
) -> String {
    let extra = tools.map_or_else(String::new, |tools| format!(r#","tools":{tools}"#));
    body(thinking, instructions, "", &user_message(input, &[]), &extra)
}

fn body(thinking: Thinking, instructions: &str, cache: &str, messages: &str, extra: &str) -> String {
    let size = messages.len() + extra.len() + instructions.len() + BODY_SLACK;
    let mut body = String::with_capacity(size);
    let _ = write!(
        body,
        r#"{{"model":"{}","max_tokens":{MAX_TOKENS},"stream":true,"output_config":{{"effort":"{}"}},"system":[{{"type":"text","text":"{}"{cache}}}],"messages":["#,
        thinking.model().to_word(),
        thinking.effort().to_word(),
        escape(instructions)
    );
    body.push_str(messages);
    body.push(']');
    body.push_str(extra);
    body.push('}');
    body
}

/// The item of a user message with the JPEG photos that go with it, each after its words.
pub fn user_message(text: &str, photos: &[&[u8]]) -> String {
    let mut blocks = format!(r#"{{"type":"text","text":"{}"}}"#, escape(text));
    for photo in photos {
        blocks.push_str(r#",{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":""#);
        base64_onto(photo, &mut blocks);
        blocks.push_str("\"}}");
    }
    to_message(USER, &blocks)
}

fn to_result(call: &str, output: &str) -> String {
    format!(r#"{{"type":"tool_result","tool_use_id":"{}","content":"{}"}}"#, escape(call), escape(output))
}

/// The item that answers a function call, by the call's id.
pub fn function_output(call: &str, output: &str) -> String {
    to_message(USER, &to_result(call, output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::models::{Effort, Model};
    use crate::base::json::{items, number_at, text_at, value_at};

    fn place() -> Location {
        Location {
            country: "NL".into(),
            region: " ".into(),
            city: "Den \"Haag\"".into(),
            zone: "Europe/Amsterdam".into(),
        }
    }

    #[test]
    fn tools_with_search() {
        assert_eq!(
            build_tools(Some(&place()), true, "[{\"name\":\"a\"}]"),
            r#"[{"type":"web_search_20250305","name":"web_search","user_location":{"type":"approximate","country":"NL","city":"Den \"Haag\"","timezone":"Europe/Amsterdam"}},{"name":"a"}]"#
        );
        let nowhere =
            Location { country: String::new(), region: String::new(), city: String::new(), zone: String::new() };
        for place in [None, Some(&nowhere)] {
            assert_eq!(build_tools(place, true, "[]"), r#"[{"type":"web_search_20250305","name":"web_search"}]"#);
        }
        assert_eq!(build_tools(Some(&place()), false, "[{\"name\":\"a\"}]"), "[{\"name\":\"a\"}]");
    }

    #[test]
    fn turn_body() {
        let call = r#"{"role":"assistant","content":[{"type":"thinking","thinking":"","signature":"s"},{"type":"tool_use","id":"c1","name":"a","input":{}},{"type":"tool_use","id":"c2","name":"b","input":{}}]}"#;
        let (hello, first, second) =
            (user_message("Hi", &[]), function_output("c1", "Done."), function_output("c2", "\"x\""));
        let thread = [hello.as_str(), call, &first, &second];
        let body = turn_request(Thinking::new(Model::Opus, Effort::Low), "You are\nthe robot.", &thread, "[]");
        assert!(body.starts_with(r#"{"model":"claude-opus-5-6","max_tokens":32000,"stream":true,"output_config":{"effort":"low"},"system":[{"type":"text","text":"You are\nthe robot.","cache_control":{"type":"ephemeral","ttl":"1h"}}],"messages":["#));
        assert!(body.contains(
            r#""context_management":{"edits":[{"type":"compact_20260112","trigger":{"type":"input_tokens","value":"#
        ));
        let messages: Vec<&str> = items(&body, &["messages"]).collect();
        assert_eq!(messages.iter().map(|message| role(message)).collect::<Vec<_>>(), ["user", "assistant", "user"]);
        assert_eq!(messages[1], call, "an answer goes back as it came, its thought among it");
        assert_eq!(items(messages[2], &["content"]).count(), 2, "the results of one answer's calls go in one message");
        assert!(value_at(&body, &["tools"]).is_some() && !body.contains('\n'));
    }

    #[test]
    fn lost_results() {
        let call = r#"{"role":"assistant","content":[{"type":"tool_use","id":"c1","name":"a","input":{}},{"type":"tool_use","id":"c2","name":"b","input":{}}]}"#;
        let (result, hello) = (function_output("c1", "Done."), user_message("Hi", &[]));
        let body = turn_request(Thinking::STANDARD, "x", &[call, &result, &hello], "[]");
        let answer = items(&body, &["messages"]).nth(2).unwrap();
        let ids: Vec<&str> = items(answer, &["content"]).filter_map(|block| text_at(block, &["tool_use_id"])).collect();
        assert_eq!(ids, ["c2", "c1"], "a call the power's end left unanswered is answered");
        assert!(
            items(&body, &["messages"]).next().is_some_and(|first| role(first) == USER),
            "the user's message is first"
        );
        assert!(answer.contains(INTERRUPTED) && answer.ends_with(r#"{"type":"text","text":"Hi"}]}"#));
    }

    #[test]
    fn writing_body() {
        let body = writing_request(Thinking::STANDARD, "Sum it up.", "He said \"yes\".\nThen: no\\maybe.", None);
        assert_eq!(number_at::<u32>(&body, &["max_tokens"]), Some(MAX_TOKENS));
        assert!(body.ends_with(
            r#""messages":[{"role":"user","content":[{"type":"text","text":"He said \"yes\".\nThen: no\\maybe."}]}]}"#
        ));
        assert!(!body.contains("cache_control"), "what is asked once is not kept for another asking");
        assert!(writing_request(Thinking::STANDARD, "x", "y", Some("[1]")).ends_with(r#"],"tools":[1]}"#));
    }

    #[test]
    fn photos_follow_words() {
        assert_eq!(
            user_message("This", &[&[0xFF, 0xD8, 0xFF]]),
            r#"{"role":"user","content":[{"type":"text","text":"This"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"/9j/"}}]}"#
        );
    }
}
