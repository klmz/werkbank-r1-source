//! The interface for the finger: three pages behind tabs, and Home Assistant's cards over whatever shows.

mod act;
mod card;
mod desk;
mod finger;
mod flow;
mod home;
mod page;
mod setup;
mod typed;

use super::Ui;
use super::keys::Keyboard;
use super::kit::mix_colour;
use super::screen::Screen;
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::house::Typing;
use crate::domain::settings::Start;
use crate::gfx::Rect;
use crate::gfx::key::Key;
use crate::gfx::motion::{Clock, Edge, PULL, REST_DISTANCE};
use crate::gfx::pen::Pen;
use crate::ui::corner::{CELL_ICON, WIFI_ICON};
use crate::ui::keys::draw_keys;
use crate::wifi::radio::Way;
use act::{Act, Choice, Tab};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use finger::Finger;
use flow::Flow;
use page::{HEAD, MARGIN, Page, Painter, Size, Stack, TABS};

pub(super) use typed::CAMERA;

const BACK_ICON: &str = icon!("chevron_left");
const HOME_ICON: &str = icon!("home");
const DESK_ICON: &str = icon!("workspaces");
const SETUP_ICON: &str = icon!("settings");
const CARDS_ICON: &str = icon!("notifications_active");
const BOLT_ICON: &str = icon!("bolt");
const ICONS: [&str; 6] = [BACK_ICON, HOME_ICON, DESK_ICON, SETUP_ICON, CARDS_ICON, BOLT_ICON];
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

pub(super) struct Front {
    is_on: bool,
    pub(super) tab: Tab,
    page: Page,
    sheet: Option<Page>,
    flows: Flows,
    scrolls: Vec<Scroll>,
    glide: Clock,
    finger: Option<Finger>,
    // The button held in a chat, since when.
    button_ns: Option<u64>,
    armed: Option<(Act, u64)>,
    choice: Option<Choice>,
    // The cards the owner put away, as they stood then.
    put_away: Vec<(String, u64)>,
    // The card on show, since when.
    card: Option<(String, u64)>,
    typing: Option<Typing>,
    pub(super) keys: Keyboard,
    // A card came while the device slept, which it wakes for.
    is_wake_due: bool,
}

impl Front {
    pub(super) fn new(keys: Keyboard) -> Front {
        Front {
            is_on: false,
            tab: Tab::default(),
            page: Page::default(),
            sheet: None,
            flows: Flows::default(),
            scrolls: Vec::new(),
            glide: Clock::new(),
            finger: None,
            button_ns: None,
            armed: None,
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
        let at = crate::base::math::round(at);
        if page.is_from_foot { page.max_scroll() - at } else { at }
    }

    fn is_armed(&self, act: &Act) -> bool {
        self.armed.as_ref().is_some_and(|armed| armed.0 == *act)
    }
}

pub(super) fn icons() -> impl Iterator<Item = &'static str> {
    let icons = [&ICONS[..], &page::ICONS, &home::ICONS, &desk::ICONS, &setup::ICONS, &typed::ICONS];
    icons.into_iter().flatten().copied()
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

    const fn tab_screen(&self) -> Screen {
        match self.front.tab {
            Tab::Home => Screen::Remote,
            Tab::Desk => Screen::Desk,
            Tab::Setup => Screen::Setup,
        }
    }

    // Stands on the tab's page where nothing else shows.
    fn stand_on_tab(&mut self) {
        if self.is_touch() && matches!(self.screen, None | Some(Screen::House)) {
            self.screen = Some(self.tab_screen());
        }
    }

    pub(in crate::ui) fn show_tab(&mut self, tab: Tab) {
        self.leave_screen();
        (self.front.tab, self.front.choice, self.front.armed) = (tab, None, None);
        self.screen = Some(self.tab_screen());
    }

    pub(in crate::ui) const fn start_tab(&self) -> Tab {
        match self.settings.start {
            Start::Home | Start::Remote => Tab::Home,
            Start::Desk => Tab::Desk,
        }
    }

    // Lets go of the finger and of what it held, as the device falls asleep or a window rises.
    pub(in crate::ui) fn let_go_front(&mut self) {
        (self.front.finger, self.front.button_ns, self.front.armed) = (None, None, None);
        self.front.keys.release();
    }

    /// A card is news to the owner from the moment the device wakes.
    pub(in crate::ui) fn wake_front(&mut self) {
        self.front.put_away.clear();
    }

    pub(in crate::ui) fn is_front_moving(&self) -> bool {
        let do_keys_move = self.keys_up().is_some_and(|id| !self.keyboard(id).is_resting());
        do_keys_move || !self.front.glide.is_resting() || !self.motions.is_resting()
    }

    pub(in crate::ui) fn is_front_sliding(&self) -> bool {
        self.front.finger.as_ref().is_some_and(Finger::is_sliding)
    }

    pub(in crate::ui) fn front_due(&self) -> Option<u64> {
        self.front.armed.as_ref().filter(|_| self.is_touch()).map(|armed| armed.1 + ARMED_NS)
    }

    pub(in crate::ui) fn tick_front(&mut self, now_ns: u64) {
        self.stand_on_tab();
        if !self.does_front_show() {
            return;
        }
        if self.front.armed.take_if(|armed| now_ns >= armed.1 + ARMED_NS).is_some() {
            self.motions.stir_at(now_ns);
        }
        self.pick_card(now_ns);
        let mut glide = core::mem::take(&mut self.front.glide);
        glide.run(now_ns, || self.step_scrolls());
        self.front.glide = glide;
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
                    *edge = Edge::still(crate::base::math::round(edge.at) as f32);
                }
                is_moving = true;
            }
        }
        is_moving
    }

    fn to_stack(&self, y: i32) -> Stack<'_> {
        Stack::new(&self.ruler, self.roles, y)
    }

    // The top of a page: its name, the way back from a page a touch led to, and how the device stands.
    fn add_head(&self, stack: &mut Stack<'_>, title: &str, is_nested: bool) {
        let roles = self.roles;
        let width = self.ruler.width;
        stack.add(Rect::new(0, 0, width, HEAD), page::Look::Plate { colour: roles.background, radius: 0 }, None);
        let mut right = width - MARGIN;
        if let Some((level, supply)) = self.charge.reading {
            let colour = if self.charge.is_low { roles.alert } else { roles.text_dim };
            let text = format!("{level}%");
            right -= self.ruler.prose.text_width(&text);
            stack.line((right, 26), width, Size::Small, &text, colour);
            if supply.is_plugged() {
                right -= 22;
                stack.icon((right, 27), 22, BOLT_ICON, roles.saved);
            }
            right -= 8;
        }
        if let Some(way) = self.link {
            right -= 24;
            let icon = if way == Way::Wifi { WIFI_ICON } else { CELL_ICON };
            stack.icon((right, 26), 24, icon, roles.text_dim);
            right -= 10;
        }
        if let Some((time, _)) = &self.clock {
            right -= self.ruler.prose_heading.text_width(time);
            stack.line((right, 20), width, Size::Strong, time, roles.text);
            right -= 10;
        }
        let away = self.put_away_count();
        if away > 0 {
            let area = Rect::new(right - 72, 12, 66, 48);
            stack.button_at(area, (Some(CARDS_ICON), ""), page::Tone::Plain, Some(Act::Cards));
            right -= 78;
        }
        let left = if is_nested {
            stack.add(Rect::new(0, 0, HEAD, HEAD), page::Look::Plate { colour: roles.background, radius: 0 }, Some(Act::Back));
            stack.icon((14, 16), 40, BACK_ICON, roles.text);
            60
        } else {
            MARGIN + 4
        };
        let size = if is_nested { Size::Strong } else { Size::Title };
        let height = page::font(&self.ruler, size).height as i32;
        stack.line((left, (HEAD - height) / 2), right - left - 8, size, title, roles.text);
    }

    fn add_tabs(&self, stack: &mut Stack<'_>) {
        let (roles, width) = (self.roles, self.ruler.width);
        let top = self.ruler.height - TABS;
        stack.add(Rect::new(0, top, width, TABS), page::Look::Plate { colour: roles.background, radius: 0 }, None);
        stack.add(Rect::new(0, top, width, 1), page::Look::Plate { colour: roles.rule, radius: 0 }, None);
        let side = width / Tab::ALL.len() as i32;
        for (at, tab) in Tab::ALL.into_iter().enumerate() {
            let area = Rect::new(at as i32 * side, top + 1, side, TABS - 1);
            let (icon, name) = match tab {
                Tab::Home => (HOME_ICON, "Home"),
                Tab::Desk => (DESK_ICON, "Werkbank"),
                Tab::Setup => (SETUP_ICON, "Settings"),
            };
            let is_here = tab == self.front.tab;
            let colour = if is_here { roles.glow } else { roles.text_dim };
            stack.add(area, page::Look::Plate { colour: roles.background, radius: 0 }, Some(Act::Tab(tab)));
            if is_here {
                let ground = mix_colour(roles.background, roles.glow, 0.18);
                let pill = Rect::new(area.x + (side - 72) / 2, top + 8, 72, 40);
                stack.add(pill, page::Look::Plate { colour: ground, radius: 20 }, None);
            }
            stack.icon((area.x + (side - 32) / 2, top + 12), 32, icon, colour);
            stack.centred(Rect::new(area.x, top + 50, side, 26), Size::Small, name, colour);
            let waiting = self.desk.book.waiting().unwrap_or(0);
            if tab == Tab::Desk && waiting > 0 {
                let badge = Rect::new(area.x + side / 2 + 14, top + 4, 30, 26);
                stack.add(badge, page::Look::Plate { colour: roles.alert, radius: 13 }, None);
                stack.centred(badge, Size::Small, &format!("{waiting}"), roles.background);
            }
        }
    }

    // A page that scrolls between its name and what stands at its foot.
    fn to_page(&self, key: u64, (title, is_nested): (&str, bool), body: Stack<'_>, foot: Option<(i32, Stack<'_>)>) -> Page {
        let mut fixed = self.to_stack(0);
        self.add_head(&mut fixed, title, is_nested);
        let bottom = match foot {
            Some((top, foot)) => {
                let area = Rect::new(0, top, self.ruler.width, self.ruler.height - top);
                fixed.add(area, page::Look::Plate { colour: self.roles.background, radius: 0 }, None);
                fixed.parts.extend(foot.parts);
                top
            }
            None if is_nested => self.ruler.height,
            None => {
                self.add_tabs(&mut fixed);
                self.ruler.height - TABS
            }
        };
        Page {
            key,
            top: HEAD,
            foot: bottom,
            height: body.y + MARGIN,
            is_from_foot: false,
            parts: body.parts,
            fixed: fixed.parts,
            ground: Vec::new(),
        }
    }

    /// Lays out what shows, which the drawing and the finger then go by.
    pub(in crate::ui) fn ready_front(&mut self, now_ns: u64) {
        let mut flows = core::mem::take(&mut self.front.flows);
        let page = match self.screen {
            Some(Screen::Desk) => self.desk_page(),
            Some(Screen::DeskPage) => self.desk_words_page(&mut flows, now_ns),
            Some(Screen::DeskPin | Screen::Pin) => self.pin_page(),
            Some(Screen::Setup) => self.setup_page(),
            Some(Screen::Networks) => self.networks_page(),
            Some(Screen::Known) => self.known_page(),
            Some(Screen::Keyboard | Screen::HouseKeys) => self.typed_page(),
            Some(Screen::Key) => self.scan_page(),
            _ => self.home_page(),
        };
        let sheet = if self.front.choice.is_some() { self.choice_sheet() } else { None };
        let sheet = sheet.or_else(|| self.card_sheet(&mut flows));
        flows.drop_unused();
        (self.front.flows, self.front.page, self.front.sheet) = (flows, page, sheet);
        self.front.keep_scrolls();
    }

    pub(in crate::ui) fn draw_front(&self, pen: &mut Pen<'_, '_>) {
        let levels = self.microphone.blocks.map(|block| block.at);
        let pressed = self.front.finger.as_ref().and_then(Finger::pressed);
        let has_sheet = self.front.sheet.is_some();
        let painter = |is_veiled: bool| Painter {
            kit: self.kit(),
            pressed: pressed.filter(|_| !is_veiled),
            is_veiled,
            camera: (&self.finder.picture[..], self.finder.id),
            levels: &levels,
        };
        pen.fill(pen.bounds(), self.roles.background);
        self.draw_page(pen, &painter(has_sheet), &self.front.page);
        let does_type = !has_sheet && matches!(self.screen, Some(Screen::Keyboard | Screen::HouseKeys | Screen::DeskPage));
        if let Some(id) = self.keys_up().filter(|_| does_type || self.front.typing.is_some()) {
            if let Some(sheet) = &self.front.sheet {
                self.draw_page(pen, &painter(false), sheet);
            }
            let keyboard = self.keyboard(id);
            let area = Rect::new(0, keyboard.top(), self.ruler.width, self.ruler.height - keyboard.top());
            pen.fill(area, self.roles.background);
            draw_keys(pen, &self.kit(), keyboard, self.key_caps());
        } else if let Some(sheet) = &self.front.sheet {
            self.draw_page(pen, &painter(false), sheet);
        }
    }

    fn draw_page(&self, pen: &mut Pen<'_, '_>, painter: &Painter<'_>, page: &Page) {
        let whole = Rect::new(0, 0, self.ruler.width, self.ruler.height);
        let room = Rect::new(0, page.top, self.ruler.width, page.foot - page.top);
        painter.draw(pen, &page.ground, 0, whole);
        painter.draw(pen, &page.parts, page.top - self.front.offset(page), room);
        painter.draw(pen, &page.fixed, 0, whole);
    }
}

impl Front {
    // Holds the pages that show within their ends, and forgets how far the others were scrolled but for the tabs'.
    fn keep_scrolls(&mut self) {
        const MOST: usize = 12;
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
