use super::Entry;
use super::act::{Act, Choice, Slider};
use super::page::{BUTTON, GAP, Look, MARGIN, Page, Row, Size, Stack, Tone};
use super::{Flows, key_of};
use crate::domain::house::{Click, Line, Order, Style};
use crate::gfx::Rect;
use crate::ui::Ui;
use crate::ui::screen::action::Action;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;

// How much of the page stays in sight over a sheet.
const PAGE_SHOWS: i32 = 48;
const TYPED_LINES: usize = 3;

impl Ui {
    // What a sheet holds is laid on its own ground.
    pub(super) fn to_sheet_stack(&self) -> Stack<'_> {
        Stack { ground: self.roles.raised(), ..self.to_stack(0) }
    }

    // A page over the lower part of the one that shows, as tall as what it holds; a tap beside it does what goes with its foot.
    pub(super) fn to_sheet(
        &self,
        key: u64,
        (title, word): (&str, &str),
        body: Stack<'_>,
        (foot, beside): (Stack<'_>, Act),
    ) -> Page {
        let (width, height, roles) = (self.ruler.width, self.ruler.height, self.roles);
        let mut fixed = self.to_sheet_stack();
        let font = &self.ruler.title;
        let titles = super::flow::wrap(font, title, fixed.width, 2);
        let step = font.height as i32 - 4;
        let words = if word.is_empty() { 0 } else { 28 };
        let head = 20 + titles.len() as i32 * step + words + 14;
        let rise = (head + body.y + foot.y).min(height - PAGE_SHOWS);
        let y = height - rise;
        let mut ground = self.to_stack(0);
        ground.add(Rect::new(0, 0, width, y), Look::Nothing, Some(beside));
        ground.add(Rect::new(0, y, width, rise), Look::Plate { colour: roles.raised(), radius: 0 }, Some(Act::Nothing));
        ground.plate(Rect::new(0, y, width, 1), roles.rule, None);
        fixed.plate(Rect::new(0, y + 1, width, head - 1), roles.raised(), None);
        for (at, line) in titles.iter().enumerate() {
            fixed.line((MARGIN, y + 20 + at as i32 * step), fixed.width, Size::Title, line, roles.text);
        }
        fixed.line((MARGIN, y + head - words - 10), fixed.width, Size::Small, word, roles.text_dim);
        let top = height - foot.y;
        fixed.plate(Rect::new(0, top, width, foot.y), roles.raised(), None);
        let lowered =
            |part: super::page::Part| super::page::Part { area: Rect { y: part.area.y + top, ..part.area }, ..part };
        fixed.parts.extend(foot.parts.into_iter().map(lowered));
        Page {
            key,
            top: y + head,
            foot: top,
            height: body.y,
            is_from_foot: false,
            parts: body.parts,
            fixed: fixed.parts,
            ground: ground.parts,
            rise,
        }
    }

    fn card_at(&self, id: &str) -> Option<usize> {
        (0..self.house.panel.card_count()).find(|card| self.house.panel.card_id(*card) == Some(id))
    }

    fn is_put_away(&self, card: usize) -> bool {
        self.house.panel.card_stamp(card).is_some_and(|stamp| self.front.put_away.contains(&stamp))
    }

    pub(super) fn put_away_count(&self) -> usize {
        (0..self.house.panel.card_count()).filter(|card| self.is_put_away(*card)).count()
    }

    // The next card to show, of whatever words, once the finger and the microphone are free.
    pub(super) fn pick_card(&mut self, now_ns: u64) {
        let shown = self.front.card.as_ref().and_then(|(id, _)| self.card_at(id));
        if shown.is_some_and(|card| !self.is_put_away(card)) {
            return;
        }
        let is_busy = self.front.finger.is_some() || self.is_front_talking();
        let next = (0..self.house.panel.card_count()).find(|card| !self.is_put_away(*card));
        let next = next.filter(|_| !is_busy).and_then(|card| self.house.panel.card_id(card)).map(String::from);
        let had_card = self.front.card.is_some();
        if next.is_some() || had_card {
            self.front.typing = None;
            self.front.choice.take_if(|choice| matches!(choice, Choice::Card(_)) || next.is_some());
            self.motions.stir_at(now_ns);
        }
        self.front.card = next.map(|id| (id, now_ns));
    }

    // True just after a card came up, while a tap is still meant for what it covers.
    pub(super) fn is_card_fresh(&self, now_ns: u64) -> bool {
        const FRESH_NS: u64 = 400_000_000;
        self.front.card.as_ref().is_some_and(|card| now_ns < card.1 + FRESH_NS)
    }

    fn add_card_line(&self, stack: &mut Stack<'_>, flows: &mut Flows, line: usize) {
        let (Some(shown), Some(anchor)) = (self.house.panel.line(line), self.house.panel.anchor(line)) else {
            return;
        };
        let (roles, act) = (self.roles, Act::CardLine(anchor.clone()));
        let row = |name, word, act| Row::of(&roles, name, word, act);
        match shown {
            Line::Title { .. } => {}
            Line::Text(text) => {
                stack.flow(flows.lay(&self.ruler, text, stack.width), roles.text_dim);
                stack.y += GAP + 6;
            }
            Line::Button { label, is_elsewhere: true, .. } => {
                stack.row(row(label, "Opens on a phone only", None));
            }
            Line::Button { label, style, .. } => {
                let tone = match style {
                    Style::Primary => Tone::Strong,
                    Style::Secondary => Tone::Plain,
                    Style::Danger => Tone::Warning,
                };
                let above = line.checked_sub(1).and_then(|above| self.house.panel.line(above));
                if !matches!(above, None | Some(Line::Title { .. } | Line::Text(_) | Line::Button { .. })) {
                    stack.rule(stack.y);
                    stack.y += GAP;
                }
                stack.button(label, tone, Some(act));
            }
            Line::Field { label, value } => {
                let word = if value.is_empty() { "Tap to type" } else { value };
                stack.row(row(label, word, Some(act)));
            }
            Line::Switch { label, is_on } => {
                let word = if is_on { "On" } else { "Off" };
                stack.row(Row { star: Some(is_on), ..row(label, word, Some(act)) });
            }
            Line::Slider { label, value } => {
                let share = self.house.panel.share(line).unwrap_or(0.0);
                self.add_slide(stack, (label, &value), share, Slider::Card(anchor));
            }
            Line::Select { label, chosen } => {
                let word = chosen.unwrap_or("Not chosen");
                stack.row(row(label, word, Some(Act::Choose(Choice::Card(anchor)))));
            }
            Line::Entity { label, state } => stack.row(row(label, state.unwrap_or("\u{2026}"), None)),
            Line::Image => stack.text(Size::Small, "The picture shows on a phone only.", roles.text_dim),
        }
    }

    fn typing_sheet(&self, entry: &Entry) -> Page {
        let keys = &self.front.keys;
        let title = match entry {
            Entry::Card(typing) => typing.title.as_str(),
            Entry::Program => "Name of the program",
        };
        let mut body = self.to_sheet_stack();
        let height = self.typed_height(keys.text(), body.width, TYPED_LINES);
        let field = Rect::new(MARGIN, 0, body.width, height);
        self.add_typed(&mut body, field, (keys.text(), ""), TYPED_LINES);
        body.y = height + GAP;
        let mut foot = self.to_sheet_stack();
        let half = (foot.width - GAP) / 2;
        foot.button_at(Rect::new(MARGIN, 0, half, 60), "Cancel", Tone::Plain, Some(Act::CloseSheet));
        foot.button_at(Rect::new(MARGIN + half + GAP, 0, half, 60), "Done", Tone::Strong, Some(Act::Done));
        // The keys stand where the sheet's foot would.
        foot.y = 72 + self.ruler.height - keys.top();
        self.to_sheet(key_of("typing", &[title]), (&to_phrase(title), ""), body, (foot, Act::Nothing))
    }

    pub(super) fn card_sheet(&self, flows: &mut Flows) -> Option<Page> {
        if let Some(typing) = &self.front.typing {
            return Some(self.typing_sheet(typing));
        }
        let (id, _) = self.front.card.as_ref()?;
        let card = self.card_at(id)?;
        let lines = self.house.panel.card_lines(card);
        let (title, subtitle) = match self.house.panel.line(lines.start) {
            Some(Line::Title { title, subtitle }) => (to_phrase(title), String::from(subtitle)),
            _ => (String::from("Home Assistant"), String::new()),
        };
        let mut stack = self.to_sheet_stack();
        lines.for_each(|line| self.add_card_line(&mut stack, flows, line));
        let mut foot = self.to_sheet_stack();
        foot.button_at(
            Rect::new(MARGIN, GAP, foot.width, BUTTON),
            "Dismiss",
            Tone::Plain,
            Some(Act::Dismiss(id.clone())),
        );
        let hint = Rect::new(MARGIN, GAP + BUTTON + 8, foot.width, 28);
        foot.centred(hint, Size::Small, "Swipe down for later", self.roles.text_dim);
        foot.y = GAP + BUTTON + 44;
        let waiting = (0..self.house.panel.card_count()).filter(|card| !self.is_put_away(*card)).count();
        let word = match waiting {
            0 | 1 => subtitle,
            _ if subtitle.is_empty() => format!("{} more after this", waiting - 1),
            _ => format!("{subtitle}, {} more after this", waiting - 1),
        };
        Some(self.to_sheet(key_of("card", &[id]), (&title, &word), stack, (foot, Act::Nothing)))
    }

    pub(super) fn put_card_away(&mut self, id: &str, now_ns: u64) {
        let stamp = self.card_at(id).and_then(|card| self.house.panel.card_stamp(card));
        self.front.put_away.extend(stamp);
        self.pick_card(now_ns);
    }

    pub(super) fn dismiss_card(&mut self, id: &str, now_ns: u64) {
        let line = self.card_at(id).map(|card| self.house.panel.card_lines(card).start);
        if let Some(press) = line.and_then(|line| self.house.panel.dismiss(line)) {
            self.house.orders.push(Order::Press(press));
        }
        self.pick_card(now_ns);
    }

    pub(super) fn touch_card_line(&mut self, anchor: &super::act::CardLine, now_ns: u64) {
        let Some(line) = self.house.panel.find(anchor) else { return };
        let click = self.house.panel.click(line);
        self.take_card_click(&anchor.0, click, now_ns);
    }

    fn take_card_click(&mut self, id: &str, click: Click, now_ns: u64) {
        match click {
            Click::Type(typing) => {
                let text = typing.text.clone();
                self.begin_entry(Entry::Card(typing), &text, super::typed::MOST_TYPED);
            }
            Click::Press(press) => {
                // It goes from Home Assistant too, which tells so a moment later.
                if press.does_dismiss() {
                    self.put_card_away(id, now_ns);
                }
                self.house.orders.push(Order::Press(press));
            }
            Click::Nothing | Click::Changed | Click::Dismiss => {}
        }
    }

    /// Brings up the keys over the page.
    pub(super) fn begin_entry(&mut self, entry: Entry, text: &str, most: usize) {
        self.front.keys.begin(0, most);
        self.front.keys.land();
        self.front.keys.set_text(text);
        self.front.typing = Some(entry);
    }

    pub(in crate::ui) const fn is_card_typing(&self) -> bool {
        self.front.typing.is_some()
    }

    // Done on a card's keys; a text the card does not take shakes.
    pub(in crate::ui) fn enter_card(&mut self, now_ns: u64) {
        let typing = match &self.front.typing {
            Some(Entry::Card(typing)) => typing,
            Some(Entry::Program) => {
                return if self.enter_program() { self.close_sheet() } else { self.front.keys.refuse() };
            }
            None => return,
        };
        let Some(click) = self.house.panel.enter(typing, self.front.keys.text()) else {
            return self.front.keys.refuse();
        };
        self.front.typing = None;
        self.front.keys.take_text();
        if let Some((id, _)) = self.front.card.clone() {
            self.take_card_click(&id, click, now_ns);
        }
    }

    // Notes the news of a card, which the owner is to see at once, though the device sleeps.
    pub(in crate::ui) fn note_card_news(&mut self) {
        self.front.is_wake_due = self.is_touch() && !self.is_awake() && !self.safe.is_shut;
    }

    /// The wake a card asks for that came while the device slept.
    pub const fn take_card_wake(&mut self) -> Option<Action> {
        if core::mem::replace(&mut self.front.is_wake_due, false) { Some(Action::Wake) } else { None }
    }
}
