use super::act::{Act, Choice, Slider};
use super::desk::COMPOSER;
use super::page::Page;
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Settings};
use crate::domain::{desk, house};
use crate::gfx::Rect;
use crate::gfx::motion::Edge;
use crate::hw::backlight::{BRIGHTEST, DIMMEST};
use crate::hw::power::Power;
use crate::hw::sound::volume::LOUDEST;
use crate::input::Event;
use crate::ui::screen::Screen;
use crate::ui::screen::action::Action;
use crate::ui::screen::typing::KeyboardId;
use crate::ui::screen::voice::PageId;
use crate::ui::{HOLD_TO_TALK_NS, Ui};

// How far a finger goes before it scrolls or slides, and how far a swipe takes.
const SCROLL_SLOP: i32 = 12;
const SLIDE_SLOP: i32 = 8;
const EDGE: i32 = 30;
const BACK_TRAVEL: i32 = 60;
const FOOT: i32 = 24;
const SLEEP_TRAVEL: i32 = 80;
// How far over the microphone a finger goes to take back what is said.
const LEAVE_TRAVEL: i32 = 40;
const DETENT: i32 = 70;
const FASTEST: f32 = 4000.0;
// A finger that rested this long before it lifted flings nothing.
const REST_NS: u64 = 80_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    // On its way to a tap, a scroll or a swipe.
    Pressing,
    Scrolling(u64),
    Sliding,
    Talking,
    Keys(KeyboardId),
    // It did what it came for.
    Spent,
}

#[derive(Clone, Debug)]
pub(super) struct Finger {
    start: (i32, i32),
    at: (i32, i32),
    start_ns: u64,
    act: Option<Act>,
    // Where what it touched stood.
    area: Rect,
    mode: Mode,
    moved_ns: u64,
    speed: f32,
}

impl Finger {
    pub(super) const fn is_sliding(&self) -> bool {
        matches!(self.mode, Mode::Sliding)
    }

    // The page it scrolls.
    pub(super) const fn scrolled(&self) -> Option<u64> {
        match self.mode {
            Mode::Scrolling(key) => Some(key),
            _ => None,
        }
    }

    pub(super) fn pressed(&self) -> Option<&Act> {
        self.act.as_ref().filter(|_| matches!(self.mode, Mode::Pressing | Mode::Talking))
    }

    fn share(&self) -> f32 {
        (self.at.0 - self.area.x) as f32 / self.area.w.max(1) as f32
    }

    const fn travel(&self) -> (i32, i32) {
        (self.at.0 - self.start.0, self.at.1 - self.start.1)
    }
}

impl Ui {
    fn front_page(&self) -> &Page {
        self.front.sheet.as_ref().unwrap_or(&self.front.page)
    }

    /// Takes a control's event while the interface for the finger shows.
    pub(in crate::ui) fn handle_front(&mut self, event: Event, now_ns: u64) -> Option<Action> {
        self.motions.stir_at(now_ns);
        let action = match event {
            Event::TouchAt { x, y } => {
                if self.front.finger.is_some() {
                    self.move_finger((x, y), now_ns);
                } else {
                    self.put_finger((x, y), now_ns);
                }
                None
            }
            Event::TouchUp => self.lift_front_finger(now_ns),
            Event::PttDown => {
                self.front.button_ns = Some(now_ns);
                if self.does_front_hear() {
                    self.desk.page.voice.listen(&mut self.desk.page.bids);
                }
                None
            }
            Event::PttUp => self.front.button_ns.take().and_then(|start_ns| {
                let was_talking = self.desk.page.voice.is_talking;
                let is_held = now_ns.saturating_sub(start_ns) >= HOLD_TO_TALK_NS;
                self.end_talk(is_held);
                (!was_talking || !is_held).then(|| self.fall_asleep(now_ns))
            }),
            Event::Wheel(detents) => {
                self.scroll_by(-detents * DETENT);
                None
            }
        };
        self.stand_on_tab();
        action
    }

    // True where a hold talks to the thread that shows, with nothing over it.
    fn does_front_hear(&self) -> bool {
        let is_open = self.screen == Some(Screen::DeskPage) && self.front.sheet.is_none();
        is_open && self.does_desk_hear() && !self.desk.page.voice.is_talking
    }

    fn end_talk(&mut self, is_sent: bool) {
        if !self.desk.page.voice.is_talking {
            return;
        }
        if is_sent {
            self.desk.page.voice.send(&mut self.desk.page.bids);
        } else {
            self.desk.page.voice.discard(&mut self.desk.page.bids);
        }
    }

    pub(super) fn is_talk_leaving(&self) -> bool {
        let line = self.ruler.height - COMPOSER - LEAVE_TRAVEL;
        self.front.finger.as_ref().is_some_and(|finger| finger.mode == Mode::Talking && finger.at.1 < line)
    }

    fn scroll_by(&mut self, rows: i32) {
        let page = self.front_page();
        let (key, end) = (page.key, page.max_scroll());
        let rows = if page.is_from_foot { -rows } else { rows };
        let at = &mut self.front.scroll_mut(key).at;
        *at = Edge::still((at.at + rows as f32).clamp(0.0, end as f32));
    }

    // The keys a finger comes down on, where they show uncovered.
    fn keys_under(&self, y: i32) -> Option<KeyboardId> {
        let id = self.keys_up().filter(|id| !matches!(id, KeyboardId::DeskKeys | KeyboardId::Pin))?;
        let is_covered = self.front.sheet.is_some() && self.front.typing.is_none();
        (!is_covered && y >= self.keyboard(id).top()).then_some(id)
    }

    fn put_finger(&mut self, at: (i32, i32), now_ns: u64) {
        self.ready_front(now_ns);
        let (act, area) = {
            let page = self.front_page();
            let found = page.part_at(at, self.front.offset(page));
            found.map_or((None, Rect::default()), |(act, area)| (Some(act.clone()), area))
        };
        let mode = if let Some(id) = self.keys_under(at.1) {
            self.keyboard_mut(id).touch(at.0, at.1, now_ns);
            Mode::Keys(id)
        } else if self.is_card_fresh(now_ns) {
            Mode::Spent
        } else if act == Some(Act::Talk) && self.does_front_hear() {
            self.desk.page.voice.listen(&mut self.desk.page.bids);
            Mode::Talking
        } else {
            Mode::Pressing
        };
        let act = act.filter(|_| !matches!(mode, Mode::Keys(_) | Mode::Spent));
        // A finger stops the page it comes down on.
        let key = self.front_page().key;
        self.front.scroll_mut(key).at.speed = 0.0;
        self.front.finger = Some(Finger { start: at, at, start_ns: now_ns, act, area, mode, moved_ns: now_ns, speed: 0.0 });
    }

    fn move_finger(&mut self, at: (i32, i32), now_ns: u64) {
        let Some(mut finger) = self.front.finger.take() else { return };
        let by = at.1 - finger.at.1;
        finger.at = at;
        let ((across, down), height) = (finger.travel(), self.ruler.height);
        match finger.mode {
            Mode::Keys(id) => self.keyboard_mut(id).touch(at.0, at.1, now_ns),
            Mode::Pressing if finger.start.0 < EDGE && across >= BACK_TRAVEL && across > down.abs() => {
                finger.mode = Mode::Spent;
                self.front_back(now_ns);
            }
            Mode::Pressing if finger.start.1 >= height - FOOT => {
                if down.abs() > SCROLL_SLOP || across.abs() > SCROLL_SLOP {
                    finger.act = None;
                }
            }
            Mode::Pressing if down.abs() > SCROLL_SLOP && down.abs() > across.abs() => {
                let page = self.front_page();
                let is_within = (page.top..page.foot).contains(&finger.start.1);
                finger.mode = if is_within { Mode::Scrolling(page.key) } else { Mode::Spent };
                finger.moved_ns = now_ns;
            }
            Mode::Pressing if across.abs() > SLIDE_SLOP => match &finger.act {
                Some(Act::Slide(slider)) => {
                    finger.mode = Mode::Sliding;
                    self.slide(slider, finger.share(), now_ns);
                }
                _ if finger.start.0 >= EDGE && !finger.area.contains(at.0, at.1) => finger.act = None,
                _ => {}
            },
            Mode::Scrolling(key) => self.drag_page(&mut finger, key, by, now_ns),
            Mode::Sliding => {
                if let Some(Act::Slide(slider)) = &finger.act {
                    self.slide(slider, finger.share(), now_ns);
                }
            }
            Mode::Pressing | Mode::Talking | Mode::Spent => {}
        }
        self.front.finger = Some(finger);
    }

    fn drag_page(&mut self, finger: &mut Finger, key: u64, by: i32, now_ns: u64) {
        let page = self.front_page();
        if page.key != key {
            finger.mode = Mode::Spent;
            return;
        }
        let (end, way) = (page.max_scroll() as f32, if page.is_from_foot { 1.0 } else { -1.0 });
        let edge = &mut self.front.scroll_mut(key).at;
        // A page drawn past its end follows at half the finger's pace.
        let is_past = edge.at < 0.0 || edge.at > end;
        let by = by as f32 * way * if is_past { 0.5 } else { 1.0 };
        *edge = Edge::still(edge.at + by);
        let took = now_ns.saturating_sub(finger.moved_ns);
        if took > 0 {
            let speed = by * NANOS_PER_SECOND as f32 / took as f32;
            finger.speed = (0.5 * finger.speed + 0.5 * speed).clamp(-FASTEST, FASTEST);
            finger.moved_ns = now_ns;
        }
    }

    fn lift_front_finger(&mut self, now_ns: u64) -> Option<Action> {
        let finger = self.front.finger.take()?;
        let (_, down) = finger.travel();
        match finger.mode {
            Mode::Keys(id) => {
                if self.keyboard_mut(id).lift() {
                    self.end_typing(id, now_ns);
                }
            }
            Mode::Scrolling(key) => {
                let is_flung = now_ns.saturating_sub(finger.moved_ns) < REST_NS;
                self.front.scroll_mut(key).at.speed = if is_flung { finger.speed } else { 0.0 };
                self.front.glide.stir_at(now_ns);
            }
            Mode::Sliding => self.end_slide(now_ns),
            Mode::Talking => {
                let is_held = now_ns.saturating_sub(finger.start_ns) >= HOLD_TO_TALK_NS;
                let line = self.ruler.height - COMPOSER - LEAVE_TRAVEL;
                self.end_talk(is_held && finger.at.1 >= line);
            }
            Mode::Pressing if finger.start.1 >= self.ruler.height - FOOT && -down >= SLEEP_TRAVEL => {
                return Some(self.fall_asleep(now_ns));
            }
            Mode::Pressing => {
                let act = finger.act.clone()?;
                self.ready_front(now_ns);
                let page = self.front_page();
                let found = page.part_at(finger.at, self.front.offset(page));
                if found.is_some_and(|(found, _)| *found == act) {
                    return self.act_front(act, finger.share(), now_ns);
                }
            }
            Mode::Spent => {}
        }
        None
    }

    fn slide(&mut self, slider: &Slider, share: f32, now_ns: u64) {
        let share = share.clamp(0.0, 1.0);
        let level = |low: u8, high: u8| low + (share * f32::from(high - low) + 0.5) as u8;
        match slider {
            Slider::Tile(sheet, row) if *sheet == self.remote.panel.sheet() => {
                self.touch_dial(now_ns, |panel| panel.set_share(*row, share));
            }
            Slider::Tile(..) => {}
            Slider::Card(anchor) => {
                if let Some(line) = self.house.panel.find(anchor) {
                    self.house.panel.set_share(line, share);
                }
            }
            Slider::Brightness => {
                self.set_front(Settings { brightness: level(DIMMEST, BRIGHTEST), ..self.settings });
            }
            Slider::Volume => self.set_front(Settings { volume: level(0, LOUDEST), ..self.settings }),
            Slider::Sounds => self.set_front(Settings { sounds: level(0, LOUDEST), ..self.settings }),
        }
    }

    fn end_slide(&mut self, now_ns: u64) {
        self.settle_remote_turn(now_ns);
    }

    fn set_front(&mut self, settings: Settings) {
        if settings != self.settings {
            let _ = self.set_settings(settings);
        }
    }

    // True where the act was asked for a second time in a row.
    fn confirm(&mut self, act: &Act, now_ns: u64) -> bool {
        let was_armed = self.front.armed.take().is_some_and(|armed| armed.0 == *act);
        if !was_armed {
            self.front.armed = Some((act.clone(), now_ns));
        }
        was_armed
    }

    fn act_front(&mut self, act: Act, share: f32, now_ns: u64) -> Option<Action> {
        let is_final = matches!(
            act,
            Act::Forget(_)
                | Act::ForgetNetwork
                | Act::Restart
                | Act::PowerOff
                | Act::Setting(Setting::OldInterface)
        );
        if is_final && !self.confirm(&act, now_ns) {
            return None;
        }
        let was_armed = self.front.armed.take().is_some_and(|armed| armed.0 == act);
        match act {
            Act::Nothing | Act::Talk => {}
            Act::Tab(tab) if tab == self.front.tab => {
                let key = self.front.page.key;
                self.front.scroll_mut(key).at = Edge::still(0.0);
            }
            Act::Tab(tab) => self.show_tab(tab),
            Act::Back => self.front_back(now_ns),
            Act::View(at) => drop(self.remote.panel.show_view(at)),
            Act::Tile(sheet, row) => {
                if sheet == self.remote.panel.sheet() {
                    if self.remote.panel.has_options(row) {
                        self.front.choice = Some(Choice::Tile(sheet, row));
                    } else if self.touch_tile(row, was_armed, now_ns) {
                        self.front.armed = Some((Act::Tile(sheet, row), now_ns));
                    }
                }
            }
            Act::Slide(slider) => {
                self.slide(&slider, share, now_ns);
                self.end_slide(now_ns);
            }
            Act::Step(sheet, row, steps) if sheet == self.remote.panel.sheet() => {
                self.touch_dial(now_ns, |panel| panel.step(row, steps));
                self.settle_remote_turn(now_ns);
            }
            Act::Step(..) => {}
            Act::Choose(choice) => self.front.choice = Some(choice),
            Act::Pick(at, name) => self.pick_front(at, &name, now_ns),
            Act::CloseSheet => self.close_sheet(),
            Act::Scan(subject) => self.begin_scan(subject),
            Act::Forget(Scan::House) => self.house.orders.push(house::Order::Forget),
            Act::Forget(Scan::Desk) => self.desk.orders.push(desk::Order::Forget),
            Act::Forget(Scan::Key | Scan::Tunnel) => {}
            Act::Address => self.type_for_house(None),
            Act::Place(place) => self.open_place(&place),
            Act::Type => self.toggle_paged_keys(PageId::Desk, now_ns),
            Act::Send => self.send_desk(now_ns),
            Act::Approve => self.ask_desk_pin(),
            Act::Digit(digit) => self.type_digit(digit, now_ns),
            Act::Erase => {
                if let Some(id) = self.keys_up() {
                    self.keyboard_mut(id).take_back();
                }
            }
            Act::Done => {
                if let Some(id) = self.keys_up()
                    && self.keyboard_mut(id).ask_done()
                {
                    self.end_typing(id, now_ns);
                }
            }
            Act::Eye => self.networks.is_shown = !self.networks.is_shown,
            Act::Networks => self.open_networks(),
            Act::Listen => self.choose_network(0),
            Act::Network(index, name) => {
                if self.network_item(index).is_some_and(|item| *item.name == *name) {
                    self.choose_network(index);
                }
            }
            Act::Prefer => self.act_on_known_line(0, now_ns),
            Act::ForgetNetwork => self.act_on_known_line(1, now_ns),
            Act::Setting(setting) => {
                if let Some(next) = self.settings.stepped(setting, 1) {
                    self.set_front(next);
                }
            }
            Act::Start(start) => self.set_front(Settings { start, ..self.settings }),
            Act::Zone(steps) => self.set_front(self.settings.step_offset(steps)),
            Act::SimPin => self.open_pin(),
            Act::Passphrase => self.change_passphrase(),
            Act::Restart => return Some(Action::Power(Power::Reboot)),
            Act::PowerOff => return Some(Action::Power(Power::PowerOff)),
            Act::Cards => {
                self.front.put_away.clear();
                self.pick_card(now_ns);
            }
            Act::CardLine(anchor) => self.touch_card_line(&anchor, now_ns),
            Act::Later(id) => self.put_card_away(&id, now_ns),
            Act::Dismiss(id) => self.dismiss_card(&id, now_ns),
        }
        None
    }

    // werkbank's PIN goes as its last digit is typed.
    fn type_digit(&mut self, digit: char, now_ns: u64) {
        let Some(id) = self.keys_up() else { return };
        self.keyboard_mut(id).put(digit);
        if id == KeyboardId::DeskKeys && self.desk.keys.is_valid() {
            self.end_typing(id, now_ns);
        }
    }

    fn pick_front(&mut self, at: usize, name: &str, now_ns: u64) {
        let is_it = |options: &[(alloc::string::String, bool)]| options.get(at).is_some_and(|option| option.0 == name);
        match self.front.choice.take() {
            Some(Choice::Tile(sheet, row)) if sheet == self.remote.panel.sheet() => {
                self.touch_dial(now_ns, |panel| panel.set_option(row, at));
                self.settle_remote_turn(now_ns);
            }
            Some(Choice::Tile(..)) => {}
            Some(Choice::Card(anchor)) => {
                if let Some(line) = self.house.panel.find(&anchor) {
                    self.house.panel.set_option(line, at);
                }
            }
            Some(Choice::Boards) | None => {
                if is_it(&self.remote.panel.board_titles()) {
                    self.remote.orders.extend(self.remote.panel.choose_board(at));
                }
            }
        }
    }

    fn close_sheet(&mut self) {
        if self.front.typing.take().is_some() {
            self.front.keys.take_text();
        }
        self.front.choice = None;
    }

    // Goes back: from a sheet to its page, from a page to the one that led to it.
    pub(super) fn front_back(&mut self, now_ns: u64) {
        if self.front.typing.is_some() || self.front.choice.is_some() {
            return self.close_sheet();
        }
        if self.front.sheet.is_some() {
            return;
        }
        match self.screen {
            Some(Screen::Remote) => drop(self.remote.panel.back()),
            Some(Screen::Desk) => drop(self.desk.book.close_project()),
            Some(Screen::DeskPage) if self.desk.page.is_typing => self.toggle_paged_keys(PageId::Desk, now_ns),
            Some(Screen::DeskPage) => {
                self.leave_screen();
                self.screen = Some(Screen::Desk);
            }
            Some(Screen::DeskPin) => self.screen = Some(Screen::DeskPage),
            Some(Screen::Known | Screen::Keyboard) => self.back_to_list(),
            Some(Screen::Setup) => {}
            _ => self.screen = Some(self.tab_screen()),
        }
    }
}
