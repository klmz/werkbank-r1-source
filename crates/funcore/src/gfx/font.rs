use super::face::{self, Case, Cased, Face};
use super::glyph::{self, Glyph};
use super::key::Key;
use super::{Lettering, Rect};
use crate::base::bytes::le32;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;

const MAGIC: [u8; 4] = [0x72, 0xB5, 0x4A, 0x86];
const FLAG_HAS_UNICODE_TABLE: u32 = 1;
const TABLE_END: u8 = 0xFF;
const TABLE_SEQUENCE: u8 = 0xFE;
const FALLBACK: char = '?';
pub(crate) const LEAN: i32 = 6;
const QUOTE_SUBSTITUTES: [(char, char); 4] =
    [('\u{201E}', '"'), ('\u{201F}', '"'), ('\u{201A}', '\''), ('\u{201B}', '\'')];
const LATIN: usize = 1 << u8::BITS;

static SPLINE_12X24: &[u8] = include_bytes!("../../assets/spline/spline-12x24.psfu");
static SPLINE_16X32: &[u8] = include_bytes!("../../assets/spline/spline-16x32.psfu");

#[derive(Debug, PartialEq, Eq)]
enum Error {
    NotPsf2,
    Truncated,
    TooWide,
    Shapeless,
}

// The lit pixels of a glyph's row in a cell that wide, the leftmost highest.
#[inline(always)]
pub(crate) fn row_bits(bits: &[u8], cell: i32) -> u64 {
    let lit = bits
        .iter()
        .take(size_of::<u64>())
        .enumerate()
        .fold(0u64, |lit, (at, byte)| lit | u64::from(*byte) << (u64::BITS as usize - 8 * (at + 1)));
    lit & !(u64::MAX >> cell)
}

// Each run of lit pixels of such a row, by its first and its length, from the left.
#[inline(always)]
pub(crate) fn runs(mut lit: u64) -> impl Iterator<Item = (u32, u32)> {
    core::iter::from_fn(move || {
        let first = lit.leading_zeros();
        (lit != 0).then(|| {
            let run = (!(lit << first)).leading_zeros();
            lit &= u64::MAX.checked_shr(first + run).unwrap_or(0);
            (first, run)
        })
    })
}

#[derive(Clone)]
pub(crate) struct Font {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) row_bytes: usize,
    glyph_bytes: usize,
    glyphs: &'static [u8],
    map: BTreeMap<char, u32>,
    latin: [u32; LATIN],
    pub(crate) id: u64,
    pub(super) set: Option<Set>,
}

// The faces a font's letters are drawn in, in place of its own: a strong letter's, those of letters grown twice as large where they have one, the room a letter takes on average, and how capitals are set.
#[derive(Clone)]
pub(super) struct Set {
    pub(super) plain: Arc<Face>,
    strong: Option<Arc<Face>>,
    grown: Option<Arc<Face>>,
    cell: i32,
    case: Case,
}

impl Set {
    // The face letters of that scale are drawn in; none where they are grown from the font's own.
    pub(super) fn face(&self, scale: i32, is_strong: bool) -> Option<&Face> {
        match (scale, is_strong) {
            (GROWN, _) => self.grown.as_deref(),
            (1, true) => self.strong.as_deref().or(Some(&self.plain)),
            (1, false) => Some(&self.plain),
            _ => None,
        }
    }
}

const GROWN: i32 = 2;

/// The writings of hyad's theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Writing {
    Title,
    Name,
    // The regular one as large as names, for what is read at length.
    Read,
    Body,
    Label,
}

impl Font {
    fn from_psf2(data: &'static [u8]) -> Result<Font, Error> {
        if data.get(..MAGIC.len()) != Some(&MAGIC[..]) {
            return Err(Error::NotPsf2);
        }
        let field = |at: usize| le32(data, at * 4).ok_or(Error::Truncated);
        let (header_size, flags, count) = (field(2)?, field(3)?, field(4)?);
        let (glyph_bytes, height, width) = (field(5)?, field(6)?, field(7)?);
        if width >= u64::BITS {
            return Err(Error::TooWide);
        }
        let glyph_bytes = glyph_bytes as usize;
        if width == 0 || height == 0 || glyph_bytes < (width as usize).div_ceil(8) * height as usize {
            return Err(Error::Shapeless);
        }
        let table_start = header_size as usize + count as usize * glyph_bytes;
        let glyphs = data.get(header_size as usize..table_start).ok_or(Error::Truncated)?;

        let mut map = BTreeMap::new();
        if flags & FLAG_HAS_UNICODE_TABLE != 0 {
            let table = &data[table_start..];
            for (glyph, entry) in table.split(|&byte| byte == TABLE_END).take(count as usize).enumerate() {
                let singles = entry.split(|&byte| byte == TABLE_SEQUENCE).next().unwrap_or(&[]);
                for character in core::str::from_utf8(singles).unwrap_or("").chars() {
                    map.entry(character).or_insert(glyph as u32);
                }
            }
        } else {
            map.extend((0..count).filter_map(|index| Some((char::from_u32(index)?, index))));
        }

        let mut font = Font {
            width,
            height,
            row_bytes: (width as usize).div_ceil(8),
            glyph_bytes,
            glyphs,
            map,
            latin: [0; LATIN],
            id: Key::default().bytes(data).value(),
            set: None,
        };
        font.latin = core::array::from_fn(|code| font.index(char::from(code as u8)));
        Ok(font)
    }

    fn substitute(&self, character: char) -> Option<char> {
        QUOTE_SUBSTITUTES
            .iter()
            .find(|(missing, _)| *missing == character)
            .map(|(_, plain)| *plain)
            .filter(|_| !self.has(character))
    }

    pub(super) fn ink_top(&self, characters: &str) -> u32 {
        let first = |character: char| {
            self.glyph(character).chunks(self.row_bytes.max(1)).position(|row| row.iter().any(|&bits| bits != 0))
        };
        characters.chars().filter_map(first).min().map_or(self.height, |row| row as u32)
    }

    /// The font with its letters drawn in hyad's faces, the interface's own words set as they are written there where `is_worded`.
    pub(crate) fn in_faces(&self, writing: Writing, is_worded: bool) -> Font {
        let read = |data| Arc::new(Face::read(data).expect("embedded face is valid"));
        let (plain, strong, grown, cell) = match writing {
            Writing::Title => (face::TITLE, None, Some(face::FIGURE), 18),
            Writing::Name => (face::NAME, None, Some(face::FIGURE), 12),
            Writing::Read => (face::READ, None, None, 12),
            Writing::Body => (face::BODY, Some(face::STRONG), None, 10),
            Writing::Label => (face::LABEL, None, None, 12),
        };
        let case = match writing {
            Writing::Label => Case::Capitals,
            _ if is_worded => Case::Sentence,
            _ => Case::Written,
        };
        let plain = read(plain);
        let id = Key::default().word(self.id).word(writing as u64).word(case as u64).value();
        let set = Set { strong: strong.map(read), grown: grown.map(read), cell, case, plain };
        Font { height: set.plain.height, id, set: Some(set), ..self.clone() }
    }

    // A text's characters as they are drawn.
    pub(super) fn letters<'a>(&self, text: &'a str) -> Cased<'a> {
        Cased::new(text, self.set.as_ref().map_or(Case::Written, |set| set.case))
    }

    // The width of what is drawn at that scale, before its scale where it is grown from the font's own letters.
    pub(super) fn advance(&self, (glyph, character): (Glyph, char), scale: i32, is_strong: bool) -> i32 {
        let face = self.set.as_ref().and_then(|set| set.face(scale, is_strong)).filter(|_| glyph == Glyph::Letter);
        let cells = glyph.cells() as i32 * self.width as i32 * scale;
        face.and_then(|face| face.letter(character)).map_or(cells, |letter| letter.advance)
    }

    pub(crate) fn text_width(&self, text: &str) -> i32 {
        self.width_at(text, 1)
    }

    /// The width of a text whose letters are grown that many times.
    pub(crate) fn width_at(&self, text: &str, scale: i32) -> i32 {
        self.width_of(text, scale, false)
    }

    // The height of a letter of the font's own.
    pub(super) const fn own_height(&self) -> i32 {
        (self.glyph_bytes / self.row_bytes) as i32
    }

    /// Whether its letters mix with what they stand on.
    pub(super) const fn has_soft_edges(&self) -> bool {
        self.set.is_some()
    }

    // What a text's letters may light: a face's reach a little past the widths they take.
    pub(super) const fn ink_box(&self, area: Rect) -> Rect {
        let reach = if self.set.is_some() { self.height as i32 / 4 } else { 0 };
        Rect::new(area.x - reach, area.y, area.w + 2 * reach, area.h)
    }

    /// How far in a line stands by that many cells: as far as the mark and the space before it take.
    pub(crate) fn indent(&self, cells: usize) -> i32 {
        let cell = self.set.as_ref().map_or(self.width as i32, |set| set.cell * 3 / 5);
        cells as i32 * cell
    }

    /// The width of a text in a lettering.
    pub(crate) fn lettered_width(&self, text: &str, lettering: Lettering) -> i32 {
        self.width_of(text, 1, lettering.is_strong)
    }

    pub(super) fn width_of(&self, text: &str, scale: i32, is_strong: bool) -> i32 {
        if self.set.is_none() {
            return glyph::cells_of(text) as i32 * self.width as i32 * scale;
        }
        glyph::glyphs(self.letters(text))
            .map(|(glyph, letter, _)| self.advance((glyph, letter), scale, is_strong))
            .sum()
    }

    // The cells a room of that many pixels holds.
    pub(crate) fn cells(&self, room: i32) -> usize {
        // A line in a face keeps a letter's room, as its letters may be wider than most.
        let (cell, spare) = self.set.as_ref().map_or((self.width as i32, 0), |set| (set.cell, set.cell));
        ((room - spare) / cell.max(1)).max(0) as usize
    }

    pub(crate) fn has(&self, character: char) -> bool {
        self.map.contains_key(&character)
    }

    pub(crate) fn can_draw(&self, character: char) -> bool {
        self.has(character) || self.substitute(character).is_some_and(|plain| self.has(plain))
    }

    fn index(&self, character: char) -> u32 {
        self.map
            .get(&character)
            .or_else(|| self.substitute(character).and_then(|plain| self.map.get(&plain)))
            .or_else(|| self.map.get(&FALLBACK))
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn glyph(&self, character: char) -> &[u8] {
        let index = self.latin.get(character as usize).copied().unwrap_or_else(|| self.index(character)) as usize;
        &self.glyphs[index * self.glyph_bytes..(index + 1) * self.glyph_bytes]
    }
}

pub(crate) fn spline_12x24() -> Font {
    Font::from_psf2(SPLINE_12X24).expect("embedded font is valid")
}

pub(crate) fn spline_16x32() -> Font {
    Font::from_psf2(SPLINE_16X32).expect("embedded font is valid")
}

/// Every character the embedded faces have a letter of their own for, which the tool that writes Unifont's drawings and the emoji leaves to them.
pub fn face_characters() -> impl Iterator<Item = char> {
    [spline_12x24(), spline_16x32()].into_iter().flat_map(|font| font.map.into_keys())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_fonts_cover_ascii_and_german() {
        for (font, width, height) in [(spline_12x24(), 12, 24), (spline_16x32(), 16, 32)] {
            assert_eq!((font.width, font.height), (width, height));
            assert_eq!(font.glyph('A').len(), font.row_bytes * height as usize);
            for character in (' '..='~').chain("äöüÄÖÜß".chars()) {
                assert!(font.has(character), "missing {character:?}");
            }
            assert_ne!(font.glyph('A'), font.glyph('B'));
            assert!(font.glyph(' ').iter().all(|&byte| byte == 0));
        }
    }

    #[test]
    fn ink_top_rows() {
        let (large, small) = (spline_16x32(), spline_12x24());
        assert_eq!(large.ink_top("0123456789:"), 5, "the digits of the clock begin five rows down their cell");
        assert_eq!((large.ink_top(" "), large.ink_top("")), (32, 32), "nothing lit, nothing above it");
        assert!(small.ink_top("y") > small.ink_top("d") && small.ink_top(":0") == small.ink_top("0"));
    }

    #[test]
    fn text_widths() {
        let (small, large) = (spline_12x24(), spline_16x32());
        assert_eq!((small.text_width("ab"), large.text_width("ab"), small.text_width("")), (24, 32, 0));
        assert_eq!(
            small.text_width("a\u{1F600}\u{200B}\u{4E2D}"),
            5 * 12,
            "a letter takes a cell, an emoji and a wide drawing two each, what is drawn as nothing none"
        );
    }

    #[test]
    fn latin_table_matches_file() {
        for font in [spline_12x24(), spline_16x32()] {
            for character in (0..=u8::MAX).map(char::from) {
                let index = font.index(character) as usize;
                let glyph = &font.glyphs[index * font.glyph_bytes..][..font.glyph_bytes];
                assert_eq!(font.glyph(character), glyph, "{character:?}");
            }
            let missing = (0..=u8::MAX).map(char::from).find(|character| !font.has(*character));
            let missing = missing.expect("one the file lacks");
            assert_eq!(font.glyph(missing), font.glyph('?'), "{missing:?}, which the file lacks, as `?`");
        }
    }

    #[test]
    fn missing_quote_substituted() {
        for font in [spline_12x24(), spline_16x32()] {
            for (missing, plain) in [('\u{201E}', '"'), ('\u{201F}', '"'), ('\u{201A}', '\''), ('\u{201B}', '\'')] {
                assert!(!font.has(missing) && font.can_draw(missing), "{missing:?} is none of the file's, and drawn");
                assert_eq!(font.glyph(missing), font.glyph(plain), "{missing:?} as {plain:?}");
            }
            for own in ['\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}'] {
                assert!(font.has(own) && font.glyph(own) != font.glyph('?'), "{own:?} is the file's own");
            }
            assert!(
                !font.can_draw('\u{1F407}') && font.glyph('\u{1F407}') == font.glyph('?'),
                "anything else the font lacks is no quotation mark, and drawn as `?`"
            );
        }
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(Font::from_psf2(b"nope").err(), Some(Error::NotPsf2));
        assert_eq!(Font::from_psf2(&MAGIC).err(), Some(Error::Truncated));
        let one = |bytes: u32, height: u32, width: u32| -> &'static [u8] {
            let header = [u32::from_le_bytes(MAGIC), 0, 32, 0, 1, bytes, height, width];
            header.iter().flat_map(|field| field.to_le_bytes()).chain([0; 8]).collect::<alloc::vec::Vec<u8>>().leak()
        };
        assert_eq!(
            Font::from_psf2(one(8, 1, 64)).err(),
            Some(Error::TooWide),
            "a strong letter's column would not fit"
        );
        for (bytes, height, width, what) in
            [(8, 1, 0, "no width"), (8, 0, 8, "no height"), (1, 1, 12, "fewer bytes than its rows")]
        {
            assert_eq!(Font::from_psf2(one(bytes, height, width)).err(), Some(Error::Shapeless), "a letter of {what}");
        }
    }
}
