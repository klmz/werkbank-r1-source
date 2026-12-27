//! The spellings the owner keeps for Signal's dictation: words and names as they are to be written, which the speech model is given with every message said.

use crate::ai::chat::request::NOTHING;
use crate::base::text::{AND, to_listing};
use crate::signal::to_tagged_line;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub const FILE: &str = "spellings";
// The speech model refuses a whole request whose keyword holds one of these.
const REFUSED: [char; 4] = ['<', '>', '\r', '\n'];

// A spelling as it is kept: the text without the blanks about it, where that holds something and nothing the speech model refuses.
pub(crate) fn to_spelling(text: &str) -> Option<&str> {
    let spelling = text.trim();
    (!spelling.is_empty() && !spelling.contains(REFUSED)).then_some(spelling)
}

/// The spellings, in the order they were added, none twice.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Spellings(Vec<String>);

// The owner's words, contacts' names among them, are told by no log.
impl core::fmt::Debug for Spellings {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Spellings").field(&self.0.len()).finish()
    }
}

/// A change the robot asked: the spellings to keep and those to take away.
#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub(crate) add: Vec<String>,
    pub(crate) remove: Vec<String>,
}

// Told by its counts alone, as the spellings are.
impl core::fmt::Debug for Change {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Change").field("add", &self.add.len()).field("remove", &self.remove.len()).finish()
    }
}

// Where each spelling of a change went.
#[derive(Default)]
pub(crate) struct Outcome<'a> {
    added: Vec<&'a str>,
    kept: Vec<&'a str>,
    removed: Vec<&'a str>,
    absent: Vec<&'a str>,
    refused: Vec<&'a str>,
}

impl Outcome<'_> {
    // True where the change changed what is kept.
    pub(crate) const fn has_changed(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }

    fn to_answer(&self) -> String {
        let parts = [
            ("Kept once your reply is over", &self.added),
            ("Kept already", &self.kept),
            ("Taken away once your reply is over", &self.removed),
            ("Not kept, so not taken away", &self.absent),
            ("No spellings, as a spelling is one line without < or >", &self.refused),
        ];
        let sentences: Vec<String> = parts
            .into_iter()
            .filter(|(_, spellings)| !spellings.is_empty())
            .map(|(head, spellings)| format!("{head}: {}.", to_listing(spellings.iter(), AND)))
            .collect();
        if sentences.is_empty() { String::from(NOTHING) } else { sentences.join(" ") }
    }
}

impl Spellings {
    /// The spellings a kept text holds, a line each; a line that is no spelling, or one kept already, is passed over.
    pub fn parse(text: &str) -> Spellings {
        let mut spellings = Spellings::default();
        for line in text.lines() {
            spellings.add(line);
        }
        spellings
    }

    /// The text of the spellings' file.
    pub fn to_text(&self) -> String {
        self.0.iter().map(|spelling| format!("{spelling}\n")).collect()
    }

    /// The log line of the spellings read at a start.
    pub fn to_read_line(&self) -> String {
        to_tagged_line(&format!("{} spellings kept, as kept", self.0.len()))
    }

    /// The log line of the spellings written.
    pub fn to_kept_line(&self) -> String {
        to_tagged_line(&format!("kept {} spellings", self.0.len()))
    }

    pub fn all(&self) -> &[String] {
        &self.0
    }

    // The place of the spelling a text is, where it is kept.
    pub(crate) fn place_of(&self, text: &str) -> Option<usize> {
        let spelling = to_spelling(text)?;
        self.0.iter().position(|kept| kept == spelling)
    }

    // Keeps the spelling a text is behind the others; true where it was not kept yet.
    pub(crate) fn add(&mut self, text: &str) -> bool {
        let Some(spelling) = to_spelling(text).filter(|spelling| self.place_of(spelling).is_none()) else {
            return false;
        };
        self.0.push(String::from(spelling));
        true
    }

    // Takes the spelling a text is away; true where it was kept.
    pub(crate) fn remove(&mut self, text: &str) -> bool {
        let Some(at) = self.place_of(text) else {
            return false;
        };
        self.0.remove(at);
        true
    }

    // Makes a change, its removals first, so that a spelling both kept and taken away stays.
    pub(crate) fn apply<'a>(&mut self, change: &'a Change) -> Outcome<'a> {
        let mut outcome = Outcome::default();
        for text in &change.remove {
            match to_spelling(text) {
                None => outcome.refused.push(text.trim()),
                Some(spelling) if self.remove(spelling) => outcome.removed.push(spelling),
                Some(spelling) => outcome.absent.push(spelling),
            }
        }
        for text in &change.add {
            match to_spelling(text) {
                None => outcome.refused.push(text.trim()),
                Some(spelling) if self.add(spelling) => outcome.added.push(spelling),
                Some(spelling) => outcome.kept.push(spelling),
            }
        }
        outcome
    }

    // The model's answer to a change as the spellings stand: what it keeps and takes away once the reply is over, and what it leaves.
    pub(crate) fn to_answer(&self, change: &Change) -> String {
        self.clone().apply(change).to_answer()
    }

    // The spellings as the model reads them, a line each.
    pub(crate) fn to_told(&self) -> String {
        if self.0.is_empty() { String::from(NOTHING) } else { self.0.join("\n") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn file_round_trip() {
        let text = "man\nJörg\nAnneliese\nr1metal\n";
        let kept = Spellings::parse(text);
        assert_eq!(kept.to_text(), text);
        assert_eq!(kept.all(), ["man", "Jörg", "Anneliese", "r1metal"]);
        assert_eq!(
            Spellings::parse("  Jörg \r\n\nman\nman\nMan\na<b\n>\n \t\n").to_text(),
            "Jörg\nman\nMan\n",
            "trimmed, none twice but for its case, and none of what the speech model refuses"
        );
        assert_eq!(Spellings::parse("").all().len(), 0);
        assert_eq!(
            (kept.to_read_line(), kept.to_kept_line()),
            ("signal: 4 spellings kept, as kept".into(), "signal: kept 4 spellings".into())
        );
        assert_eq!(alloc::format!("{kept:?}"), "Spellings(4)", "the owner's words are told by no log");
    }

    #[test]
    fn one_line_without_marks() {
        assert_eq!(
            ["  Jörg ", "New York", "", "  ", "a<b", "a>b", "a\nb", "a\rb", "Anne\tLiese"].map(to_spelling),
            [Some("Jörg"), Some("New York"), None, None, None, None, None, None, Some("Anne\tLiese")]
        );
    }

    #[test]
    fn added_and_removed() {
        let mut kept = Spellings::parse("man\n");
        assert!(kept.add(" Jörg ") && !kept.add("Jörg") && !kept.add("x<y") && !kept.add(" "));
        assert_eq!((kept.place_of("Jörg"), kept.place_of("jörg")), (Some(1), None), "a spelling's case counts");
        assert!(kept.remove("man") && !kept.remove("man") && !kept.remove("<"));
        assert_eq!(kept.to_text(), "Jörg\n");
    }

    #[test]
    fn changes_answered() {
        let kept = Spellings::parse("man\nAnneliese\n");
        let change = Change {
            add: vec!["Jörg".into(), "Anneliese".into(), "a<b".into(), "Mann".into()],
            remove: vec!["man".into(), "Bob".into(), "Mann".into()],
        };
        assert_eq!(
            kept.to_answer(&change),
            "Kept once your reply is over: Jörg and Mann. Kept already: Anneliese. Taken away once your reply is over: man. Not kept, so not taken away: Bob and Mann. No spellings, as a spelling is one line without < or >: a<b."
        );
        assert_eq!(kept.to_text(), "man\nAnneliese\n", "the answer changes nothing");
        let mut changed = kept.clone();
        assert!(changed.apply(&change).has_changed());
        assert_eq!(changed.to_text(), "Anneliese\nJörg\nMann\n", "a spelling asked both ways stays");
        let again =
            changed.clone().apply(&Change { add: vec!["Jörg".into()], remove: vec!["Bob".into()] }).has_changed();
        assert!(!again, "what changes nothing is no change");
        let empty = Change { add: Vec::new(), remove: Vec::new() };
        assert_eq!(kept.to_answer(&empty), NOTHING);
        assert_eq!(alloc::format!("{change:?}"), "Change { add: 4, remove: 3 }", "nor does a change's");
        assert_eq!((kept.to_told(), Spellings::default().to_told()), ("man\nAnneliese".into(), NOTHING.into()));
    }
}
