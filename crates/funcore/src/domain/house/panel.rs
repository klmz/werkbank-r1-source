use super::cards::{Action, Card, Node, Style};
use super::quote;
use crate::base::math::round;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// The steps a slider without one is turned in.
const SLIDER_STEPS: f64 = 10.0;
// The steps a finger slides it in.
const WHOLE: f64 = 100.0;

/// A press that goes back to Home Assistant.
#[derive(Clone, PartialEq, Eq)]
pub struct Press {
    card: String,
    // The action's members of the body, all but the card's.
    action: String,
    values: String,
}

// What the owner typed is told by no log.
impl core::fmt::Debug for Press {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Press({:?})", self.card)
    }
}

impl Press {
    /// True where it takes its card away.
    pub(crate) fn does_dismiss(&self) -> bool {
        self.action.ends_with(r#""dismiss":true"#)
    }

    pub(super) fn to_body(&self, device: &str) -> String {
        let Press { card, action, values } = self;
        format!(r#"{{"device_id":{},"card_id":{},{action},"values":{{{values}}}}}"#, quote(device), quote(card))
    }
}

/// What a line of the panel shows.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Line<'a> {
    Title { title: &'a str, subtitle: &'a str },
    Text(&'a str),
    Button { label: &'a str, style: Style, is_elsewhere: bool },
    Field { label: &'a str, value: &'a str },
    Switch { label: &'a str, is_on: bool },
    Slider { label: &'a str, value: String },
    Select { label: &'a str, chosen: Option<&'a str> },
    Entity { label: &'a str, state: Option<&'a str> },
    Image,
}

/// What the keys are up for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Typing {
    pub(crate) title: String,
    pub(crate) text: String,
    is_numeric: bool,
    card: String,
    at: usize,
}

/// What a click on a line comes to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Click {
    Nothing,
    Changed,
    Type(Typing),
    Press(Press),
    // A card's title: the card goes once this is confirmed.
    Dismiss,
}

/// The cards on show, with the values their inputs hold and the states of the entities they name.
#[derive(Default)]
pub(crate) struct Panel {
    cards: Vec<Card>,
    states: Vec<(String, String)>,
}

fn to_text(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

// A number as JSON takes it, from what was typed; none where it is none.
fn to_number(text: &str) -> Option<String> {
    let number: f64 = text.trim().replace(',', ".").parse().ok()?;
    number.is_finite().then(|| number.to_string())
}

fn to_members((is_service, name, data, is_dismissing): (bool, &str, Option<&str>, bool)) -> String {
    let (kind, key) = if is_service { ("service", "service") } else { ("event", "name") };
    let data = data.map(|data| format!(r#","data":{data}"#)).unwrap_or_default();
    format!(r#""type":"{kind}","{key}":{}{data},"dismiss":{is_dismissing}"#, quote(name))
}

impl Node {
    fn to_value(&self) -> Option<(&str, String)> {
        match self {
            Node::Field { key, value, is_numeric: true, .. } => {
                Some((key, to_number(value).unwrap_or_else(|| quote(value))))
            }
            Node::Field { key, value, .. } => Some((key, quote(value))),
            Node::Switch { key, is_on, .. } => Some((key, is_on.to_string())),
            Node::Slider { key, value, .. } => Some((key, value.to_string())),
            Node::Select { key, options, chosen, .. } => Some((key, quote(&options.get((*chosen)?)?.0))),
            _ => None,
        }
    }
}

impl Card {
    fn press(&self, action: String, extra: Option<(&str, String)>) -> Press {
        let mut values = String::new();
        for (key, value) in self.nodes.iter().filter_map(Node::to_value).chain(extra) {
            let comma = if values.is_empty() { "" } else { "," };
            values.push_str(&format!("{comma}{}:{value}", quote(key)));
        }
        Press { card: self.id.clone(), action, values }
    }
}

impl Panel {
    /// Takes the cards as they stand; one that did not change keeps what the owner set on it.
    pub(crate) fn take_cards(&mut self, cards: Vec<Card>) {
        let old = core::mem::take(&mut self.cards);
        let kept = |card: Card| {
            let same = |old: &&Card| old.id == card.id && old.updated_ms == card.updated_ms;
            old.iter().find(same).cloned().unwrap_or(card)
        };
        self.cards = cards.into_iter().map(kept).collect();
    }

    /// Takes the states of the entities on show; true where one is news.
    pub(crate) fn take_states(&mut self, states: Vec<(String, String)>) -> bool {
        let has_changed = self.states != states;
        self.states = states;
        has_changed
    }

    pub(crate) fn card_count(&self) -> usize {
        self.cards.len()
    }

    // The line's card, with the place of its node; none for the card's title.
    fn place(&self, mut line: usize) -> Option<(usize, Option<usize>)> {
        for (at, card) in self.cards.iter().enumerate() {
            let titles = usize::from(card.title.is_some());
            if line < titles {
                return Some((at, None));
            }
            line -= titles;
            if line < card.nodes.len() {
                return Some((at, Some(line)));
            }
            line -= card.nodes.len();
        }
        None
    }

    /// What a line stands on, to be found again where cards come and go around it.
    pub(crate) fn anchor(&self, line: usize) -> Option<(String, Option<usize>)> {
        self.place(line).map(|(card, node)| (self.cards[card].id.clone(), node))
    }

    /// The line that stands on that now.
    pub(crate) fn find(&self, anchor: &(String, Option<usize>)) -> Option<usize> {
        (0..self.line_count()).find(|line| self.anchor(*line).as_ref() == Some(anchor))
    }

    pub(crate) fn line_count(&self) -> usize {
        self.cards.iter().map(|card| usize::from(card.title.is_some()) + card.nodes.len()).sum()
    }

    pub(crate) fn line(&self, line: usize) -> Option<Line<'_>> {
        let (card, node) = self.place(line)?;
        let card = &self.cards[card];
        let Some(node) = node else {
            let title = card.title.as_deref().unwrap_or_default();
            return Some(Line::Title { title, subtitle: card.subtitle.as_deref().unwrap_or_default() });
        };
        Some(match &card.nodes[node] {
            Node::Text { text } => Line::Text(text),
            Node::Button { label, action, style } => {
                Line::Button { label, style: *style, is_elsewhere: *action == Action::Elsewhere }
            }
            Node::Field { label, value, .. } => Line::Field { label, value },
            Node::Switch { label, is_on, .. } => Line::Switch { label, is_on: *is_on },
            Node::Slider { label, value, .. } => Line::Slider { label, value: to_text(*value) },
            Node::Select { label, options, chosen, .. } => {
                Line::Select { label, chosen: chosen.and_then(|at| options.get(at)).map(|option| option.1.as_str()) }
            }
            Node::Entity { id, label } => Line::Entity {
                label: label.as_deref().unwrap_or(id),
                state: self.states.iter().find(|state| state.0 == *id).map(|state| state.1.as_str()),
            },
            Node::Image => Line::Image,
        })
    }

    pub(crate) fn card_id(&self, card: usize) -> Option<&str> {
        self.cards.get(card).map(|card| card.id.as_str())
    }

    /// A card's id, with when it was last changed: another where it has news.
    pub(crate) fn card_stamp(&self, card: usize) -> Option<(String, u64)> {
        self.cards.get(card).map(|card| (card.id.clone(), card.updated_ms))
    }

    /// The lines of a card.
    pub(crate) fn card_lines(&self, card: usize) -> core::ops::Range<usize> {
        let count = |card: &Card| usize::from(card.title.is_some()) + card.nodes.len();
        let start = self.cards.iter().take(card).map(count).sum();
        start..start + self.cards.get(card).map_or(0, count)
    }

    fn node_mut(&mut self, line: usize) -> Option<&mut Node> {
        let (card, node) = self.place(line)?;
        self.cards[card].nodes.get_mut(node?)
    }

    fn node(&self, line: usize) -> Option<&Node> {
        let (card, node) = self.place(line)?;
        self.cards[card].nodes.get(node?)
    }

    /// The share of its range a line's slider stands at; none for any other line.
    pub(crate) fn share(&self, line: usize) -> Option<f32> {
        match self.node(line)? {
            Node::Slider { min, max, value, .. } => Some(((value - min) / (max - min)) as f32),
            _ => None,
        }
    }

    /// Sets a line's slider to that share of its range, on the nearest step.
    pub(crate) fn set_share(&mut self, line: usize, share: f32) {
        if let Some(Node::Slider { min, max, step, value, .. }) = self.node_mut(line) {
            let step = if *step > 0.0 { *step } else { (*max - *min) / WHOLE };
            let steps = round((f64::from(share.clamp(0.0, 1.0)) * (*max - *min) / step) as f32);
            *value = (*min + f64::from(steps) * step).clamp(*min, *max);
        }
    }

    /// The options of a line that offers some, each with whether it is the chosen one.
    pub(crate) fn options(&self, line: usize) -> Option<Vec<(String, bool)>> {
        match self.node(line)? {
            Node::Select { options, chosen, .. } => {
                Some(options.iter().enumerate().map(|(at, option)| (option.1.clone(), *chosen == Some(at))).collect())
            }
            _ => None,
        }
    }

    pub(crate) fn set_option(&mut self, line: usize, at: usize) {
        if let Some(Node::Select { options, chosen, .. }) = self.node_mut(line) {
            *chosen = Some(at).filter(|at| *at < options.len()).or(*chosen);
        }
    }

    /// The entities the cards name, each once.
    pub(crate) fn entities(&self) -> Vec<String> {
        let mut entities = Vec::new();
        for node in self.cards.iter().flat_map(|card| &card.nodes) {
            if let Node::Entity { id, .. } = node
                && !entities.contains(id)
            {
                entities.push(id.clone());
            }
        }
        entities
    }

    pub(crate) fn click(&mut self, line: usize) -> Click {
        let Some((at, node)) = self.place(line) else {
            return Click::Nothing;
        };
        let Some(node) = node else {
            return Click::Dismiss;
        };
        let card = &mut self.cards[at];
        let id = card.id.clone();
        let typing = |title: &str, text: &str, is_numeric| {
            Click::Type(Typing { title: title.into(), text: text.into(), is_numeric, card: id, at: node })
        };
        match &mut card.nodes[node] {
            Node::Text { .. } | Node::Entity { .. } | Node::Image => return Click::Nothing,
            Node::Field { label, value, is_numeric, .. } => return typing(label, value, *is_numeric),
            Node::Switch { is_on, .. } => *is_on = !*is_on,
            Node::Slider { min, max, step, value, .. } => {
                let step = if *step > 0.0 { *step } else { (*max - *min) / SLIDER_STEPS };
                *value = if *value >= *max { *min } else { (*value + step).min(*max) };
            }
            Node::Select { options, chosen, .. } => *chosen = Some(chosen.map_or(0, |at| (at + 1) % options.len())),
            Node::Button { action, .. } => {
                let members = match action {
                    Action::Send { is_service, name, data, is_dismissing } => {
                        to_members((*is_service, name, data.as_deref(), *is_dismissing))
                    }
                    Action::Prompt { title, is_numeric, .. } => return typing(title, "", *is_numeric),
                    Action::Elsewhere => return Click::Nothing,
                    Action::Dismiss => return self.dismiss(line).map_or(Click::Nothing, Click::Press),
                };
                return Click::Press(self.cards[at].press(members, None));
            }
        }
        Click::Changed
    }

    #[cfg(test)]
    pub(super) fn press_of_test(&self) -> Press {
        Press { card: "a".into(), action: to_members((false, "go", None, true)), values: String::new() }
    }

    /// The press that takes the line's card away, there as here.
    pub(crate) fn dismiss(&mut self, line: usize) -> Option<Press> {
        let (at, _) = self.place(line)?;
        let card = self.cards.remove(at);
        Some(card.press(String::from(r#""type":"dismiss","dismiss":true"#), None))
    }

    /// Takes what was typed: a field holds it, a button that asked for it sends it; none where it is no number and one was asked, or where the card is gone.
    pub(crate) fn enter(&mut self, typing: &Typing, typed: &str) -> Option<Click> {
        let card = self.cards.iter_mut().find(|card| card.id == typing.card)?;
        let number = to_number(typed);
        if typing.is_numeric && number.is_none() {
            return None;
        }
        match card.nodes.get_mut(typing.at)? {
            Node::Field { value, .. } => {
                *value = typed.trim().into();
                Some(Click::Changed)
            }
            Node::Button {
                action: Action::Prompt { key, then: (is_service, name, data, is_dismissing), .. }, ..
            } => {
                let members = to_members((*is_service, name, data.as_deref(), *is_dismissing));
                let extra = (key.clone(), number.filter(|_| typing.is_numeric).unwrap_or_else(|| quote(typed.trim())));
                Some(Click::Press(card.press(members, Some((&extra.0, extra.1)))))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::cards::tests::CARDS;
    use super::super::read_cards;
    use super::*;
    use crate::base::json::{text_at, value_at};
    use alloc::vec;

    fn panel() -> Panel {
        let mut panel = Panel::default();
        panel.take_cards(read_cards(CARDS.as_bytes()).unwrap());
        panel
    }

    // The place of the line whose words begin so.
    fn find_line(panel: &Panel, words: &str) -> usize {
        let is_found = |line: &usize| {
            matches!(panel.line(*line), Some(
                Line::Button { label, .. } | Line::Switch { label, .. } | Line::Slider { label, .. }
                | Line::Select { label, .. } | Line::Field { label, .. } | Line::Title { title: label, .. }
                | Line::Entity { label, .. } | Line::Text(label)) if label.starts_with(words))
        };
        (0..panel.line_count()).find(is_found).unwrap()
    }

    fn body(click: Option<Click>) -> String {
        match click {
            Some(Click::Press(press)) => press.to_body("dev"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn lines_of_cards() {
        let mut panel = panel();
        assert_eq!(
            (panel.card_count(), panel.line_count(), panel.line(99)),
            (4, 15, None),
            "one that says nothing is a card all the same"
        );
        assert_eq!(panel.line(0), Some(Line::Title { title: "First", subtitle: "" }));
        assert_eq!(panel.line(1), Some(Line::Title { title: "Shall Robbie vacuum?", subtitle: "Nobody's home" }));
        assert_eq!(panel.entities(), ["vacuum.robbie"]);
        assert!(panel.take_states(vec![("vacuum.robbie".into(), "docked".into())]));
        assert!(!panel.take_states(vec![("vacuum.robbie".into(), "docked".into())]));
        assert_eq!(panel.line(3), Some(Line::Entity { label: "Robbie", state: Some("docked") }));
    }

    #[test]
    fn inputs_go_back_with_a_press() {
        let mut panel = panel();
        for (words, clicks) in [("Mop", 1), ("Power", 2), ("room", 1)] {
            let line = find_line(&panel, words);
            (0..clicks).for_each(|_| assert_eq!(panel.click(line), Click::Changed));
        }
        let line = find_line(&panel, "Power");
        assert_eq!(
            panel.line(line),
            Some(Line::Slider { label: "Power", value: "0".into() }),
            "past its end it begins anew"
        );
        let note = find_line(&panel, "A note");
        let Click::Type(typing) = panel.click(note) else { panic!("a field is typed") };
        assert_eq!(panel.enter(&typing, " \"Hi\" "), Some(Click::Changed));
        let line = find_line(&panel, "Vacuum");
        let body = body(Some(panel.click(line)));
        assert_eq!(
            [&["device_id"][..], &["card_id"], &["type"], &["name"], &["values", "room"]]
                .map(|path| text_at(&body, path)),
            [Some("dev"), Some("ask"), Some("event"), Some("start"), Some("hall")]
        );
        assert_eq!(
            [&["dismiss"][..], &["values", "mop"], &["values", "power"], &["values", "note"]]
                .map(|path| value_at(&body, path)),
            [Some("true"), Some("true"), Some("0"), Some(r#""\"Hi\"""#)]
        );
    }

    #[test]
    fn prompts_and_services() {
        let mut panel = panel();
        let line = find_line(&panel, "Pause");
        let Click::Type(typing) = panel.click(line) else { panic!("it asks first") };
        assert_eq!((typing.title.as_str(), typing.is_numeric), ("How long?", true));
        assert_eq!(panel.enter(&typing, "soon"), None);
        let pause = body(panel.enter(&typing, "7,5"));
        assert_eq!(
            (value_at(&pause, &["values", "minutes"]), value_at(&pause, &["dismiss"])),
            (Some("7.5"), Some("false"))
        );
        let line = find_line(&panel, "Off");
        let off = body(Some(panel.click(line)));
        assert_eq!(text_at(&off, &["service"]), Some("light.turn_off"));
        assert_eq!(text_at(&off, &["data", "entity_id"]), Some("light.hall"));
        panel.take_cards(Vec::new());
        assert_eq!(panel.enter(&typing, "7"), None, "its card is gone");
    }

    #[test]
    fn dismissals() {
        let mut panel = panel();
        assert_eq!(panel.click(0), Click::Dismiss, "a title asks to be sure");
        assert_eq!(text_at(&panel.dismiss(0).unwrap().to_body("dev"), &["card_id"]), Some("first"));
        let line = find_line(&panel, "Not now");
        assert_eq!(text_at(&body(Some(panel.click(line))), &["type"]), Some("dismiss"));
        assert_eq!(panel.card_count(), 2, "gone at once here");
    }

    #[test]
    fn anchors_follow_their_card() {
        let mut panel = panel();
        let line = find_line(&panel, "Off");
        let anchor = panel.anchor(line).unwrap();
        assert_eq!(panel.find(&anchor), Some(line));
        panel.dismiss(0);
        assert_eq!(panel.find(&anchor), Some(line - 1), "a card above it gone, it is the same button still");
        panel.take_cards(Vec::new());
        assert_eq!((panel.find(&anchor), panel.anchor(0)), (None, None));
    }

    #[test]
    fn values_stay_on_an_unchanged_card() {
        let mut panel = panel();
        let line = find_line(&panel, "Mop");
        panel.click(line);
        panel.take_cards(read_cards(CARDS.as_bytes()).unwrap());
        assert_eq!(panel.line(line), Some(Line::Switch { label: "Mop too", is_on: true }));
        panel.take_cards(read_cards(CARDS.replace("\"updated_at\": 9", "\"updated_at\": 10").as_bytes()).unwrap());
        assert_eq!(panel.line(line), Some(Line::Switch { label: "Mop too", is_on: false }), "put anew, it begins anew");
    }
}
