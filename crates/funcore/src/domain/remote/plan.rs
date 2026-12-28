use crate::base::json::{items, text_at, unescape, value_at};
use alloc::string::String;
use alloc::vec::Vec;

// Cards nested deeper than this, and tiles past so many, are left out.
const MAX_DEPTH: usize = 12;
const MAX_TILES: usize = 300;
// The members of a card that hold others.
const CONTAINERS: [&str; 5] = ["sections", "cards", "badges", "chips", "elements"];
const TEMPLATE_MARKS: [&str; 3] = ["[[[", "{{", "{%"];

/// What a click on a tile does.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) enum Tap {
    // What its entity's kind does.
    #[default]
    Default,
    Nothing,
    // Its value is turned.
    Turn,
    // To the view of that path, in this dashboard.
    View(String),
    Perform {
        domain: String,
        service: String,
        data: Option<String>,
        target: Option<String>,
    },
}

/// When a tile shows.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Condition {
    State { entity: String, is_not: bool, states: Vec<String> },
    Number { entity: String, above: Option<f64>, below: Option<f64> },
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Neither(Vec<Condition>),
    // One the device cannot tell, such as the width of a screen.
    Unknown,
}

/// A tile as the dashboard sets it.
#[derive(Clone, PartialEq, Default, Debug)]
pub(super) struct Spec {
    pub(super) entity: Option<String>,
    pub(super) name: Option<String>,
    pub(super) icon: Option<String>,
    pub(super) tap: Tap,
    pub(super) is_confirmed: bool,
    // The heading it stands under.
    pub(super) heading: Option<usize>,
    pub(super) conditions: Vec<Condition>,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub(super) struct Sheet {
    pub(super) path: Option<String>,
    pub(super) title: Option<String>,
    // One reached from another alone.
    pub(super) is_sub: bool,
    pub(super) headings: Vec<String>,
    pub(super) tiles: Vec<Spec>,
}

/// A dashboard, its views read into tiles.
#[derive(Clone, PartialEq, Default, Debug)]
pub(super) struct Plan {
    pub(super) sheets: Vec<Sheet>,
}

// A text the card sets, none where it is empty or a template, which only a browser works out.
fn plain(card: &str, name: &str) -> Option<String> {
    let text = unescape(text_at(card, &[name])?);
    let text = text.trim();
    (!text.is_empty() && !TEMPLATE_MARKS.iter().any(|mark| text.contains(mark))).then(|| text.into())
}

fn is_entity(id: &str) -> bool {
    let is_plain = |part: &str| {
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    };
    id.split_once('.').is_some_and(|(domain, name)| is_plain(domain) && is_plain(name))
}

fn read_entity(card: &str) -> Option<String> {
    ["entity", "entity_id"].iter().find_map(|name| text_at(card, &[name])).filter(|id| is_entity(id)).map(String::from)
}

// The dashboard's own path left out, a path names a view.
fn read_view(path: &str) -> Option<String> {
    let path = unescape(path);
    let path = path.split(['?', '#']).next()?.trim_end_matches('/');
    path.rsplit('/').next().filter(|view| !view.is_empty()).map(String::from)
}

fn read_tap(card: &str) -> (Tap, bool) {
    let Some(action) = value_at(card, &["tap_action"]) else {
        return (Tap::Default, false);
    };
    let is_confirmed = value_at(action, &["confirmation"]).is_some_and(|value| value != "false" && value != "null");
    let tap = match text_at(action, &["action"]).unwrap_or_default() {
        "none" | "url" | "assist" | "fire-dom-event" => Tap::Nothing,
        "more-info" => Tap::Turn,
        "navigate" => text_at(action, &["navigation_path"]).and_then(read_view).map_or(Tap::Nothing, Tap::View),
        "perform-action" | "call-service" => {
            let name = ["perform_action", "service"].iter().find_map(|name| text_at(action, &[name]));
            let object = |name: &str| value_at(action, &[name]).filter(|value| value.starts_with('{'));
            match name.and_then(|name| name.split_once('.')) {
                Some((domain, service)) => Tap::Perform {
                    domain: domain.into(),
                    service: service.into(),
                    data: object("data").or_else(|| object("service_data")).map(String::from),
                    target: object("target").map(String::from),
                },
                None => Tap::Nothing,
            }
        }
        _ => Tap::Default,
    };
    (tap, is_confirmed)
}

// A number a condition sets, as one or as a text.
fn read_bound(condition: &str, name: &str) -> Result<Option<f64>, ()> {
    match value_at(condition, &[name]) {
        None | Some("null") => Ok(None),
        Some(value) => value.trim_matches('"').parse().map(Some).map_err(drop),
    }
}

fn read_words(condition: &str, name: &str) -> Vec<String> {
    let value = value_at(condition, &[name]).unwrap_or_default();
    if value.starts_with('[') {
        items(value, &[]).map(|item| unescape(text_at(item, &[]).unwrap_or(item))).collect()
    } else if value.is_empty() {
        Vec::new()
    } else {
        Vec::from([unescape(text_at(value, &[]).unwrap_or(value))])
    }
}

fn read_conditions(card: &str, name: &str, depth: usize) -> Vec<Condition> {
    if depth >= MAX_DEPTH {
        return Vec::new();
    }
    items(card, &[name]).map(|item| read_condition(item, depth + 1)).collect()
}

fn read_condition(item: &str, depth: usize) -> Condition {
    let entity = read_entity(item);
    let nested = || read_conditions(item, "conditions", depth);
    match (text_at(item, &["condition"]).unwrap_or("state"), entity) {
        ("and", _) => Condition::All(nested()),
        ("or", _) => Condition::Any(nested()),
        ("not", _) => Condition::Neither(nested()),
        ("state", Some(entity)) => {
            let is_not = value_at(item, &["state_not"]).is_some();
            Condition::State { entity, is_not, states: read_words(item, if is_not { "state_not" } else { "state" }) }
        }
        ("numeric_state", Some(entity)) => match (read_bound(item, "above"), read_bound(item, "below")) {
            (Ok(above), Ok(below)) => Condition::Number { entity, above, below },
            _ => Condition::Unknown,
        },
        _ => Condition::Unknown,
    }
}

impl Condition {
    // Whether it holds, none where that cannot be told.
    pub(super) fn holds(&self, state_of: &dyn Fn(&str) -> Option<String>) -> Option<bool> {
        let all = |conditions: &[Condition], sought: bool| {
            let mut answer = Some(!sought);
            for condition in conditions {
                match condition.holds(state_of) {
                    Some(holds) if holds == sought => return Some(sought),
                    Some(_) => {}
                    None => answer = None,
                }
            }
            answer
        };
        match self {
            Condition::State { entity, is_not, states } => {
                let state = state_of(entity).unwrap_or_else(|| "unavailable".into());
                Some(states.contains(&state) != *is_not)
            }
            Condition::Number { entity, above, below } => {
                let number = state_of(entity).and_then(|state| state.parse::<f64>().ok());
                let is_within =
                    |number: f64| above.is_none_or(|above| number > above) && below.is_none_or(|below| number < below);
                Some(number.is_some_and(is_within))
            }
            Condition::All(conditions) => all(conditions, false),
            Condition::Any(conditions) if conditions.is_empty() => Some(true),
            Condition::Any(conditions) => all(conditions, true),
            Condition::Neither(conditions) => all(conditions, true).map(|holds| !holds),
            Condition::Unknown => None,
        }
    }

    fn note_entities(&self, entities: &mut Vec<String>) {
        match self {
            Condition::State { entity, .. } | Condition::Number { entity, .. } => note(entity, entities),
            Condition::All(nested) | Condition::Any(nested) | Condition::Neither(nested) => {
                nested.iter().for_each(|condition| condition.note_entities(entities));
            }
            Condition::Unknown => {}
        }
    }
}

fn note(entity: &str, entities: &mut Vec<String>) {
    if !entities.iter().any(|known| known == entity) {
        entities.push(entity.into());
    }
}

impl Sheet {
    fn add(&mut self, spec: Spec, conditions: &[Condition]) {
        if self.tiles.len() < MAX_TILES {
            let heading = self.headings.len().checked_sub(1);
            self.tiles.push(Spec { heading, conditions: conditions.to_vec(), ..spec });
        }
    }

    // Reads one card, row, badge or section, and those it holds.
    fn read_card(&mut self, card: &str, conditions: &[Condition], depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        if card.starts_with('"') {
            let entity = card.trim_matches('"');
            if is_entity(entity) {
                self.add(Spec { entity: Some(entity.into()), ..Spec::default() }, conditions);
            }
            return;
        }
        let kind = text_at(card, &["type"]).unwrap_or_default();
        if value_at(card, &["hidden"]) == Some("true") || value_at(card, &["disabled"]) == Some("true") {
            return;
        }
        let mut conditions = conditions.to_vec();
        conditions.extend(read_conditions(card, "visibility", depth));
        if kind == "conditional" {
            conditions.extend(read_conditions(card, "conditions", depth));
        }
        let heading = match kind {
            "heading" => plain(card, "heading"),
            "section" => plain(card, "label"),
            _ => plain(card, "title"),
        };
        let entity = read_entity(card);
        let is_alone = entity.is_some() || value_at(card, &["tap_action"]).is_some() && kind != "heading";
        if is_alone {
            let (tap, is_confirmed) = read_tap(card);
            let name = plain(card, "name").or_else(|| plain(card, "primary")).or(heading);
            let icon = plain(card, "icon");
            if entity.is_some() || tap != Tap::Default && tap != Tap::Nothing {
                self.add(Spec { entity, name, icon, tap, is_confirmed, ..Spec::default() }, &conditions);
            }
        } else {
            self.headings.extend(heading);
        }
        for container in CONTAINERS {
            items(card, &[container]).for_each(|nested| self.read_card(nested, &conditions, depth + 1));
        }
        items(card, &["entities"]).for_each(|row| self.read_card(row, &conditions, depth + 1));
        for nested in ["card", "row", "header", "footer"] {
            if let Some(nested) = value_at(card, &[nested]).filter(|nested| nested.starts_with('{')) {
                self.read_card(nested, &conditions, depth + 1);
            }
        }
    }

    fn read(view: &str) -> Sheet {
        let mut sheet = Sheet {
            path: plain(view, "path"),
            title: plain(view, "title"),
            is_sub: value_at(view, &["subview"]) == Some("true"),
            ..Sheet::default()
        };
        for container in ["badges", "cards", "sections"] {
            items(view, &[container]).for_each(|card| sheet.read_card(card, &[], 0));
        }
        sheet
    }
}

impl Plan {
    /// Reads a dashboard's config, as Home Assistant keeps it.
    pub(super) fn read(config: &str) -> Plan {
        Plan { sheets: items(config, &["views"]).map(Sheet::read).collect() }
    }

    /// The entities its tiles and their conditions name, each once.
    pub(super) fn entities(&self) -> Vec<String> {
        let mut entities = Vec::new();
        for tile in self.sheets.iter().flat_map(|sheet| &sheet.tiles) {
            tile.entity.iter().for_each(|entity| note(entity, &mut entities));
            tile.conditions.iter().for_each(|condition| condition.note_entities(&mut entities));
        }
        entities
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    const CONFIG: &str = r#"{"views":[
      {"title":"Home","path":"home","badges":["sensor.outside",{"type":"entity","entity":"person.anna"}],
       "sections":[{"type":"grid","cards":[
          {"type":"heading","heading":"Hall","badges":[{"type":"entity","entity":"sensor.hall"}]},
          {"type":"tile","entity":"light.hall","name":"Lamp","icon":"mdi:lamp"},
          {"type":"custom:button-card","entity":"cover.gate","name":"[[[ return 1 ]]]","tap_action":
             {"action":"call-service","service":"cover.toggle","service_data":{"entity_id":"cover.gate"},"confirmation":true}},
          {"type":"button","name":"Films","tap_action":{"action":"navigate","navigation_path":"/r1-remote/films"}},
          {"type":"button","name":"Phone","tap_action":{"action":"url","url_path":"https://example.org"}},
          {"type":"markdown","content":"words"}]}]},
      {"path":"films","subview":true,"cards":[
          {"type":"entities","title":"Room","entities":["switch.tv",{"entity":"light.back","name":"Back","tap_action":{"action":"more-info"}},{"type":"divider"},{"type":"section","label":"More"},{"entity":"scene.film"}]},
          {"type":"conditional","conditions":[{"entity":"switch.tv","state":"on"}],"card":{"type":"tile","entity":"media_player.tv"}},
          {"type":"tile","entity":"light.night","visibility":[{"condition":"or","conditions":[
             {"condition":"numeric_state","entity":"sensor.lux","below":"10"},{"condition":"state","entity":"sun.sun","state":["below_horizon"]}]}]}]}]}"#;

    #[test]
    fn dashboard_read() {
        let plan = Plan::read(CONFIG);
        let [home, films] = &plan.sheets[..] else { panic!("two views") };
        let entities = |sheet: &Sheet| -> Vec<String> {
            sheet.tiles.iter().map(|tile| tile.entity.clone().or(tile.name.clone()).unwrap()).collect()
        };
        assert_eq!(
            entities(home),
            ["sensor.outside", "person.anna", "sensor.hall", "light.hall", "cover.gate", "Films"],
            "in their order, without what only a browser shows"
        );
        assert_eq!(
            (home.headings.join(" "), home.tiles[1].heading, home.tiles[3].heading),
            ("Hall".into(), None, Some(0))
        );
        assert_eq!((home.tiles[3].name.as_deref(), home.tiles[3].icon.as_deref()), (Some("Lamp"), Some("mdi:lamp")));
        let gate = &home.tiles[4];
        assert!(gate.name.is_none() && gate.is_confirmed, "a name a script works out is the entity's own");
        let Tap::Perform { domain, service, data, target } = &gate.tap else { panic!("{:?}", gate.tap) };
        assert_eq!((domain.as_str(), service.as_str(), target), ("cover", "toggle", &None));
        assert_eq!(data.as_deref(), Some(r#"{"entity_id":"cover.gate"}"#));
        assert_eq!(home.tiles[5].tap, Tap::View("films".into()));
        assert_eq!(entities(films), ["switch.tv", "light.back", "scene.film", "media_player.tv", "light.night"]);
        assert_eq!((films.is_sub, films.tiles[1].tap.clone(), films.tiles[2].heading), (true, Tap::Turn, Some(1)));
        assert_eq!(plan.entities().len(), 12, "the conditions' entities with the tiles', each once");
        assert_eq!(Plan::read("{\"strategy\":{}}"), Plan::default());
    }

    #[test]
    fn conditions() {
        let plan = Plan::read(CONFIG);
        let holds = |tile: usize, states: &[(&str, &str)]| {
            let state_of = |id: &str| states.iter().find(|state| state.0 == id).map(|state| String::from(state.1));
            plan.sheets[1].tiles[tile].conditions[0].holds(&state_of)
        };
        assert_eq!((holds(3, &[("switch.tv", "on")]), holds(3, &[])), (Some(true), Some(false)));
        assert_eq!(holds(4, &[("sensor.lux", "9.5")]), Some(true));
        assert_eq!(holds(4, &[("sensor.lux", "12"), ("sun.sun", "above_horizon")]), Some(false));
        let read = |text: &str| read_condition(text, 0).holds(&|_| Some("on".into()));
        assert_eq!(read(r#"{"condition":"screen","media_query":"x"}"#), None);
        let state = r#"{"condition":"state","entity":"a.b","state":"on"}"#;
        let list = |kind: &str| format!(r#"{{"condition":"{kind}","conditions":[{state},{{"condition":"user"}}]}}"#);
        assert_eq!(["and", "or", "not"].map(|kind| read(&list(kind))), [None, Some(true), Some(false)]);
        assert_eq!(read(r#"{"entity":"a.b","state_not":"on"}"#), Some(false));
    }

    #[test]
    fn depth_is_bounded() {
        let deep = format!(r#"{{"views":[{}{}]}}"#, r#"{"cards":["#.repeat(5000), "]}".repeat(5000));
        assert_eq!(Plan::read(&deep).sheets[0].tiles.len(), 0);
    }
}
