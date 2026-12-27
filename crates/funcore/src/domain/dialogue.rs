//! A conversation the translator rendered.

use crate::base::text::has_words;
use alloc::string::String;
use alloc::vec::Vec;

/// A remark as spoken and as translated.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Turn {
    pub source: String,
    pub translation: String,
}

/// The remarks of a conversation, built from the pieces that arrive.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Dialogue {
    pub turns: Vec<Turn>,
    is_answered: bool,
}

impl Dialogue {
    pub(super) fn add_source(&mut self, piece: &str) {
        if let Some(turn) = self.turns.last_mut().filter(|_| !self.is_answered) {
            turn.source.push_str(piece);
        } else {
            self.turns.push(Turn { source: piece.into(), translation: String::new() });
            self.is_answered = false;
        }
    }

    pub(super) fn add_translation(&mut self, piece: &str) {
        if self.turns.is_empty() {
            self.turns.push(Turn::default());
        }
        if let Some(turn) = self.turns.last_mut() {
            turn.translation.push_str(piece);
        }
    }

    // Ends what the model said: what is heard from now on is the next remark. One it said nothing to goes on.
    pub(super) fn end_reply(&mut self) {
        self.is_answered = self.turns.last().is_some_and(|turn| !turn.translation.is_empty());
    }

    /// True once someone spoke whom the translator had to render.
    pub fn has_speech(&self) -> bool {
        self.turns.iter().any(|turn| has_words(&turn.source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remarks_from_pieces() {
        let mut dialogue = Dialogue::default();
        assert!(dialogue.turns.is_empty() && !dialogue.has_speech());
        dialogue.add_translation("Hello, I am ");
        dialogue.add_translation("the translator.");
        dialogue.end_reply();
        assert!(!dialogue.has_speech());
        dialogue.add_source("Wo ist ");
        dialogue.end_reply();
        dialogue.add_source("der Bahnhof?");
        dialogue.add_translation("Where is ");
        dialogue.add_source(" Bitte.");
        dialogue.add_translation("the station? Please.");
        dialogue.end_reply();
        dialogue.add_source("Over there.");
        dialogue.add_translation("Dort dr\u{FC}ben.");
        dialogue.end_reply();
        dialogue.add_source("Thanks");
        dialogue.add_source(" a lot.");
        let turn = |source: &str, translation: &str| Turn { source: source.into(), translation: translation.into() };
        assert_eq!(
            dialogue.turns,
            [
                turn("", "Hello, I am the translator."),
                turn("Wo ist der Bahnhof? Bitte.", "Where is the station? Please."),
                turn("Over there.", "Dort dr\u{FC}ben."),
                turn("Thanks a lot.", "")
            ]
        );
        assert!(dialogue.has_speech());
    }
}
