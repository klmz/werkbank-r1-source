use super::act::{Act, Choice, Column, Slider};
use super::page::Page;
use super::setup::level_of;
use super::shift::{COLUMNS, PAGE, SHADE, Way};
use super::{Armed, Entry, Kind};
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::keyboard::{Order, Sequence};
use crate::domain::remote::Knob;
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

// How far a finger goes before it is on its way somewhere.
const SLOP: i32 = 12;
// The strips at the top and the foot of the screen a finger pulls from.
const TOP: i32 = 28;
const FOOT: i32 = 24;
// How far a page is moved to change, or how far and how fast it is flicked.
const TURN_TRAVEL: i32 = 150;
const FLICK_TRAVEL: i32 = 40;
const FLICK_NS: u64 = 300_000_000;
const LOWER_TRAVEL: i32 = 120;
const SLEEP_TRAVEL: i32 = 80;
// How far up a finger goes to take back what is said.
const LEAVE_TRAVEL: i32 = 120;
// How long a finger rests on a tile to set its value, or in a chat to talk.
const HOLD_NS: u64 = 240_000_000;
// How far a finger goes from a value's one end to the other, and for one step of it.
const SLIDE_TRAVEL: f32 = 360.0;
const STEP_TRAVEL: i32 = 40;
const DETENT: i32 = 70;
const FASTEST: f32 = 4000.0;
// A finger that rested this long before it lifted flings nothing.
const REST_NS: u64 = 80_000_000;
const CONFIRM: &str = "Tap again to do it";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    // On its way to a tap, a hold, a scroll or a swipe.
    Pressing,
    // The same, with its hold over and nothing come of it.
    Resting,
    Scrolling(u64),
    // It moves a page, which stood so far from its place.
    Shifting(Way, i32),
    // It draws a sheet down.
    Lowering,
    // It sets a value, which stood at that share where the finger was then.
    Sliding(f32, i32),
    // The same by steps, so many taken.
    Stepping(i32, i32),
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
    pub(super) area: Rect,
    mode: Mode,
    moved_ns: u64,
    speed: f32,
}

impl Finger {
    pub(super) const fn is_sliding(&self) -> bool {
        matches!(self.mode, Mode::Sliding(..))
    }

    pub(super) const fn is_lowering(&self) -> bool {
        matches!(self.mode, Mode::Lowering)
    }

    // The page it scrolls.
    pub(super) const fn scrolled(&self) -> Option<u64> {
        match self.mode {
            Mode::Scrolling(key) => Some(key),
            _ => None,
        }
    }

    pub(super) fn pressed(&self) -> Option<&Act> {
        self.act.as_ref().filter(|_| matches!(self.mode, Mode::Pressing | Mode::Resting))
    }

    // What it sets the value of.
    pub(super) fn held(&self) -> Option<&Act> {
        self.act.as_ref().filter(|_| matches!(self.mode, Mode::Sliding(..) | Mode::Stepping(..)))
    }

    pub(super) fn hold_due(&self) -> Option<u64> {
        (self.mode == Mode::Pressing).then_some(self.start_ns + HOLD_NS)
    }

    const fn travel(&self) -> (i32, i32) {
        (self.at.0 - self.start.0, self.at.1 - self.start.1)
    }

    const fn is_flick(&self, travel: i32, now_ns: u64) -> bool {
        travel > FLICK_TRAVEL && now_ns.saturating_sub(self.start_ns) < FLICK_NS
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
                self.press_front(now_ns);
                None
            }
            Event::PttUp => self.front.button_ns.take().and_then(|start_ns| {
                let is_held = now_ns.saturating_sub(start_ns) >= HOLD_TO_TALK_NS;
                self.end_button(is_held, now_ns)
            }),
            Event::Wheel(detents) => {
                self.scroll_by(-detents * DETENT);
                None
            }
        };
        self.stand_on_base();
        self.follow_front(now_ns);
        action
    }

    fn press_front(&mut self, now_ns: u64) {
        (self.front.button_ns, self.front.is_waking) = (Some(now_ns), false);
        if self.does_front_hear() && !self.is_speech_keyless() {
            self.begin_front_talk(now_ns + HOLD_TO_TALK_NS, now_ns);
        }
    }

    // The press that lights the screen again before a computer that was kept talks to it where it is held.
    pub(in crate::ui) fn press_kept(&mut self, now_ns: u64) {
        if self.is_button_down && !self.safe.is_shut {
            self.press_front(now_ns);
            self.front.is_waking = true;
        }
    }

    // The button let go: a hold talks where somebody listens and leads to them elsewhere, a press turns the screen off, but for the one that lit it.
    fn end_button(&mut self, is_held: bool, now_ns: u64) -> Option<Action> {
        // Any press ends what is said without a hold.
        if self.computer.is_hands_free {
            self.end_talk(true);
            return None;
        }
        let was_talking = self.is_front_talking();
        self.end_talk(is_held);
        if !is_held {
            return (!self.front.is_waking).then(|| self.fall_asleep(now_ns));
        }
        if !was_talking && self.front.sheet.is_none() {
            if self.does_front_hear() {
                self.scan_from_here(Scan::Key);
            } else if !matches!(self.screen, Some(Screen::DeskPage | Screen::Computer)) {
                self.show_column(if self.settings.has_desk_pages { Column::Chats } else { Column::Home });
            }
        }
        None
    }

    // True where a hold talks to the thread that shows, to the computer or to Home Assistant, with nothing over it.
    fn does_front_hear(&self) -> bool {
        let is_heard = match self.screen {
            Some(Screen::DeskPage) => self.does_desk_hear(),
            Some(Screen::Computer) => self.is_computer_paired(),
            Some(Screen::Remote) => self.does_house_hear(),
            _ => false,
        };
        is_heard && self.front.sheet.is_none() && !self.is_front_talking()
    }

    pub(in crate::ui) const fn is_front_talking(&self) -> bool {
        self.desk.page.voice.is_talking || self.computer.voice.is_talking || self.remote.speech.voice.is_talking
    }

    fn begin_front_talk(&mut self, due_ns: u64, now_ns: u64) {
        match self.screen {
            Some(Screen::Computer) => self.begin_computer_talk(due_ns, now_ns),
            Some(Screen::Remote) => self.begin_house_talk(),
            _ => self.desk.page.voice.listen(&mut self.desk.page.bids),
        }
    }

    fn end_talk(&mut self, is_sent: bool) {
        self.computer.is_hands_free = false;
        if is_sent {
            // A hold may end before the clock was looked at.
            self.press_before(u64::MAX);
        }
        self.computer.before_due_ns = None;
        self.end_house_talk(is_sent);
        if is_sent {
            self.desk.page.voice.send(&mut self.desk.page.bids);
            self.computer.voice.send(&mut self.computer.bids);
        } else {
            self.desk.page.voice.discard(&mut self.desk.page.bids);
            self.computer.voice.discard(&mut self.computer.bids);
        }
    }

    pub(super) fn is_talk_leaving(&self) -> bool {
        let is_away = |finger: &Finger| finger.mode == Mode::Talking && -finger.travel().1 > LEAVE_TRAVEL;
        self.front.finger.as_ref().is_some_and(is_away)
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
        // Two columns on their way are held where they are; any other page is in its place at once.
        let moving = self.front.shift.filter(|shift| shift.way == Way::Beside && self.front.sheet.is_none());
        if moving.is_none() {
            (self.front.shift, self.front.other) = (None, None);
        }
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
        } else if let Some(shift) = moving {
            self.grab((Way::Beside, None));
            Mode::Shifting(Way::Beside, crate::base::math::round(shift.at.at))
        } else {
            Mode::Pressing
        };
        // A finger stops the page it comes down on.
        let key = self.front_page().key;
        self.front.scroll_mut(key).at.speed = 0.0;
        let act = act.filter(|_| mode == Mode::Pressing);
        self.front.finger =
            Some(Finger { start: at, at, start_ns: now_ns, act, area, mode, moved_ns: now_ns, speed: 0.0 });
    }

    // What a finger that rested where it came down does.
    pub(super) fn hold_finger(&mut self, now_ns: u64) {
        let is_due = |finger: &Finger| finger.hold_due().is_some_and(|due| now_ns >= due);
        let Some(mut finger) = self.front.finger.take_if(|finger| is_due(finger)) else { return };
        self.motions.stir_at(now_ns);
        finger.mode = self.begin_hold(finger.act.as_ref(), finger.at.0, now_ns);
        self.front.finger = Some(finger);
    }

    fn begin_hold(&mut self, act: Option<&Act>, x: i32, now_ns: u64) -> Mode {
        // On Home a finger that rests on a line is there for the line.
        let is_on_line = self.screen == Some(Screen::Remote) && act.is_some();
        if self.does_front_hear() && !is_on_line {
            if self.is_speech_keyless() {
                self.scan_from_here(Scan::Key);
                return Mode::Spent;
            }
            self.begin_front_talk(now_ns, now_ns);
            return Mode::Talking;
        }
        let Some(Act::Tile(sheet, row)) = act else { return Mode::Resting };
        self.remote.panel.stand_on(*sheet);
        self.front.armed = None;
        match self.remote.panel.knob(*row) {
            Some(Knob::Slide(share)) => Mode::Sliding(share, x),
            Some(Knob::Step) => Mode::Stepping(0, x),
            Some(Knob::Options(_)) => {
                self.front.choice = Some(Choice::Tile(*sheet, *row));
                Mode::Spent
            }
            None => Mode::Resting,
        }
    }

    fn move_finger(&mut self, at: (i32, i32), now_ns: u64) {
        let Some(mut finger) = self.front.finger.take() else { return };
        let by = at.1 - finger.at.1;
        finger.at = at;
        let (across, down) = finger.travel();
        if matches!(finger.mode, Mode::Pressing | Mode::Resting) && across.abs().max(down.abs()) > SLOP {
            finger.mode = self.begin_drag(&finger, now_ns);
            finger.moved_ns = now_ns;
        }
        match finger.mode {
            Mode::Keys(id) => self.keyboard_mut(id).touch(at.0, at.1, now_ns),
            Mode::Scrolling(key) => self.drag_page(&mut finger, key, by, now_ns),
            Mode::Shifting(way, from) => self.drag_shift(way, from, (across, down)),
            Mode::Lowering => self.front.rise = Edge::still(down.max(0) as f32),
            Mode::Sliding(share, x) => {
                let share = share + (at.0 - x) as f32 / SLIDE_TRAVEL;
                if let Some(act) = &finger.act {
                    self.slide(act, share, now_ns);
                }
            }
            Mode::Stepping(taken, x) => {
                let steps = (at.0 - x) / STEP_TRAVEL;
                if let Some(Act::Tile(_, row)) = finger.act.as_ref().filter(|_| steps != taken) {
                    self.touch_dial(now_ns, |panel| panel.step(*row, steps - taken));
                }
                finger.mode = Mode::Stepping(steps, x);
            }
            Mode::Pressing | Mode::Resting | Mode::Talking | Mode::Spent => {}
        }
        self.front.finger = Some(finger);
    }

    // What a finger that left its place is on its way to.
    fn begin_drag(&mut self, finger: &Finger, now_ns: u64) -> Mode {
        let ((across, down), (x, y)) = (finger.travel(), finger.start);
        let rank = self.spot().rank;
        let has_sheet = self.front.sheet.is_some();
        if across.abs() > down.abs() {
            if let Some(Act::Slide(slider)) = &finger.act {
                return Mode::Sliding(self.share_of(slider), x);
            }
            return if has_sheet { Mode::Spent } else { self.begin_swipe(rank, across, now_ns) };
        }
        let page = self.front_page();
        let scroll = self.front.offset(page);
        if has_sheet {
            let is_loose = self.front.kind != Some(Kind::Typing) && (y < page.top || scroll <= 0);
            if down > 0 && is_loose && y >= self.ruler.height - page.rise {
                return Mode::Lowering;
            }
        } else if rank == SHADE && down < 0 && (scroll >= page.max_scroll() || y >= self.ruler.height - FOOT) {
            let below = self.with_flows(|ui, flows| ui.page_below(flows, now_ns));
            self.grab((Way::OwnDown, Some(below)));
            return Mode::Shifting(Way::OwnDown, 0);
        } else if rank < SHADE && y < TOP && down > 0 {
            let shade = self.shade_page();
            self.grab((Way::OtherDown, Some(shade)));
            return Mode::Shifting(Way::OtherDown, -self.ruler.height);
        }
        let page = self.front_page();
        if y >= self.ruler.height - FOOT {
            // Its way up, off the foot of the screen, turns the screen off.
            return if down < 0 { Mode::Resting } else { Mode::Spent };
        }
        if (page.top..page.foot).contains(&y) { Mode::Scrolling(page.key) } else { Mode::Spent }
    }

    fn begin_swipe(&mut self, rank: u8, across: i32, now_ns: u64) -> Mode {
        let width = self.ruler.width;
        match rank {
            COLUMNS => {
                self.grab((Way::Beside, None));
                Mode::Shifting(Way::Beside, 0)
            }
            SHADE => Mode::Spent,
            _ if across > 0 => {
                let under = self.with_flows(|ui, flows| ui.page_under(flows, now_ns));
                self.grab((Way::Own, under));
                Mode::Shifting(Way::Own, 0)
            }
            PAGE if self.may_approve() => {
                let keys = self.pin_page(true);
                self.grab((Way::Other, Some(keys)));
                Mode::Shifting(Way::Other, width)
            }
            _ => Mode::Spent,
        }
    }

    fn may_approve(&self) -> bool {
        self.screen == Some(Screen::DeskPage) && !self.desk.is_approving && self.desk.book.approvable().is_some()
    }

    fn with_flows<T>(&mut self, lay: impl FnOnce(&Ui, &mut super::Flows) -> T) -> T {
        let mut flows = core::mem::take(&mut self.front.flows);
        let laid = lay(self, &mut flows);
        self.front.flows = flows;
        laid
    }

    fn drag_shift(&mut self, way: Way, from: i32, (across, down): (i32, i32)) {
        let (width, height) = (self.ruler.width, self.ruler.height);
        let at = match way {
            Way::Beside => {
                let at = (from + across).clamp(-width, width);
                // Past the last column a page gives way a little and no more.
                if self.column_beside(-at.signum()).is_none() { at / 5 } else { at }
            }
            Way::Own => across.clamp(0, width),
            Way::Other => (from + across).clamp(0, width),
            Way::OwnDown => down.clamp(-height, 0),
            Way::OtherDown => (from + down).clamp(-height, 0),
        };
        if let Some(shift) = &mut self.front.shift {
            shift.at = Edge::still(at as f32);
        }
    }

    // A page let go goes on to where it was moved, or back.
    fn end_shift(&mut self, finger: &Finger, (way, from): (Way, i32), now_ns: u64) {
        self.release_shift(now_ns);
        let (across, down) = finger.travel();
        let does_turn = |travel: i32| travel > TURN_TRAVEL || finger.is_flick(travel, now_ns);
        match way {
            Way::Beside => {
                let by = if from + across < 0 { 1 } else { -1 };
                let is_far = (from + across).abs() > TURN_TRAVEL || finger.is_flick(-across * by, now_ns);
                if let Some(column) = self.column_beside(by).filter(|_| is_far) {
                    self.show_column(column);
                }
            }
            Way::Own if does_turn(across) => self.front_back(now_ns),
            Way::Other if does_turn(-across) => self.ask_desk_pin(),
            Way::OwnDown if does_turn(-down) => self.close_shade(),
            Way::OtherDown if does_turn(down) => self.open_shade(),
            _ => {}
        }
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
            Mode::Shifting(way, from) => self.end_shift(&finger, (way, from), now_ns),
            Mode::Lowering => {
                self.front.glide.stir_at(now_ns);
                if down > LOWER_TRAVEL || finger.is_flick(down, now_ns) {
                    self.lower_sheet(now_ns);
                }
            }
            Mode::Sliding(..) | Mode::Stepping(..) => self.settle_remote_turn(now_ns),
            Mode::Talking => self.end_talk(-down <= LEAVE_TRAVEL),
            Mode::Pressing | Mode::Resting if finger.start.1 >= self.ruler.height - FOOT && -down >= SLEEP_TRAVEL => {
                return Some(self.fall_asleep(now_ns));
            }
            Mode::Pressing | Mode::Resting => return self.tap_front(finger, now_ns),
            Mode::Spent => {}
        }
        None
    }

    fn tap_front(&mut self, finger: Finger, now_ns: u64) -> Option<Action> {
        self.ready_front(now_ns);
        let page = self.front_page();
        let found = page.part_at(finger.at, self.front.offset(page)).map(|(act, _)| act.clone());
        match finger.act {
            Some(act) if found.as_ref() == Some(&act) => return self.act_front(act, now_ns),
            // A tap beside what is typed to a chat puts the keys away.
            None if found.is_none() && self.keys_up() == Some(KeyboardId::Desk) => {
                self.toggle_paged_keys(PageId::Desk, now_ns);
            }
            _ => {}
        }
        None
    }

    // A sheet drawn down: a card waits for later, a choice is none.
    fn lower_sheet(&mut self, now_ns: u64) {
        match (self.front.kind, self.front.card.clone()) {
            (Some(Kind::Card), Some((id, _))) => self.put_card_away(&id, now_ns),
            _ => self.close_sheet(),
        }
    }

    fn share_of(&self, slider: &Slider) -> f32 {
        match slider {
            Slider::Card(anchor) => {
                let line = self.house.panel.find(anchor);
                line.and_then(|line| self.house.panel.share(line)).unwrap_or(0.0)
            }
            slider => level_of(slider, &self.settings),
        }
    }

    fn slide(&mut self, act: &Act, share: f32, now_ns: u64) {
        let share = share.clamp(0.0, 1.0);
        let level = |low: u8, high: u8| low + (share * f32::from(high - low) + 0.5) as u8;
        match act {
            Act::Tile(_, row) => self.touch_dial(now_ns, |panel| panel.set_share(*row, share)),
            Act::Slide(Slider::Card(anchor)) => {
                if let Some(line) = self.house.panel.find(anchor) {
                    self.house.panel.set_share(line, share);
                }
            }
            Act::Slide(Slider::Brightness) => {
                self.set_front(Settings { brightness: level(DIMMEST, BRIGHTEST), ..self.settings });
            }
            Act::Slide(Slider::Volume) => self.set_front(Settings { volume: level(0, LOUDEST), ..self.settings }),
            Act::Slide(Slider::Sounds) => self.set_front(Settings { sounds: level(0, LOUDEST), ..self.settings }),
            _ => {}
        }
    }

    fn set_front(&mut self, settings: Settings) {
        if settings != self.settings {
            let _ = self.set_settings(settings);
        }
    }

    // Scans a code, and comes back here after.
    fn scan_from_here(&mut self, subject: Scan) {
        self.leave_for_scan();
        self.begin_scan(subject);
    }

    // Another code scanned from the scan's own page comes back to where the first was asked for.
    fn leave_for_scan(&mut self) {
        if !matches!(self.screen, Some(Screen::Key | Screen::HouseKeys)) {
            self.front.origin = self.screen;
        }
    }

    fn touch_front_tile(&mut self, (sheet, row): (usize, crate::domain::remote::Row), was_armed: bool, now_ns: u64) {
        self.remote.panel.stand_on(sheet);
        if self.remote.panel.has_options(row) {
            self.front.choice = Some(Choice::Tile(sheet, row));
            return;
        }
        if let Some(hint) = self.touch_tile(row, was_armed, now_ns) {
            self.front.armed = Some(Armed { act: Act::Tile(sheet, row), at_ns: now_ns, hint });
        }
        // A tile that leads to another view that stands on this page scrolls to it.
        let shown = self.remote.panel.sheet();
        if shown != sheet && self.remote.panel.sub_title().is_none() {
            let is_of = |part: &&super::page::Part| matches!(part.act, Some(Act::Tile(of, _)) if of == shown);
            let page = &self.front.page;
            if let Some(y) = page.parts.iter().find(is_of).map(|part| part.area.y - super::page::LABEL) {
                let (key, end) = (page.key, page.max_scroll());
                self.front.scroll_mut(key).at = Edge::still(y.clamp(0, end) as f32);
            }
        }
    }

    fn act_front(&mut self, act: Act, now_ns: u64) -> Option<Action> {
        let is_final = matches!(
            act,
            Act::Forget(_)
                | Act::Keyboard(Order::Forget)
                | Act::ForgetNetwork
                | Act::RemoveProgram
                | Act::Restart
                | Act::PowerOff
                | Act::Setting(Setting::OldInterface)
        );
        let was_armed = self.front.armed.take().is_some_and(|armed| armed.act == act);
        if is_final && !was_armed {
            self.front.armed = Some(Armed { act, at_ns: now_ns, hint: CONFIRM });
            return None;
        }
        match act {
            // A drag alone sets a slider.
            Act::Nothing | Act::Slide(_) => {}
            Act::Back => self.front_back(now_ns),
            Act::Tile(sheet, row) => self.touch_front_tile((sheet, row), was_armed, now_ns),
            Act::Choose(choice) => self.front.choice = Some(choice),
            Act::Pick(at, name) => self.pick_front(at, &name, now_ns),
            Act::CloseSheet => self.close_sheet(),
            Act::Scan(subject) => self.scan_from_here(subject),
            Act::Forget(Scan::House) => self.house.orders.push(house::Order::Forget),
            Act::Forget(Scan::Desk) => self.desk.orders.push(desk::Order::Forget),
            Act::Forget(Scan::Key | Scan::Tunnel) => {}
            Act::Address => {
                self.leave_for_scan();
                self.type_for_house(None);
            }
            Act::Leaf(leaf) => self.front.leaf = Some(leaf),
            Act::Place(place) => self.open_place(&place),
            Act::Type => self.toggle_paged_keys(PageId::Desk, now_ns),
            Act::Send => self.send_desk(now_ns),
            Act::Approve => self.ask_desk_pin(),
            Act::Column(column) => self.show_column(column),
            Act::Keyboard(order) => self.ask_keyboard(order),
            Act::Talk if self.is_speech_keyless() => self.scan_from_here(Scan::Key),
            Act::Talk => self.begin_hands_free(now_ns),
            Act::Said => self.end_talk(true),
            Act::Retype => self.type_words(),
            Act::Use(at) => self.use_program(at),
            Act::NewProgram => self.add_new_program(),
            Act::NameProgram => self.name_program(),
            Act::RemoveProgram => self.remove_program(),
            Act::Chord(moment, chord) => self.change_keys(moment, |keys| keys.set_last(chord)),
            Act::NextChord(moment) => self.change_keys(moment, Sequence::go_on),
            Act::DropChord(moment) => self.change_keys(moment, Sequence::drop_last),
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
            Act::DeskPages => {
                self.set_front(Settings { has_desk_pages: !self.settings.has_desk_pages, ..self.settings });
                if !self.settings.has_desk_pages {
                    self.leave_desk();
                }
            }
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
            Some(Choice::Tile(..) | Choice::Programs | Choice::Program | Choice::Chord(_)) => {}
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

    pub(super) fn close_sheet(&mut self) {
        let typed = self.front.typing.take();
        if typed.is_some() {
            self.front.keys.take_text();
        }
        // A program that is named shows again.
        if typed != Some(Entry::Program) {
            self.front.choice = None;
        }
    }

    // Goes back from a page to the one under it.
    fn front_back(&mut self, now_ns: u64) {
        match self.screen {
            Some(Screen::Remote) => drop(self.remote.panel.back()),
            Some(Screen::DeskPage) => {
                if self.desk.page.is_typing {
                    self.toggle_paged_keys(PageId::Desk, now_ns);
                }
                self.leave_screen();
                self.screen = Some(Screen::Desk);
            }
            Some(Screen::DeskPin) => self.screen = Some(Screen::DeskPage),
            Some(Screen::Known | Screen::Keyboard) => self.back_to_list(),
            Some(Screen::Key | Screen::HouseKeys) => {
                self.screen = Some(self.front.origin.take().unwrap_or_else(|| self.base_screen()));
            }
            Some(Screen::Setup) if self.front.leaf.is_some() => self.front.leaf = None,
            Some(Screen::Setup) => self.close_shade(),
            _ => self.screen = Some(self.base_screen()),
        }
    }
}
