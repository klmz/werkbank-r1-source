use crate::base::json::{items, number_at, text_at, unescape, value_at};
use alloc::string::String;
use alloc::vec::Vec;

// Rows in columns in rows: past this it is a mistake upstream.
const MAX_DEPTH: usize = 6;
const MAX_CARDS: usize = 40;
const MAX_NODES: usize = 60;
const DEFAULT_MAX: f64 = 100.0;
const DEFAULT_TITLE: &str = "HOME ASSISTANT";
const DEFAULT_CONFIRM: &str = "ENTER A VALUE";

/// How a button is meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Style {
    Primary,
    Secondary,
    Danger,
}

// What a button does.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Action {
    // Sent back: an event by its name or a service to call, with its data as the card gave it.
    Send { is_service: bool, name: String, data: Option<String>, is_dismissing: bool },
    Dismiss,
    // Asks for a value first, which goes back under `key` with what `then` sends.
    Prompt { title: String, key: String, is_numeric: bool, then: (bool, String, Option<String>, bool) },
    // Only a phone opens an address.
    Elsewhere,
}

// A line of a card, an input with the value it holds.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Node {
    Text { text: String },
    Button { label: String, action: Action, style: Style },
    Field { key: String, label: String, value: String, is_numeric: bool },
    Switch { key: String, label: String, is_on: bool },
    Slider { key: String, label: String, min: f64, max: f64, step: f64, value: f64 },
    Select { key: String, label: String, options: Vec<(String, String)>, chosen: Option<usize> },
    Entity { id: String, label: Option<String> },
    Image,
}

/// A card an automation of Home Assistant put on the device.
#[derive(Clone, PartialEq, Debug)]
pub struct Card {
    pub(super) id: String,
    pub(super) title: Option<String>,
    pub(super) subtitle: Option<String>,
    pub(super) updated_ms: u64,
    priority: i64,
    pub(super) nodes: Vec<Node>,
}

fn text(json: &str, name: &str) -> Option<String> {
    let text = unescape(text_at(json, &[name])?);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn is_true(json: &str, name: &str, default: bool) -> bool {
    match value_at(json, &[name]) {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn number(json: &str, name: &str) -> Option<f64> {
    number_at::<f64>(json, &[name]).filter(|number| number.is_finite())
}

// An id as Home Assistant writes an entity's or a service's: a domain and a name.
fn is_dotted(id: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    };
    id.split_once('.').is_some_and(|(domain, name)| is_part(domain) && is_part(name))
}

fn read_sent(json: &str) -> Option<(bool, String, Option<String>, bool)> {
    let is_service = match text_at(json, &["type"]).unwrap_or("event") {
        "event" => false,
        "service" => true,
        _ => return None,
    };
    let name = text(json, if is_service { "service" } else { "name" })?;
    if is_service && !is_dotted(&name) {
        return None;
    }
    let data = value_at(json, &["data"]).filter(|data| data.starts_with('{')).map(String::from);
    Some((is_service, name, data, is_true(json, "dismiss", true)))
}

// An action's object, or a bare text as short for an event of that name.
fn read_action(json: &str) -> Option<Action> {
    if let Some(name) = json.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        let name = String::from(unescape(name).trim());
        return (!name.is_empty()).then_some(Action::Send { is_service: false, name, data: None, is_dismissing: true });
    }
    match text_at(json, &["type"]) {
        Some("dismiss") => Some(Action::Dismiss),
        Some("open_url") => Some(Action::Elsewhere),
        Some("prompt") => Some(Action::Prompt {
            title: text(json, "title").unwrap_or_else(|| DEFAULT_CONFIRM.into()),
            key: text(json, "key")?,
            is_numeric: text_at(json, &["keyboard"]) == Some("number"),
            then: read_sent(value_at(json, &["action"])?).or_else(|| {
                match read_action(value_at(json, &["action"])?)? {
                    Action::Send { is_service, name, data, is_dismissing } => {
                        Some((is_service, name, data, is_dismissing))
                    }
                    _ => None,
                }
            })?,
        }),
        _ => read_sent(json).map(|(is_service, name, data, is_dismissing)| Action::Send {
            is_service,
            name,
            data,
            is_dismissing,
        }),
    }
}

fn read_option(json: &str) -> Option<(String, String)> {
    if json.starts_with('"') {
        let word = unescape(json.trim_matches('"'));
        return (!word.trim().is_empty()).then(|| (word.clone(), word));
    }
    let value = text(json, "value")?;
    let label = text(json, "label").unwrap_or_else(|| value.clone());
    Some((value, label))
}

fn read_node(json: &str) -> Option<Node> {
    let key = || text(json, "key");
    let labelled = |key: &String| text(json, "label").unwrap_or_else(|| key.clone());
    Some(match text_at(json, &["type"])? {
        "text" => Node::Text { text: text(json, "text")? },
        "button" => Node::Button {
            label: text(json, "label")?,
            action: read_action(value_at(json, &["action"])?)?,
            style: match text_at(json, &["style"]) {
                Some("primary") => Style::Primary,
                Some("danger") => Style::Danger,
                _ => Style::Secondary,
            },
        },
        "text_field" => {
            let key = key()?;
            Node::Field {
                label: text(json, "label").or_else(|| text(json, "placeholder")).unwrap_or_else(|| key.clone()),
                value: text_at(json, &["value"]).map(unescape).unwrap_or_default(),
                is_numeric: text_at(json, &["keyboard"]) == Some("number"),
                key,
            }
        }
        "switch" => Node::Switch { key: key()?, label: text(json, "label")?, is_on: is_true(json, "value", false) },
        "slider" => {
            let (key, min) = (key()?, number(json, "min").unwrap_or(0.0));
            let max = number(json, "max").unwrap_or(DEFAULT_MAX);
            let max = if max > min { max } else { min + 1.0 };
            Node::Slider {
                label: labelled(&key),
                step: number(json, "step").filter(|step| *step > 0.0).unwrap_or(0.0),
                value: number(json, "value").unwrap_or(min).clamp(min, max),
                key,
                min,
                max,
            }
        }
        "select" => {
            let key = key()?;
            let options: Vec<(String, String)> = items(json, &["options"]).filter_map(read_option).collect();
            let value = text(json, "value");
            let chosen = options.iter().position(|option| Some(&option.0) == value.as_ref());
            if options.is_empty() {
                return None;
            }
            Node::Select { label: labelled(&key), key, options, chosen }
        }
        "entity" => {
            Node::Entity { id: text(json, "entity_id").filter(|id| is_dotted(id))?, label: text(json, "label") }
        }
        "image" => Node::Image,
        _ => return None,
    })
}

// The lines of a body, one under another: what stands in rows and columns on a phone stands in their order.
fn add_nodes(json: &str, name: &str, depth: usize, nodes: &mut Vec<Node>) {
    if depth > MAX_DEPTH {
        return;
    }
    for item in items(json, &[name]) {
        if nodes.len() == MAX_NODES {
            return;
        }
        match text_at(item, &["type"]) {
            Some("row" | "column") => add_nodes(item, "children", depth + 1, nodes),
            _ => nodes.extend(read_node(item)),
        }
    }
}

fn read_card(json: &str) -> Option<Card> {
    let (id, title) = (text_at(json, &["id"]).map(unescape).filter(|id| !id.is_empty())?, text(json, "title"));
    let mut nodes = Vec::new();
    add_nodes(json, "body", 0, &mut nodes);
    // A card that says nothing this reads is shown all the same: someone meant it to be seen.
    let title = title.or_else(|| nodes.is_empty().then(|| DEFAULT_TITLE.into()));
    Some(Card {
        id,
        title,
        subtitle: text(json, "subtitle"),
        updated_ms: number_at(json, &["updated_at"]).unwrap_or(0),
        priority: number_at(json, &["priority"]).unwrap_or(0),
        nodes,
    })
}

/// The cards of the integration's answer, the highest priority first and of equals the newest; none where it is no such answer.
pub fn read_cards(answer: &[u8]) -> Option<Vec<Card>> {
    let json = core::str::from_utf8(answer).ok()?;
    value_at(json, &["cards"]).filter(|cards| cards.starts_with('['))?;
    let mut cards: Vec<Card> = items(json, &["cards"]).filter_map(read_card).take(MAX_CARDS).collect();
    cards.sort_by_key(|card| core::cmp::Reverse((card.priority, card.updated_ms)));
    Some(cards)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use alloc::format;
    use alloc::vec;

    // A card with a line of every kind.
    pub(in crate::domain::house) const CARDS: &str = r#"{"cards": [
        {"id": "old", "title": "Old", "updated_at": 5, "body": []},
        {"id": "ask", "title": "Shall Robbie vacuum?", "subtitle": "Nobody's\n home", "updated_at": 9, "body": [
            {"type": "text", "text": "Last clean: 2 days"},
            {"type": "entity", "entity_id": "vacuum.robbie", "label": "Robbie"},
            {"type": "divider"}, {"type": "hologram"},
            {"type": "row", "children": [
                {"type": "button", "label": "Vacuum", "style": "primary", "action": "start"},
                {"type": "button", "label": "Not now", "action": {"type": "dismiss"}}]},
            {"type": "switch", "key": "mop", "label": "Mop too"},
            {"type": "slider", "key": "power", "label": "Power", "min": 0, "max": 10, "step": 5, "value": 5},
            {"type": "select", "key": "room", "options": ["hall", {"value": "k", "label": "Kitchen"}], "value": "k"},
            {"type": "text_field", "key": "note", "placeholder": "A note"},
            {"type": "button", "label": "Pause", "style": "danger", "action": {"type": "prompt", "title": "How long?",
                "key": "minutes", "keyboard": "number", "action": {"type": "event", "name": "pause", "dismiss": false}}},
            {"type": "button", "label": "Off", "action": {"type": "service", "service": "light.turn_off",
                "data": {"entity_id": "light.hall"}}},
            {"type": "image", "url": "/api/x"}]},
        {"id": "", "title": "no id"}, {"id": "empty"},
        {"id": "first", "title": "First", "priority": 3, "updated_at": 1}
    ]}"#;

    #[test]
    fn cards_in_order() {
        let cards = read_cards(CARDS.as_bytes()).unwrap();
        assert_eq!(cards.iter().map(|card| card.id.as_str()).collect::<Vec<_>>(), ["first", "ask", "old", "empty"]);
        assert_eq!(cards[1].subtitle.as_deref(), Some("Nobody's home"), "on one line");
        assert_eq!(cards[1].nodes.len(), 11, "rows are taken apart, and what is unknown is passed over");
        assert_eq!(read_cards(b"{\"cards\": []}"), Some(vec![]));
        assert_eq!((read_cards(b"{}"), read_cards(b"<html>"), read_cards(&[0xff])), (None, None, None));
    }

    #[test]
    fn actions() {
        let send = |is_service, name: &str, data: Option<&str>, is_dismissing| {
            Some(Action::Send { is_service, name: name.into(), data: data.map(String::from), is_dismissing })
        };
        assert_eq!(read_action("\"undo\""), send(false, "undo", None, true));
        assert_eq!(read_action(r#"{"name": "x", "dismiss": false}"#), send(false, "x", None, false));
        assert_eq!(
            read_action(r#"{"type": "service", "service": "a.b", "data": {"n": [1]}}"#),
            send(true, "a.b", Some(r#"{"n": [1]}"#), true)
        );
        assert_eq!(read_action(r#"{"type": "open_url", "url": "https://x.org"}"#), Some(Action::Elsewhere));
        for refused in ["\"\"", "{}", r#"{"type": "service", "service": "a/b"}"#, r#"{"type": "later"}"#, "7"] {
            assert_eq!(read_action(refused), None, "{refused}");
        }
        let prompt = r#"{"type": "prompt", "key": "k", "action": "go"}"#;
        assert!(
            matches!(read_action(prompt), Some(Action::Prompt { then: (false, name, None, true), .. }) if name == "go")
        );
        let nested = r#"{"type": "prompt", "key": "k", "action": {"type": "dismiss"}}"#;
        assert_eq!(read_action(nested), None, "a value asked for that goes nowhere");
    }

    #[test]
    fn bounds() {
        let deep = |depth: usize| {
            let (open, close) = (r#"{"type": "row", "children": ["#.repeat(depth), "]}".repeat(depth));
            let card =
                format!(r#"{{"cards": [{{"id": "a", "body": [{open}{{"type": "text", "text": "x"}}{close}]}}]}}"#);
            match read_cards(card.as_bytes()).unwrap().remove(0) {
                Card { title: Some(title), .. } => title,
                Card { mut nodes, .. } => match nodes.remove(0) {
                    Node::Text { text } => text,
                    node => panic!("{node:?}"),
                },
            }
        };
        assert_eq!((deep(MAX_DEPTH), deep(MAX_DEPTH + 1)), ("x".into(), DEFAULT_TITLE.into()));
        let slider = read_node(r#"{"type": "slider", "key": "s", "min": 5, "max": 1, "value": 90}"#);
        assert!(matches!(slider, Some(Node::Slider { min: 5.0, max: 6.0, value: 6.0, .. })));
    }
}
