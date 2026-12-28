use crate::base::json::{items, members, text_at, unescape, value_at};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const UNAVAILABLE: &str = "unavailable";
const UNKNOWN: &str = "unknown";
// The attributes the device reads: what a tile tells, and what a turn on it needs.
const KEPT: [&str; 26] = [
    "friendly_name",
    "unit_of_measurement",
    "device_class",
    "icon",
    "brightness",
    "supported_color_modes",
    "current_position",
    "percentage",
    "percentage_step",
    "temperature",
    "current_temperature",
    "min_temp",
    "max_temp",
    "target_temp_step",
    "humidity",
    "min_humidity",
    "max_humidity",
    "volume_level",
    "media_title",
    "min",
    "max",
    "step",
    "options",
    "hvac_action",
    "supported_features",
    "code_format",
];

/// An entity as Home Assistant told it last.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Entity {
    pub(super) id: String,
    pub(super) state: String,
    // Each kept attribute with its value's source text.
    attributes: Vec<(&'static str, String)>,
}

/// What Home Assistant tells of the entities asked for.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Change {
    Is(Entity),
    // A new state where it is one, attributes set, and attributes gone.
    Turns { id: String, state: Option<String>, set: Vec<(&'static str, String)>, gone: Vec<&'static str> },
    Goes(String),
}

fn to_kept(name: &str) -> Option<&'static str> {
    KEPT.into_iter().find(|kept| *kept == name)
}

fn read_attributes(object: &str) -> Vec<(&'static str, String)> {
    members(object, &["a"])
        .filter(|(_, value)| *value != "null")
        .filter_map(|(name, value)| Some((to_kept(name)?, value.into())))
        .collect()
}

/// Reads an event of `subscribe_entities`: the entities that are there, those that changed, and those that went.
pub(super) fn read_changes(event: &str) -> Vec<Change> {
    let state_of = |object: &str| text_at(object, &["s"]).map(unescape);
    let added = members(event, &["a"]).map(|(id, object)| {
        let state = state_of(object).unwrap_or_else(|| UNKNOWN.into());
        Change::Is(Entity { id: id.into(), state, attributes: read_attributes(object) })
    });
    let changed = members(event, &["c"]).map(|(id, difference)| {
        let plus = value_at(difference, &["+"]).unwrap_or("{}");
        let gone = items(difference, &["-", "a"]).filter_map(|name| to_kept(name.trim_matches('"'))).collect();
        Change::Turns { id: id.into(), state: state_of(plus), set: read_attributes(plus), gone }
    });
    let removed = items(event, &["r"]).map(|id| Change::Goes(id.trim_matches('"').into()));
    added.chain(changed).chain(removed).collect()
}

impl Entity {
    pub(super) fn domain(&self) -> &str {
        self.id.split('.').next().unwrap_or_default()
    }

    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|attribute| attribute.0 == name).map(|attribute| attribute.1.as_str())
    }

    pub(super) fn text(&self, name: &str) -> Option<String> {
        text_at(self.attribute(name)?, &[]).map(unescape)
    }

    pub(super) fn number(&self, name: &str) -> Option<f64> {
        self.attribute(name)?.parse().ok().filter(|number: &f64| number.is_finite())
    }

    pub(super) fn options(&self) -> Vec<String> {
        items(self.attribute("options").unwrap_or_default(), &[])
            .map(|option| unescape(text_at(option, &[]).unwrap_or(option)))
            .collect()
    }

    pub(super) fn is_there(&self) -> bool {
        self.state != UNAVAILABLE
    }

    pub(super) fn is_known(&self) -> bool {
        self.is_there() && self.state != UNKNOWN
    }

    #[cfg(test)]
    pub(super) fn of_test(id: &str, state: &str, attributes: &str) -> Entity {
        let object = format!(r#"{{"a":{attributes}}}"#);
        Entity { id: id.into(), state: state.into(), attributes: read_attributes(&object) }
    }
}

/// The entities, each as it was told last.
#[derive(Default)]
pub(super) struct Entities(Vec<Entity>);

impl Entities {
    pub(super) fn get(&self, id: &str) -> Option<&Entity> {
        self.0.iter().find(|entity| entity.id == id)
    }

    pub(super) fn take(&mut self, change: Change) {
        match change {
            Change::Is(entity) => match self.0.iter_mut().find(|known| known.id == entity.id) {
                Some(known) => *known = entity,
                None => self.0.push(entity),
            },
            Change::Turns { id, state, set, gone } => {
                let Some(entity) = self.0.iter_mut().find(|known| known.id == id) else {
                    return;
                };
                if let Some(state) = state {
                    entity.state = state;
                }
                let is_new = |name: &'static str| set.iter().any(|new| new.0 == name);
                entity.attributes.retain(|old| !gone.contains(&old.0) && !is_new(old.0));
                entity.attributes.extend(set);
            }
            Change::Goes(id) => self.0.retain(|known| known.id != id),
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

/// A state's words, as a reader takes them: `not_home` as `not home`.
pub(super) fn to_words(state: &str) -> String {
    state.replace('_', " ")
}

/// A number without the zeros it does not need.
pub(super) fn to_text(number: f64) -> String {
    let text = format!("{number:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".into() } else { text.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_followed() {
        let mut entities = Entities::default();
        let mut take = |event: &str| read_changes(event).into_iter().for_each(|change| entities.take(change));
        take(
            r#"{"a":{"light.hall":{"s":"on","a":{"friendly_name":"Hall \u00e9","brightness":128,"color_mode":"xy"},"c":"x","lc":1.5},"switch.tv":{"s":"off","a":{},"c":"y","lc":1}}}"#,
        );
        take(
            r#"{"c":{"light.hall":{"+":{"s":"off","lc":2,"a":{"icon":"mdi:lamp"}},"-":{"a":["brightness"]}}},"r":["switch.tv"]}"#,
        );
        let light = entities.get("light.hall").unwrap();
        assert_eq!((light.state.as_str(), light.text("friendly_name").as_deref()), ("off", Some("Hall é")));
        assert_eq!((light.number("brightness"), light.text("icon").as_deref()), (None, Some("mdi:lamp")));
        assert!(entities.get("switch.tv").is_none());
    }

    #[test]
    fn numbers_told() {
        assert_eq!([20.0, 20.5, 0.25, -0.001, 100.0].map(to_text), ["20", "20.5", "0.25", "0", "100"]);
        assert_eq!(to_words("not_home"), "not home");
    }
}
