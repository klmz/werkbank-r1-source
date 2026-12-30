//! The interface for the finger: pages side by side, a swipe apart, what is pulled down from the top, and Home Assistant's cards over whatever shows.

mod act;
mod card;
mod computer;
mod desk;
mod finger;
mod flow;
mod home;
mod page;
mod program;
mod setup;
mod shift;
mod typed;

use super::Ui;
use super::keys::Keyboard;
use super::screen::Screen;
use crate::base::math::round;
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::house::Typing;
use crate::domain::settings::Start;
use crate::gfx::Rect;
use crate::gfx::key::Key;
use crate::gfx::motion::{Clock, Edge, PULL, REST_DISTANCE};
use crate::gfx::pen::Pen;
use crate::ui::keys::draw_keys;
use act::{Act, Choice, Leaf};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use finger::Finger;
use flow::Flow;
use page::{MARGIN, Page, Painter, Stack};
use shift::{Shift, Spot, Way};

pub(super) use act::Column;
pub(super) use typed::CAMERA;

// The mark that tells which column shows, while they move.
const MARK: i32 = 4;
// How long a second tap may take to confirm the first.
const ARMED_NS: u64 = 5 * NANOS_PER_SECOND;
// What a flung page keeps of its speed each millisecond.
const GLIDE: f32 = 0.9965;
const SLOWEST: f32 = 12.0;

// How far a page is scrolled, from its foot where it is read from there.
#[derive(Clone, Copy)]
struct Scroll {
    key: u64,
    at: Edge,
}

/// The texts laid out for the pages, kept while they show.
#[derive(Default)]
struct Flows {
    kept: Vec<(u64, Arc<Flow>)>,
    used: Vec<u64>,
}

impl Flows {
    fn lay(&mut self, ruler: &super::ruler::Ruler, text: &str, width: i32) -> Arc<Flow> {
        let key = Key::default().bytes(text.as_bytes()).number(width).value();
        self.used.push(key);
        if let Some((_, flow)) = self.kept.iter().find(|kept| kept.0 == key) {
            return flow.clone();
        }
        let flow = Arc::new(Flow::of(ruler, text, width));
        self.kept.push((key, flow.clone()));
        flow
    }

    fn drop_unused(&mut self) {
        let used = core::mem::take(&mut self.used);
        self.kept.retain(|kept| used.contains(&kept.0));
    }
}

/// What a touch asked of the owner before it does more, and since when.
struct Armed {
    act: Act,
    at_ns: u64,
    hint: &'static str,
}

/// What a sheet is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Card,
    Choice,
    Typing,
}

// What the keys over a page are up for.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Entry {
    Card(Typing),
    // The name of the chosen program.
    Program,
}

pub(super) struct Front {
    is_on: bool,
    column: Column,
    // What the settings were pulled down over, while they show.
    below: Option<Screen>,
    leaf: Option<Leaf>,
    // Where a scan or the keys of an address were asked for.
    origin: Option<Screen>,
    // Where the page stands among the others, and the one it makes way for or takes the place of.
    spot: Spot,
    page: Page,
    other: Option<Page>,
    shift: Option<Shift>,
    sheet: Option<Page>,
    kind: Option<Kind>,
    // How far the sheet stands under its place, and the one that sinks out of sight.
    rise: Edge,
    fallen: Option<(Page, Edge)>,
    flows: Flows,
    scrolls: Vec<Scroll>,
    glide: Clock,
    finger: Option<Finger>,
    // The button held in a chat, since when.
    button_ns: Option<u64>,
    // Whether that press lit the screen.
    is_waking: bool,
    armed: Option<Armed>,
    // When the dots of Claude's work change next.
    working_due: Option<u64>,
    choice: Option<Choice>,
    // The cards the owner put away, as they stood then.
    put_away: Vec<(String, u64)>,
    // The card on show, since when.
    card: Option<(String, u64)>,
    typing: Option<Entry>,
    pub(super) keys: Keyboard,
    // A card came while the device slept, which it wakes for.
    is_wake_due: bool,
}

impl Front {
    pub(super) fn new(keys: Keyboard) -> Front {
        Front {
            is_on: false,
            column: Column::default(),
            below: None,
            leaf: None,
            origin: None,
            spot: Spot::default(),
            page: Page::default(),
            other: None,
            shift: None,
            sheet: None,
            kind: None,
            rise: Edge::still(0.0),
            fallen: None,
            flows: Flows::default(),
            scrolls: Vec::new(),
            glide: Clock::new(),
            finger: None,
            button_ns: None,
            is_waking: false,
            armed: None,
            working_due: None,
            choice: None,
            put_away: Vec::new(),
            card: None,
            typing: None,
            keys,
            is_wake_due: false,
        }
    }

    fn scroll_mut(&mut self, key: u64) -> &mut Scroll {
        let at = self.scrolls.iter().position(|scroll| scroll.key == key).unwrap_or_else(|| {
            self.scrolls.push(Scroll { key, at: Edge::still(0.0) });
            self.scrolls.len() - 1
        });
        &mut self.scrolls[at]
    }

    // How many rows of a page stand above its room.
    fn offset(&self, page: &Page) -> i32 {
        let at = self.scrolls.iter().find(|scroll| scroll.key == page.key).map_or(0.0, |scroll| scroll.at.at);
        let at = round(at);
        if page.is_from_foot { page.max_scroll() - at } else { at }
    }

    // What the owner is told of a touch that did not do it yet.
    fn hint_of(&self, act: &Act) -> Option<&'static str> {
        self.armed.as_ref().filter(|armed| armed.act == *act).map(|armed| armed.hint)
    }

    // The tile whose value a finger sets.
    fn held_tile(&self) -> Option<&Act> {
        self.finger.as_ref()?.held().filter(|act| matches!(act, Act::Tile(..)))
    }

    fn held_area(&self) -> Option<Rect> {
        self.finger.as_ref().map(|finger| finger.area)
    }

    // The sheet as it stands now, which rises, takes another's place or sinks.
    fn take_sheet(&mut self, sheet: Option<Page>, kind: Option<Kind>, now_ns: u64) {
        let was = core::mem::replace(&mut self.kind, kind);
        let is_same = self.sheet.as_ref().map(|sheet| sheet.key) == sheet.as_ref().map(|sheet| sheet.key);
        let last = core::mem::replace(&mut self.sheet, sheet);
        let does_rise = match (was, kind) {
            (None, Some(_)) | (Some(Kind::Card), Some(Kind::Choice)) => true,
            (Some(Kind::Card), Some(Kind::Card)) => !is_same,
            _ => false,
        };
        let does_fall = kind.is_none() || kind == Some(Kind::Card) && was == kind && !is_same;
        if let Some(last) = last.filter(|_| does_fall) {
            self.fallen = Some((last, core::mem::replace(&mut self.rise, Edge::still(0.0))));
            self.glide.stir_at(now_ns);
        }
        if let Some(sheet) = self.sheet.as_ref().filter(|_| does_rise) {
            self.rise = Edge::still(sheet.rise as f32);
            self.glide.stir_at(now_ns);
        }
    }

    // Carries the sheets a millisecond on; true while one moves.
    fn step_sheets(&mut self) -> bool {
        let is_held = self.finger.as_ref().is_some_and(Finger::is_lowering);
        let is_rising = !is_held && self.rise.at != 0.0 && self.rise.settle(0.0, PULL, REST_DISTANCE);
        let is_sinking =
            self.fallen.as_mut().is_some_and(|(page, at)| at.settle(page.rise as f32, PULL, REST_DISTANCE));
        if !is_sinking {
            self.fallen = None;
        }
        is_rising || is_sinking
    }
}

fn key_of(name: &str, words: &[&str]) -> u64 {
    words.iter().fold(Key::default().bytes(name.as_bytes()), |key, word| key.bytes(word.as_bytes())).value()
}

impl Ui {
    /// The interface for a device with a touchscreen.
    #[must_use]
    pub fn with_touch(mut self) -> Ui {
        self.front.is_on = true;
        self.recolour();
        self.relayout();
        self
    }

    /// True where the interface for the finger shows, not the one the wheel leads.
    pub const fn is_touch(&self) -> bool {
        self.front.is_on && !self.settings.is_old_interface
    }

    /// True while what shows is drawn for the finger; the safe and a ringing alarm keep their windows.
    pub(in crate::ui) fn does_front_show(&self) -> bool {
        let is_drawn = matches!(
            self.screen,
            None | Some(
                Screen::Remote
                    | Screen::Setup
                    | Screen::Computer
                    | Screen::Desk
                    | Screen::DeskPage
                    | Screen::DeskPin
                    | Screen::Networks
                    | Screen::Known
                    | Screen::Keyboard
                    | Screen::Pin
                    | Screen::House
                    | Screen::HouseKeys
                    | Screen::Key
            )
        );
        self.is_touch() && is_drawn
    }

    pub(in crate::ui) const fn front_column(&self) -> Column {
        self.front.column
    }

    const fn column_screen(&self) -> Screen {
        match self.front.column {
            Column::Home => Screen::Remote,
            Column::Proposals | Column::Chats => Screen::Desk,
            Column::Computer => Screen::Computer,
        }
    }

    // What shows where nothing else does: the settings while they are pulled down, else the column.
    const fn base_screen(&self) -> Screen {
        if self.front.below.is_some() { Screen::Setup } else { self.column_screen() }
    }

    fn stand_on_base(&mut self) {
        if self.is_touch() && matches!(self.screen, None | Some(Screen::House)) {
            self.screen = Some(self.base_screen());
        }
    }

    pub(in crate::ui) fn show_column(&mut self, column: Column) {
        self.leave_screen();
        if column == Column::Home && self.remote.panel.sub_title().is_some() {
            self.remote.panel.back();
        }
        let front = &mut self.front;
        (front.column, front.choice, front.armed) = (column, None, None);
        (front.below, front.leaf, front.origin) = (None, None, None);
        self.screen = Some(self.column_screen());
    }

    pub(in crate::ui) const fn start_column(&self) -> Column {
        match self.settings.start {
            Start::Home | Start::Remote => Column::Home,
            Start::Desk if self.settings.has_desk_pages => Column::Proposals,
            Start::Desk => Column::Home,
        }
    }

    // Pulls the settings down over what shows.
    fn open_shade(&mut self) {
        (self.front.below, self.front.leaf) = (self.screen, None);
        self.screen = Some(Screen::Setup);
    }

    fn close_shade(&mut self) {
        self.front.leaf = None;
        self.screen = self.front.below.take();
        self.stand_on_base();
    }

    // Lets go of the finger and of what it held, as the device falls asleep or a window rises.
    pub(in crate::ui) fn let_go_front(&mut self) {
        (self.front.finger, self.front.button_ns, self.front.armed) = (None, None, None);
        (self.front.shift, self.front.other) = (None, None);
        self.front.keys.release();
    }

    /// A card is news to the owner from the moment the device wakes, and no page moves that nobody saw.
    pub(in crate::ui) fn wake_front(&mut self) {
        self.front.put_away.clear();
        self.front.page = Page::default();
    }

    pub(in crate::ui) fn is_front_moving(&self) -> bool {
        let do_keys_move = self.keys_up().is_some_and(|id| !self.keyboard(id).is_resting());
        do_keys_move || !self.front.glide.is_resting() || !self.motions.is_resting()
    }

    pub(in crate::ui) fn is_front_sliding(&self) -> bool {
        self.front.finger.as_ref().is_some_and(Finger::is_sliding)
    }

    pub(in crate::ui) fn front_due(&self) -> Option<u64> {
        let armed = self.front.armed.as_ref().map(|armed| armed.at_ns + ARMED_NS);
        let held = self.front.finger.as_ref().and_then(Finger::hold_due);
        armed
            .into_iter()
            .chain(held)
            .chain(self.computer.before_due_ns)
            .chain(self.working_due())
            .min()
            .filter(|_| self.is_touch())
    }

    pub(in crate::ui) fn tick_front(&mut self, now_ns: u64) {
        self.stand_on_base();
        if !self.does_front_show() {
            return;
        }
        if self.front.armed.take_if(|armed| now_ns >= armed.at_ns + ARMED_NS).is_some() {
            self.motions.stir_at(now_ns);
        }
        let working_due = self.working_due();
        if core::mem::replace(&mut self.front.working_due, working_due) != working_due {
            self.motions.stir_at(now_ns);
        }
        self.hold_finger(now_ns);
        self.press_before(now_ns);
        self.type_late(now_ns);
        self.pick_card(now_ns);
        self.follow_front(now_ns);
        let mut glide = core::mem::take(&mut self.front.glide);
        glide.run(now_ns, || {
            let moves = [self.step_scrolls(), self.step_shift(), self.front.step_sheets()];
            moves.contains(&true)
        });
        self.front.glide = glide;
    }

    // Has another page or sheet begin its way in as soon as it is what shows.
    fn follow_front(&mut self, now_ns: u64) {
        let Front { choice, typing, card, sheet, kind, .. } = &self.front;
        let has_sheet = choice.is_some() || typing.is_some() || card.is_some();
        let is_next = |(id, _): &(String, u64)| sheet.as_ref().is_some_and(|sheet| sheet.key != key_of("card", &[id]));
        let has_news = has_sheet != sheet.is_some() || *kind == Some(Kind::Card) && card.as_ref().is_some_and(is_next);
        if self.does_front_show() && (self.spot() != self.front.spot || has_news) {
            self.ready_front(now_ns);
        }
    }

    // Carries each flung page a millisecond on; true while one moves.
    fn step_scrolls(&mut self) -> bool {
        let held = self.front.finger.as_ref().and_then(Finger::scrolled);
        let pages = [Some(&self.front.page), self.front.sheet.as_ref()];
        let ends = pages.map(|page| page.map(|page| (page.key, page.max_scroll() as f32)));
        let mut is_moving = false;
        for (key, end) in ends.into_iter().flatten().filter(|(key, _)| held != Some(*key)) {
            let edge = &mut self.front.scroll_mut(key).at;
            let bound = edge.at.clamp(0.0, end);
            if bound != edge.at {
                is_moving |= edge.settle(bound, PULL, REST_DISTANCE);
            } else if edge.speed != 0.0 {
                edge.at += edge.speed / 1000.0;
                edge.speed *= GLIDE;
                if edge.speed.abs() < SLOWEST {
                    *edge = Edge::still(round(edge.at) as f32);
                }
                is_moving = true;
            }
        }
        is_moving
    }

    fn to_stack(&self, y: i32) -> Stack<'_> {
        Stack::new(&self.ruler, self.roles, y)
    }

    // A page that scrolls over what stands at its foot.
    fn to_page(&self, key: u64, body: Stack<'_>, foot: Option<(i32, Stack<'_>)>) -> Page {
        let (bottom, fixed) = foot.map_or((self.ruler.height, Vec::new()), |(top, foot)| (top, foot.parts));
        // What ends at the foot of the screen needs no room under it.
        let height = if body.y == self.ruler.height { body.y } else { body.y + MARGIN };
        Page { key, foot: bottom, height, parts: body.parts, fixed, ..Page::default() }
    }

    /// Lays out what shows, which the drawing and the finger then go by.
    pub(in crate::ui) fn ready_front(&mut self, now_ns: u64) {
        let mut flows = core::mem::take(&mut self.front.flows);
        let page = match (self.screen, self.front.leaf) {
            (Some(Screen::Desk), _) => self.column_page(self.front.column),
            (Some(Screen::Computer), _) => self.computer_page(now_ns),
            (Some(Screen::DeskPage), _) => self.desk_words_page(&mut flows, now_ns),
            (Some(Screen::DeskPin), _) => self.pin_page(true),
            (Some(Screen::Pin), _) => self.pin_page(false),
            (Some(Screen::Setup), None) => self.shade_page(),
            (Some(Screen::Setup), Some(leaf)) => self.leaf_page(leaf),
            (Some(Screen::Networks), _) => self.networks_page(),
            (Some(Screen::Known), _) => self.known_page(),
            (Some(Screen::Keyboard | Screen::HouseKeys), _) => self.typed_page(),
            (Some(Screen::Key), _) => self.scan_page(),
            _ => self.home_page(&self.remote.panel.rooms(), now_ns),
        };
        let last = core::mem::replace(&mut self.front.page, page);
        self.begin_shift(last, now_ns);
        self.ready_beside();
        let has_choice = self.front.choice.is_some() && self.front.typing.is_none();
        let choice = if has_choice { self.choice_sheet() } else { None };
        let kind = if choice.is_some() { Kind::Choice } else { Kind::Card };
        let sheet = choice.or_else(|| self.card_sheet(&mut flows));
        let kind = if self.front.typing.is_some() { Kind::Typing } else { kind };
        let kind = sheet.as_ref().map(|_| kind);
        self.front.take_sheet(sheet, kind, now_ns);
        flows.drop_unused();
        self.front.flows = flows;
        self.front.keep_scrolls();
    }

    pub(in crate::ui) fn draw_front(&self, pen: &mut Pen<'_, '_>) {
        let levels = self.microphone.blocks.map(|block| block.at);
        let pressed = self.front.finger.as_ref().and_then(Finger::pressed);
        let sheet = self.front.sheet.as_ref();
        let painter = |veil: f32, is_live: bool| Painter {
            kit: self.kit(),
            pressed: pressed.filter(|_| is_live),
            veil,
            camera: (&self.finder.picture[..], self.finder.id),
            levels: &levels,
        };
        // How much of the sheet stands over the page.
        let share = |sheet: &Page, at: f32| 1.0 - (at / sheet.rise.max(1) as f32).clamp(0.0, 1.0);
        let risen = sheet.map_or(0.0, |sheet| share(sheet, self.front.rise.at));
        let sunk = self.front.fallen.as_ref().map_or(0.0, |(sheet, at)| share(sheet, at.at));
        let under = painter(risen.max(sunk), sheet.is_none());
        self.draw_pages(pen, &under);
        let has_keys = matches!(self.screen, Some(Screen::Keyboard | Screen::HouseKeys | Screen::DeskPage));
        if has_keys && sheet.is_none() && self.front.shift.is_none() {
            self.draw_front_keys(pen);
        }
        let over = painter(0.0, true);
        if let Some((sheet, at)) = &self.front.fallen {
            self.draw_page(pen, &over, sheet, (0, round(at.at)));
        }
        if let Some(sheet) = sheet {
            self.draw_page(pen, &over, sheet, (0, round(self.front.rise.at)));
        }
        if self.front.typing.is_some() {
            self.draw_front_keys(pen);
        }
    }

    // The page that shows, and while one makes way for another both of them.
    fn draw_pages(&self, pen: &mut Pen<'_, '_>, painter: &Painter<'_>) {
        let (page, width) = (&self.front.page, self.ruler.width);
        let Some((Shift { way, at, .. }, other)) = self.front.shift.zip(self.front.other.as_ref()) else {
            return self.draw_ground(pen, painter, page, (0, 0));
        };
        let at = round(at.at);
        match way {
            Way::Beside => {
                self.draw_ground(pen, painter, page, (at, 0));
                self.draw_ground(pen, painter, other, (if at < 0 { at + width } else { at - width }, 0));
                let share = width / self.columns().len() as i32;
                let mark = self.column_place() * share - at * share / width;
                pen.fill(Rect::new(mark, 0, share, MARK), painter.colour(self.roles.glow));
            }
            Way::Own | Way::Other => {
                let (over, under) = if way == Way::Own { (page, other) } else { (other, page) };
                self.draw_ground(pen, painter, under, (0, 0));
                self.draw_ground(pen, painter, over, (at, 0));
                pen.fill(Rect::new(at - 1, 0, 1, self.ruler.height), painter.colour(self.roles.rule));
            }
            Way::OwnDown | Way::OtherDown => {
                let (over, under) = if way == Way::OwnDown { (page, other) } else { (other, page) };
                self.draw_ground(pen, painter, under, (0, 0));
                self.draw_ground(pen, painter, over, (0, at));
                pen.fill(Rect::new(0, at + self.ruler.height, width, 1), painter.colour(self.roles.rule));
            }
        }
    }

    fn draw_front_keys(&self, pen: &mut Pen<'_, '_>) {
        let Some(id) = self.keys_up() else { return };
        let keyboard = self.keyboard(id);
        let area = Rect::new(0, keyboard.top(), self.ruler.width, self.ruler.height - keyboard.top());
        pen.fill(area, self.roles.background);
        draw_keys(pen, &self.kit(), keyboard, self.key_caps());
    }

    fn draw_ground(&self, pen: &mut Pen<'_, '_>, painter: &Painter<'_>, page: &Page, at: (i32, i32)) {
        if let Some(area) = Rect::new(at.0, at.1, self.ruler.width, self.ruler.height).clip(pen.bounds()) {
            pen.fill(area, self.roles.background);
        }
        self.draw_page(pen, painter, page, at);
    }

    // A page moved so far from its place.
    fn draw_page(&self, pen: &mut Pen<'_, '_>, painter: &Painter<'_>, page: &Page, (across, down): (i32, i32)) {
        let bounds = pen.bounds();
        let room = Rect::new(across, page.top + down, self.ruler.width, page.foot - page.top);
        painter.draw(pen, &page.ground, (across, down), bounds);
        if let Some(room) = room.clip(bounds) {
            painter.draw(pen, &page.parts, (across, down + page.top - self.front.offset(page)), room);
        }
        painter.draw(pen, &page.fixed, (across, down), bounds);
    }
}

impl Front {
    // Holds the pages that show within their ends, and forgets how far the pages of long ago were scrolled.
    fn keep_scrolls(&mut self) {
        const MOST: usize = 32;
        let surplus = self.scrolls.len().saturating_sub(MOST);
        self.scrolls.drain(..surplus);
        let is_held = self.finger.is_some() || !self.glide.is_resting();
        if is_held {
            return;
        }
        let pages = [Some(&self.page), self.sheet.as_ref()].map(|page| page.map(|page| (page.key, page.max_scroll())));
        for (key, end) in pages.into_iter().flatten() {
            let at = &mut self.scroll_mut(key).at;
            *at = Edge::still(at.at.clamp(0.0, end as f32));
        }
    }
}

#[cfg(test)]
mod tests;
