//! Text as the keys a computer's keyboard types it by.

use alloc::string::String;
use alloc::vec::Vec;

/// The bytes of a report: the modifiers, one that is reserved, and up to six keys that are down.
pub(super) const REPORT_BYTES: usize = 8;
/// Which keys are down.
pub type Report = [u8; REPORT_BYTES];
/// No key down.
pub(crate) const RELEASED: Report = [0; REPORT_BYTES];
/// What the reports hold, as a computer reads it (Device Class Definition for HID 1.11, appendix B.1), under report 1.
pub(super) const REPORT_MAP: [u8; 65] = [
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, // A keyboard, report 1.
    0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, // Modifiers.
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01, // Reserved.
    0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, // Lights.
    0x95, 0x01, 0x75, 0x03, 0x91, 0x01, // Their padding.
    0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, // Keys.
    0x00, 0xC0,
];

const SHIFT: u8 = 0x02;
const ENTER: u8 = 0x28;
const ESCAPE: u8 = 0x29;
const TAB: u8 = 0x2B;
const SPACE: u8 = 0x2C;
// The keys of a US keyboard from the one of `1` on that type no letter, each with what it types alone and with shift.
const SIGNS: [(u8, char, char); 21] = [
    (0x1E, '1', '!'),
    (0x1F, '2', '@'),
    (0x20, '3', '#'),
    (0x21, '4', '$'),
    (0x22, '5', '%'),
    (0x23, '6', '^'),
    (0x24, '7', '&'),
    (0x25, '8', '*'),
    (0x26, '9', '('),
    (0x27, '0', ')'),
    (0x2D, '-', '_'),
    (0x2E, '=', '+'),
    (0x2F, '[', '{'),
    (0x30, ']', '}'),
    (0x31, '\\', '|'),
    (0x33, ';', ':'),
    (0x34, '\'', '"'),
    (0x35, '`', '~'),
    (0x36, ',', '<'),
    (0x37, '.', '>'),
    (0x38, '/', '?'),
];
// The signs that wait for the next key on the US International layout.
const DEAD: [char; 5] = ['\'', '"', '`', '~', '^'];
// Letters with a mark, by the mark's sign and the letter it stands on.
const MARKED: [(char, char, char); 32] = [
    ('á', '\'', 'a'),
    ('é', '\'', 'e'),
    ('í', '\'', 'i'),
    ('ó', '\'', 'o'),
    ('ú', '\'', 'u'),
    ('ý', '\'', 'y'),
    ('ç', '\'', 'c'),
    ('à', '`', 'a'),
    ('è', '`', 'e'),
    ('ì', '`', 'i'),
    ('ò', '`', 'o'),
    ('ù', '`', 'u'),
    ('â', '^', 'a'),
    ('ê', '^', 'e'),
    ('î', '^', 'i'),
    ('ô', '^', 'o'),
    ('û', '^', 'u'),
    ('ä', '"', 'a'),
    ('ë', '"', 'e'),
    ('ï', '"', 'i'),
    ('ö', '"', 'o'),
    ('ü', '"', 'u'),
    ('ã', '~', 'a'),
    ('ñ', '~', 'n'),
    ('õ', '~', 'o'),
    ('É', '\'', 'E'),
    ('Á', '\'', 'A'),
    ('Ó', '\'', 'O'),
    ('Ë', '"', 'E'),
    ('Ï', '"', 'I'),
    ('Ö', '"', 'O'),
    ('Ü', '"', 'U'),
];

/// The layout the computer reads the keys by.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Layout {
    #[default]
    Us,
    UsInternational,
}

/// A key a computer is told of by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    // Any sign a US keyboard types.
    Letter(char),
    Enter,
    Escape,
    Tab,
}

// The keys a chord's text and its name on the screen call by more than their sign.
const NAMED: [(Key, &str, &str); 4] = [
    (Key::Enter, "enter", "Enter"),
    (Key::Escape, "escape", "Escape"),
    (Key::Tab, "tab", "Tab"),
    (Key::Letter(' '), "space", "Space"),
];

/// A key held while another is pressed, by its bit in a report.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Modifier {
    Control = 0x01,
    Shift = 0x02,
    Option = 0x04,
    Command = 0x08,
}

impl Modifier {
    pub(crate) const ALL: [Modifier; 4] = [Modifier::Command, Modifier::Control, Modifier::Option, Modifier::Shift];

    /// What stands on the key.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Modifier::Control => "Ctrl",
            Modifier::Shift => "Shift",
            Modifier::Option => "Option",
            Modifier::Command => "Cmd",
        }
    }
}

/// Keys pressed together: one at most, with the modifiers held; without either, nothing.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Chord {
    pub(crate) key: Option<Key>,
    modifiers: u8,
}

impl From<Key> for Chord {
    fn from(key: Key) -> Chord {
        Chord { key: Some(key), modifiers: 0 }
    }
}

impl Chord {
    pub(crate) const fn has(self, modifier: Modifier) -> bool {
        self.modifiers & modifier as u8 != 0
    }

    /// The chord with that key in place of its own.
    pub(crate) const fn with(self, key: Key) -> Chord {
        Chord { key: Some(key), ..self }
    }

    /// The chord with the modifier the other way.
    pub(crate) const fn toggled(self, modifier: Modifier) -> Chord {
        Chord { modifiers: self.modifiers ^ modifier as u8, ..self }
    }

    // Its parts one by one, a sign in capitals.
    fn join(self, between: &str) -> String {
        let mut text = String::new();
        let modifiers = Modifier::ALL.into_iter().filter(|modifier| self.has(*modifier)).map(Modifier::name);
        for name in modifiers.chain(self.key.and_then(Key::name)) {
            text.push_str(if text.is_empty() { "" } else { between });
            text.push_str(name);
        }
        if let Some(Key::Letter(sign)) = self.key.filter(|key| key.name().is_none()) {
            text.push_str(if text.is_empty() { "" } else { between });
            text.push(sign.to_ascii_uppercase());
        }
        text
    }

    /// What it is called on the screen.
    pub(crate) fn name(self) -> String {
        self.join(" + ")
    }

    /// Its text in a file.
    pub(crate) fn to_text(self) -> String {
        self.join(" ").to_ascii_lowercase()
    }

    /// Reads that text; what it does not know is left out.
    pub(crate) fn parse(text: &str) -> Chord {
        let mut chord = Chord::default();
        for word in text.split_whitespace() {
            let modifier = Modifier::ALL.into_iter().find(|modifier| modifier.name().eq_ignore_ascii_case(word));
            let named = NAMED.iter().find(|named| named.1 == word).map(|named| named.0);
            let mut signs = word.chars();
            match (modifier, named, signs.next(), signs.next()) {
                (Some(modifier), ..) => chord.modifiers |= modifier as u8,
                (None, Some(key), ..) => chord.key = Some(key),
                (None, None, Some(sign), None) if stroke(sign).is_some() => chord.key = Some(Key::Letter(sign)),
                _ => {}
            }
        }
        chord
    }
}

impl Key {
    /// What stands on a key that types no sign to go by.
    pub(crate) fn name(self) -> Option<&'static str> {
        NAMED.iter().find(|named| named.0 == self).map(|named| named.2)
    }
}

// The key that types a sign on a US keyboard, with its modifiers.
fn stroke(sign: char) -> Option<(u8, u8)> {
    let shift = |is_shifted: bool| if is_shifted { SHIFT } else { 0 };
    match sign {
        'a'..='z' | 'A'..='Z' => {
            Some((shift(sign.is_ascii_uppercase()), sign.to_ascii_lowercase() as u8 - b'a' + 0x04))
        }
        ' ' => Some((0, SPACE)),
        _ => SIGNS.iter().find(|key| key.1 == sign || key.2 == sign).map(|key| (shift(key.2 == sign), key.0)),
    }
}

// Signs a US keyboard lacks as the ones it has.
const fn plain(sign: char) -> Option<&'static str> {
    Some(match sign {
        '\u{2018}' | '\u{2019}' => "'",
        '\u{201C}' | '\u{201D}' | '\u{201E}' => "\"",
        '\u{2013}' | '\u{2014}' => "-",
        '\u{2026}' => "...",
        '\u{20AC}' => "EUR ",
        '\n' | '\r' | '\t' | '\u{A0}' => " ",
        _ => return None,
    })
}

fn push(reports: &mut Vec<Report>, (modifiers, key): (u8, u8)) {
    // Keys follow each other without a release between them, but for the same key again or another shift.
    if reports.last().is_some_and(|last| *last != RELEASED && (last[2] == key || last[0] != modifiers)) {
        reports.push(RELEASED);
    }
    reports.push([modifiers, 0, key, 0, 0, 0, 0, 0]);
}

fn type_sign(reports: &mut Vec<Report>, sign: char, layout: Layout) {
    let marked = MARKED.iter().find(|marked| marked.0 == sign);
    match (marked, layout) {
        (Some(&(_, mark, letter)), Layout::UsInternational) => {
            [mark, letter].into_iter().filter_map(stroke).for_each(|stroke| push(reports, stroke));
        }
        (Some(&(_, _, letter)), Layout::Us) => type_sign(reports, letter, layout),
        (None, _) => {
            let Some(stroke) = stroke(sign) else { return };
            push(reports, stroke);
            if layout == Layout::UsInternational && DEAD.contains(&sign) {
                push(reports, (0, SPACE));
            }
        }
    }
}

/// The reports that type a text, line ends as spaces, so that no form is sent by one; a sign no US keyboard types is left out.
pub(crate) fn type_text(text: &str, layout: Layout) -> Vec<Report> {
    let mut reports = Vec::new();
    for sign in text.chars() {
        match plain(sign) {
            Some(signs) => signs.chars().for_each(|sign| type_sign(&mut reports, sign, layout)),
            None => type_sign(&mut reports, sign, layout),
        }
    }
    if !reports.is_empty() {
        reports.push(RELEASED);
    }
    reports
}

/// The reports that press a chord, each held a while: the modifiers go down first, as a hand does it.
pub(crate) fn press(chord: Chord) -> Vec<Report> {
    let stroke = match chord.key {
        Some(Key::Letter(sign)) => stroke(sign),
        Some(Key::Enter) => Some((0, ENTER)),
        Some(Key::Escape) => Some((0, ESCAPE)),
        Some(Key::Tab) => Some((0, TAB)),
        None => None,
    };
    let held = (chord.modifiers != 0).then_some((chord.modifiers, 0));
    let pressed = stroke.map(|(modifiers, code)| (modifiers | chord.modifiers, code));
    held.into_iter().chain(pressed).map(|(modifiers, code)| [modifiers, 0, code, 0, 0, 0, 0, 0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    // What a computer of that layout makes of the reports.
    fn read(reports: &[Report], layout: Layout) -> String {
        let (mut text, mut down, mut dead) = (String::new(), 0, None);
        for report in reports {
            let key = report[2];
            if key != down && key != 0 {
                let is_shifted = report[0] == SHIFT;
                let sign = match key {
                    0x04..=0x1D if is_shifted => (key - 0x04 + b'A') as char,
                    0x04..=0x1D => (key - 0x04 + b'a') as char,
                    SPACE => ' ',
                    _ => SIGNS
                        .iter()
                        .find(|sign| sign.0 == key)
                        .map(|sign| if is_shifted { sign.2 } else { sign.1 })
                        .unwrap(),
                };
                match dead.take() {
                    Some(mark) if sign == ' ' => text.push(mark),
                    Some(mark) => match MARKED.iter().find(|marked| (marked.1, marked.2) == (mark, sign)) {
                        Some(marked) => text.push(marked.0),
                        None => text.extend([mark, sign]),
                    },
                    None if layout == Layout::UsInternational && DEAD.contains(&sign) => dead = Some(sign),
                    None => text.push(sign),
                }
            }
            down = key;
        }
        assert_eq!((down, dead), (0, None), "every key is let go of");
        text
    }

    #[test]
    fn text_typed() {
        let every: String = (' '..='~').collect();
        for layout in [Layout::Us, Layout::UsInternational] {
            for text in ["Aap, noot; \"mies\" isn't 100% ~ ok?!", "boot  aAaa ''\"\"", every.as_str()] {
                assert_eq!(read(&type_text(text, layout), layout), text, "{layout:?}");
            }
            assert_eq!(
                read(&type_text("één \u{2018}deur\u{2019}\nzweeft\u{2026}", layout), layout).replace("een", "één"),
                "één 'deur' zweeft..."
            );
        }
        assert_eq!(read(&type_text("reëel café", Layout::Us), Layout::Us), "reeel cafe");
        assert_eq!(read(&type_text("reëel café", Layout::UsInternational), Layout::UsInternational), "reëel café");
        assert!(type_text("\u{1F600}", Layout::Us).is_empty());
    }

    #[test]
    fn single_keys() {
        let codes = |chord: Chord| press(chord).iter().map(|report| (report[0], report[2])).collect::<Vec<_>>();
        assert_eq!(codes(Key::Letter('b').into()), [(0, 0x05)]);
        assert_eq!([Key::Enter, Key::Escape, Key::Tab].map(|key| codes(key.into())[0].1), [ENTER, ESCAPE, TAB]);
        assert!(codes(Key::Letter('\u{1F600}').into()).is_empty() && codes(Chord::default()).is_empty());
        let chord = Chord::from(Key::Letter('k')).toggled(Modifier::Command);
        assert_eq!(codes(chord), [(0x08, 0), (0x08, 0x0E)], "the modifier goes down first");
    }

    #[test]
    fn chords_kept() {
        let base = Chord::default();
        let command = base.toggled(Modifier::Command);
        for (chord, name, text) in [
            (base, "", ""),
            (Key::Enter.into(), "Enter", "enter"),
            (command, "Cmd", "cmd"),
            (
                Chord { key: Some(Key::Letter('k')), ..command }.toggled(Modifier::Shift),
                "Cmd + Shift + K",
                "cmd shift k",
            ),
            (Chord { key: Some(Key::Letter(' ')), ..base }.toggled(Modifier::Option), "Option + Space", "option space"),
        ] {
            assert_eq!((chord.name().as_str(), chord.to_text().as_str()), (name, text));
            assert_eq!(Chord::parse(text), chord);
        }
        assert_eq!(command.toggled(Modifier::Command), base);
        assert_eq!(Chord::parse("hyper \u{1F600} enter\n"), Key::Enter.into());
    }

    #[test]
    fn report_map_items() {
        let (mut at, mut depth) = (0, 0);
        while at < REPORT_MAP.len() {
            depth += match REPORT_MAP[at] {
                0xA1 => 1,
                0xC0 => -1,
                _ => 0,
            };
            at += 1 + usize::from(REPORT_MAP[at] & 3);
        }
        assert_eq!((at, depth), (REPORT_MAP.len(), 0), "whole items, the collection closed");
    }
}
