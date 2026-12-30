use super::act::{Act, Choice, Column, Leaf, Moment};
use super::page::{Look, MARGIN, Page, Part};
use super::*;
use crate::ai::key::{Kept, Report as KeyReport, Service};
use crate::base::pixel::PixelFormat;
use crate::domain::desk::{Access, Order as DeskOrder, Place, State as DeskState, Task};
use crate::domain::dictation::Said;
use crate::domain::house::tests::access;
use crate::domain::house::{self, Order as HouseOrder, State as HouseState};
use crate::domain::keyboard::{Order as KeyboardOrder, Report as KeyboardReport, Stage, Standing};
use crate::domain::remote::{Link, Next, Order as RemoteOrder, Row, State as RemoteState, Talk};
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Settings};
use crate::domain::voice::{Bid, Phase};
use crate::hw::bluetooth::keys::{Chord, Key as BluetoothKey, Layout, Modifier};
use crate::hw::power::Power;
use crate::input::Event;
use crate::ui::screen::action::Action;
use crate::ui::screen::computer::{AWAY_NS, KEPT_NS, LATE_NS};
use crate::ui::{FrameKind, Surface};
use alloc::boxed::Box;
use alloc::{format, vec};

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
            let answers: &[&str] = match &look.place {
                Place::Projects | Place::Everything => &[PROJECTS],
                Place::Project(id) if id == "app-b" => &[r#"{"reviews":[],"tickets":[]}"#, r#"{"threads":[]}"#],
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

    // Moves a finger across the screen in so many milliseconds and lets it go.
    fn swipe(&mut self, from: (i32, i32), to: (i32, i32), length_ms: u64) -> Option<Action> {
        const STEPS: i32 = 10;
        for step in 0..=STEPS {
            self.now += length_ms * MS / STEPS as u64;
            self.ui.tick(self.now);
            let at = (from.0 + (to.0 - from.0) * step / STEPS, from.1 + (to.1 - from.1) * step / STEPS);
            self.put(at.0, at.1);
        }
        let action = self.lift();
        if action.is_none() {
            self.wait(SECOND);
        }
        action
    }

    fn swipe_left(&mut self) {
        self.swipe((400, 300), (150, 300), 500);
    }

    fn swipe_right(&mut self) {
        self.swipe((100, 300), (350, 300), 500);
    }

    fn pull_down(&mut self) {
        self.swipe((240, 5), (240, 400), 500);
    }

    // Rests a finger on a point until its hold is over.
    fn hold(&mut self, (x, y): (i32, i32)) {
        self.put(x, y);
        self.wait(400 * MS);
    }

    fn keep(&mut self, kept: Kept) {
        let _ = self.ui.take_key_report(&KeyReport::with_start(Some(kept), false), self.now);
        self.wait(MS);
    }

    fn open_thread(&mut self) {
        self.pair();
        self.swipe_left();
        self.swipe_left();
        self.tap(&Act::Place(Place::Thread { project: "app-a".into(), thread: 3 }));
        self.wait(SECOND);
        self.pair();
    }

    fn open_proposal(&mut self) {
        self.pair();
        self.swipe_left();
        self.tap(&Act::Place(Place::Proposal { project: "app-a".into(), id: 72 }));
        self.wait(SECOND);
        self.pair();
    }
}

#[test]
fn columns() {
    let mut hand = Hand::new();
    let column = |hand: &Hand| (hand.ui.front.column, hand.ui.screen);
    hand.swipe_right();
    assert_eq!(column(&hand), (Column::Home, Some(Screen::Remote)), "nothing stands left of the first");
    hand.swipe((400, 300), (330, 300), 600);
    assert_eq!(hand.ui.front.column, Column::Home, "a small slow move takes it nowhere");
    hand.swipe((400, 300), (330, 300), 80);
    assert_eq!(column(&hand), (Column::Proposals, Some(Screen::Desk)), "a small quick one does");
    hand.swipe_left();
    assert_eq!(column(&hand), (Column::Chats, Some(Screen::Desk)));
    hand.swipe_left();
    hand.swipe_left();
    assert_eq!(column(&hand), (Column::Computer, Some(Screen::Computer)), "nor right of the last");
    assert!(hand.ui.front.shift.is_none() && !hand.ui.is_animating(), "it came to rest");
    hand.swipe_right();
    assert_eq!(hand.ui.front.column, Column::Chats);
}

#[test]
fn a_moving_column_is_caught() {
    let mut hand = Hand::new();
    for x in [400, 300, 200, 100] {
        hand.put(x, 300);
    }
    hand.now += 10 * MS;
    hand.ui.handle(Event::TouchUp, hand.now);
    assert_eq!(hand.ui.front.column, Column::Proposals);
    hand.now += 20 * MS;
    hand.ui.tick(hand.now);
    let before = hand.ui.front.shift.unwrap().at.at;
    assert!(before > 20.0, "{before}");
    hand.put(200, 300);
    let held = hand.ui.front.shift.unwrap();
    assert!(held.is_held && (held.at.at - before).abs() < 40.0, "it stands under the finger");
    hand.wait(SECOND);
    assert_eq!(hand.ui.front.shift.map(|shift| shift.is_held), Some(true));
    hand.put(400, 300);
    hand.lift();
    hand.wait(SECOND);
    assert_eq!(hand.ui.front.column, Column::Home, "and goes back with it");
}

#[test]
fn starts_on_the_chosen_column() {
    let mut hand = Hand::new();
    hand.ui.await_settings();
    hand.ui.is_start_due = true;
    let settings = Settings { start: Start::Desk, ..Settings::default() };
    let _ = hand.ui.recall(settings);
    hand.wait(MS);
    assert_eq!((hand.ui.front.column, hand.ui.screen), (Column::Proposals, Some(Screen::Desk)));
}

#[test]
fn werkbank_can_be_hidden() {
    let mut hand = Hand::new();
    hand.open_thread();
    assert!(hand.ui.desk_place().is_some());
    hand.pull_down();
    hand.tap(&Act::Leaf(Leaf::Device));
    hand.wait(SECOND);
    let start = Act::Start(Start::Desk);
    assert!(hand.page().area_of(&start, 0).is_some());
    hand.tap(&Act::DeskPages);
    assert!(hand.ui.front.shift.is_none(), "the page of the settings stays where it is");
    assert_eq!((hand.ui.front.leaf, hand.ui.desk_place()), (Some(Leaf::Device), None), "nothing is asked of werkbank");
    assert!(hand.page().area_of(&start, 0).is_none(), "there is one page to start on");
    hand.swipe_right();
    hand.swipe((240, 635), (240, 200), 500);
    let column = |hand: &Hand| (hand.ui.front.column, hand.ui.screen);
    assert_eq!(column(&hand), (Column::Home, Some(Screen::Remote)), "the chat under the settings is gone");
    hand.swipe_left();
    assert_eq!(column(&hand), (Column::Computer, Some(Screen::Computer)), "the computer stands next to Home");
    hand.swipe_left();
    assert_eq!(hand.ui.front.column, Column::Computer);
    hand.swipe_right();
    assert_eq!(hand.ui.front.column, Column::Home);
    hand.press(SECOND);
    assert_eq!(hand.ui.front.column, Column::Home, "the button held leads to no chats");
    let _ = hand.ui.set_settings(Settings { start: Start::Desk, ..hand.ui.settings });
    assert_eq!(hand.ui.start_column(), Column::Home);
    let _ = hand.ui.set_settings(Settings { has_desk_pages: true, ..hand.ui.settings });
    assert_eq!(hand.ui.start_column(), Column::Proposals, "what was chosen before counts again");
    assert!(hand.ui.is_desk_paired() && hand.ui.desk_place().is_some());
    hand.swipe_left();
    assert_eq!(hand.ui.front.column, Column::Proposals);
}

#[test]
fn settings_are_pulled_down_over_a_page() {
    let mut hand = Hand::new();
    hand.open_thread();
    hand.pull_down();
    assert_eq!(hand.ui.screen, Some(Screen::Setup));
    hand.tap(&Act::Leaf(Leaf::Device));
    hand.wait(SECOND);
    assert_eq!(hand.ui.front.leaf, Some(Leaf::Device));
    hand.swipe_right();
    assert_eq!((hand.ui.screen, hand.ui.front.leaf), (Some(Screen::Setup), None));
    hand.swipe((240, 635), (240, 200), 500);
    assert_eq!(
        hand.ui.screen,
        Some(Screen::DeskPage),
        "up from the foot closes them, and does not turn the screen off"
    );
    assert!(hand.ui.is_awake());
}

#[test]
fn a_slider_follows_the_finger() {
    let mut hand = Hand::new();
    hand.pull_down();
    let before = hand.ui.settings.brightness;
    let (x, y) = hand.middle_of(&Act::Slide(super::act::Slider::Brightness));
    hand.put(x, y);
    hand.lift();
    assert_eq!(hand.ui.settings.brightness, before, "a tap leaves it");
    hand.swipe((x, y), (x + 100, y), 400);
    let after = hand.ui.settings.brightness;
    assert!(after > before && after < 100, "{before} to {after}");
}

#[test]
fn the_old_interface_is_a_tap_away() {
    let mut hand = Hand::new();
    hand.pull_down();
    hand.tap(&Act::Leaf(Leaf::Device));
    hand.wait(SECOND);
    let _ = hand.ui.handle(Event::Wheel(-72), hand.now);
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
    hand.pull_down();
    hand.tap(&Act::Leaf(Leaf::Device));
    hand.wait(SECOND);
    let _ = hand.ui.handle(Event::Wheel(-72), hand.now);
    assert_eq!(hand.tap(&Act::PowerOff), None);
    hand.wait(6 * SECOND);
    assert_eq!(hand.tap(&Act::PowerOff), None, "the first tap is long gone");
    assert_eq!(hand.tap(&Act::PowerOff), Some(Action::Power(Power::PowerOff)));
}

#[test]
fn scrolls() {
    let mut hand = Hand::new();
    hand.pull_down();
    hand.tap(&Act::Leaf(Leaf::Pairing));
    hand.wait(SECOND);
    let key = hand.page().key;
    let at = |hand: &mut Hand| hand.ui.front.scroll_mut(key).at.at;
    for y in [400, 380, 360, 340] {
        hand.put(240, y);
    }
    hand.lift();
    let lifted = at(&mut hand);
    assert!(lifted >= 40.0, "{lifted}");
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
    assert_eq!(
        hand.swipe((240, 630), (240, 500), 200),
        Some(Action::Sleep),
        "a swipe up from the foot turns the screen off"
    );
}

#[test]
fn the_side_button() {
    let mut hand = Hand::new();
    assert_eq!(hand.press(SECOND), None);
    assert_eq!(hand.ui.front.column, Column::Chats, "held where nobody listens, it leads to who does");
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
    let tile = |at| Act::Tile(0, Row::Tile(at));
    hand.tap(&tile(1));
    assert!(matches!(hand.ui.take_remote_orders()[..], [RemoteOrder::Call(_)]));
    let (x, y) = hand.middle_of(&tile(0));
    let foot = hand.page().fixed.len();
    hand.hold((x, y));
    assert!(hand.ui.take_remote_orders().is_empty(), "the hold alone changes nothing");
    hand.put(x + 90, y);
    hand.wait(MS);
    assert!(hand.page().fixed.len() > foot, "its value shows large");
    hand.lift();
    assert!(matches!(hand.ui.take_remote_orders()[..], [RemoteOrder::Set(..)]));
    assert_eq!((hand.ui.front.column, hand.page().fixed.len()), (Column::Home, foot));
    hand.tap(&tile(2));
    assert!(hand.ui.take_remote_orders().is_empty(), "a lock asks first");
    hand.tap(&tile(2));
    assert_eq!(hand.ui.take_remote_orders().len(), 1);
    hand.tap(&tile(3));
    assert_eq!(hand.ui.front.choice, Some(Choice::Tile(0, Row::Tile(3))));
    hand.wait(SECOND);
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
    hand.open_proposal();
    hand.swipe_left();
    assert_eq!(hand.ui.screen, Some(Screen::DeskPin), "a swipe on brings the keys");
    hand.swipe_right();
    assert_eq!(hand.ui.screen, Some(Screen::DeskPage));
    let _ = hand.ui.handle(Event::Wheel(-72), hand.now);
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
    let answer = |result| crate::domain::desk::Report { approved: Some(result), ..Default::default() };
    let _ = hand.ui.take_desk_report(answer(Err(crate::domain::desk::Fault::Told("Wrong PIN".into()))), hand.now);
    assert_eq!(hand.ui.screen, Some(Screen::DeskPage), "what went wrong is told on its page");
    let _ = hand.ui.take_desk_report(answer(Ok(())), hand.now);
    assert_eq!((hand.ui.screen, hand.ui.front.column), (Some(Screen::Desk), Column::Proposals));
    assert!(hand.ui.desk.book.reviews()[0].is_approved, "the list tells it until werkbank does");
}

#[test]
fn talks_to_a_chat() {
    let mut hand = Hand::new();
    hand.keep(Kept::default().with(Service::Gemini));
    hand.open_thread();
    hand.hold((240, 200));
    assert!(hand.ui.desk.page.voice.is_talking, "anywhere on the page");
    hand.lift();
    assert!(!hand.ui.desk.page.voice.is_talking);
    let sent = hand.ui.take_desk_bids();
    hand.hold((240, 400));
    hand.put(240, 200);
    hand.lift();
    let left = hand.ui.take_desk_bids();
    assert_ne!(format!("{sent:?}"), format!("{left:?}"), "a finger slid up takes it back");
    assert_eq!(hand.press(SECOND), None, "the side button held talks too");
    assert_eq!(format!("{:?}", hand.ui.take_desk_bids()), format!("{sent:?}"));
    hand.tap(&Act::Type);
    assert!(hand.ui.desk.page.is_typing);
    hand.put(240, 200);
    hand.lift();
    assert!(!hand.ui.desk.page.is_typing, "a tap beside the keys puts them away");
    hand.swipe_right();
    assert_eq!((hand.ui.screen, hand.ui.front.column), (Some(Screen::Desk), Column::Chats));
}

#[test]
fn a_chat_shows_whose_word_it_is_and_what_became_of_it() {
    let mut hand = Hand::new();
    hand.open_thread();
    let say = |hand: &mut Hand, answer: &str| {
        hand.now += 5 * SECOND;
        let crate::domain::desk::Next::Do(Task::Look(look)) = hand.desk.next(hand.now / SECOND) else {
            panic!("the thread is looked at")
        };
        hand.desk.end_look(Ok(look.read(&[answer.as_bytes().to_vec()]).unwrap()), hand.now / SECOND);
        let _ = hand.ui.take_desk_report(hand.desk.take_report(), hand.now);
        hand.wait(MS);
    };
    let has = |hand: &Hand, word: &str| {
        hand.page().parts.iter().any(|part| matches!(&part.look, Look::Text { text, .. } if text == word))
    };
    let asked = r#"{"seq":1,"from":"Claude","mine":false,"text":"Hi"},{"seq":2,"from":"me","mine":true,"text":"Go"}"#;
    say(&mut hand, &format!(r#"{{"messages":[{asked}],"claude":{{"read":0,"working":false}}}}"#));
    assert!(has(&hand, "Sent") && has(&hand, "Claude"));
    let is_bubble = |part: &&Part| matches!(part.look, Look::Plate { radius, .. } if radius > 0);
    let bubbles: Vec<_> = hand.page().parts.iter().filter(is_bubble).map(|part| (part.area, &part.look)).collect();
    let [(theirs, their_look), (own, own_look)] = bubbles[..] else { panic!("two bubbles") };
    assert_eq!((theirs.x, own.x + own.w), (MARGIN, 480 - MARGIN), "theirs at the left, the owner's at the right");
    assert_ne!(format!("{their_look:?}"), format!("{own_look:?}"));
    say(&mut hand, r#"{"messages":[],"claude":{"read":2,"working":true}}"#);
    assert!(has(&hand, "Read by Claude") && has(&hand, "Claude is working\u{2026}") && !has(&hand, "Sent"));
    let dots = |hand: &Hand| format!("{:?}", hand.page().parts);
    let before = dots(&hand);
    let due = hand.ui.front_due().expect("the dots go on");
    hand.wait(due + MS - hand.now);
    assert_ne!(dots(&hand), before);
    say(
        &mut hand,
        r#"{"messages":[{"seq":3,"from":"Claude","mine":false,"text":"Done"}],"claude":{"read":2,"working":false}}"#,
    );
    assert!(!has(&hand, "Read by Claude") && !has(&hand, "Claude is working\u{2026}"));
    assert_eq!(hand.ui.front_due(), None);
}

#[test]
fn talking_without_a_key_asks_for_it() {
    for is_button in [false, true] {
        let mut hand = Hand::new();
        hand.keep(Kept::default().with(Service::Claude));
        hand.open_thread();
        if is_button {
            assert_eq!(hand.press(SECOND), None);
        } else {
            hand.hold((240, 200));
        }
        assert!(hand.ui.take_desk_bids().is_empty(), "nothing is recorded that nobody writes down");
        assert_eq!((hand.ui.screen, hand.ui.keying.subject), (Some(Screen::Key), Scan::Key));
        hand.lift();
        hand.wait(SECOND);
        hand.swipe_right();
        assert_eq!(hand.ui.screen, Some(Screen::DeskPage), "and leads back to the chat");
    }
}

#[test]
fn keys_are_told_apart() {
    let mut hand = Hand::new();
    let words = |hand: &Hand| Service::ALL.map(|service| hand.ui.key_word(service));
    assert_eq!(words(&hand), ["Looking\u{2026}"; 2]);
    let both = Kept::default().with(Service::Claude).with(Service::Gemini);
    hand.keep(both);
    assert_eq!(words(&hand), ["Set", "Set"]);
    let left = Kept::default().with(Service::Claude);
    let _ = hand.ui.take_key_report(&KeyReport::from_recheck(true, Some(left)), hand.now);
    assert_eq!(words(&hand), ["Set", "Refused and removed"]);
    hand.keep(both);
    assert_eq!(words(&hand), ["Set", "Set"]);
    hand.keep(left);
    assert_eq!(words(&hand)[0], "Set");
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
        Hand::pull_down,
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
    hand.tap(&Act::Dismiss("a".into()));
    assert!(hand.shows_card("a"), "a tap meant for what it covered does nothing");
    hand.wait(SECOND);
    let lower = |hand: &mut Hand| hand.swipe((240, 630 - hand.page().rise + 30), (240, 635), 500);
    lower(&mut hand);
    assert!(!hand.shows_card("a"));
    assert_eq!(hand.ui.put_away_count(), 1);
    hand.bring(r#"{"id":"a","title":"A","updated_at":2}"#);
    assert!(hand.shows_card("a"));
    hand.wait(SECOND);
    lower(&mut hand);
    hand.pull_down();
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
    assert_eq!(hand.ui.house.panel.line(1), Some(house::Line::Field { label: "Note", value: "q" }));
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
            1 => drop(hand.ui.handle(Event::Wheel(-2), hand.now)),
            2 => {
                hand.put(400, 300);
                hand.put(200, 300);
            }
            3 => drop(hand.lift()),
            4 => hand.bring(r#"{"id":"a","title":"A","updated_at":1}"#),
            _ => hand.wait(SECOND),
        }
        let kind = hand.ui.render_over(
            &mut Surface::new(&mut kept, 480, 640, 480, PixelFormat::XRGB8888).unwrap(),
            hand.now,
            back,
        );
        back = Some(match kind {
            FrameKind::New(serial) | FrameKind::Same(serial) => serial,
        });
        let mut other = Hand::new();
        core::mem::swap(&mut other.ui.display_list, &mut hand.ui.display_list);
        hand.ui.render_over(
            &mut Surface::new(&mut fresh, 480, 640, 480, PixelFormat::XRGB8888).unwrap(),
            hand.now,
            None,
        );
        core::mem::swap(&mut other.ui.display_list, &mut hand.ui.display_list);
        assert!(kept == fresh, "step {step}");
    }
}

impl Hand {
    // Has the keyboard stand so, on its page.
    fn stand(&mut self, stage: Stage, is_paired: bool) {
        let standing = Standing { stage, is_paired, ..Standing::default() };
        let _ = self.ui.take_keyboard_report(KeyboardReport { standing: Some(standing) });
        self.wait(MS);
    }

    fn open_computer(&mut self) {
        self.keep(Kept::default().with(Service::Gemini));
        (0..3).for_each(|_| self.swipe_left());
        assert_eq!((self.ui.front.column, self.ui.screen), (Column::Computer, Some(Screen::Computer)));
    }

    fn hear(&mut self, words: &str) {
        let said = Said { phase: Phase::Idle, words: vec![words.into()] };
        let _ = self.ui.take_dictation(said, self.now);
        self.wait(MS);
    }
}

#[test]
fn a_computer_is_paired() {
    let mut hand = Hand::new();
    assert!(!hand.ui.is_keyboard_wanted(), "off until its page shows");
    hand.open_computer();
    assert!(hand.ui.is_keyboard_wanted() && !hand.ui.is_dictation_wanted());
    hand.stand(Stage::Off, false);
    hand.tap(&Act::Keyboard(KeyboardOrder::Pair));
    assert_eq!(hand.ui.take_keyboard_orders(), [KeyboardOrder::Pair]);
    hand.stand(Stage::Pairing, false);
    hand.hold((240, 300));
    hand.lift();
    assert!(hand.ui.take_dictation_bids().is_empty(), "nobody is there to type to");
    hand.stand(Stage::Ready, true);
    assert!(hand.ui.is_dictation_wanted());
    hand.pull_down();
    assert!(hand.ui.is_keyboard_wanted(), "the settings leave it connected");
    hand.tap(&Act::Leaf(Leaf::Pairing));
    hand.wait(SECOND);
    let _ = hand.ui.handle(Event::Wheel(-72), hand.now);
    let layout = KeyboardOrder::Layout(Layout::UsInternational);
    hand.tap(&Act::Keyboard(layout.clone()));
    hand.tap(&Act::Keyboard(KeyboardOrder::Forget));
    assert_eq!(hand.ui.take_keyboard_orders(), [layout], "forgetting takes a second tap");
    hand.tap(&Act::Keyboard(KeyboardOrder::Forget));
    assert_eq!(hand.ui.take_keyboard_orders(), [KeyboardOrder::Forget]);
}

#[test]
fn feedback_is_said_and_typed() {
    let mut hand = Hand::new();
    hand.open_computer();
    hand.stand(Stage::Ready, true);
    hand.tap(&Act::Choose(Choice::Programs));
    hand.wait(SECOND);
    hand.tap(&Act::Use(Some(0)));
    hand.wait(SECOND);
    hand.ui.take_keyboard_orders();
    hand.tap(&Act::Talk);
    let form = KeyboardOrder::Press(BluetoothKey::Letter('b').into());
    assert_eq!(hand.ui.take_keyboard_orders(), core::slice::from_ref(&form));
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen]);
    hand.tap(&Act::Said);
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Send]);
    hand.hear("The bridge is too high.");
    hand.hold((240, 560));
    hand.lift();
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Send], "a hold types where the cursor is");
    hand.hear("And red.");
    let typed = |words: &str| KeyboardOrder::Type(words.into());
    assert_eq!(hand.ui.take_keyboard_orders(), [typed("The bridge is too high."), form, typed("And red.")]);
    hand.tap(&Act::Keyboard(KeyboardOrder::Press(BluetoothKey::Enter.into())));
    hand.ui.take_keyboard_orders();
    hand.stand(Stage::Waiting, true);
    hand.hear("Lost?");
    assert!(hand.ui.take_keyboard_orders().is_empty(), "what the computer cannot take waits");
    hand.now += LATE_NS;
    hand.stand(Stage::Ready, true);
    assert!(hand.ui.take_keyboard_orders().is_empty(), "too long for it to be typed by itself");
    hand.tap(&Act::Retype);
    assert_eq!(hand.ui.take_keyboard_orders(), [typed("Lost?")]);
}

#[test]
fn what_is_said_too_early_is_typed_once_the_computer_is_there() {
    let mut hand = Hand::new();
    hand.open_computer();
    hand.stand(Stage::Ready, true);
    hand.tap(&Act::Choose(Choice::Programs));
    hand.wait(SECOND);
    hand.tap(&Act::Use(Some(0)));
    hand.wait(SECOND);
    hand.ui.take_keyboard_orders();
    let there = hand.ui.computer.standing.clone().unwrap();
    let stand = |hand: &mut Hand, stage: Stage| {
        let standing = Some(Standing { stage, ..there.clone() });
        let _ = hand.ui.take_keyboard_report(KeyboardReport { standing });
        hand.wait(MS);
    };
    stand(&mut hand, Stage::Waiting);
    assert_eq!(hand.press(SECOND), None);
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Send], "it listens all the same");
    hand.hear("Too early.");
    assert!(hand.ui.take_keyboard_orders().is_empty());
    stand(&mut hand, Stage::Ready);
    let form = KeyboardOrder::Press(BluetoothKey::Letter('b').into());
    assert_eq!(hand.ui.take_keyboard_orders(), [form, KeyboardOrder::Type("Too early.".into())]);
    hand.wait(SECOND);
    assert!(hand.ui.take_keyboard_orders().is_empty(), "once");
}

#[test]
fn a_program_has_its_keys() {
    let mut hand = Hand::new();
    hand.open_computer();
    hand.stand(Stage::Ready, true);
    hand.tap(&Act::Choose(Choice::Programs));
    hand.wait(SECOND);
    hand.tap(&Act::NewProgram);
    hand.wait(SECOND);
    hand.tap(&Act::Choose(Choice::Chord(Moment::Before)));
    hand.wait(SECOND);
    let command = Chord::default().toggled(Modifier::Command);
    let both = command.with(BluetoothKey::Tab);
    let enter = Chord::from(BluetoothKey::Enter);
    hand.tap(&Act::Chord(Moment::Before, command));
    hand.tap(&Act::Chord(Moment::Before, both));
    hand.tap(&Act::Choose(Choice::Program));
    hand.wait(SECOND);
    hand.tap(&Act::NameProgram);
    hand.wait(SECOND);
    hand.ui.front.keys.set_text("Claude");
    hand.tap(&Act::Done);
    hand.wait(SECOND);
    assert_eq!(hand.ui.front.choice, Some(Choice::Program), "back to what was named");
    hand.tap(&Act::Choose(Choice::Chord(Moment::After)));
    hand.wait(SECOND);
    hand.tap(&Act::Chord(Moment::After, BluetoothKey::Tab.into()));
    hand.tap(&Act::NextChord(Moment::After));
    hand.tap(&Act::Chord(Moment::After, enter));
    let last = hand.ui.take_keyboard_orders().pop();
    assert_eq!(last, Some(KeyboardOrder::Programs(hand.ui.programs().clone())), "what shows is kept");
    assert_eq!(hand.ui.programs().chosen().map(|program| program.name.as_str()), Some("Claude"));
    hand.tap(&Act::Choose(Choice::Program));
    hand.wait(SECOND);
    hand.tap(&Act::CloseSheet);
    hand.wait(SECOND);

    let (before, after) = (KeyboardOrder::Press(both), KeyboardOrder::Press(enter));
    let typed = |words: &str| KeyboardOrder::Type(words.into());
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    assert!(hand.ui.take_keyboard_orders().is_empty(), "a short press is no talk");
    hand.ui.note_wake(hand.now, false);
    hand.hold((240, 560));
    assert_eq!(hand.ui.take_keyboard_orders(), core::slice::from_ref(&before), "as the talk begins");
    hand.lift();
    hand.hear("Hello.");
    assert_eq!(
        hand.ui.take_keyboard_orders(),
        [typed("Hello."), KeyboardOrder::Press(BluetoothKey::Tab.into()), after],
        "the keys after, one by one"
    );
    hand.tap(&Act::Retype);
    assert_eq!(hand.ui.take_keyboard_orders(), [typed("Hello.")], "typed again, nothing is sent again");
    hand.ui.handle(Event::PttDown, hand.now);
    hand.wait(SECOND);
    assert_eq!(hand.ui.take_keyboard_orders(), [before], "the button held");
    hand.ui.handle(Event::PttUp, hand.now);
    hand.wait(MS);

    hand.tap(&Act::Choose(Choice::Programs));
    hand.wait(SECOND);
    hand.tap(&Act::Use(None));
    hand.wait(SECOND);
    hand.ui.take_keyboard_orders();
    hand.hold((240, 560));
    hand.lift();
    hand.hear("Hi.");
    assert_eq!(hand.ui.take_keyboard_orders(), [typed("Hi.")], "without a program the words alone");
}

#[test]
fn the_button_ends_feedback() {
    let mut hand = Hand::new();
    hand.open_computer();
    hand.stand(Stage::Ready, true);
    hand.tap(&Act::Talk);
    assert_eq!(hand.press(50 * MS), None, "it does not turn the screen off");
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Send]);
    assert_eq!(hand.press(SECOND), None);
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Send], "held it talks");
    hand.wait(MS);
    hand.tap(&Act::Talk);
    hand.swipe_right();
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Drop], "leaving the page takes it back");
    assert!(!hand.ui.is_keyboard_wanted());
}

#[test]
fn a_dark_screen_keeps_the_computer() {
    let mut hand = Hand::new();
    hand.open_computer();
    hand.stand(Stage::Waiting, true);
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    assert!(!hand.ui.is_keyboard_wanted(), "no computer is there to keep");
    hand.ui.note_wake(hand.now, false);
    hand.stand(Stage::Ready, true);
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    assert!(hand.ui.is_keyboard_wanted() && !hand.ui.is_dictation_wanted());
    hand.stand(Stage::Waiting, true);
    hand.ui.let_go_kept(hand.now);
    hand.now += AWAY_NS - SECOND;
    hand.ui.let_go_kept(hand.now);
    assert!(hand.ui.is_keyboard_wanted(), "a connection that broke may come back");
    hand.stand(Stage::Ready, true);
    hand.ui.let_go_kept(hand.now);
    hand.now += KEPT_NS - AWAY_NS;
    hand.ui.let_go_kept(hand.now);
    hand.ui.take_dictation_bids();
    assert_eq!(hand.ui.handle(Event::PttDown, hand.now), Some(Action::Wake));
    hand.ui.note_wake(hand.now, false);
    assert_eq!(hand.ui.front.column, Column::Computer, "it wakes where it was left, however long ago");
    hand.now += 50 * MS;
    assert_eq!(hand.ui.handle(Event::PttUp, hand.now), None, "a short press lights the screen and no more");
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Drop]);
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    hand.ui.take_dictation_bids();
    hand.ui.handle(Event::PttDown, hand.now);
    hand.ui.note_wake(hand.now, false);
    hand.now += SECOND;
    hand.ui.handle(Event::PttUp, hand.now);
    assert_eq!(hand.ui.take_dictation_bids(), [Bid::Listen, Bid::Send], "held it talks at once");
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    hand.now += KEPT_NS;
    hand.ui.let_go_kept(hand.now);
    assert!(!hand.ui.is_keyboard_wanted(), "the time is over");
    hand.ui.note_wake(hand.now, false);
    assert_ne!(hand.ui.front.column, Column::Computer);
}

#[test]
fn home_assistant_does_what_is_said() {
    let mut hand = Hand::new();
    hand.keep(Kept::default().with(Service::Gemini));
    hand.connect();
    assert!(hand.ui.is_house_talk_wanted());
    let foot = (240, 610);
    hand.hold(foot);
    assert!(hand.ui.is_front_talking());
    hand.lift();
    assert_eq!(hand.ui.take_house_bids(), [Bid::Listen, Bid::Send]);
    hand.hold(foot);
    hand.put(240, 400);
    hand.lift();
    assert_eq!(hand.ui.take_house_bids(), [Bid::Listen, Bid::Drop], "a finger slid up takes it back");
    assert_eq!(hand.press(SECOND), None);
    assert_eq!(hand.ui.front.column, Column::Home, "the button talks here, and leads nowhere else");
    assert_eq!(hand.ui.take_house_bids(), [Bid::Listen, Bid::Send]);
    let _ = hand.ui.take_remote_orders();
    let said = Said { phase: Phase::Idle, words: vec!["Lamp off".into()] };
    let _ = hand.ui.take_house_said(said, hand.now);
    assert_eq!(hand.ui.take_remote_orders(), [RemoteOrder::Say("Lamp off".into())]);
    assert_eq!(hand.ui.remote.speech.voice.phase, Phase::Thinking);
    hand.remote.order(RemoteOrder::Say("Lamp off".into()));
    assert_eq!(hand.press(50 * MS), Some(Action::Sleep));
    assert!(hand.ui.is_remote_wanted(), "put away at once, the device still has it done");
    hand.ui.note_wake(hand.now, false);
    hand.tell(&[
        STATES,
        r#"{"id":5,"type":"result","success":false}"#,
        r#"{"id":6,"type":"event","event":{"type":"intent-end","data":{"intent_output":{"response":{"speech":{"plain":{"speech":"It is off."}},"response_type":"action_done"}}}}}"#,
    ]);
    assert_eq!(hand.ui.remote.speech.voice.phase, Phase::Idle);
    assert!(hand.ui.remote.speech.answer.as_ref().is_some_and(|(answer, _)| answer.words == "It is off."));
    hand.wait(11 * SECOND);
    assert!(hand.ui.remote.speech.answer.is_none(), "the answer makes way by itself");
}

#[test]
fn what_is_said_and_lost_is_told() {
    let mut hand = Hand::new();
    hand.keep(Kept::default().with(Service::Gemini));
    hand.connect();
    let said = Said { phase: Phase::Idle, words: vec!["Lamp off".into()] };
    let _ = hand.ui.take_house_said(said, hand.now);
    hand.remote.order(RemoteOrder::Say("Lamp off".into()));
    hand.tell(&[STATES]);
    hand.remote.end_talk(Err(house::Fault::NoAnswer), 0);
    let _ = hand.ui.take_remote_report(hand.remote.take_report(), hand.now);
    assert!(hand.ui.remote.speech.answer.as_ref().is_some_and(|(answer, _)| !answer.is_done));
    assert_eq!(hand.ui.remote.speech.voice.phase, Phase::Idle, "it waits for nothing any more");
}

#[test]
fn talking_to_the_house_without_a_key_asks_for_it() {
    let mut hand = Hand::new();
    hand.keep(Kept::default().with(Service::Claude));
    hand.connect();
    hand.hold((240, 610));
    assert!(hand.ui.take_house_bids().is_empty());
    assert_eq!((hand.ui.screen, hand.ui.keying.subject), (Some(Screen::Key), Scan::Key));
}
