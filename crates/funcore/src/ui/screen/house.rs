use super::bar::BarWords;
use super::typing::KeyboardId;
use super::{BACKWARD, FORWARD, Screen, View};
use crate::domain::cause::Cause;
use crate::domain::chat::tools::Destination;
use crate::domain::house::{Click, Fault, Line, Order, Panel, Piece, Press, Report, Standing, Style, Typing};
use crate::domain::scene::{FORGET, HOUSE};
use crate::domain::uses::Use;
use crate::ui::Ui;
use crate::ui::grid::Grid;
use crate::ui::item::Item;
use crate::ui::keys::Keyboard;
use crate::ui::robot::Reaction;
use crate::ui::view::lines::List;
use crate::ui::words::{OFF, ON, cause_word};
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const SCAN_ICON: &str = icon!("qr_code_scanner");
const ADDRESS_ICON: &str = icon!("link");
const FORGET_ICON: &str = icon!("link_off");
const CARD_ICON: &str = icon!("dashboard");
const TEXT_ICON: &str = icon!("notes");
const BUTTON_ICON: &str = icon!("touch_app");
const PRIMARY_ICON: &str = icon!("play_circle");
const DANGER_ICON: &str = icon!("warning");
const FIELD_ICON: &str = icon!("edit");
const SWITCH_ICONS: [&str; 2] = [icon!("toggle_off"), icon!("toggle_on")];
const SLIDER_ICON: &str = icon!("tune");
const SELECT_ICON: &str = icon!("list");
const ENTITY_ICON: &str = icon!("sensors");
const IMAGE_ICON: &str = icon!("image");
pub(super) const ICONS: [&str; 15] = [
    SCAN_ICON,
    ADDRESS_ICON,
    FORGET_ICON,
    CARD_ICON,
    TEXT_ICON,
    BUTTON_ICON,
    PRIMARY_ICON,
    DANGER_ICON,
    FIELD_ICON,
    SWITCH_ICONS[0],
    SWITCH_ICONS[1],
    SLIDER_ICON,
    SELECT_ICON,
    ENTITY_ICON,
    IMAGE_ICON,
];
pub(super) const TOKEN_OR_ADDRESS: &str = "OF THE TOKEN OR THE ADDRESS";
const NOT_SET_UP: &str = "NOT SET UP";
const NO_CARDS: &str = "NO CARDS";
const NEEDS_TOKEN: &str = "A TOKEN IS MISSING";
const NEEDS_ADDRESS: &str = "THE ADDRESS IS MISSING";
const IS_READY: &str = "CONNECTED FROM NOW ON";
const ADDRESS: &str = "ADDRESS";
const CLICK_TO_DISMISS: &str = "CLICK TO TAKE IT AWAY";
const CLICK_TO_FORGET: &str = "CLICK TO FORGET IT";
const ELSEWHERE: &str = "OPENS ON A PHONE ONLY";
const PICTURE: &str = "PICTURE";
const PICTURE_WORD: &str = "SHOWS ON A PHONE ONLY";
const NOT_CHOSEN: &str = "NOT CHOSEN";
const NOT_TOLD: &str = "...";
// The lines while the connection is not whole: the scan's, then the one the address is typed by.
const SCAN_LINE: usize = 0;
const ADDRESS_LINE: usize = 1;
const SETUP_LINES: usize = 2;

pub(in crate::ui) const fn fault_word(fault: Fault) -> &'static str {
    match fault {
        Fault::Offline => cause_word(Cause::NoNetwork),
        Fault::NoAnswer => cause_word(Cause::NoAnswer),
        Fault::Refused => "TOKEN REFUSED",
        Fault::Missing => "NO MINIEM THERE",
    }
}

pub(crate) struct House {
    pub(in crate::ui) standing: Standing,
    pub(in crate::ui) panel: Panel,
    fault: Option<Fault>,
    // What the keys are up for: a card's value, or the address where there is none.
    typing: Option<Typing>,
    pub(in crate::ui) orders: Vec<Order>,
    pub(crate) list: Grid,
    pub(in crate::ui) keys: Keyboard,
}

impl House {
    pub(crate) fn new(keys: Keyboard) -> House {
        House {
            standing: Standing::default(),
            panel: Panel::default(),
            fault: None,
            typing: None,
            orders: Vec::new(),
            list: Grid::empty(),
            keys,
        }
    }
}

fn write_list_speech(ui: &Ui, text: &mut String) {
    let _ = match (ui.is_house_ready(), ui.house.panel.card_count()) {
        (false, _) => text.write_str("Show me the way to Home Assistant."),
        (true, 0) => text.write_str("The house has nothing to say."),
        (true, 1) => text.write_str("The house has one card for you."),
        (true, count) => write!(text, "The house has {count} cards for you."),
    };
}

fn write_keys_speech(_: &Ui, text: &mut String) {
    text.push_str("I listen.");
}

fn to_item(line: Line<'_>) -> Item {
    match line {
        Line::Title { title, subtitle } => Item::new(title, subtitle).with_icon(CARD_ICON),
        Line::Text(text) => Item::new(text, "").with_icon(TEXT_ICON),
        Line::Button { label, is_elsewhere: true, .. } => {
            Item::new(label, ELSEWHERE).with_icon(BUTTON_ICON).with_faint(true)
        }
        Line::Button { label, style, .. } => Item::lead(label, "").with_icon(match style {
            Style::Primary => PRIMARY_ICON,
            Style::Secondary => BUTTON_ICON,
            Style::Danger => DANGER_ICON,
        }),
        Line::Field { label, value } => Item::lead(label, value).with_icon(FIELD_ICON),
        Line::Switch { label, is_on } => {
            Item::new(label, if is_on { ON } else { OFF }).with_icon(SWITCH_ICONS[usize::from(is_on)])
        }
        Line::Slider { label, value } => Item::new(label, value).with_icon(SLIDER_ICON),
        Line::Select { label, chosen } => Item::new(label, chosen.unwrap_or(NOT_CHOSEN)).with_icon(SELECT_ICON),
        Line::Entity { label, state } => Item::new(label, state.unwrap_or(NOT_TOLD)).with_icon(ENTITY_ICON),
        Line::Image => Item::new(PICTURE, PICTURE_WORD).with_icon(IMAGE_ICON).with_faint(true),
    }
}

impl Ui {
    /// The entities whose states the screen shows, while Home Assistant's cards are on it; none while they are not.
    pub fn house_entities(&self) -> Option<Vec<String>> {
        let does_list = matches!(self.screen, Some(Screen::House | Screen::HouseKeys));
        let does_show = self.is_awake() && (does_list || self.is_touch());
        does_show.then(|| self.house.panel.entities())
    }

    /// What the screens asked of Home Assistant's thread since this was last asked.
    pub fn take_house_orders(&mut self) -> Vec<Order> {
        core::mem::take(&mut self.house.orders)
    }

    /// Takes the report of Home Assistant's thread; true if the screen changed.
    #[must_use]
    pub fn take_house_report(&mut self, report: Report, now_ns: u64) -> bool {
        let Report { standing, cards, states, has_news, is_kept, fault, access: _ } = report;
        let was_led = self.house_card_count() > 0;
        let mut has_changed = standing.is_some() || cards.is_some() || fault.is_some();
        if let Some(standing) = standing {
            self.house.standing = standing;
        }
        if let Some(cards) = cards {
            let anchor = self.house.panel.anchor(self.house.list.selection);
            self.house.panel.take_cards(cards);
            self.stand_on(anchor);
        }
        if let Some(states) = states {
            has_changed |= self.house.panel.take_states(states);
        }
        if let Some(fault) = fault {
            self.house.fault = fault;
        }
        if has_news {
            self.notice(true);
            self.note_card_news();
        }
        let is_window_changed = is_kept.is_some_and(|is_kept| self.note_piece_kept(is_kept, now_ns));
        let is_remote_changed = has_changed && self.note_remote_house(was_led);
        has_changed && self.note_house_change() || is_remote_changed || is_window_changed
    }

    // Keeps the chosen line on what it stood on as cards come and go around it, so that a click never lands on a button that moved there; where that is gone, on the first card's title.
    fn stand_on(&mut self, anchor: Option<(String, Option<usize>)>) {
        self.armed.take_if(|(list, _)| *list == List::House);
        if let Some(anchor) = anchor {
            let line = self.house.panel.find(&anchor).unwrap_or(0);
            if self.screen == Some(Screen::House) && line != self.house.list.selection {
                self.show_lines(List::House, self.house_line_count(), Some(line));
            }
        }
    }

    fn note_house_change(&mut self) -> bool {
        let does_show = self.screen == Some(Screen::House) || self.does_front_show();
        if does_show {
            self.lay_house();
        }
        self.redeal_lines(&[Use::Open(Destination::House)]) || does_show
    }

    pub(super) fn house_card_count(&self) -> usize {
        self.house.panel.card_count()
    }

    pub(in crate::ui) const fn is_house_ready(&self) -> bool {
        self.house.standing.is_ready()
    }

    // What the connection still needs, as the window tells once it kept a piece.
    pub(in crate::ui) const fn house_need(&self) -> &'static str {
        match (&self.house.standing.address, self.house.standing.has_token) {
            (Some(_), true) => IS_READY,
            (Some(_), false) => NEEDS_TOKEN,
            (None, _) => NEEDS_ADDRESS,
        }
    }

    pub(super) fn write_house_word(&self, text: &mut String) {
        let _ = match (self.is_house_ready(), self.house.fault, self.house.panel.card_count()) {
            (false, ..) => text.write_str(NOT_SET_UP),
            (true, Some(fault), _) => text.write_str(fault_word(fault)),
            (true, None, 0) => text.write_str(NO_CARDS),
            (true, None, 1) => text.write_str("1 CARD"),
            (true, None, count) => write!(text, "{count} CARDS"),
        };
    }

    fn house_line_count(&self) -> usize {
        // The line that forgets the connection stands last.
        if self.is_house_ready() { self.house.panel.line_count() + 1 } else { SETUP_LINES }
    }

    pub(super) fn open_house(&mut self) {
        self.armed = None;
        self.show_lines(List::House, self.house_line_count(), None);
        self.screen = Some(Screen::House);
    }

    // Lays the list anew as the cards stand, on the line it stood on.
    pub(super) fn lay_house(&mut self) {
        let count = self.house_line_count();
        self.armed.take_if(|(list, at)| *list == List::House && *at >= count);
        let selection = self.house.list.selection.min(count - 1);
        self.house.list.choose(selection);
        self.lay_lines(List::House, count);
    }

    pub(crate) fn house_item(&self, index: usize) -> Option<Item> {
        let is_armed = self.armed == Some((List::House, index));
        let address = self.house.standing.address.as_deref();
        if !self.is_house_ready() {
            return match index {
                SCAN_LINE => Some(Item::lead("SCAN QR CODE", TOKEN_OR_ADDRESS).with_icon(SCAN_ICON)),
                ADDRESS_LINE => Some(Item::lead(ADDRESS, address.unwrap_or(NOT_SET_UP)).with_icon(ADDRESS_ICON)),
                _ => None,
            };
        }
        if let Some(line) = self.house.panel.line(index) {
            let item = to_item(line);
            return Some(if is_armed { Item { word: CLICK_TO_DISMISS.into(), ..item } } else { item });
        }
        let word = if is_armed { CLICK_TO_FORGET } else { address.unwrap_or_default() };
        (index == self.house.panel.line_count()).then(|| Item::new(FORGET, word).with_icon(FORGET_ICON))
    }

    // As many characters as the lines between the bar and the keys hold, the caret's cell kept free: an address of Home Assistant's own cloud takes more than one.
    fn house_text_length(&self) -> usize {
        let (ruler, keys) = (&self.ruler, &self.house.keys);
        let lines = (keys.top() - ruler.bar() - ruler.gap) / ruler.large().max(1);
        (keys.line_length() * lines.max(1) as usize).saturating_sub(1).max(1)
    }

    pub(in crate::ui) fn type_for_house(&mut self, typing: Option<Typing>) {
        self.depart(FORWARD);
        let length = self.house_text_length();
        self.house.keys.begin(1, length);
        let kept = self.house.standing.address.as_deref().unwrap_or_default();
        self.house.keys.set_text(typing.as_ref().map_or(kept, |typing| typing.text.as_str()));
        self.house.typing = typing;
        self.screen = Some(Screen::HouseKeys);
    }

    fn press_house(&mut self, press: Press, now_ns: u64) {
        self.house.orders.push(Order::Press(press));
        self.react(Reaction::Nod, now_ns);
        self.note_house_change();
    }

    pub(super) fn pick_house(&mut self, now_ns: u64) {
        let at = self.house.list.selection;
        let was_armed = self.armed.take() == Some((List::House, at));
        if !self.is_house_ready() {
            return match at {
                SCAN_LINE => self.open_house_scan(),
                _ => self.type_for_house(None),
            };
        }
        if at == self.house.panel.line_count() {
            if !was_armed {
                return self.arm(List::House, at);
            }
            self.house.orders.push(Order::Forget);
            return self.react(Reaction::Shake, now_ns);
        }
        match self.house.panel.click(at) {
            Click::Nothing => self.swing_line(),
            Click::Changed => drop(self.note_house_change()),
            Click::Type(typing) => self.type_for_house(Some(typing)),
            Click::Press(press) => self.press_house(press, now_ns),
            Click::Dismiss if !was_armed => self.arm(List::House, at),
            Click::Dismiss => {
                if let Some(press) = self.house.panel.dismiss(at) {
                    self.press_house(press, now_ns);
                }
            }
        }
    }

    // Done on the keys: the address is kept, or the card takes the value; a text neither takes shakes.
    pub(super) fn enter_house(&mut self, now_ns: u64) {
        let text = self.house.keys.text();
        let order = match &self.house.typing {
            None => match Piece::typed(text) {
                Some(piece) => Some(Order::Keep(piece)),
                None => return self.house.keys.refuse(),
            },
            Some(typing) => match self.house.panel.enter(typing, text) {
                Some(Click::Press(press)) => Some(Order::Press(press)),
                Some(_) => None,
                None => return self.house.keys.refuse(),
            },
        };
        self.house.orders.extend(order);
        (self.house.typing, self.screen) = (None, Some(Screen::House));
        self.house.keys.take_text();
        self.depart(BACKWARD);
        self.react(Reaction::Nod, now_ns);
        self.note_house_change();
    }

    pub(super) fn view_house(&self) -> View<'_> {
        let count = self.house.panel.card_count();
        let words = BarWords {
            status: self.house.fault.map(fault_word),
            place: self.entry_place(List::House, 0, self.house_line_count()).filter(|_| self.is_house_ready()),
            subject: match (self.is_house_ready(), count) {
                (false, _) => Some(self.house_need()),
                (true, 0) => Some(NO_CARDS),
                (true, _) => None,
            },
            speech: Some(write_list_speech),
            ..BarWords::default()
        };
        View::Lines { list: List::House, name: HOUSE, words }
    }

    pub(super) fn view_house_keys(&self) -> View<'_> {
        let subject = self.house.typing.as_ref().map_or(ADDRESS, |typing| typing.title.as_str());
        let words = BarWords { subject: Some(subject), speech: Some(write_keys_speech), ..BarWords::default() };
        View::Typed { name: HOUSE, words, keys: KeyboardId::House, secret: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::pixel::PixelFormat;
    use crate::gfx::theme::THEMES;

    // The longest a scheme and a name of its own cloud's come to.
    const CLOUD: &str = "https://abcdefghijklmnopqrstuvwxyz012345.ui.nabu.casa";

    #[test]
    fn whole_address_typed() {
        let mut ui = Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new());
        for theme in THEMES {
            ui.settings.theme = theme;
            ui.relayout();
            ui.type_for_house(None);
            ui.house.keys.set_text(CLOUD);
            assert_eq!(ui.house.keys.text(), CLOUD, "{theme:?}");
            let foot = ui.ruler.bar() + ui.ruler.gap + (ui.house.keys.caret().0 as i32 + 1) * ui.ruler.large();
            assert!(foot <= ui.house.keys.top(), "{theme:?}: over the keys");
            ui.enter_house(0);
            let kept = Order::Keep(Piece::typed(CLOUD).unwrap());
            assert!(ui.take_house_orders().contains(&kept), "{theme:?}");
        }
    }
}
