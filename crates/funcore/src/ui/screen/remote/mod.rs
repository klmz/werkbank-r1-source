pub(in crate::ui) mod icons;
mod speech;

use super::bar::BarWords;
use super::house::fault_word;
use super::input::tapped;
use super::{BACKWARD, FORWARD, Screen, View};
use crate::base::time::{NANOS_PER_MS, NANOS_PER_SECOND};
use crate::domain::chat::tools::Destination;
use crate::domain::remote::{Click, Line, Link, Order, Panel, Report, Row};
use crate::domain::scene::{HOUSE, REMOTE};
use crate::domain::uses::Use;
use crate::ui::Ui;
use crate::ui::grid::Grid;
use crate::ui::item::Item;
use crate::ui::robot::Reaction;
use crate::ui::view::lines::List;
use crate::ui::words::CONNECTING;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const CARDS_ICON: &str = icon!("notifications_active");
const SETUP_ICON: &str = icon!("home_iot_device");
const VIEW_ICON: &str = icon!("web_asset");
const DASHBOARD_ICON: &str = icon!("dashboard");
const CHOSEN_ICON: &str = icon!("check");
const SET_UP: &str = "SET UP HOME ASSISTANT";
const DASHBOARD: &str = "DASHBOARD";
const NOT_SET_UP: &str = "NOT SET UP";
const CHOOSE: &str = "CHOOSE A DASHBOARD";
const NOTHING_TO_SHOW: &str = "NOTHING TO SHOW";
const NOT_DONE: &str = "NOT DONE";
const TURN_IT: &str = "TURN, THEN CLICK";
const CLICK_TO_CONFIRM: &str = "Click again to confirm";
const UNAVAILABLE: &str = "Unavailable";
// How long the wheel stays with a value nobody turns, and how long that value then stands for what Home Assistant tells.
const TURN_NS: u64 = 6 * NANOS_PER_SECOND;
const SETTLE_NS: u64 = 2 * NANOS_PER_SECOND;
// How long a finger rests on a tile to turn its value.
const TOUCH_HOLD_NS: u64 = 450 * NANOS_PER_MS;
// How long a click waits for Home Assistant to be reached.
const WAIT_NS: u64 = 10 * NANOS_PER_SECOND;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turning {
    // The wheel turns the value, until then.
    Until(u64),
    // The value stands until Home Assistant tells it, or until then.
    Settles(u64),
}

pub(crate) struct Remote {
    pub(in crate::ui) panel: Panel,
    pub(in crate::ui) link: Link,
    pub(in crate::ui) is_refused: bool,
    turning: Option<Turning>,
    // A click made before Home Assistant was reached.
    pub(in crate::ui) waiting: Option<(Row, u64)>,
    pub(in crate::ui) orders: Vec<Order>,
    pub(in crate::ui) speech: speech::Speech,
    pub(crate) list: Grid,
}

impl Remote {
    pub(crate) fn new() -> Remote {
        Remote {
            panel: Panel::default(),
            link: Link::default(),
            is_refused: false,
            turning: None,
            waiting: None,
            orders: Vec::new(),
            speech: speech::Speech::default(),
            list: Grid::empty(),
        }
    }
}

pub(in crate::ui) fn icons() -> impl Iterator<Item = &'static str> {
    [CARDS_ICON, SETUP_ICON, VIEW_ICON, DASHBOARD_ICON, CHOSEN_ICON].into_iter().chain(icons::all())
}

fn write_speech(ui: &Ui, text: &mut String) {
    text.push_str(match ui.remote.link {
        _ if !ui.is_house_ready() => "Show me the way to Home Assistant.",
        Link::Failed(_) => "I cannot reach the house.",
        _ if ui.remote.panel.is_choosing() => "Which one shall I show?",
        _ => "What shall I switch?",
    });
}

fn to_item(line: Line, is_armed: bool) -> Item {
    match line {
        Line::Tile(tile) => {
            let word = match (is_armed, tile.is_there) {
                (true, _) => CLICK_TO_CONFIRM.into(),
                (_, false) => UNAVAILABLE.into(),
                _ => tile.word,
            };
            let item = Item::new(tile.name, word)
                .with_icon(icons::of(&tile.glyph))
                .with_faint(!tile.is_there)
                .with_control(tile.is_on, tile.level);
            match tile.heading {
                Some(heading) => item.with_caption(heading),
                None => item,
            }
        }
        Line::View(title) => Item::lead(title, "").with_icon(VIEW_ICON),
        Line::Dashboard(title) => Item::lead(DASHBOARD, title).with_icon(DASHBOARD_ICON),
        Line::Choice { title, is_chosen } => {
            Item::lead(title, "").with_icon(if is_chosen { CHOSEN_ICON } else { DASHBOARD_ICON })
        }
    }
}

impl Ui {
    /// True while Home Assistant's dashboard shows and the device is awake, so that nothing is asked unseen, and until what was said there is done.
    pub fn is_remote_wanted(&self) -> bool {
        // The page for the finger stands a swipe away from every other.
        let does_show = self.screen == Some(Screen::Remote) || self.does_front_show();
        self.is_house_ready() && (self.is_awake() && does_show || self.remote.speech.is_under_way())
    }

    /// What the owner did on the dashboard since this was last asked.
    pub fn take_remote_orders(&mut self) -> Vec<Order> {
        core::mem::take(&mut self.remote.orders)
    }

    /// Takes the report of the thread that talks to Home Assistant; true if the screen changed.
    #[must_use]
    pub fn take_remote_report(&mut self, report: Report, now_ns: u64) -> bool {
        let anchor = self.remote_row();
        let (link, is_refused, answers) = self.remote.panel.take(report);
        if let Some(link) = link {
            self.remote.link = link;
        }
        self.take_house_answers(answers, now_ns);
        if is_refused {
            (self.remote.is_refused, self.remote.waiting) = (true, None);
            self.react(Reaction::Shake, now_ns);
        }
        if self.remote.link == Link::Live
            && let Some((row, at_ns)) = self.remote.waiting.take()
            && now_ns.saturating_sub(at_ns) < WAIT_NS
            && self.screen == Some(Screen::Remote)
            && let Some(line) = self.remote.panel.find(row)
        {
            if self.is_touch() {
                self.touch_tile(row, false, now_ns);
            } else {
                self.click_remote(line, false, now_ns);
            }
        }
        self.lay_remote(anchor)
    }

    // The lines over the dashboard's own: the one that tells of cards that wait.
    fn remote_lead(&self) -> usize {
        usize::from(self.house_card_count() > 0)
    }

    fn remote_line_count(&self) -> usize {
        if self.is_house_ready() { self.remote_lead() + self.remote.panel.line_count() } else { 1 }
    }

    fn remote_row(&self) -> Option<Row> {
        self.remote.panel.anchor(self.remote.list.selection.checked_sub(self.remote_lead())?)
    }

    pub(super) fn open_remote(&mut self) {
        (self.armed, self.remote.is_refused) = (None, false);
        self.show_lines(List::Remote, self.remote_line_count(), Some(self.remote.list.selection));
        self.screen = Some(Screen::Remote);
    }

    // Lays the lines anew on what the chosen one stood for; true where they show.
    fn lay_remote(&mut self, anchor: Option<Row>) -> bool {
        if self.is_touch() {
            return self.does_front_show();
        }
        if self.screen == Some(Screen::Remote) {
            let (lead, count) = (self.remote_lead(), self.remote_line_count());
            let stood = anchor.and_then(|row| self.remote.panel.find(row)).map(|line| line + lead);
            let line = stood.unwrap_or(self.remote.list.selection).min(count.saturating_sub(1));
            if self.armed.is_some_and(|(list, at)| list == List::Remote && at != line) {
                self.armed = None;
            }
            if stood.is_some_and(|line| line != self.remote.list.selection) {
                self.show_lines(List::Remote, count, Some(line));
            } else {
                self.remote.list.choose(line);
                self.lay_lines(List::Remote, count);
            }
        }
        self.redeal_lines(&[Use::Open(Destination::Remote)]) || self.screen == Some(Screen::Remote)
    }

    // Lays the lines anew where Home Assistant's connection or its cards changed, whose count stands over them; true where they show.
    pub(super) fn note_remote_house(&mut self, was_led: bool) -> bool {
        let dashboard = self.remote.list.selection.checked_sub(usize::from(was_led));
        let anchor = dashboard.and_then(|line| self.remote.panel.anchor(line));
        self.lay_remote(anchor)
    }

    pub(super) fn write_remote_word(&self, text: &mut String) {
        match self.remote.panel.title() {
            _ if !self.is_house_ready() => text.push_str(NOT_SET_UP),
            Some(title) => text.push_str(title),
            None => {}
        }
    }

    pub(crate) fn remote_item(&self, index: usize) -> Option<Item> {
        if !self.is_house_ready() {
            return (index == 0).then(|| Item::lead(SET_UP, "").with_icon(SETUP_ICON));
        }
        let Some(line) = index.checked_sub(self.remote_lead()) else {
            let mut word = String::new();
            self.write_house_word(&mut word);
            return Some(Item::lead(HOUSE, word).with_icon(CARDS_ICON));
        };
        Some(to_item(self.remote.panel.line(line)?, self.armed == Some((List::Remote, index))))
    }

    pub(in crate::ui) const fn is_remote_turning(&self) -> bool {
        matches!((self.screen, self.remote.turning), (Some(Screen::Remote), Some(Turning::Until(_))))
    }

    // The wheel turns the chosen tile's value from now on; false where it has none.
    fn begin_remote_turn(&mut self, now_ns: u64) -> bool {
        let line = self.remote.list.selection.checked_sub(self.remote_lead());
        let is_live = self.screen == Some(Screen::Remote) && self.remote.link == Link::Live;
        let has_begun = is_live && line.is_some_and(|line| self.remote.panel.begin_turn(line));
        if has_begun {
            (self.armed, self.remote.turning) = (None, Some(Turning::Until(now_ns + TURN_NS)));
            self.deal_lines(List::Remote, |_| true);
        }
        has_begun
    }

    // The button held on a tile whose value can be turned gives the wheel to it, in place of the robot's ear.
    pub(super) fn hold_remote(&mut self, now_ns: u64) -> bool {
        self.is_remote_turning() || self.begin_remote_turn(now_ns)
    }

    pub(super) fn turn_remote(&mut self, detents: i32, now_ns: u64) {
        self.remote.turning = Some(Turning::Until(now_ns + TURN_NS));
        match self.remote.panel.turn(-detents) {
            Some(order) => self.remote.orders.push(order),
            None => self.swing_line(),
        }
        self.deal_lines(List::Remote, |_| true);
    }

    pub(in crate::ui) fn settle_remote_turn(&mut self, now_ns: u64) {
        self.remote.turning = self.remote.turning.map(|_| Turning::Settles(now_ns + SETTLE_NS));
    }

    fn end_remote_turn(&mut self) {
        self.remote.turning = None;
        if self.remote.panel.end_turn() && self.screen == Some(Screen::Remote) {
            self.deal_lines(List::Remote, |_| true);
        }
    }

    // When a finger that rests on a tile with a value turns it.
    fn remote_touch_due(&self) -> Option<u64> {
        let is_there = self.screen == Some(Screen::Remote) && !self.is_remote_turning();
        let is_live = is_there && self.remote.link == Link::Live;
        let touch = self.touch.as_ref().filter(|touch| is_live && !touch.is_spent && touch.is_tap())?;
        let line = tapped(&self.remote.list, touch)?.checked_sub(self.remote_lead())?;
        self.remote.panel.has_dial(line).then_some(touch.start_ns + TOUCH_HOLD_NS)
    }

    pub(in crate::ui) fn remote_due(&self) -> Option<u64> {
        let turning = self.remote.turning.map(|(Turning::Until(due) | Turning::Settles(due))| due);
        let waiting = self.remote.waiting.map(|(_, at_ns)| at_ns + WAIT_NS);
        [turning, waiting, self.remote.speech.due(), self.remote_touch_due()].into_iter().flatten().min()
    }

    pub(in crate::ui) fn tick_remote(&mut self, now_ns: u64) {
        self.tick_house_answer(now_ns);
        match self.remote.turning {
            Some(Turning::Until(_)) if self.screen != Some(Screen::Remote) => self.end_remote_turn(),
            Some(Turning::Until(due)) if now_ns >= due => self.settle_remote_turn(now_ns),
            Some(Turning::Settles(due)) if now_ns >= due => self.end_remote_turn(),
            _ => {}
        }
        if self.remote.waiting.take_if(|(_, at_ns)| now_ns >= *at_ns + WAIT_NS).is_some() {
            self.remote.is_refused = true;
        }
        if self.remote_touch_due().is_none_or(|due| now_ns < due) {
            return;
        }
        if let Some(touch) = &mut self.touch
            && let Some(item) = tapped(&self.remote.list, touch)
        {
            touch.hold(now_ns);
            self.remote.list.choose(item);
            self.begin_remote_turn(now_ns);
        }
    }

    pub(super) fn pick_remote(&mut self, now_ns: u64) {
        let at = self.remote.list.selection;
        let was_armed = self.armed.take() == Some((List::Remote, at));
        if self.is_remote_turning() {
            return self.settle_remote_turn(now_ns);
        }
        self.remote.is_refused = false;
        let Some(line) = at.checked_sub(self.remote_lead()).filter(|_| self.is_house_ready()) else {
            self.depart(FORWARD);
            return self.open_house();
        };
        // What a click does hangs on the states, which are old until Home Assistant is reached.
        if let Some(row @ Row::Tile(_)) = self.remote.panel.anchor(line)
            && self.remote.link != Link::Live
        {
            self.remote.waiting = Some((row, now_ns));
            return;
        }
        self.click_remote(line, was_armed, now_ns);
    }

    fn click_remote(&mut self, line: usize, was_armed: bool, now_ns: u64) {
        let at = line + self.remote_lead();
        match self.remote.panel.click(line, was_armed) {
            Click::Nothing => self.swing_line(),
            Click::Ask => self.arm(List::Remote, at),
            Click::Turn => drop(self.begin_remote_turn(now_ns)),
            Click::Moved => {
                self.depart(FORWARD);
                self.show_lines(List::Remote, self.remote_line_count(), Some(0));
            }
            Click::Order(order) => {
                self.remote.orders.push(order);
                self.react(Reaction::Nod, now_ns);
                self.deal_lines(List::Remote, |_| true);
            }
        }
    }

    // A finger's tap on a tile; what it is told where the tap did not do it.
    pub(in crate::ui) fn touch_tile(&mut self, row: Row, is_confirmed: bool, now_ns: u64) -> Option<&'static str> {
        self.remote.is_refused = false;
        if self.remote.link != Link::Live {
            self.remote.waiting = Some((row, now_ns));
            return None;
        }
        let line = self.remote.panel.find(row)?;
        match self.remote.panel.click(line, is_confirmed) {
            Click::Ask => return Some("Tap again to confirm"),
            Click::Turn => return Some("Hold, then drag"),
            Click::Order(order) => self.remote.orders.push(order),
            Click::Nothing | Click::Moved => {}
        }
        None
    }

    // A finger sets a tile's value, which stands until the finger is gone and Home Assistant tells it.
    pub(in crate::ui) fn touch_dial(&mut self, now_ns: u64, set: impl FnOnce(&mut Panel) -> Option<Order>) {
        if self.remote.link == Link::Live {
            self.remote.is_refused = false;
            self.remote.orders.extend(set(&mut self.remote.panel));
            self.remote.turning = Some(Turning::Until(now_ns + TURN_NS));
        }
    }

    // Back from another view or from the dashboards to the first view; true where there was one.
    pub(super) fn remote_back(&mut self) -> bool {
        if self.screen != Some(Screen::Remote) || !self.remote.panel.back() {
            return false;
        }
        self.end_remote_turn();
        self.depart(BACKWARD);
        self.show_lines(List::Remote, self.remote_line_count(), Some(0));
        true
    }

    pub(super) fn view_remote<'a>(&'a self, word: &'a mut String) -> View<'a> {
        let Remote { panel, link, is_refused, .. } = &self.remote;
        let subject = match panel.view_title() {
            _ if !self.is_house_ready() => NOT_SET_UP,
            _ if panel.is_choosing() => CHOOSE,
            _ if panel.has_plan() && panel.is_bare() => NOTHING_TO_SHOW,
            Some(title) => {
                let _ = word.write_str(&title);
                word.as_str()
            }
            None => panel.title().unwrap_or_default(),
        };
        let status = match link {
            _ if !self.is_house_ready() => None,
            _ if self.is_remote_turning() => Some(TURN_IT),
            _ if *is_refused => Some(NOT_DONE),
            Link::Failed(fault) => Some(fault_word(*fault)),
            Link::Connecting => Some(CONNECTING),
            Link::Off | Link::Live => None,
        };
        let subject = Some(subject).filter(|subject| !subject.is_empty());
        let words = BarWords { status, subject, speech: Some(write_speech), ..BarWords::default() };
        View::Lines { list: List::Remote, name: REMOTE, words }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::pixel::PixelFormat;
    use crate::domain::house::tests::access;
    use crate::domain::house::{Fault, State as HouseState};
    use crate::domain::remote::{Next, State, Talk};
    use crate::domain::settings::{Settings, Start};
    use crate::gfx::theme::Theme;
    use crate::input::Event;
    use alloc::boxed::Box;
    use alloc::format;

    const CONFIG: &str = r#"{"id":3,"type":"result","success":true,"result":{"views":[{"cards":[{"type":"tile","entity":"light.a"},{"type":"tile","entity":"switch.b"},{"type":"tile","entity":"lock.c"}]},{"title":"Up","cards":[]}]}}"#;
    const STATES: &str = r#"{"id":4,"type":"event","event":{"a":{"light.a":{"s":"on","a":{"brightness":128,"supported_color_modes":["brightness"]}},"switch.b":{"s":"off","a":{}},"lock.c":{"s":"locked","a":{}}}}}"#;

    fn new_ui(start: Start) -> Ui {
        let mut ui = Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new());
        ui.settings = Settings { start, theme: Theme::Werkbank, ..ui.settings };
        ui.relayout();
        let mut house = HouseState::default();
        house.next(0);
        house.end_read(Some(access()));
        let _ = ui.take_house_report(house.take_report(), 0);
        ui
    }

    struct Far(State, Box<Talk>);

    impl Far {
        fn new() -> Far {
            let mut state = State::default();
            state.next(0);
            state.end_read(Some("r1-remote".into()));
            state.set_access(Some(access()));
            state.want(true);
            let Next::Talk(_, talk) = state.next(0) else { panic!("it is asked for") };
            Far(state, talk)
        }

        fn tell(&mut self, ui: &mut Ui, messages: &[&str], now_ns: u64) {
            for message in messages {
                self.1.take(message, 0).unwrap();
                self.0.exchange(&mut self.1, 0).unwrap();
            }
            let _ = ui.take_remote_report(self.0.take_report(), now_ns);
        }
    }

    fn click(ui: &mut Ui, now_ns: u64) {
        ui.handle(Event::PttDown, now_ns);
        ui.handle(Event::PttUp, now_ns);
    }

    fn shown() -> (Ui, Far) {
        let (mut ui, mut far) = (new_ui(Start::Remote), Far::new());
        ui.tick(1);
        assert!(ui.is_remote_wanted(), "the device starts on the dashboard");
        far.tell(&mut ui, &[r#"{"type":"auth_ok"}"#, CONFIG, STATES], 2);
        assert_eq!((ui.remote_line_count(), ui.remote.link), (5, Link::Live));
        (ui, far)
    }

    #[test]
    fn clicks_steer() {
        let (mut ui, mut far) = shown();
        click(&mut ui, 3);
        let orders = format!("{:?}", ui.take_remote_orders());
        assert!(orders.starts_with("[Call(") && orders.contains("light.a"), "{orders}");
        ui.remote.list.choose(2);
        click(&mut ui, 4);
        assert!(ui.take_remote_orders().is_empty(), "a lock opens at a second click");
        assert_eq!(ui.remote_item(2).unwrap().word, CLICK_TO_CONFIRM);
        far.tell(&mut ui, &[r#"{"id":4,"type":"event","event":{"c":{"switch.b":{"+":{"s":"on"}}}}}"#], 5);
        click(&mut ui, 6);
        let orders = format!("{:?}", ui.take_remote_orders());
        assert!(orders.contains("unlock"), "{orders}");
    }

    #[test]
    fn hold_turns_value() {
        let (mut ui, _far) = shown();
        ui.handle(Event::PttDown, 10);
        ui.tick(10 + NANOS_PER_SECOND);
        ui.handle(Event::PttUp, 11 + NANOS_PER_SECOND);
        assert!(ui.is_remote_turning() && ui.screen == Some(Screen::Remote));
        ui.handle(Event::Wheel(-1), 12 + NANOS_PER_SECOND);
        let orders = ui.take_remote_orders();
        assert!(matches!(&orders[..], [Order::Set(entity, _)] if entity == "light.a"), "{orders:?}");
        assert_eq!(ui.remote.list.selection, 0, "the wheel turns the value alone");
        click(&mut ui, 13 + NANOS_PER_SECOND);
        assert!(!ui.is_remote_turning() && ui.take_remote_orders().is_empty(), "the click ends it");
        ui.handle(Event::Wheel(1), 14 + NANOS_PER_SECOND);
        assert_eq!(ui.remote.list.selection, 1);
        ui.handle(Event::PttDown, 2 * NANOS_PER_SECOND);
        ui.tick(3 * NANOS_PER_SECOND);
        assert_eq!(ui.screen, Some(Screen::Chat), "a hold on what has no value talks to the robot");
    }

    #[test]
    fn finger_turns_value() {
        let (mut ui, _far) = shown();
        ui.land_screen();
        ui.remote.list.land();
        let area = ui.remote.list.selection_area().unwrap();
        let at = |down: i32| Event::TouchAt { x: area.x + area.w / 2, y: area.y + area.h / 2 + down };
        ui.handle(at(0), 10);
        assert_eq!(ui.remote_due(), Some(10 + TOUCH_HOLD_NS));
        ui.tick(10 + TOUCH_HOLD_NS);
        assert!(ui.is_remote_turning());
        ui.handle(at(-40), 20 + TOUCH_HOLD_NS);
        let orders = ui.take_remote_orders();
        assert!(matches!(&orders[..], [Order::Set(entity, _)] if entity == "light.a"), "{orders:?}");
        ui.handle(Event::TouchUp, 30 + TOUCH_HOLD_NS);
        assert!(ui.take_remote_orders().is_empty(), "lifted, it switches nothing");
        ui.tick(30 + TOUCH_HOLD_NS + TURN_NS);
        assert!(!ui.is_remote_turning(), "left alone, the wheel goes back to the lines");
    }

    #[test]
    fn click_waits_for_home_assistant() {
        let (mut ui, mut far) = shown();
        far.0.end_talk(Err(Fault::NoAnswer), 0);
        far.tell(&mut ui, &[], 3);
        click(&mut ui, 4);
        assert!(ui.take_remote_orders().is_empty());
        ui.remote.list.choose(1);
        let mut far = Far::new();
        far.tell(&mut ui, &[r#"{"type":"auth_ok"}"#, CONFIG, STATES], 5);
        let orders = format!("{:?}", ui.take_remote_orders());
        assert!(orders.contains("light.a"), "what was clicked, not what is chosen now: {orders}");
        far.0.end_talk(Err(Fault::NoAnswer), 0);
        far.tell(&mut ui, &[], 6);
        click(&mut ui, 7);
        ui.tick(8 + WAIT_NS);
        assert!(ui.remote.is_refused && ui.remote.waiting.is_none(), "one that waited too long is not done");
    }

    #[test]
    fn start_screen_after_long_sleep() {
        let (mut ui, _far) = shown();
        ui.go_home(2);
        ui.tick(3);
        assert_eq!(ui.screen, None, "home is left alone while the device is awake");
        ui.fall_asleep(4);
        assert!(!ui.is_remote_wanted());
        ui.note_wake(5, false);
        assert_eq!(ui.screen, None, "a short sleep keeps the place");
        ui.fall_asleep(6);
        ui.note_wake(6 + 200 * NANOS_PER_SECOND, false);
        assert!(ui.is_remote_wanted());
        let mut plain = new_ui(Start::Home);
        plain.tick(1);
        assert_eq!(plain.screen, None);
    }

    #[test]
    fn views_and_back() {
        let (mut ui, _far) = shown();
        ui.remote.list.choose(3);
        click(&mut ui, 3);
        assert_eq!(ui.remote.panel.view_title().as_deref(), Some("Up"));
        ui.go_back(4);
        assert_eq!((ui.screen, ui.remote.panel.anchor(0)), (Some(Screen::Remote), Some(Row::Tile(0))));
        ui.go_back(5);
        assert_eq!(ui.screen, None);
    }
}
