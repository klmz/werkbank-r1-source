//! hyad's faces: letters of their own widths with soft edges, drawn by `scripts/drawtype.py`.

use crate::base::bytes::le32;
use alloc::vec::Vec;

const MAGIC: &[u8] = b"TYPE";
const HEAD: usize = 16;
const RECORD: usize = 12;
const STEP: usize = 16;
const LATIN: usize = 1 << u8::BITS;
// The covered share of a pixel, of 256ths, by its nibble.
const WEIGHTS: [u32; 16] = [0, 17, 34, 51, 68, 85, 102, 120, 137, 154, 171, 188, 205, 222, 239, 256];

pub(super) static TITLE: &[u8] = include_bytes!("../../assets/type/title.type");
pub(super) static FIGURE: &[u8] = include_bytes!("../../assets/type/figure.type");
pub(super) static NAME: &[u8] = include_bytes!("../../assets/type/name.type");
pub(super) static READ: &[u8] = include_bytes!("../../assets/type/read.type");
pub(super) static BODY: &[u8] = include_bytes!("../../assets/type/body.type");
pub(super) static STRONG: &[u8] = include_bytes!("../../assets/type/strong.type");
pub(super) static LABEL: &[u8] = include_bytes!("../../assets/type/label.type");

#[derive(Clone, Copy)]
pub(super) struct Letter {
    code: u32,
    offset: usize,
    pub(super) advance: i32,
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

#[derive(Clone)]
pub(super) struct Face {
    pub(super) height: u32,
    letters: Vec<Letter>,
    latin: [u16; LATIN],
    coverage: &'static [u8],
}

impl Face {
    pub(super) fn read(data: &'static [u8]) -> Option<Face> {
        let word = |at: usize| le32(data, at).map(|word| word as usize);
        let (height, count, length) = (word(4)?, word(8)?, word(12)?);
        let records = data.strip_prefix(MAGIC).and_then(|_| data.get(HEAD..HEAD + count * RECORD))?;
        let coverage = data.get(HEAD + records.len()..)?;
        let to_letter = |record: &[u8; RECORD]| {
            let [_, _, _, _, low, high, advance, left, top, width, height, _] = *record;
            Some(Letter {
                code: le32(record, 0)?,
                offset: usize::from(u16::from_le_bytes([low, high])) * STEP,
                advance: advance.into(),
                left: i32::from(left.cast_signed()),
                top: top.into(),
                width: width.into(),
                height: height.into(),
            })
        };
        let letters: Vec<Letter> = records.as_chunks::<RECORD>().0.iter().map(to_letter).collect::<Option<_>>()?;
        let is_whole = coverage.len() == length
            && letters.is_sorted_by_key(|letter| letter.code)
            && letters.iter().all(|letter| letter.offset + letter.bytes() <= length);
        let latin = core::array::from_fn(|code| {
            letters.binary_search_by_key(&(code as u32), |letter| letter.code).map_or(u16::MAX, |at| at as u16)
        });
        is_whole.then_some(Face { height: height as u32, letters, latin, coverage })
    }

    pub(super) fn letter(&self, character: char) -> Option<&Letter> {
        let code = u32::from(character);
        match self.latin.get(code as usize) {
            Some(at) => self.letters.get(usize::from(*at)),
            None => self.letters.binary_search_by_key(&code, |letter| letter.code).ok().map(|at| &self.letters[at]),
        }
    }

    // The covered shares of a letter's row from its pixel `from` on, of 256ths.
    pub(super) fn row(&self, letter: &Letter, row: i32, from: i32) -> impl Iterator<Item = u32> + '_ {
        let start = letter.offset + row as usize * letter.row_bytes();
        let bytes = &self.coverage[start..start + letter.row_bytes()];
        bytes
            .iter()
            .flat_map(|pair| [WEIGHTS[usize::from(pair >> 4)], WEIGHTS[usize::from(pair & 0xF)]])
            .skip(from as usize)
    }
}

impl Letter {
    const fn row_bytes(&self) -> usize {
        (self.width as usize).div_ceil(2)
    }

    const fn bytes(&self) -> usize {
        self.row_bytes() * self.height as usize
    }
}

/// How writing in capitals alone, as the interface's own words are kept, is set in a face.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Case {
    // As it is written.
    #[default]
    Written,
    // As a sentence is: small letters after the first, but for short forms and names.
    Sentence,
    // In capitals, whatever it was.
    Capitals,
}

// Words that are not set small, as they are kept and as they are set, a letter for a letter: short forms, units and names.
const FORMS: [(&str, &str); 52] = [
    ("AI", "AI"),
    ("ANTHROPIC", "Anthropic"),
    ("API", "API"),
    ("BLUETOOTH", "Bluetooth"),
    ("CLAUDE", "Claude"),
    ("CPU", "CPU"),
    ("DNS", "DNS"),
    ("GB", "GB"),
    ("GEMINI", "Gemini"),
    ("GHZ", "GHz"),
    ("GIB", "GiB"),
    ("GOOGLE", "Google"),
    ("GPS", "GPS"),
    ("GPU", "GPU"),
    ("HTTP", "HTTP"),
    ("HTTPS", "HTTPS"),
    ("HUE", "Hue"),
    ("IMEI", "IMEI"),
    ("IP", "IP"),
    ("KB", "kB"),
    ("KIB", "KiB"),
    ("LED", "LED"),
    ("LTE", "LTE"),
    ("MA", "mA"),
    ("MAH", "mAh"),
    ("MB", "MB"),
    ("MHZ", "MHz"),
    ("MIB", "MiB"),
    ("MINIEM", "Miniem"),
    ("MTU", "MTU"),
    ("MV", "mV"),
    ("NFC", "NFC"),
    ("OK", "OK"),
    ("PDF", "PDF"),
    ("PIN", "PIN"),
    ("POKEDEX", "Pokedex"),
    ("PUK", "PUK"),
    ("QR", "QR"),
    ("RABBIT", "Rabbit"),
    ("RAM", "RAM"),
    ("SIM", "SIM"),
    ("SMS", "SMS"),
    ("SOS", "SOS"),
    ("TLS", "TLS"),
    ("TV", "TV"),
    ("URL", "URL"),
    ("USB", "USB"),
    ("UTC", "UTC"),
    ("VPN", "VPN"),
    ("WERKBANK", "werkbank"),
    ("WIFI", "WiFi"),
    ("ZIP", "ZIP"),
];
const HOME_ASSISTANT: &str = "HOME ASSISTANT";
const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || !character.is_ascii()
}

fn first_word(text: &str) -> &str {
    &text[..text.find(|character| !is_word(character)).unwrap_or(text.len())]
}

// Whether a text begins as the device writes a day: with its name, or with its number and its month's.
fn is_day(text: &str) -> bool {
    let mut words = text.split(' ');
    let first = words.next().unwrap_or_default();
    let is_number = !first.is_empty() && first.bytes().all(|byte| byte.is_ascii_digit());
    DAYS.contains(&first) || is_number && words.next().is_some_and(|month| MONTHS.contains(&month))
}

// Whether a word is a month's name behind a day's number, whole or cut to its first three letters, as a day is written among other words.
fn is_month(before: &str, word: &str) -> bool {
    let is_name = word.len() == 3 && MONTHS.iter().any(|month| month.starts_with(word)) || MONTHS.contains(&word);
    is_name && is_counted(before)
}

fn is_counted(before: &str) -> bool {
    before.strip_suffix(' ').is_some_and(|before| before.ends_with(|character: char| character.is_ascii_digit()))
}

// Whether a writing is in capitals alone, but for the months of the days in it.
fn is_shouted(text: &str) -> bool {
    let mut at = 0;
    let has_small = text.split(|character| !is_word(character)).any(|word| {
        let before = &text[..at];
        // What stands between words is a byte long.
        at += word.len() + 1;
        word.contains(char::is_lowercase) && !is_month(before, word)
    });
    !has_small && text.chars().filter(|character| character.is_uppercase()).nth(1).is_some()
}

#[derive(Clone, Copy)]
enum Word {
    // As it is written.
    Kept,
    // Small, its first letter a capital or not.
    Small(bool),
    // As the form at that place of `FORMS`, from its first byte on.
    Form(usize, usize),
}

// A writing's characters as a face sets them, one for each.
#[derive(Clone)]
pub(super) struct Cased<'a> {
    text: &'a str,
    at: usize,
    case: Case,
    is_day: bool,
    is_inside: bool,
    word: Word,
}

impl<'a> Cased<'a> {
    pub(super) fn new(text: &'a str, case: Case) -> Cased<'a> {
        let is_day = case == Case::Sentence && is_day(text);
        let case = if case == Case::Sentence && !is_day && !is_shouted(text) { Case::Written } else { case };
        Cased { text, at: 0, case, is_day, is_inside: false, word: Word::Kept }
    }

    // How the word at `at` is set.
    fn read_word(&self) -> Word {
        let word = first_word(&self.text[self.at..]);
        if self.is_day {
            return if DAYS.contains(&word) || MONTHS.contains(&word) { Word::Small(true) } else { Word::Kept };
        }
        if let Ok(form) = FORMS.binary_search_by_key(&word, |form| form.0) {
            return Word::Form(form, self.at);
        }
        let before = &self.text[..self.at];
        if is_month(before, word) {
            return Word::Small(true);
        }
        if word == "S" && is_counted(before) {
            return Word::Small(false);
        }
        let is_letter = word.chars().nth(1).is_none() && word != "A";
        if is_letter || word.bytes().any(|byte| byte.is_ascii_digit()) {
            return Word::Kept;
        }
        let is_name = matches!(word, "HOME" | "ASSISTANT") && self.text.contains(HOME_ASSISTANT);
        Word::Small(is_name || !before.contains(is_word))
    }
}

impl Iterator for Cased<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        let character = self.text[self.at..].chars().next()?;
        let set = match self.case {
            Case::Written => character,
            Case::Capitals => character.to_uppercase().next().filter(|_| character != 'ß').unwrap_or(character),
            Case::Sentence => {
                let is_first = is_word(character) && !self.is_inside;
                if is_first && !self.text[..self.at].ends_with('\'') {
                    self.word = self.read_word();
                } else if is_first {
                    self.word = Word::Small(false);
                }
                self.is_inside = is_word(character);
                match self.word {
                    Word::Small(true) if is_first => character.to_uppercase().next().unwrap_or(character),
                    Word::Small(_) => character.to_lowercase().next().unwrap_or(character),
                    Word::Form(form, start) if self.is_inside => {
                        FORMS[form].1.as_bytes().get(self.at - start).map_or(character, |byte| char::from(*byte))
                    }
                    Word::Kept | Word::Form(..) => character,
                }
            }
        };
        self.at += character.len_utf8();
        Some(set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    #[test]
    fn embedded_faces() {
        for (data, height) in [(TITLE, 42), (FIGURE, 64), (NAME, 32), (BODY, 24), (STRONG, 24), (LABEL, 24)] {
            let face = Face::read(data).unwrap();
            assert_eq!(face.height, height);
            for character in (' '..='~').filter(|character| *character != ' ') {
                let letter = face.letter(character).unwrap();
                let covered = (0..letter.height).flat_map(|row| face.row(letter, row, 0)).max();
                assert!(covered > Some(200) && letter.top + letter.height <= height as i32, "{character}");
            }
            assert!(face.letter(' ').is_some_and(|space| space.advance > 0 && space.width == 0));
            assert!(face.letter('\u{4E2D}').is_none());
        }
        assert!(Face::read(b"TYPE").is_none() && Face::read(&BODY[..400]).is_none() && Face::read(b"").is_none());
        for data in [TITLE, FIGURE] {
            let face = Face::read(data).unwrap();
            assert!(('0'..='9').all(|digit| face.letter(digit).unwrap().advance == face.letter('0').unwrap().advance));
        }
    }

    #[test]
    fn writing_set_by_its_case() {
        assert!(FORMS.is_sorted_by_key(|form| form.0));
        assert!(FORMS.iter().all(|(kept, set)| set.is_ascii() && kept.eq_ignore_ascii_case(set)));
        let set = |text: &str, case: Case| Cased::new(text, case).collect::<String>();
        for (text, sentence) in [
            ("HOLD TO TALK", "Hold to talk"),
            ("SIM PIN NEEDED, 3 LEFT", "SIM PIN needed, 3 left"),
            ("SCAN A QR CODE", "Scan a QR code"),
            ("A TOKEN IS MISSING", "A token is missing"),
            ("NO CLAUDE KEY", "No Claude key"),
            ("WERKBANK", "werkbank"),
            ("ON WERKBANK'S PAGE", "On werkbank's page"),
            ("60.0 MAH, 3 GIB", "60.0 mAh, 3 GiB"),
            ("thursday 8 october 2026", "Thursday 8 October 2026"),
            ("12 october 2026 19:03", "12 October 2026 19:03"),
            ("tea in may", "tea in may"),
            ("INCOMING VIDEO, DECLINED, 7 oct 21:03", "Incoming video, declined, 7 Oct 21:03"),
            ("YES, see you 7 oct", "YES, see you 7 oct"),
            ("30 S BETWEEN REPLIES", "30 s between replies"),
            ("S FERN", "S fern"),
            ("OPEN HOME ASSISTANT", "Open Home Assistant"),
            ("GO HOME", "Go home"),
            ("70%, SOUNDS 40%", "70%, sounds 40%"),
            ("C AMBER", "C amber"),
            ("KPN12AB", "KPN12AB"),
            ("Upstairs", "Upstairs"),
            ("ÜBER UNS", "Über uns"),
            ("R1", "R1"),
            ("X", "X"),
            ("", ""),
        ] {
            assert_eq!(set(text, Case::Sentence), sentence);
            assert_eq!(set(text, Case::Sentence).chars().count(), text.chars().count());
            assert_eq!(set(text, Case::Written), text);
        }
        assert_eq!(set("Request 47, groß", Case::Capitals), "REQUEST 47, GROß");
    }
}
