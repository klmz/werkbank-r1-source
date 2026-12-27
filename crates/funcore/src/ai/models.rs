//! The models and addresses of the services, with their parameters and time limits, and the language model and effort a use is set to.

use core::time::Duration;

/// A model of Claude's a use may be set to, the cheapest first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Model {
    #[default]
    Haiku,
    Sonnet,
    Opus,
    Fable,
}

impl Model {
    pub(crate) const ALL: [Model; 4] = [Model::Haiku, Model::Sonnet, Model::Opus, Model::Fable];

    pub(crate) const fn to_word(self) -> &'static str {
        match self {
            Model::Haiku => "claude-haiku-5-5",
            Model::Sonnet => "claude-sonnet-5-6",
            Model::Opus => "claude-opus-5-6",
            Model::Fable => "claude-fable-5-2",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Model> {
        Model::ALL.into_iter().find(|model| model.to_word() == word)
    }

    // The model an answer names, a snapshot's date behind the name included; Haiku for any other name.
    pub(super) fn named(name: &str) -> Model {
        let is_named = |model: &Model| {
            name.strip_prefix(model.to_word()).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        };
        Model::ALL.into_iter().find(is_named).unwrap_or_default()
    }
}

/// How hard a model thinks, the least first: every model takes each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub(crate) const ALL: [Effort; 5] = [Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh, Effort::Max];

    pub(crate) const fn to_word(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Effort> {
        Effort::ALL.into_iter().find(|effort| effort.to_word() == word)
    }
}

/// A model and the effort it thinks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Thinking {
    model: Model,
    effort: Effort,
}

impl Thinking {
    // What every use is set to on a new device: a quick model that thinks as much as it does by itself.
    pub(crate) const STANDARD: Thinking = Thinking::new(Model::Sonnet, Effort::Medium);

    pub(crate) const fn new(model: Model, effort: Effort) -> Thinking {
        Thinking { model, effort }
    }

    pub(crate) const fn model(self) -> Model {
        self.model
    }

    pub(crate) const fn effort(self) -> Effort {
        self.effort
    }
}

/// A use of the language model, each set to a model and effort of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
    Chat,
    Recollect,
    // The summaries of notes and of translations.
    Summary,
    News,
    Auto,
    // The browser's resolving of what was asked and its writing of a page.
    Web,
    // The reading of a request said or typed to the bell.
    Bell,
    // The reading of a request for the rundowns, with the search for a new one's feeds.
    Rundowns,
}

impl Task {
    pub(crate) const ALL: [Task; 8] =
        [Task::Chat, Task::Recollect, Task::Summary, Task::News, Task::Auto, Task::Web, Task::Bell, Task::Rundowns];

    // The word the settings' file keeps it by.
    pub(crate) const fn to_word(self) -> &'static str {
        match self {
            Task::Chat => "robot",
            Task::Recollect => "recollection",
            Task::Summary => "notes",
            Task::News => "news",
            Task::Auto => "auto",
            Task::Web => "web",
            Task::Bell => "bell",
            Task::Rundowns => "rundowns",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Task> {
        Task::ALL.into_iter().find(|task| task.to_word() == word)
    }
}

// The voice of every model that speaks: a warm one.
pub(super) const VOICE: &str = "Sulafat";
/// The limit on each piece of an answer before the connection counts as dead: as long as a long recording's words, the conversation's thinking or a picture may take.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// The image model that redraws a photo as pixel art, and draws the pictures the robot shows.
pub mod image {
    pub const ADDRESS: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
    pub(crate) const MODEL: &str = "gemini-nano-banana-2.1";
    // The picture's size as the model names it.
    pub(crate) const SIZE: &str = "1K";
    /// The pixels along a side of the picture both ways: both are paid for by their size.
    pub const SIDE: usize = 1024;
}

/// The speech model that writes a recording's words down.
pub mod transcriber {
    pub const ADDRESS: &str =
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-transcribe-1:generateContent";
    pub(crate) const MODEL: &str = "gemini-transcribe-1";
}

/// Claude: its address, and how the robot's conversation is kept and folded there.
pub mod chat {
    use crate::base::time::SECONDS_PER_HOUR;

    pub const ADDRESS: &str = "https://api.anthropic.com/v1/messages";
    // The tokens of a thread from which on the service folds it.
    pub(crate) const COMPACT_THRESHOLD: u64 = 150_000;
    // How long the service keeps a thread in its cache.
    pub(crate) const CACHE_DURATION: super::Duration = super::Duration::from_secs(SECONDS_PER_HOUR);
}

/// The translator's live model.
pub mod interpreter {
    pub const ADDRESS: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
    pub(crate) const MODEL: &str = "gemini-live-1";
    /// The limit on the service's word that a session stands.
    pub const TIMEOUT: super::Duration = super::Duration::from_secs(15);
    /// The sample rate both ways, one channel of 16 bits: the rate the model speaks at, which the microphone records at too.
    pub const RATE: u32 = 24_000;
}

/// The speech model that reads a text aloud.
pub mod reader {
    /// The answer streams, so that the voice begins before the passage is whole.
    pub const ADDRESS: &str = "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash-lite-tts:streamGenerateContent?alt=sse";
    pub(crate) const RATE: u32 = 24_000;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        assert!(Model::ALL.into_iter().all(|model| Model::parse(model.to_word()) == Some(model)));
        assert!(Effort::ALL.into_iter().all(|effort| Effort::parse(effort.to_word()) == Some(effort)));
        assert!(Task::ALL.into_iter().all(|task| Task::parse(task.to_word()) == Some(task)));
        assert_eq!((Model::parse("claude-opus-4"), Effort::parse("none"), Task::parse("chat")), (None, None, None));
    }

    #[test]
    fn model_named_by_answer() {
        assert_eq!(
            ["claude-sonnet-5-6-20261225", "claude-opus-5-6", "claude-opus-5-60", "", "o9"].map(Model::named),
            [Model::Sonnet, Model::Opus, Model::Haiku, Model::Haiku, Model::Haiku],
            "a snapshot by its model, and any other name as the cheapest"
        );
    }
}
