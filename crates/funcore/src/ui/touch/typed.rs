use super::act::Act;
use super::key_of;
use super::page::{BUTTON, GAP, Look, MARGIN, Page, Size, Stack, Tone};
use crate::ai::key::Service;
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

/// The most characters a card's value holds.
pub(super) const MOST_TYPED: usize = 200;
const LINE: i32 = 34;
const DOT: char = '\u{2022}';
// The scan's picture, under what it looks for.
pub(in crate::ui) const CAMERA: Rect = Rect::new(40, 84, 400, 400);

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
        let mut stack = self.to_stack(20);
        let word = if is_password {
            format!("Password of {}", self.networks.name)
        } else {
            "Home Assistant's address, with https:// or http://".into()
        };
        stack.text(Size::Small, &word, self.roles.text_dim);
        stack.y += 10;
        let is_hidden = is_password && !self.networks.is_shown;
        let text = if is_hidden { keys.text().chars().map(|_| DOT).collect() } else { String::from(keys.text()) };
        let height = self.typed_height(&text, stack.width, LINES);
        let field = Rect::new(MARGIN, stack.y, stack.width, height);
        self.add_typed(&mut stack, field, (&text, ""), LINES);
        stack.y += height + GAP;
        let done = keys.is_valid().then_some(Act::Done);
        if is_password {
            let half = (stack.width - GAP) / 2;
            let eye = if is_hidden { "Show it" } else { "Hide it" };
            stack.button_at(Rect::new(MARGIN, stack.y, half, BUTTON), eye, Tone::Plain, Some(Act::Eye));
            stack.button_at(Rect::new(MARGIN + half + GAP, stack.y, half, BUTTON), "Connect", Tone::Strong, done);
            stack.y += BUTTON;
        } else {
            stack.button("Save", Tone::Strong, done);
        }
        let foot = (keys.top(), self.to_stack(keys.top()));
        self.to_page(key_of("typed", &[&word]), stack, Some(foot))
    }

    // The keys of a PIN: werkbank's, which goes as its last digit is typed, or the SIM's.
    pub(super) fn pin_page(&self, is_desk: bool) -> Page {
        const DIGITS: [&str; 12] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "Undo"];
        const DOTS: i32 = 34;
        const HIGH: i32 = 104;
        let keys = if is_desk { &self.desk.keys } else { &self.pin.keys };
        let (typed, roles, width) = (keys.text().chars().count() as i32, self.roles, self.ruler.width);
        let typed = if self.screen == Some(Screen::DeskPage) { 0 } else { typed };
        let mut stack = self.to_stack(28);
        stack.text(Size::Small, if is_desk { "Approve with your PIN" } else { "The SIM card's PIN" }, roles.text_dim);
        stack.y += 6;
        if let Some((title, _)) = self.desk.book.proposal_words().filter(|_| is_desk) {
            for line in super::flow::wrap(&self.ruler.prose_heading, title, stack.width, 2) {
                stack.line((MARGIN, stack.y), stack.width, Size::Strong, &line, roles.text);
                stack.y += 32;
            }
        }
        let count = if is_desk { crate::domain::desk::PIN_DIGITS as i32 } else { typed.max(4) };
        let top = self.ruler.height - 4 * HIGH;
        for at in 0..count {
            let area = Rect::new(MARGIN + at * DOTS, top - 52, 28, 28);
            let (is_lit, colour) = (at < typed, if at < typed { roles.glow } else { roles.rule });
            stack.add(area, Look::Star { is_lit, colour }, None);
        }
        let wide = width / 3;
        for (at, word) in DIGITS.into_iter().enumerate() {
            let (column, line) = (at as i32 % 3, at as i32 / 3);
            let area = Rect::new(column * wide, top + line * HIGH, wide, HIGH);
            let act = match word {
                "" => (!is_desk && keys.is_valid()).then_some(Act::Done),
                "Undo" => Some(Act::Erase),
                digit => digit.chars().next().map(Act::Digit),
            };
            let word = if word.is_empty() && !is_desk { "OK" } else { word };
            let (size, ink) = match act {
                None => (Size::Strong, roles.text_dim),
                Some(Act::Digit(_)) => (Size::Title, roles.text),
                Some(_) => (Size::Strong, roles.text),
            };
            stack.plate(area, roles.background, act);
            stack.centred(area, size, word, ink);
            stack.plate(Rect::new(area.x, area.y, 1, HIGH), roles.neatline(), None);
        }
        (0..4).for_each(|line| stack.rule(top + line * HIGH));
        stack.y = self.ruler.height;
        self.to_page(key_of("pin", &[]), stack, None)
    }

    pub(super) fn scan_page(&self) -> Page {
        let (subject, roles) = (self.keying.subject, self.roles);
        let hint = match subject {
            Scan::Key => "The code of a Gemini or a Claude key",
            Scan::House => "The code of the token or the address",
            Scan::Desk => "The code on werkbank's R1 page",
            Scan::Tunnel => "The code of the tunnel's config",
        };
        let keys = || {
            let word = |service: Service| self.key_word(service).to_lowercase();
            format!("Gemini key: {}. Claude key: {}.", word(Service::Gemini), word(Service::Claude))
        };
        if self.keying.step == Step::Done {
            let mut stack = self.to_stack(0);
            let words = match subject {
                Scan::House => to_phrase(self.house_need()),
                Scan::Desk => to_phrase(self.desk_need()),
                Scan::Key => keys(),
                Scan::Tunnel => String::new(),
            };
            stack.notice("Got it", &words);
            let needs_more = match subject {
                Scan::House => !self.is_house_ready(),
                Scan::Key => self.is_speech_keyless(),
                Scan::Desk | Scan::Tunnel => false,
            };
            if needs_more {
                let next = if subject == Scan::Key { "Scan the Gemini key" } else { "Scan the next code" };
                stack.button(next, Tone::Strong, Some(Act::Scan(subject)));
            }
            stack.button("Done", if needs_more { Tone::Plain } else { Tone::Strong }, Some(Act::Back));
            return self.to_page(key_of("scan", &["done"]), stack, None);
        }
        let mut stack = self.to_stack(28);
        stack.centred(Rect::new(MARGIN, 28, stack.width, 32), Size::Strong, hint, roles.text);
        stack.add(CAMERA, Look::Camera, None);
        stack.y = CAMERA.y + CAMERA.h + 14;
        let own = if subject == Scan::Key { keys() } else { String::new() };
        let words = match &self.keying.step {
            Step::Checking(_) => "Checking the key\u{2026}",
            Step::Keeping => "One moment\u{2026}",
            _ => &own,
        };
        let failure = self.keying.failure.map(to_phrase);
        let (words, colour) = failure.as_deref().map_or((words, roles.text_dim), |failure| (failure, roles.alert));
        stack.centred(Rect::new(MARGIN, stack.y, stack.width, 28), Size::Small, words, colour);
        stack.y += 40;
        if self.keying.step == Step::Asking {
            stack.button("Scan again", Tone::Strong, Some(Act::Scan(subject)));
        }
        self.to_page(key_of("scan", &[]), stack, None)
    }
}
