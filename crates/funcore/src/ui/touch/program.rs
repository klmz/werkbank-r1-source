use super::Entry;
use super::act::{Act, Choice, Moment};
use super::key_of;
use super::page::{BUTTON, GAP, MARGIN, Page, Row, Size, Stack, Tone};
use crate::domain::keyboard::{MOST_NAME, Order, Program, Programs, Sequence};
use crate::gfx::Rect;
use crate::hw::bluetooth::keys::{Chord, Key, Modifier};
use crate::ui::Ui;
use alloc::format;
use alloc::string::String;

const KEY_GAP: i32 = 8;
const KEY: i32 = 64;
// How much fits beside a name.
const MOST_WORDS: usize = 28;
/// What is typed in where no program is chosen.
const NO_PROGRAM: &str = "Just type";

// What it presses around the words, in a few words.
fn to_words(program: Option<&Program>) -> String {
    let Some(Program { before, after, .. }) = program else { return "Your words alone".into() };
    let words = match (before.is_empty(), after.is_empty()) {
        (true, true) => return "No keys yet".into(),
        (false, true) => format!("{} first", before.name()),
        (true, false) => format!("{} after", after.name()),
        (false, false) => format!("{} first, {} after", before.name(), after.name()),
    };
    if words.chars().count() <= MOST_WORDS {
        return words;
    }
    let short = match (before.is_empty(), after.is_empty()) {
        (_, true) => "Keys first",
        (true, _) => "Keys after",
        _ => "Keys first and after",
    };
    short.into()
}

// Keys side by side, so many to a line, the chosen ones standing out.
fn add_keys(stack: &mut Stack<'_>, columns: i32, keys: impl IntoIterator<Item = (String, bool, Act)>) {
    let width = (stack.width - (columns - 1) * KEY_GAP) / columns;
    let mut column = 0;
    for (name, is_chosen, act) in keys {
        if column == columns {
            (column, stack.y) = (0, stack.y + KEY + KEY_GAP);
        }
        let area = Rect::new(MARGIN + column * (width + KEY_GAP), stack.y, width, KEY);
        stack.button_at(area, &name, if is_chosen { Tone::Strong } else { Tone::Plain }, Some(act));
        column += 1;
    }
    stack.y += KEY + 2 * KEY_GAP;
}

impl Ui {
    /// The program that is typed in, which leads to the others.
    pub(super) fn add_program(&self, stack: &mut Stack<'_>, is_free: bool) {
        let program = self.programs().chosen();
        let name = program.map_or(NO_PROGRAM, |program| program.name.as_str());
        let act = if is_free { Act::Choose(Choice::Programs) } else { Act::Nothing };
        let ink = self.roles.text;
        stack.entry(("Program", &to_words(program)), Size::Strong, name, ink, act);
    }

    /// The sheets on which a program is chosen and changed.
    pub(super) fn program_sheet(&self, choice: &Choice) -> Option<Page> {
        if self.screen != Some(crate::ui::screen::Screen::Computer) || !self.is_computer_paired() {
            return None;
        }
        let programs = self.programs();
        match choice {
            Choice::Programs => Some(self.programs_sheet(programs)),
            Choice::Program => Some(self.keys_sheet(programs.chosen()?)),
            Choice::Chord(moment) => Some(self.chord_sheet(programs.chosen()?, *moment)),
            _ => None,
        }
    }

    fn programs_sheet(&self, programs: &Programs) -> Page {
        let mut stack = self.to_sheet_stack();
        let list = programs.list().iter().enumerate().map(|(at, program)| (Some(at), Some(program)));
        for (at, program) in core::iter::once((None, None)).chain(list) {
            let name = program.map_or(NO_PROGRAM, |program| program.name.as_str());
            let row = Row::of(&self.roles, name, "", Some(Act::Use(at)));
            stack.row(Row { word: &to_words(program), star: Some(programs.chosen_at() == at), ..row });
        }
        let mut foot = self.to_sheet_stack();
        let half = (foot.width - GAP) / 2;
        let new = programs.has_room().then_some(Act::NewProgram);
        foot.button_at(Rect::new(MARGIN, GAP, half, BUTTON), "New", Tone::Plain, new);
        let change = programs.chosen().map(|_| Act::Choose(Choice::Program));
        foot.button_at(Rect::new(MARGIN + half + GAP, GAP, half, BUTTON), "Change it", Tone::Plain, change);
        foot.y = BUTTON + 2 * GAP;
        self.to_sheet(key_of("programs", &[]), ("Where do you type?", ""), stack, (foot, Act::CloseSheet))
    }

    fn keys_sheet(&self, program: &Program) -> Page {
        let mut stack = self.to_sheet_stack();
        for (name, keys, moment) in
            [("Before talking", &program.before, Moment::Before), ("After typing", &program.after, Moment::After)]
        {
            let act = Some(Act::Choose(Choice::Chord(moment)));
            stack.row(Row::of(&self.roles, name, &keys.name(), act));
        }
        stack.row(Row::of(&self.roles, "Name", "Change", Some(Act::NameProgram)));
        let hint = self.front.hint_of(&Act::RemoveProgram);
        let word_ink = if hint.is_some() { self.roles.alert } else { self.roles.text_dim };
        let row = Row::of(&self.roles, "Remove it", hint.unwrap_or_default(), Some(Act::RemoveProgram));
        stack.row(Row { word_ink, ..row });
        let mut foot = self.to_sheet_stack();
        let done = Rect::new(MARGIN, GAP, foot.width, BUTTON);
        foot.button_at(done, "Done", Tone::Strong, Some(Act::CloseSheet));
        foot.y = BUTTON + 2 * GAP;
        self.to_sheet(key_of("program", &[]), (&program.name, ""), stack, (foot, Act::CloseSheet))
    }

    // The keys pressed together, each a tap.
    fn chord_sheet(&self, program: &Program, moment: Moment) -> Page {
        let (keys, title) = match moment {
            Moment::Before => (&program.before, "Before talking"),
            Moment::After => (&program.after, "After typing"),
        };
        let chord = keys.last();
        let act = |chord: Chord| Act::Chord(moment, chord);
        let with = |key: Key| (chord.key == Some(key), act(chord.with(key)));
        let mut stack = self.to_sheet_stack();
        let modifiers = Modifier::ALL
            .map(|modifier| (String::from(modifier.name()), chord.has(modifier), act(chord.toggled(modifier))));
        add_keys(&mut stack, 4, modifiers);
        let drop = if keys.has_steps() { "Undo" } else { "Nothing" };
        let nothing = (String::from(drop), keys.is_empty(), Act::DropChord(moment));
        let named = [Key::Enter, Key::Escape, Key::Tab, Key::Letter(' ')].into_iter().filter_map(|key| {
            let (is_chosen, act) = with(key);
            Some((String::from(key.name()?), is_chosen, act))
        });
        add_keys(&mut stack, 3, core::iter::once(nothing).chain(named));
        let signs = ('a'..='z').chain('0'..='9').map(|sign| {
            let (is_chosen, act) = with(Key::Letter(sign));
            (String::from(sign.to_ascii_uppercase()), is_chosen, act)
        });
        add_keys(&mut stack, 6, signs);
        let mut foot = self.to_sheet_stack();
        let half = (foot.width - GAP) / 2;
        let next = keys.may_go_on().then_some(Act::NextChord(moment));
        foot.button_at(Rect::new(MARGIN, GAP, half, BUTTON), "Then another", Tone::Plain, next);
        let back = Some(Act::Choose(Choice::Program));
        foot.button_at(Rect::new(MARGIN + half + GAP, GAP, half, BUTTON), "Done", Tone::Strong, back);
        foot.y = BUTTON + 2 * GAP;
        self.to_sheet(key_of("chord", &[title]), (title, &keys.name()), stack, (foot, Act::CloseSheet))
    }

    // Has the programs changed and kept, shown at once.
    fn change_programs(&mut self, change: impl FnOnce(&mut Programs)) {
        if let Some(standing) = &mut self.computer.standing {
            change(&mut standing.programs);
            let programs = standing.programs.clone();
            self.ask_keyboard(Order::Programs(programs));
        }
    }

    pub(super) fn use_program(&mut self, at: Option<usize>) {
        self.change_programs(|programs| programs.choose(at));
        self.front.choice = None;
    }

    pub(super) fn add_new_program(&mut self) {
        self.change_programs(Programs::add);
        self.front.choice = Some(Choice::Program);
    }

    pub(super) fn remove_program(&mut self) {
        self.change_programs(Programs::remove);
        self.front.choice = Some(Choice::Programs);
    }

    pub(super) fn change_keys(&mut self, moment: Moment, change: impl FnOnce(&mut Sequence)) {
        self.change_programs(|programs| {
            if let Some(program) = programs.chosen_mut() {
                change(match moment {
                    Moment::Before => &mut program.before,
                    Moment::After => &mut program.after,
                });
            }
        });
    }

    pub(super) fn name_program(&mut self) {
        let Some(name) = self.programs().chosen().map(|program| program.name.clone()) else { return };
        self.begin_entry(Entry::Program, &name, MOST_NAME);
    }

    /// Takes the name that was typed; false where it is none.
    pub(super) fn enter_program(&mut self) -> bool {
        let name = String::from(self.front.keys.text());
        let mut is_name = false;
        self.change_programs(|programs| is_name = programs.rename(&name));
        is_name
    }
}
