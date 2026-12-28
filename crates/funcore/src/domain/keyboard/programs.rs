use crate::hw::bluetooth::keys::{Chord, Key};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// The owner's game, whose key B opens its form for feedback.
const GAME: &str = "HOFSTAD";
const NEW: &str = "New program";
const MOST: usize = 12;
const NONE: &str = "none";
const MOST_KEYS: usize = 6;
const NEXT: &str = ", ";
/// The most characters a program's name holds.
pub(crate) const MOST_NAME: usize = 24;

/// Chords pressed one after another; the last one may still be empty, as the owner chooses it.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Sequence(Vec<Chord>);

impl Sequence {
    fn parse(text: &str) -> Sequence {
        let chords = text.split(',').map(Chord::parse).filter(|chord| *chord != Chord::default());
        Sequence(chords.take(MOST_KEYS).collect())
    }

    fn to_text(&self) -> String {
        self.chords().map(Chord::to_text).collect::<Vec<_>>().join(NEXT)
    }

    /// What is pressed.
    pub(crate) fn chords(&self) -> impl Iterator<Item = Chord> {
        self.0.iter().copied().filter(|chord| *chord != Chord::default())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chords().next().is_none()
    }

    /// What it is called on the screen, with an ellipsis for the step still to be chosen.
    pub(crate) fn name(&self) -> String {
        if self.is_empty() {
            return "Nothing".into();
        }
        let name = |chord: &Chord| if *chord == Chord::default() { "\u{2026}".into() } else { chord.name() };
        self.0.iter().map(name).collect::<Vec<_>>().join(NEXT)
    }

    /// The step that is being chosen.
    pub(crate) fn last(&self) -> Chord {
        self.0.last().copied().unwrap_or_default()
    }

    pub(crate) fn set_last(&mut self, chord: Chord) {
        match self.0.last_mut() {
            Some(last) => *last = chord,
            None => self.0.push(chord),
        }
    }

    pub(crate) fn may_go_on(&self) -> bool {
        self.last() != Chord::default() && self.0.len() < MOST_KEYS
    }

    /// Begins the next step.
    pub(crate) fn go_on(&mut self) {
        if self.may_go_on() {
            self.0.push(Chord::default());
        }
    }

    pub(crate) fn has_steps(&self) -> bool {
        self.0.len() > 1
    }

    pub(crate) fn drop_last(&mut self) {
        self.0.pop();
    }
}

/// A program on the computer: what is pressed there as the owner begins to talk, and once the words are typed.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Program {
    pub(crate) name: String,
    pub(crate) before: Sequence,
    pub(crate) after: Sequence,
}

/// The programs the owner types in, and the one that is typed in now; without one the words alone are typed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Programs {
    list: Vec<Program>,
    chosen: Option<usize>,
}

impl Default for Programs {
    fn default() -> Programs {
        let game = Program {
            name: GAME.into(),
            before: Sequence(Vec::from([Key::Letter('b').into()])),
            after: Sequence::default(),
        };
        Programs { list: Vec::from([game]), chosen: None }
    }
}

impl Programs {
    pub(crate) const fn none() -> Programs {
        Programs { list: Vec::new(), chosen: None }
    }

    /// Reads its text, the first ones where there is none yet.
    pub(super) fn parse(text: &str) -> Programs {
        let mut lines = text.lines();
        let Some(chosen) = lines.next() else { return Programs::default() };
        let to_program = |line: &str| {
            let mut parts = line.splitn(3, '\t');
            let (before, after) = (Sequence::parse(parts.next()?), Sequence::parse(parts.next()?));
            Some(Program { name: parts.next()?.into(), before, after })
        };
        let list: Vec<Program> = lines.filter_map(to_program).take(MOST).collect();
        let chosen = chosen.trim().parse().ok().filter(|at| *at < list.len());
        Programs { list, chosen }
    }

    pub(super) fn to_text(&self) -> String {
        let mut text = self.chosen.map_or(NONE.into(), |at| format!("{at}"));
        text.push('\n');
        for Program { name, before, after } in &self.list {
            text.push_str(&format!("{}\t{}\t{name}\n", before.to_text(), after.to_text()));
        }
        text
    }

    pub(crate) fn list(&self) -> &[Program] {
        &self.list
    }

    pub(crate) const fn chosen_at(&self) -> Option<usize> {
        self.chosen
    }

    pub(crate) fn chosen(&self) -> Option<&Program> {
        self.list.get(self.chosen?)
    }

    pub(crate) fn chosen_mut(&mut self) -> Option<&mut Program> {
        self.list.get_mut(self.chosen?)
    }

    pub(crate) fn choose(&mut self, at: Option<usize>) {
        self.chosen = at.filter(|at| *at < self.list.len());
    }

    pub(crate) const fn has_room(&self) -> bool {
        self.list.len() < MOST
    }

    /// Adds one and chooses it, where there is room.
    pub(crate) fn add(&mut self) {
        if self.has_room() {
            self.chosen = Some(self.list.len());
            self.list.push(Program { name: NEW.into(), ..Program::default() });
        }
    }

    /// Names the chosen one; false where the name holds nothing.
    pub(crate) fn rename(&mut self, name: &str) -> bool {
        let name: String = name.trim().chars().filter(|sign| !sign.is_control()).take(MOST_NAME).collect();
        let is_name = !name.is_empty();
        if let Some(program) = self.chosen_mut().filter(|_| is_name) {
            program.name = name;
        }
        is_name
    }

    /// Removes the chosen one.
    pub(crate) fn remove(&mut self) {
        if let Some(at) = self.chosen.take().filter(|at| *at < self.list.len()) {
            self.list.remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::bluetooth::keys::Modifier;

    #[test]
    fn a_sequence_step_by_step() {
        let mut keys = Sequence::default();
        assert!(keys.is_empty() && !keys.may_go_on() && keys.name() == "Nothing");
        keys.go_on();
        assert!(!keys.has_steps(), "nothing follows on nothing");
        keys.set_last(Key::Tab.into());
        keys.go_on();
        assert_eq!(
            (keys.name().as_str(), keys.chords().count()),
            ("Tab, \u{2026}", 1),
            "an empty step presses nothing"
        );
        keys.set_last(Key::Enter.into());
        assert_eq!((keys.name().as_str(), keys.to_text().as_str()), ("Tab, Enter", "tab, enter"));
        assert_eq!(Sequence::parse("tab, enter"), keys);
        keys.drop_last();
        assert_eq!(keys.name(), "Tab");
        (0..2 * MOST_KEYS).for_each(|_| {
            keys.go_on();
            keys.set_last(Key::Tab.into());
        });
        assert_eq!(keys.chords().count(), MOST_KEYS);
    }

    #[test]
    fn programs_kept() {
        let mut programs = Programs::parse("");
        assert_eq!(programs, Programs::default());
        assert_eq!((programs.chosen(), programs.list().len()), (None, 1));
        programs.add();
        assert!(programs.rename(" Claude\t ") && !programs.rename(" "));
        let program = programs.chosen_mut().unwrap();
        program.before.set_last(Chord::from(Key::Letter('k')).toggled(Modifier::Command));
        program.after.set_last(Key::Tab.into());
        program.after.go_on();
        program.after.set_last(Key::Enter.into());
        assert_eq!(programs.to_text(), "1\nb\t\tHOFSTAD\ncmd k\ttab, enter\tClaude\n");
        assert_eq!(Programs::parse(&programs.to_text()), programs);
        programs.remove();
        assert_eq!((programs.chosen(), programs.list().len()), (None, 1));
        programs.choose(Some(0));
        programs.remove();
        assert_eq!(Programs::parse(&programs.to_text()), programs, "none are left, and the first ones stay away");
        assert!(programs.list().is_empty());
        (0..2 * MOST).for_each(|_| programs.add());
        assert_eq!(programs.list().len(), MOST);
        assert_eq!(Programs::parse("7\nb\t\tGame\nodd\n").chosen_at(), None);
    }
}
