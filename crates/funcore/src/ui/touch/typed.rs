use super::act::Act;
use super::home::{CHOSEN_ICON, SCAN_ICON};
use super::key_of;
use super::page::{GAP, Look, MARGIN, Page, Size, Stack, Tone};
use crate::domain::scene::Scan;
use crate::gfx::Rect;
use crate::gfx::font::Font;
use crate::ui::Ui;
use crate::ui::screen::Screen;
use crate::ui::screen::keying::Step;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const SHOWN_ICON: &str = icon!("visibility");
const HIDDEN_ICON: &str = icon!("visibility_off");
const ERASE_ICON: &str = icon!("backspace");
pub(super) const ICONS: [&str; 3] = [SHOWN_ICON, HIDDEN_ICON, ERASE_ICON];
/// The most characters a card's value holds.
pub(super) const MOST_TYPED: usize = 200;
const LINE: i32 = 34;
const DOT: char = '\u{2022}';
// The scan's picture, under the page's name.
pub(in crate::ui) const CAMERA: Rect = Rect::new(40, 92, 400, 400);

// What is typed on lines of that width, broken after a word where one ends on it.
fn to_lines(font: &Font, text: &str, width: i32) -> Vec<String> {
    let mut lines = Vec::from([String::new()]);
    for letter in text.chars() {
        let line = lines.last_mut().expect("there is always a line");
        line.push(letter);
        if font.text_width(line) > width && line.chars().count() > 1 {
            let end = line.trim_end_matches(|letter: char| !letter.is_whitespace()).len();
            let at = if end == 0 || end == line.len() { line.len() - letter.len_utf8() } else { end };
            let rest = line.split_off(at);
            lines.push(rest);
        }
    }
    lines
}

impl Ui {
    pub(super) fn typed_height(&self, text: &str, width: i32, most: usize) -> i32 {
        to_lines(&self.ruler.reading, text, width - 36).len().min(most) as i32 * LINE + 26
    }

    // The field of what is typed, with its caret, or in its place the word for what goes there.
    pub(super) fn add_typed(&self, stack: &mut Stack<'_>, area: Rect, (text, hint): (&str, &str), most: usize) {
        let roles = self.roles;
        stack.plate(area, roles.surface(), None);
        let font = &self.ruler.reading;
        let lines = to_lines(font, text, area.w - 36);
        let first = lines.len().saturating_sub(most);
        let (left, top) = (area.x + 16, area.y + 13);
        for (at, line) in lines[first..].iter().enumerate() {
            stack.line((left, top + at as i32 * LINE), area.w, Size::Read, line, roles.text);
        }
        if text.is_empty() {
            stack.line((left + 8, top), area.w - 40, Size::Read, hint, roles.text_dim);
        }
        let last = lines.last().map_or("", String::as_str);
        let caret = Rect::new(left + font.text_width(last) + 2, top + (lines.len() - first - 1) as i32 * LINE, 2, 30);
        stack.add(caret, Look::Plate { colour: roles.glow, radius: 0 }, None);
    }

    // A network's password, or Home Assistant's address.
    pub(super) fn typed_page(&self) -> Page {
        const LINES: usize = 5;
        let is_password = self.screen == Some(Screen::Keyboard);
        let keys = if is_password { &self.networks.keyboard } else { &self.house.keys };
        let mut stack = self.to_stack(12);
        let (title, word) = if is_password {
            (self.networks.name.as_str(), "Password")
        } else {
            ("Home Assistant", "The address, with https:// or http:// in front")
        };
        stack.text(Size::Small, word, self.roles.text_dim);
        stack.y += 4;
        let is_hidden = is_password && !self.networks.is_shown;
        let text = if is_hidden { keys.text().chars().map(|_| DOT).collect() } else { String::from(keys.text()) };
        let width = if is_password { stack.width - 82 } else { stack.width };
        let height = self.typed_height(&text, width, LINES);
        let field = Rect::new(MARGIN, stack.y, width, height);
        self.add_typed(&mut stack, field, (&text, ""), LINES);
        if is_password {
            let eye = Rect::new(MARGIN + width + GAP, stack.y, 72, 60);
            let icon = if is_hidden { SHOWN_ICON } else { HIDDEN_ICON };
            stack.button_at(eye, (Some(icon), ""), Tone::Plain, Some(Act::Eye));
        }
        stack.y += height + GAP;
        let done = if is_password { "Connect" } else { "Save" };
        stack.button((None, done), Tone::Strong, keys.is_valid().then_some(Act::Done));
        let foot = (keys.top(), self.to_stack(0));
        self.to_page(key_of("typed", &[title]), (title, true), stack, Some(foot))
    }

    // The keys of a PIN: werkbank's, which goes as its last digit is typed, or the SIM's.
    pub(super) fn pin_page(&self) -> Page {
        const DIGITS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "x"];
        const DOTS: i32 = 30;
        let is_desk = self.screen == Some(Screen::DeskPin);
        let (keys, title) = if is_desk { (&self.desk.keys, "Approve") } else { (&self.pin.keys, "SIM card") };
        let (typed, roles) = (keys.text().chars().count() as i32, self.roles);
        let mut stack = self.to_stack(4);
        let words = if is_desk { format!("Your PIN for proposal {}", self.desk.book.title()) } else { "The SIM's PIN".into() };
        stack.centred(Rect::new(MARGIN, 4, stack.width, 28), Size::Strong, &words, roles.text);
        let count = if is_desk { crate::domain::desk::PIN_DIGITS as i32 } else { typed.max(4) };
        let left = (self.ruler.width - count * DOTS) / 2;
        for at in 0..count {
            let colour = if at < typed { roles.glow } else { roles.neatline() };
            let area = Rect::new(left + at * DOTS + 7, 50, 16, 16);
            stack.add(area, Look::Plate { colour, radius: 8 }, None);
        }
        let (wide, high) = ((stack.width - 2 * GAP) / 3, 104);
        for (at, word) in DIGITS.into_iter().enumerate() {
            let (column, line) = (at as i32 % 3, at as i32 / 3);
            let area = Rect::new(MARGIN + column * (wide + GAP), 88 + line * (high + GAP), wide, high);
            match word.chars().next() {
                Some('x') => stack.button_at(area, (Some(ERASE_ICON), ""), Tone::Plain, Some(Act::Erase)),
                Some(digit) => {
                    stack.plate(area, roles.surface(), Some(Act::Digit(digit)));
                    stack.centred(area, Size::Title, word, roles.text);
                }
                None if is_desk => {}
                None => stack.button_at(area, (None, "OK"), Tone::Strong, keys.is_valid().then_some(Act::Done)),
            }
        }
        stack.y = 88 + 4 * (high + GAP) - GAP;
        self.to_page(key_of("pin", &[title]), (title, true), stack, None)
    }

    pub(super) fn scan_page(&self) -> Page {
        let (subject, roles) = (self.keying.subject, self.roles);
        let (title, hint) = match subject {
            Scan::Key => ("Key", "Point it at the code of a Claude or Gemini key"),
            Scan::House => ("Home Assistant", "Point it at the code of the token or the address"),
            Scan::Desk => ("Werkbank", "Point it at the code on werkbank's R1 page"),
            Scan::Tunnel => ("Tunnel", "Point it at the code of the tunnel's config"),
        };
        let mut stack = self.to_stack(0);
        if self.keying.step == Step::Done {
            let words = match subject {
                Scan::House => self.house_need(),
                Scan::Desk => self.desk_need(),
                Scan::Key | Scan::Tunnel => self.key_need(),
            };
            stack.notice(CHOSEN_ICON, "Got it", &to_phrase(words));
            let needs_more = match subject {
                Scan::House => !self.is_house_ready(),
                Scan::Key => self.missing_key().is_some(),
                Scan::Desk | Scan::Tunnel => false,
            };
            if needs_more {
                stack.button((Some(SCAN_ICON), "Scan the next code"), Tone::Strong, Some(Act::Scan(subject)));
            }
            let tone = if needs_more { Tone::Plain } else { Tone::Strong };
            stack.button((None, "Done"), tone, Some(Act::Back));
            return self.to_page(key_of("scan", &["done"]), (title, true), stack, None);
        }
        let area = Rect { y: CAMERA.y - super::HEAD, ..CAMERA };
        stack.add(area, Look::Camera, None);
        stack.y = area.y + area.h + 14;
        let words = match self.keying.step {
            Step::Checking(_) => "Checking the key\u{2026}",
            Step::Keeping => "One moment\u{2026}",
            _ => hint,
        };
        let failure = self.keying.failure.map(to_phrase);
        let (words, colour) = failure.as_deref().map_or((words, roles.text_dim), |failure| (failure, roles.alert));
        stack.centred(Rect::new(MARGIN, stack.y, stack.width, 28), Size::Small, words, colour);
        stack.y += 28;
        if self.keying.step == Step::Asking {
            stack.button((Some(SCAN_ICON), "Scan again"), Tone::Strong, Some(Act::Scan(subject)));
        }
        self.to_page(key_of("scan", &[]), (title, true), stack, None)
    }
}
