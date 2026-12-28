use super::act::{Act, Choice, Slider};
use super::flow::wrap;
use super::key_of;
use super::page::{GAP, MARGIN, Page, Row as ListRow, Size, Stack, Tone};
use crate::base::pixel::Color;
use crate::domain::remote::{Knob, Line, Link, Room, Row, Tile};
use crate::domain::scene::Scan;
use crate::domain::voice::Phase;
use crate::gfx::Rect;

use crate::ui::Ui;
use crate::ui::screen::Screen;
use crate::ui::screen::house::fault_word;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;

const PANEL: i32 = 176;
const STEPPED_BACK: f32 = 0.75;
// The widest word of a tile that still leaves its name room.
const WORD: i32 = 190;
// The most lines of an answer that show.
const ANSWER_LINES: usize = 4;
// What is asked of these is done and over: they are neither on nor off.
const MOMENTARY: [&str; 6] = ["", "scene", "script", "button", "input_button", "automation"];
// These are read, not pressed.
const READ: [&str; 4] = ["sensor", "weather", "sun", "device_tracker"];

// The last thing a tile's word tells, which is its value.
fn to_value(word: &str) -> &str {
    let last = word.rsplit(", ").next().unwrap_or(word);
    last.strip_prefix("set to ").unwrap_or(last)
}

impl Ui {
    fn add_tile(&self, stack: &mut Stack<'_>, sheet: usize, (row, tile, knob): &(Row, Tile, Option<Knob>)) {
        let roles = self.roles;
        let act = Act::Tile(sheet, *row);
        let is_waiting =
            sheet == self.remote.panel.sheet() && self.remote.waiting.is_some_and(|waiting| waiting.0 == *row);
        let hint = self.front.hint_of(&act);
        let word = match hint {
            Some(hint) => hint,
            None if is_waiting => "One moment",
            None if !tile.is_there => "Unavailable",
            None if self.ruler.prose.text_width(&tile.word) > WORD => to_value(&tile.word),
            None => &tile.word,
        };
        let is_plain = MOMENTARY.contains(&tile.glyph.domain.as_str());
        let has_star = !is_plain && !READ.contains(&tile.glyph.domain.as_str());
        let share = match knob {
            _ if !tile.is_there || !has_star => 0.0,
            Some(Knob::Slide(share)) if tile.is_on => *share,
            None if tile.is_on => 1.0,
            _ => 0.0,
        };
        let held = self.front.held_tile();
        stack.fade = if held.is_some_and(|held| *held != act) { STEPPED_BACK } else { 0.0 };
        stack.row(ListRow {
            name: &tile.name,
            word: if is_plain && hint.is_none() && !is_waiting { "" } else { word },
            star: has_star.then_some(tile.is_on),
            share,
            ink: if tile.is_there { roles.text } else { roles.text_dim },
            word_ink: if hint.is_some() { roles.glow } else { roles.text_dim },
            act: Some(act),
        });
    }

    fn add_rooms(&self, stack: &mut Stack<'_>, rooms: &[Room]) {
        for room in rooms {
            stack.fade = if self.front.held_tile().is_some() { STEPPED_BACK } else { 0.0 };
            let first = room.tiles.first().and_then(|(_, tile, _)| tile.heading.as_deref());
            match (room.title.as_deref(), first) {
                (Some(title), Some(first)) if title != first => stack.heading(&format!("{title}, {first}")),
                (Some(words), _) | (None, Some(words)) => stack.heading(words),
                (None, None) => {}
            }
            for (at, tile) in room.tiles.iter().enumerate() {
                if let Some(heading) = tile.1.heading.as_deref().filter(|_| at > 0) {
                    stack.fade = if self.front.held_tile().is_some() { STEPPED_BACK } else { 0.0 };
                    stack.heading(heading);
                }
                self.add_tile(stack, room.sheet, tile);
            }
            stack.rule(stack.y);
        }
        stack.fade = 0.0;
    }

    // The value a finger sets, large, clear of the finger.
    fn add_figure(&self, stack: &mut Stack<'_>, rooms: &[Room]) {
        let Some((Act::Tile(sheet, row), area)) = self.front.held_tile().zip(self.front.held_area()) else { return };
        let tiles = rooms.iter().filter(|room| room.sheet == *sheet).flat_map(|room| &room.tiles);
        let Some((_, tile, _)) = tiles.into_iter().find(|tile| tile.0 == *row) else { return };
        let (roles, height, width) = (self.roles, self.ruler.height, self.ruler.width);
        let is_low = area.y + area.h / 2 > height / 2;
        let y = if is_low { 0 } else { height - PANEL };
        stack.plate(Rect::new(0, y, width, PANEL), roles.raised(), None);
        stack.rule(if is_low { PANEL - 1 } else { y });
        stack.line((MARGIN, y + 28), width - 2 * MARGIN, Size::Figure, to_value(&tile.word), roles.text);
        stack.line((MARGIN, y + 122), width - 2 * MARGIN, Size::Strong, &tile.name, roles.text_dim);
    }

    // How to reach Home Assistant, while it is not known.
    fn add_house_setup(&self, stack: &mut Stack<'_>) {
        stack.button("Scan the code", Tone::Strong, Some(Act::Scan(Scan::House)));
        stack.button("Type the address", Tone::Plain, Some(Act::Address));
    }

    pub(super) fn home_page(&self, rooms: &[Room], now_ns: u64) -> Page {
        let (panel, roles) = (&self.remote.panel, self.roles);
        let mut stack = self.to_stack(0);
        let key = key_of("home", &[panel.sub_title().as_deref().unwrap_or_default()]);
        if !self.is_house_ready() {
            stack.notice("Connect Home Assistant", &to_phrase(self.house_need()));
            self.add_house_setup(&mut stack);
            return self.to_page(key, stack, None);
        }
        let status = match self.remote.link {
            _ if self.remote.is_refused => Some(String::from("Home Assistant did not do it.")),
            Link::Failed(fault) => Some(to_phrase(fault_word(fault))),
            Link::Connecting if panel.has_plan() => Some("Connecting to Home Assistant\u{2026}".into()),
            _ => None,
        };
        if let Some(status) = status {
            stack.y = GAP;
            stack.text(Size::Small, &status, roles.alert);
            stack.y += GAP;
        }
        if panel.is_choosing() {
            stack.heading("Which dashboard shows here?");
            self.add_boards(&mut stack);
        } else if !panel.has_plan() {
            stack.notice("One moment", "Asking Home Assistant for your dashboard.");
        } else if rooms.is_empty() {
            stack.notice("Nothing here yet", "Put tiles on this dashboard in Home Assistant.");
        } else {
            self.add_rooms(&mut stack, rooms);
        }
        let mut figure = self.to_stack(0);
        self.add_figure(&mut figure, rooms);
        let mut page = self.to_page(key, stack, Some(self.house_foot(now_ns)));
        page.fixed.append(&mut figure.parts);
        page
    }

    // What a hold does here, or what became of what was said last.
    fn house_foot(&self, now_ns: u64) -> (i32, Stack<'_>) {
        let speech = &self.remote.speech;
        if speech.voice.is_talking {
            return self.talking_foot("do it", false);
        }
        match (speech.voice.phase, &speech.answer) {
            (Phase::Thinking, _) => self.answer_foot("One moment\u{2026}", self.roles.glow),
            (Phase::Idle, Some((answer, _))) => {
                let words = match answer.words.trim() {
                    "" if answer.is_done => "Done",
                    "" => "Home Assistant did not answer. Say it again",
                    words => words,
                };
                self.answer_foot(words, if answer.is_done { self.roles.text } else { self.roles.alert })
            }
            _ => self.resting_foot(&speech.voice, ("Hold here or the side button to talk", None), now_ns),
        }
    }

    // What was understood, and what Home Assistant says to it.
    fn answer_foot(&self, answer: &str, colour: Color) -> (i32, Stack<'_>) {
        let (roles, width) = (self.roles, self.ruler.width);
        let lines = wrap(&self.ruler.reading, answer, width - 2 * MARGIN, ANSWER_LINES);
        let (said, line) = (self.ruler.prose.height as i32, self.ruler.reading.height as i32);
        let height = 3 * GAP + said + line * lines.len() as i32;
        let top = self.ruler.height - height;
        let mut foot = self.to_stack(top);
        foot.plate(Rect::new(0, top, width, height), roles.surface(), None);
        foot.rule(top);
        foot.y = top + GAP;
        foot.line((MARGIN, foot.y), foot.width, Size::Small, &self.remote.speech.words, roles.text_dim);
        foot.y += said + GAP;
        for words in &lines {
            foot.line((MARGIN, foot.y), foot.width, Size::Read, words, colour);
            foot.y += line;
        }
        (top, foot)
    }

    fn add_boards(&self, stack: &mut Stack<'_>) {
        for (at, (title, is_chosen)) in self.remote.panel.board_titles().into_iter().enumerate() {
            let act = Some(Act::Pick(at, title.clone()));
            stack.row(ListRow { star: Some(is_chosen), ..ListRow::of(&self.roles, &title, "", act) });
        }
        stack.rule(stack.y);
    }

    // The options of what was touched, on a sheet over its page.
    pub(super) fn choice_sheet(&self) -> Option<Page> {
        let (title, options) = match self.front.choice.as_ref()? {
            choice @ (Choice::Programs | Choice::Program | Choice::Chord(_)) => return self.program_sheet(choice),
            Choice::Tile(sheet, row) => {
                if *sheet != self.remote.panel.sheet() || self.screen != Some(Screen::Remote) {
                    return None;
                }
                let Knob::Options(options) = self.remote.panel.knob(*row)? else { return None };
                let Line::Tile(tile) = self.remote.panel.line(self.remote.panel.find(*row)?)? else { return None };
                (tile.name, options)
            }
            Choice::Card(anchor) => {
                let line = self.house.panel.find(anchor)?;
                let label = match self.house.panel.line(line)? {
                    crate::domain::house::Line::Select { label, .. } => String::from(label),
                    _ => return None,
                };
                (label, self.house.panel.options(line)?)
            }
            Choice::Boards => (String::from("Dashboard"), self.remote.panel.board_titles()),
        };
        let mut stack = self.to_sheet_stack();
        for (at, (name, is_chosen)) in options.iter().enumerate() {
            let act = Some(Act::Pick(at, name.clone()));
            stack.row(ListRow { star: Some(*is_chosen), ..ListRow::of(&self.roles, name, "", act) });
        }
        Some(self.to_sheet(key_of("choice", &[&title]), (&title, ""), stack, (self.to_sheet_stack(), Act::CloseSheet)))
    }

    /// The slider of what a row's value is, for a card and for the settings alike.
    pub(super) fn add_slide(&self, stack: &mut Stack<'_>, (name, word): (&str, &str), share: f32, slider: Slider) {
        stack.row(ListRow { share, ..ListRow::of(&self.roles, name, word, Some(Act::Slide(slider))) });
    }
}
