use super::act::{Act, Choice, Slider, Tab};
use super::page::Page;
use super::*;
use crate::base::pixel::PixelFormat;
use crate::domain::desk::{Access, Order as DeskOrder, Place, State as DeskState, Task};
use crate::domain::house::tests::access;
use crate::domain::house::{self, Order as HouseOrder, State as HouseState};
use crate::domain::remote::{Link, Next, Order as RemoteOrder, Row, State as RemoteState, Talk};
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Settings};
use crate::hw::power::Power;
use crate::input::Event;
use crate::ui::screen::action::Action;
use alloc::boxed::Box;

const MS: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MS;
const PROJECTS: &str = r#"{"projects":[{"id":"app-a","name":"Maple","waiting":{"reviews":1,"questions":2}},{"id":"app-b","name":"Birch"}]}"#;
const BOARD: &str = r#"{"reviews":[{"id":72,"title":"A door for the device"}],"tickets":[]}"#;
const THREADS: &str = r#"{"threads":[{"id":3,"title":"Main"}]}"#;
const PROPOSAL: &str = r#"{"id":72,"title":"A door","summary":"What it is.","status":"review","revision":4,"body":"How it is done.","needsPage":false}"#;
const CONFIG: &str = r#"{"id":3,"type":"result","success":true,"result":{"views":[{"cards":[{"type":"tile","entity":"light.a"},{"type":"tile","entity":"switch.b"},{"type":"tile","entity":"lock.c"},{"type":"tile","entity":"select.d"}]},{"title":"Up","cards":[]}]}}"#;
const STATES: &str = r#"{"id":4,"type":"event","event":{"a":{"light.a":{"s":"on","a":{"brightness":128,"supported_color_modes":["brightness"]}},"switch.b":{"s":"off","a":{}},"lock.c":{"s":"locked","a":{}},"select.d":{"s":"low","a":{"options":["low","high"]}}}}}"#;

struct Hand {
    ui: Ui,
    desk: DeskState,
    house: HouseState,
    remote: RemoteState,
    talk: Option<Box<Talk>>,
    now: u64,
}

impl Hand {
    fn new() -> Hand {
        let ui = Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new()).with_touch();
        let (desk, house, remote) = (DeskState::default(), HouseState::default(), RemoteState::default());
        let mut hand = Hand { ui, desk, house, remote, talk: None, now: 10 * SECOND };
        hand.wait(MS);
        hand
    }

    fn wait(&mut self, length_ns: u64) {
        let steps = (length_ns / (16 * MS)).max(1);
        for _ in 0..steps {
            self.now += length_ns / steps;
            self.ui.tick(self.now);
        }
        self.ui.ready_front(self.now);
    }

    fn pair(&mut self) {
        let messages = "{\"messages\":[]}";
        let token = format!(r#"{{"token":"wbr_{}"}}"#, "a".repeat(43));
        if !self.ui.is_desk_paired() {
            self.desk.end_read(Access::from_pairing("https://desk.example.org/r1", token.as_bytes()).unwrap());
        }
        let _ = self.ui.take_desk_report(self.desk.take_report(), self.now);
        self.desk.want(self.ui.desk_place());
        while let crate::domain::desk::Next::Do(Task::Look(look)) = self.desk.next(self.now / SECOND) {
            let answers: &[&str] = match look.place {
                Place::Projects => &[PROJECTS],
                Place::Project(_) => &[BOARD, THREADS],
                Place::Thread { .. } => &[messages],
                Place::Proposal { .. } => &[PROPOSAL],
            };
            let answers: Vec<Vec<u8>> = answers.iter().map(|answer| answer.as_bytes().to_vec()).collect();
            self.desk.end_look(Ok(look.read(&answers).unwrap()), self.now / SECOND);
        }
        let _ = self.ui.take_desk_report(self.desk.take_report(), self.now);
        self.wait(MS);
    }

    fn connect(&mut self) {
        self.house.next(0);
        self.house.end_read(Some(access()));
        let _ = self.ui.take_house_report(self.house.take_report(), self.now);
        self.remote.next(0);
        self.remote.end_read(Some("r1-remote".into()));
        self.remote.set_access(Some(access()));
        self.remote.want(true);
        let Next::Talk(_, talk) = self.remote.next(0) else { panic!("it is asked for") };
        self.talk = Some(talk);
        self.tell(&[r#"{"type":"auth_required"}"#, r#"{"type":"auth_ok"}"#, CONFIG, STATES]);
        assert_eq!(self.ui.remote.link, Link::Live);
    }

    fn tell(&mut self, messages: &[&str]) {
        let talk = self.talk.as_mut().unwrap();
        for message in messages {
            talk.take(message, 0).unwrap();
            self.remote.exchange(talk, 0).unwrap();
        }
        let _ = self.ui.take_remote_report(self.remote.take_report(), self.now);
        self.wait(MS);
    }

    // Has the cards reach the screen, as the thread of Home Assistant does.
    fn bring(&mut self, cards: &str) {
        self.house.want(true, Some(Vec::new()), 0);
        self.house.next(self.now / SECOND);
        let cards = house::read_cards(format!(r#"{{"cards":[{cards}]}}"#).as_bytes()).unwrap();
        self.house.end_look(Ok(house::Found { cards, states: Vec::new() }), self.now / SECOND);
        let _ = self.ui.take_house_report(self.house.take_report(), self.now);
        self.wait(MS);
    }

    fn page(&self) -> &Page {
        self.ui.front.sheet.as_ref().unwrap_or(&self.ui.front.page)
    }

    fn put(&mut self, x: i32, y: i32) {
        self.now += 10 * MS;
        assert_eq!(self.ui.handle(Event::TouchAt { x, y }, self.now), None);
    }

    fn lift(&mut self) -> Option<Action> {
        self.now += 10 * MS;
        let action = self.ui.handle(Event::TouchUp, self.now);
        if self.ui.is_awake() {
            self.wait(MS);
        }
        action
    }

    fn middle_of(&self, act: &Act) -> (i32, i32) {
        let page = self.page();
        let area = page.area_of(act, self.ui.front.offset(page)).unwrap_or_else(|| panic!("no {act:?} shows"));
        (area.x + area.w / 2, area.y + area.h / 2)
    }

    fn tap(&mut self, act: &Act) -> Option<Action> {
        let (x, y) = self.middle_of(act);
        self.put(x, y);
        self.lift()
    }

    fn press(&mut self, length_ns: u64) -> Option<Action> {
        self.ui.handle(Event::PttDown, self.now);
        self.now += length_ns;
        self.ui.handle(Event::PttUp, self.now)
    }

    fn shows_card(&self, id: &str) -> bool {
        self.ui.front.sheet.is_some() && self.ui.front.card.as_ref().is_some_and(|card| card.0 == id)
    }

    fn open_thread(&mut self) {
        self.pair();
        self.tap(&Act::Tab(Tab::Desk));
        self.tap(&Act::Place(Place::Project("app-a".into())));
        self.pair();
        self.tap(&Act::Place(Place::Thread { project: "app-a".into(), thread: 3 }));
        self.pair();
    }
}

#[test]
fn tabs() {
    let mut hand = Hand::new();
    for (tab, screen) in [(Tab::Desk, Screen::Desk), (Tab::Setup, Screen::Setup), (Tab::Home, Screen::Remote)] {
        hand.tap(&Act::Tab(tab));
        assert_eq!((hand.ui.front.tab, hand.ui.screen), (tab, Some(screen)));
    }
}

#[test]
fn starts_on_the_chosen_tab() {
    let mut hand = Hand::new();
    hand.ui.await_settings();
    hand.ui.is_start_due = true;
    let settings = Settings { start: Start::Desk, ..Settings::default() };
    let _ = hand.ui.recall(settings);
    hand.wait(MS);
    assert_eq!(hand.ui.screen, Some(Screen::Desk));
}

#[test]
fn the_old_interface_is_a_tap_away() {
    let mut hand = Hand::new();
    hand.tap(&Act::Tab(Tab::Setup));
    hand.ui.scroll_by(5_000);
    let old = Act::Setting(Setting::OldInterface);
    hand.tap(&old);
    assert!(hand.ui.is_touch(), "one tap only asks");
    hand.tap(&old);
    assert!(!hand.ui.is_touch());
    assert_eq!((hand.ui.screen, hand.ui.does_robot_live()), (None, true));
    let _ = hand.ui.set_settings(Settings { is_old_interface: false, ..hand.ui.settings });
    hand.wait(MS);
    assert!(hand.ui.does_front_show());
}

#[test]
fn power_off_asks_first() {
    let mut hand = Hand::new();
    hand.tap(&Act::Tab(Tab::Setup));
    hand.ui.scroll_by(5_000);
    assert_eq!(hand.tap(&Act::PowerOff), None);
    hand.wait(6 * SECOND);
    assert_eq!(hand.tap(&Act::PowerOff), None, "the first tap is long gone");
    assert_eq!(hand.tap(&Act::PowerOff), Some(Action::Power(Power::PowerOff)));
}

#[test]
fn scrolls_and_swipes() {
    let mut hand = Hand::new();
    hand.tap(&Act::Tab(Tab::Setup));
    let key = hand.page().key;
    let at = |hand: &mut Hand| hand.ui.front.scroll_mut(key).at.at;
    for y in [400, 380, 340, 300] {
        hand.put(240, y);
    }
    hand.lift();
    let lifted = at(&mut hand);
    assert!(lifted >= 80.0, "{lifted}");
    hand.wait(3 * SECOND);
    assert!(at(&mut hand) > lifted, "it glides on");
    assert!(!hand.ui.is_animating());
    for y in [200, 400, 550, 550] {
        hand.put(240, y);
    }
    hand.lift();
    hand.wait(3 * SECOND);
    assert_eq!(at(&mut hand), 0.0, "it springs back to its top");
    hand.ui.handle(Event::Wheel(-1), hand.now);
    assert!(at(&mut hand) > 0.0);
    hand.tap(&Act::Tab(Tab::Home));
    for y in [630, 600, 540] {
        hand.put(240, y);
    }
    assert_eq!(hand.lift(), Some(Action::Sleep), "a swipe up from the foot turns the screen off");
}

#[test]
fn the_side_button_turns_the_screen_off() {
    let mut hand = Hand::new();
    assert_eq!(hand.press(100 * MS), Some(Action::Sleep));
    hand.ui.handle(Event::PttDown, hand.now);
    hand.ui.note_wake(hand.now, false);
    assert_eq!(hand.ui.handle(Event::PttUp, hand.now), None, "the press that wakes it does no more");
    assert!(hand.ui.is_awake());
}

#[test]
fn tiles() {
    let mut hand = Hand::new();
    hand.connect();
    let _ = hand.ui.take_remote_orders();
    hand.tap(&Act::Tile(0, Row::Tile(1)));
    assert!(matches!(hand.ui.take_remote_orders()[..], [RemoteOrder::Call(_)]));
    let light = Act::Slide(Slider::Tile(0, Row::Tile(0)));
    let (x, y) = hand.middle_of(&light);
    for by in [0, 20, 60, 100] {
        hand.put(x + by, y);
    }
    hand.lift();
    assert!(matches!(hand.ui.take_remote_orders()[..], [.., RemoteOrder::Set(..)]));
    hand.tap(&Act::Tile(0, Row::Tile(2)));
    assert!(hand.ui.take_remote_orders().is_empty(), "a lock asks first");
    hand.tap(&Act::Tile(0, Row::Tile(2)));
    assert_eq!(hand.ui.take_remote_orders().len(), 1);
    hand.ui.scroll_by(1_000);
    hand.tap(&Act::Tile(0, Row::Tile(3)));
    assert_eq!(hand.ui.front.choice, Some(Choice::Tile(0, Row::Tile(3))));
    hand.tap(&Act::Pick(1, "high".into()));
    assert!(matches!(hand.ui.take_remote_orders()[..], [RemoteOrder::Set(..)]));
    assert!(hand.ui.front.sheet.is_none());
}

#[test]
fn a_dragged_page_presses_nothing() {
    let mut hand = Hand::new();
    hand.connect();
    let (x, y) = hand.middle_of(&Act::Tile(0, Row::Tile(1)));
    for by in [0, 20, 30] {
        hand.put(x, y - by);
    }
    hand.lift();
    assert!(hand.ui.take_remote_orders().is_empty());
}

#[test]
fn approves_with_a_pin() {
    let mut hand = Hand::new();
    hand.pair();
    hand.tap(&Act::Tab(Tab::Desk));
    hand.tap(&Act::Place(Place::Project("app-a".into())));
    hand.pair();
    hand.tap(&Act::Place(Place::Proposal { project: "app-a".into(), id: 72 }));
    hand.pair();
    hand.tap(&Act::Approve);
    for digit in "12".chars() {
        hand.tap(&Act::Digit(digit));
    }
    hand.tap(&Act::Erase);
    for digit in "34567".chars() {
        hand.tap(&Act::Digit(digit));
    }
    let orders = hand.ui.take_desk_orders();
    assert!(
        matches!(&orders[..], [DeskOrder::Approve { id: 72, revision: 4, pin, .. }] if pin == "134567"),
        "the last digit sends it"
    );
    assert_eq!(hand.ui.screen, Some(Screen::DeskPage));
}

#[test]
fn talks_to_a_chat() {
    let mut hand = Hand::new();
    hand.open_thread();
    let (x, y) = hand.middle_of(&Act::Talk);
    hand.put(x, y);
    assert!(hand.ui.desk.page.voice.is_talking);
    hand.wait(SECOND);
    hand.lift();
    assert!(!hand.ui.desk.page.voice.is_talking);
    let sent = hand.ui.take_desk_bids();
    hand.put(x, y);
    hand.wait(SECOND);
    hand.put(x, y - 200);
    hand.lift();
    let left = hand.ui.take_desk_bids();
    assert_ne!(format!("{sent:?}"), format!("{left:?}"), "a finger that slides off takes it back");
    assert_eq!(hand.press(SECOND), None, "the side button held talks too");
    assert_eq!(format!("{:?}", hand.ui.take_desk_bids()), format!("{sent:?}"));
    hand.tap(&Act::Back);
    hand.tap(&Act::Back);
    assert_eq!(hand.ui.desk.book.project_name(), None);
}

#[test]
fn cards_cover_every_page() {
    let pages: [fn(&mut Hand); 7] = [
        |_| {},
        |hand| hand.connect(),
        Hand::open_thread,
        |hand| {
            hand.open_thread();
            hand.tap(&Act::Type);
        },
        |hand| drop(hand.tap(&Act::Tab(Tab::Setup))),
        |hand| hand.ui.begin_scan(Scan::Desk),
        |hand| hand.ui.open_networks(),
    ];
    for open in pages {
        let mut hand = Hand::new();
        open(&mut hand);
        let screen = hand.ui.screen;
        hand.house.next(0);
        hand.house.end_read(Some(access()));
        hand.bring(r#"{"id":"empty"}"#);
        assert!(hand.shows_card("empty"), "on {screen:?}, though it says nothing");
        hand.wait(SECOND);
        hand.tap(&Act::Dismiss("empty".into()));
        assert!(hand.ui.front.sheet.is_none());
        assert_eq!(hand.ui.screen, screen, "what it covered stands as it was");
        assert!(matches!(hand.ui.take_house_orders()[..], [.., HouseOrder::Press(_)]));
    }
}

#[test]
fn cards_put_away_come_back_with_news() {
    let mut hand = Hand::new();
    hand.connect();
    hand.bring(r#"{"id":"a","title":"A","updated_at":1}"#);
    hand.tap(&Act::Later("a".into()));
    assert!(hand.shows_card("a"), "a tap meant for what it covered does nothing");
    hand.wait(SECOND);
    hand.tap(&Act::Later("a".into()));
    assert!(!hand.shows_card("a"));
    assert_eq!(hand.ui.put_away_count(), 1);
    hand.bring(r#"{"id":"a","title":"A","updated_at":2}"#);
    assert!(hand.shows_card("a"));
    hand.wait(SECOND);
    hand.tap(&Act::Later("a".into()));
    hand.tap(&Act::Cards);
    assert!(hand.shows_card("a"));
}

#[test]
fn cards_wake_the_device() {
    let mut hand = Hand::new();
    hand.connect();
    hand.bring(r#"{"id":"a","title":"A","updated_at":1}"#);
    let _ = hand.ui.take_card_wake();
    hand.press(MS);
    assert!(!hand.ui.is_awake());
    hand.house.want(true, Some(Vec::new()), 0);
    hand.now += 60 * SECOND;
    hand.house.next(hand.now / SECOND);
    let cards = house::read_cards(br#"{"cards":[{"id":"b","updated_at":2}]}"#).unwrap();
    hand.house.end_look(Ok(house::Found { cards, states: Vec::new() }), hand.now / SECOND);
    let _ = hand.ui.take_house_report(hand.house.take_report(), hand.now);
    assert_eq!(hand.ui.take_card_wake(), Some(Action::Wake));
    assert_eq!(hand.ui.take_card_wake(), None);
}

#[test]
fn a_card_takes_what_is_typed() {
    let mut hand = Hand::new();
    hand.connect();
    hand.bring(r#"{"id":"a","title":"A","updated_at":1,"body":[{"type":"text_field","key":"n","label":"Note"}]}"#);
    hand.wait(SECOND);
    let line = hand.ui.house.panel.anchor(1).unwrap();
    hand.tap(&Act::CardLine(line));
    let top = hand.ui.front.keys.top();
    hand.put(24, top + 20);
    hand.lift();
    hand.tap(&Act::Done);
    assert_eq!(
        hand.ui.house.panel.line(1),
        Some(house::Line::Field { label: "Note", value: "q" })
    );
    assert!(hand.shows_card("a"));
}

#[test]
fn frames_drawn_over_match_whole_ones() {
    let mut hand = Hand::new();
    hand.connect();
    let mut kept = vec![0; 480 * 640];
    let mut fresh = kept.clone();
    let mut back = None;
    for step in 0..6 {
        match step {
            1 => hand.ui.scroll_by(90),
            2 => hand.put(100, 300),
            3 => drop(hand.lift()),
            4 => hand.bring(r#"{"id":"a","title":"A","updated_at":1}"#),
            _ => hand.wait(SECOND),
        }
        hand.ui.render_over(&mut Surface::new(&mut kept, 480, 640), hand.now, back);
        back = Some(hand.ui.frame);
        let mut other = Hand::new();
        core::mem::swap(&mut other.ui.display_list, &mut hand.ui.display_list);
        hand.ui.render_over(&mut Surface::new(&mut fresh, 480, 640), hand.now, None);
        core::mem::swap(&mut other.ui.display_list, &mut hand.ui.display_list);
        assert!(kept == fresh, "step {step}");
    }
}
