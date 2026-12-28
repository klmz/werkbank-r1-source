//! Palettes and their colour roles.

use super::measures::{PHI, PHI2, PHI3};
use crate::base::pixel::Color;

const WHOLE: u32 = 1000;
const DIM: u32 = (WHOLE as f32 / PHI + 0.5) as u32;
const FAINT: u32 = (WHOLE as f32 / PHI2 + 0.5) as u32;
const SURFACE: u32 = (WHOLE as f32 / (PHI2 * PHI3) + 0.5) as u32;
const CONTENT_SURFACE: u32 = (WHOLE as f32 / (PHI2 * PHI2) + 0.5) as u32;
const GROUND: Color = Color(0x00_0000);
const SAVED_GREEN: Color = Color(0x55_9A00);
const ALERT_RED: Color = Color(0xFF_4300);
// A camera reads dark on light, whatever the palette.
pub(crate) const CODE_LIGHT: Color = Color(0xFF_FFFF);

/// The three base colours of a palette.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Palette {
    interface: Color,
    content: Color,
    mark: Color,
    tones: Tones,
}

// What a palette draws beside its base colours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tones {
    // Its base colours weakened toward black.
    Weakened,
    // Colours of its own.
    Own {
        background: Color,
        dim: Color,
        rule: Color,
        neatline: Color,
        raised: Color,
        surface: Color,
        glow: Color,
        saved: Color,
        alert: Color,
    },
}

const fn palette(interface: u32, content: u32, mark: u32) -> Palette {
    Palette { interface: Color(interface), content: Color(content), mark: Color(mark), tones: Tones::Weakened }
}

// werkbank's night, by the tokens of its `static/ui.css`: starlight on the sky, class A for what is chosen, class K for the mark.
const WERKBANK: Palette = Palette {
    interface: Color(0xEC_E7DD),
    content: Color(0xEC_E7DD),
    mark: Color(0xF2_A660),
    tones: Tones::Own {
        background: Color(0x0A_0E13),
        dim: Color(0xA3_AEBB),
        rule: Color(0x66_788C),
        neatline: Color(0x27_323F),
        raised: Color(0x10_161D),
        surface: Color(0x18_212B),
        glow: Color(0xBD_D1FF),
        saved: Color(0xF1_E1B0),
        alert: Color(0xF4_806C),
    },
};

/// Where werkbank's own colours stand among the palettes.
pub(crate) const WERKBANK_COLOURS: usize = 20;

/// Palettes in menu order, A to U.
pub const PALETTES: [Palette; 21] = [
    palette(0xD4_B997, 0xF2_E8D7, 0xC0_7851),
    palette(0xAF_BFD5, 0xE4_EAF1, 0x6D_9DCE),
    palette(0xFF_E47A, 0xFF_B000, 0xF0_6A00),
    palette(0xBE_BEBE, 0xE8_E8E8, 0xFC_A942),
    palette(0xF8_B478, 0xF5_EAD9, 0xAE_7EE2),
    palette(0xFF_7A2E, 0xFF_D0B0, 0xC2_5B20),
    palette(0xFE_D8C7, 0xFE_B0A6, 0xD6_6778),
    palette(0xF5_86A7, 0xFE_DCE1, 0xC7_5783),
    palette(0xFC_D7F8, 0xEC_AFEF, 0xBF_6DCC),
    palette(0xB6_96F7, 0xEA_E1FE, 0x8E_68DC),
    palette(0x6B_B9F8, 0xD8_EDFC, 0x40_87DE),
    palette(0xC2_F2FA, 0x7A_DFF7, 0x26_A7D0),
    palette(0x52_CEC4, 0xD0_F2EF, 0x14_9D99),
    palette(0x8C_E6C4, 0xD8_EEF4, 0xAB_8BE3),
    palette(0xB8_FACE, 0x72_F08B, 0x08_BA87),
    palette(0xB4_C786, 0xEC_EBD1, 0xCE_9B2B),
    palette(0xE0_E0DB, 0xFF_FFFF, 0xFF_4F00),
    palette(0x5C_9DFF, 0xF4_F4F0, 0xFF_5A1F),
    palette(0x3F_D67E, 0xF2_F5EE, 0xFF_C21F),
    palette(0xFF_6A2B, 0xFF_F1E8, 0x5C_B0FF),
    WERKBANK,
];
/// The default palette: C.
pub const STANDARD: usize = 2;
const FIRST_LETTER: u8 = b'A';

const fn valid_index(index: usize) -> usize {
    if index < PALETTES.len() { index } else { STANDARD }
}

pub(crate) fn letter(index: usize) -> char {
    char::from(FIRST_LETTER + valid_index(index) as u8)
}

pub(crate) fn parse_letter(word: &str) -> Option<usize> {
    let &[byte] = word.as_bytes() else {
        return None;
    };
    let index = usize::from(byte.wrapping_sub(FIRST_LETTER));
    (index < PALETTES.len()).then_some(index)
}

const fn weaken(colour: Color, share: u32) -> Color {
    GROUND.toward(colour, share, WHOLE)
}

/// The colour roles of screens and pages.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Roles {
    pub background: Color,
    pub text: Color,
    pub(crate) text_dim: Color,
    pub(crate) rule: Color,
    pub(crate) glow: Color,
    pub robot: Color,
    pub(crate) content: Color,
    pub(crate) content_dim: Color,
    pub(crate) mark: Color,
    pub(crate) saved: Color,
    pub(crate) alert: Color,
    neatline: Color,
    raised: Color,
    surface: Color,
    content_surface: Color,
}

impl Roles {
    /// The roles of a palette.
    pub const fn of(palette: &Palette) -> Roles {
        let weakened = Roles {
            background: GROUND,
            text: palette.interface,
            text_dim: weaken(palette.interface, DIM),
            rule: weaken(palette.interface, FAINT),
            glow: palette.interface,
            robot: palette.mark,
            content: palette.content,
            content_dim: weaken(palette.content, DIM),
            mark: palette.mark,
            saved: SAVED_GREEN,
            alert: ALERT_RED,
            neatline: weaken(palette.interface, FAINT),
            raised: weaken(palette.interface, SURFACE),
            surface: weaken(palette.interface, SURFACE),
            content_surface: weaken(palette.content, CONTENT_SURFACE),
        };
        match palette.tones {
            Tones::Weakened => weakened,
            Tones::Own { background, dim, rule, neatline, raised, surface, glow, saved, alert } => Roles {
                background,
                text_dim: dim,
                rule,
                glow,
                content_dim: dim,
                saved,
                alert,
                neatline,
                raised,
                surface,
                content_surface: surface,
                ..weakened
            },
        }
    }

    /// The roles of the palette at an index.
    pub const fn at(index: usize) -> Roles {
        Roles::of(&PALETTES[valid_index(index)])
    }

    // The line between lists' lines and about a plate.
    pub(crate) const fn neatline(&self) -> Color {
        self.neatline
    }

    // The ground of a plate.
    pub(crate) const fn raised(&self) -> Color {
        self.raised
    }

    pub(crate) const fn surface(&self) -> Color {
        self.surface
    }

    pub(crate) const fn content_surface(&self) -> Color {
        self.content_surface
    }

    pub(crate) const fn swatches(&self) -> [Color; 3] {
        [self.text, self.content, self.mark]
    }
}

impl Default for Roles {
    fn default() -> Roles {
        Roles::at(STANDARD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_letters() {
        assert_eq!((letter(0), letter(20), letter(99)), ('A', 'U', 'C'));
        assert_eq!(
            (parse_letter("A"), parse_letter("U"), parse_letter("V"), parse_letter("AB")),
            (Some(0), Some(20), None, None)
        );
        assert_eq!(Roles::at(99), Roles::of(&PALETTES[STANDARD]));
    }
}
