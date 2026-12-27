// The token counts of Claude and of the image model, and their price.

use super::models::Model;
use super::money::dollars;
use crate::base::json::{items, number_at, text_at, value_at};
use alloc::format;
use alloc::string::String;

const LONG_CONTEXT_TOKENS: u64 = 100_000;
const RATE_UNIT: u64 = 1000;
const FOLD: &str = "compaction";
// Millionths of a dollar a token of the image model's: what goes in costs less than one, which counts as one.
const PICTURE_IN: u64 = 1;
const PICTURE_OUT: u64 = 30;
// The tokens of thought that cost as much as one of a picture.
const THOUGHTS_PER_TOKEN: u64 = 4;

// Millionths of a dollar a thousand tokens, from Anthropic's price page: Haiku alone costs more for a long prompt.
const fn rates(model: Model, is_long: bool) -> Rates {
    let [plain, cache_read, cache_write, cache_write_1h, output] = match (model, is_long) {
        (Model::Haiku, false) => [100, 10, 125, 200, 500],
        (Model::Haiku, true) => [500, 50, 625, 1_000, 2_500],
        (Model::Sonnet, _) => [2_000, 100, 2_500, 4_000, 10_000],
        (Model::Opus, _) => [4_000, 200, 5_000, 8_000, 20_000],
        (Model::Fable, _) => [8_000, 200, 10_000, 16_000, 40_000],
    };
    Rates { plain, cache_read, cache_write, cache_write_1h, output }
}

struct Rates {
    plain: u64,
    cache_read: u64,
    cache_write: u64,
    cache_write_1h: u64,
    output: u64,
}

/// The tokens of an answer: all input, those read from the cache, those written into it, of which those kept an hour, and the output, thought included; its web searches; and the model that answered, which prices them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Usage {
    pub input: u64,
    pub cache_reads: u64,
    pub(crate) cache_writes: u64,
    pub(crate) cache_writes_1h: u64,
    pub(super) output: u64,
    pub(crate) searches: u64,
    pub model: Model,
}

impl Usage {
    // The usage a message, or an event about one, tells; what the service spent on folding a thread stands apart there and is added.
    pub(super) fn parse(message: &str) -> Usage {
        let Some(usage) = value_at(message, &["usage"]) else {
            return Usage { model: named(message), ..Usage::default() };
        };
        let folds = items(usage, &["iterations"]).filter(|part| text_at(part, &["type"]) == Some(FOLD));
        let whole = folds.map(Usage::counted).fold(Usage::counted(usage), Usage::plus);
        Usage { model: named(message), ..whole }
    }

    // The service counts what was read from the cache and written into it beside the input: here the input is all of it.
    fn counted(usage: &str) -> Usage {
        let count = |path: &[&str]| number_at::<u64>(usage, path).unwrap_or(0);
        let (reads, writes) = (count(&["cache_read_input_tokens"]), count(&["cache_creation_input_tokens"]));
        Usage {
            input: count(&["input_tokens"]).saturating_add(reads).saturating_add(writes),
            cache_reads: reads,
            cache_writes: writes,
            cache_writes_1h: count(&["cache_creation", "ephemeral_1h_input_tokens"]),
            output: count(&["output_tokens"]),
            searches: count(&["server_tool_use", "web_search_requests"]),
            model: Model::default(),
        }
    }

    fn combine(self, other: Usage, join: fn(u64, u64) -> u64) -> Usage {
        Usage {
            input: join(self.input, other.input),
            cache_reads: join(self.cache_reads, other.cache_reads),
            cache_writes: join(self.cache_writes, other.cache_writes),
            cache_writes_1h: join(self.cache_writes_1h, other.cache_writes_1h),
            output: join(self.output, other.output),
            searches: join(self.searches, other.searches),
            model: self.model,
        }
    }

    fn plus(self, other: Usage) -> Usage {
        self.combine(other, u64::saturating_add)
    }

    // The usage a later event of the same answer tells: its counts are of the whole answer so far, and it may leave some out.
    pub(super) fn with_later(self, later: Usage) -> Usage {
        self.combine(later, u64::max)
    }

    pub(super) fn is_counted(&self) -> bool {
        Usage { model: Model::default(), ..*self } != Usage::default()
    }

    // The cost in millionths of a dollar, to the nearest, its searches apart; a count no answer could hold costs the most there is.
    pub(super) const fn micros(&self) -> u64 {
        let rates = rates(self.model, self.input > LONG_CONTEXT_TOKENS);
        let plain = self.input.saturating_sub(self.cache_reads).saturating_sub(self.cache_writes);
        let long_writes =
            if self.cache_writes_1h < self.cache_writes { self.cache_writes_1h } else { self.cache_writes };
        let units = plain
            .saturating_mul(rates.plain)
            .saturating_add(self.cache_reads.saturating_mul(rates.cache_read))
            .saturating_add((self.cache_writes - long_writes).saturating_mul(rates.cache_write))
            .saturating_add(long_writes.saturating_mul(rates.cache_write_1h))
            .saturating_add(self.output.saturating_mul(rates.output));
        units.saturating_add(RATE_UNIT / 2) / RATE_UNIT
    }

    /// The log text of the usage and its cost.
    pub(crate) fn to_log_line(self) -> String {
        format!(
            "{} tokens in, {} of them read from the cache and {} written into it, {} out, {} millionths of a dollar by {}",
            self.input,
            self.cache_reads,
            self.cache_writes,
            self.output,
            self.micros(),
            self.model.to_word()
        )
    }
}

fn named(message: &str) -> Model {
    text_at(message, &["model"]).map_or_else(Model::default, Model::named)
}

/// The tokens the service counted for a picture: text and picture in, picture out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Picture {
    pub(super) text: u64,
    pub(super) image: u64,
    pub(super) out: u64,
}

impl core::ops::AddAssign for Picture {
    fn add_assign(&mut self, other: Picture) {
        self.text = self.text.saturating_add(other.text);
        self.image = self.image.saturating_add(other.image);
        self.out = self.out.saturating_add(other.out);
    }
}

impl Picture {
    pub(super) fn parse(document: &str) -> Picture {
        let count = |name: &str| number_at(document, &["usage", name]).unwrap_or(0u64);
        let modalities = || items(document, &["usage", "input_tokens_by_modality"]);
        let image = modalities()
            .filter(|part| text_at(part, &["modality"]) == Some("image"))
            .filter_map(|part| number_at::<u64>(part, &["tokens"]))
            .fold(0, u64::saturating_add);
        let thoughts = count("total_thought_tokens").div_ceil(THOUGHTS_PER_TOKEN);
        Picture {
            text: count("total_input_tokens").saturating_sub(image),
            image,
            out: count("total_output_tokens").saturating_add(thoughts),
        }
    }

    pub(super) fn is_counted(&self) -> bool {
        *self != Picture::default()
    }

    // A count no answer could hold costs the most there is.
    pub(super) const fn micros(&self) -> u64 {
        self.text
            .saturating_mul(PICTURE_IN)
            .saturating_add(self.image.saturating_mul(PICTURE_IN))
            .saturating_add(self.out.saturating_mul(PICTURE_OUT))
    }

    /// The log text of a picture's cost.
    pub fn to_log_line(self) -> String {
        let Picture { text, image, out } = self;
        format!("{text} tokens of text and {image} of picture in, {out} out, {}", dollars(self.micros()))
    }

    /// The log text of the cost of an answer without a picture.
    pub fn to_paid_text(self) -> String {
        format!("{} paid", dollars(self.micros()))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    // What a picture of the size and quality asked for counts.
    pub(in crate::ai) const PICTURE: Picture = Picture { text: 426, image: 1024, out: 1140 };

    #[test]
    fn picture_cost() {
        assert_eq!(
            (PICTURE.micros(), dollars(PICTURE.micros())),
            (35_650, "$0.04".into()),
            "a picture at this quality costs three and a half cents"
        );
        assert!(PICTURE.is_counted() && !Picture::default().is_counted());
        assert_eq!(PICTURE.to_log_line(), "426 tokens of text and 1024 of picture in, 1140 out, $0.04");
        assert_eq!(PICTURE.to_paid_text(), "$0.04 paid");
    }

    #[test]
    fn usage_and_cost() {
        let told = r#"{"model": "claude-haiku-5-5", "usage": {"input_tokens": 234, "cache_read_input_tokens": 50000, "cache_creation_input_tokens": 1000, "cache_creation": {"ephemeral_1h_input_tokens": 400}, "output_tokens": 2100}}"#;
        let usage = Usage::parse(told);
        assert_eq!(
            usage,
            Usage {
                input: 51_234,
                cache_reads: 50_000,
                cache_writes: 1_000,
                cache_writes_1h: 400,
                output: 2_100,
                ..Usage::default()
            },
            "the service counts the cache beside the input"
        );
        assert_eq!(usage.micros(), 1_728, "23.4 in, 500 read, 75 written for minutes and 80 for an hour, 1,050 out");
        assert_eq!([0, 4, 5].map(|input| Usage { input, ..Usage::default() }.micros()), [0, 0, 1], "to the nearest");
        assert_eq!(
            Usage { input: u64::MAX, output: u64::MAX, ..Usage::default() }.micros(),
            u64::MAX / RATE_UNIT,
            "a count no answer could hold costs the most there is, never what is left of it once it wraps"
        );
        for body in [r#"{"usage": null}"#, "{}", "not json"] {
            assert_eq!(Usage::parse(body), Usage::default(), "{body}");
        }
        assert!(usage.is_counted() && !Usage { model: Model::Fable, ..Usage::default() }.is_counted());
        assert!(usage.to_log_line().ends_with("2100 out, 1728 millionths of a dollar by claude-haiku-5-5"));
    }

    #[test]
    fn events_of_one_answer() {
        let start = Usage::parse(r#"{"model":"claude-opus-5-6","usage":{"input_tokens":1000,"output_tokens":1}}"#);
        let later = Usage::parse(r#"{"usage":{"output_tokens":300,"server_tool_use":{"web_search_requests":2}}}"#);
        let whole = start.with_later(later);
        assert_eq!((whole.input, whole.output, whole.searches, whole.model), (1_000, 300, 2, Model::Opus));
        let folded = r#"{"usage":{"input_tokens":23000,"output_tokens":1000,"iterations":[{"type":"compaction","input_tokens":180000,"output_tokens":3500},{"type":"message","input_tokens":23000,"output_tokens":1000}]}}"#;
        let folded = Usage::parse(folded);
        assert_eq!((folded.input, folded.output), (203_000, 4_500), "a fold is paid for beside the answer");
    }

    #[test]
    fn rates_of_answering_model() {
        let cost =
            |model| Usage { input: 100_000, cache_reads: 50_000, output: 10_000, model, ..Usage::default() }.micros();
        assert_eq!(Model::ALL.map(cost), [10_500, 205_000, 410_000, 810_000]);
        let long = |model| Usage { input: 100_001, output: 1_000, model, ..Usage::default() }.micros();
        assert_eq!(
            [Model::Haiku, Model::Sonnet].map(long),
            [52_501, 210_002],
            "a long prompt costs more of Haiku alone"
        );
    }
}
