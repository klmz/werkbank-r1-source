use super::entity::{Entity, to_text, to_words};
use crate::base::json::{escape, items};
use crate::base::math::round;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const WHOLE: f64 = 100.0;
const BRIGHTEST: f64 = 255.0;
const PERCENT_STEP: f64 = 5.0;
const COVER_STEP: f64 = 10.0;
const DEGREE_STEP: f64 = 0.5;
const COLDEST: f64 = 7.0;
const WARMEST: f64 = 35.0;
// The share of a step within which a value stands on it.
const NEAR: f64 = 0.01;
// A colour mode of a light that is switched alone.
const SWITCHED: [&str; 2] = ["onoff", "unknown"];
// Covers whose opening lets someone in.
const ENTRANCES: [&str; 3] = ["garage", "door", "gate"];
// The states of an entity at work, by which its tile is lit.
const AT_WORK: [&str; 27] = [
    "on",
    "open",
    "opening",
    "closing",
    "unlocked",
    "unlocking",
    "home",
    "playing",
    "paused",
    "buffering",
    "cleaning",
    "returning",
    "mowing",
    "heat",
    "cool",
    "heat_cool",
    "auto",
    "dry",
    "fan_only",
    "active",
    "triggered",
    "armed_home",
    "armed_away",
    "armed_night",
    "eco",
    "electric",
    "performance",
];

/// A service of Home Assistant's to be called.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Call {
    pub(super) domain: String,
    pub(super) service: String,
    // A JSON object each.
    pub(super) data: Option<String>,
    pub(super) target: Option<String>,
}

impl Call {
    // A service called on one entity, with more members of its data.
    fn on(domain: &str, service: &str, id: &str, more: &str) -> Call {
        let comma = if more.is_empty() { "" } else { "," };
        let data = format!(r#"{{"entity_id":"{}"{comma}{more}}}"#, escape(id));
        Call { domain: domain.into(), service: service.into(), data: Some(data), target: None }
    }

    pub(super) fn to_frame(&self, number: u32) -> String {
        let member = |name: &str, object: &Option<String>| {
            object.as_ref().map(|object| format!(r#","{name}":{object}"#)).unwrap_or_default()
        };
        format!(
            r#"{{"id":{number},"type":"call_service","domain":"{}","service":"{}"{}{}}}"#,
            escape(&self.domain),
            escape(&self.service),
            member("service_data", &self.data),
            member("target", &self.target)
        )
    }
}

/// A value of an entity's the wheel turns.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Dial {
    kind: Kind,
    min: f64,
    max: f64,
    step: f64,
    pub(super) value: f64,
    unit: &'static str,
    options: Vec<String>,
}

/// How a finger sets a dial's value.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Knob {
    // It slides, and stands at that share of its range.
    Slide(f32),
    // It goes by steps, as a finger is too coarse for it.
    Step,
    Options(Vec<(String, bool)>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Light,
    Cover,
    Fan,
    Humidity,
    Volume,
    Temperature,
    Number,
    Option,
}

impl Dial {
    /// The value of `entity` a turn changes, none where it has none.
    pub(super) fn of(entity: &Entity) -> Option<Dial> {
        if !entity.is_there() {
            return None;
        }
        let number = |name: &str| entity.number(name);
        let dial = |kind, (min, max), step: f64, value: f64, unit| {
            let step = if step > 0.0 { step } else { 1.0 };
            (max > min).then(|| Dial { kind, min, max, step, value: value.clamp(min, max), unit, options: Vec::new() })
        };
        let percent = |kind, step, value: f64| dial(kind, (0.0, WHOLE), step, value, "%");
        match entity.domain() {
            "light" => {
                let modes = entity.attribute("supported_color_modes").unwrap_or_default();
                let is_dimmed = items(modes, &[]).any(|mode| !SWITCHED.contains(&mode.trim_matches('"')));
                let level = number("brightness").unwrap_or(0.0) / BRIGHTEST * WHOLE;
                is_dimmed.then(|| percent(Kind::Light, PERCENT_STEP, round(level as f32).into()))?
            }
            "cover" => percent(Kind::Cover, COVER_STEP, number("current_position")?),
            "fan" => {
                let step = number("percentage_step").unwrap_or(COVER_STEP);
                let is_told = entity.attribute("percentage_step").is_some() || entity.attribute("percentage").is_some();
                is_told.then(|| percent(Kind::Fan, step, number("percentage").unwrap_or(0.0)))?
            }
            "humidifier" => {
                let range = (number("min_humidity").unwrap_or(0.0), number("max_humidity").unwrap_or(WHOLE));
                dial(Kind::Humidity, range, PERCENT_STEP, number("humidity")?, "%")
            }
            "media_player" => {
                let level = number("volume_level")? * WHOLE;
                percent(Kind::Volume, PERCENT_STEP, round(level as f32).into())
            }
            "climate" | "water_heater" => {
                let range = (number("min_temp").unwrap_or(COLDEST), number("max_temp").unwrap_or(WARMEST));
                let step = number("target_temp_step").unwrap_or(DEGREE_STEP);
                dial(Kind::Temperature, range, step, number("temperature")?, "°")
            }
            "number" | "input_number" => {
                let step = number("step").unwrap_or(1.0);
                dial(Kind::Number, (number("min")?, number("max")?), step, entity.state.parse().ok()?, "")
            }
            "select" | "input_select" => {
                let options = entity.options();
                let at = options.iter().position(|option| *option == entity.state).unwrap_or(0);
                let last = options.len().checked_sub(2)? + 1;
                let dial = dial(Kind::Option, (0.0, last as f64), 1.0, at as f64, "")?;
                Some(Dial { options, ..dial })
            }
            _ => None,
        }
    }

    /// The dial so many steps on, none where it stands at that end; one between two steps goes to the next of them.
    pub(super) fn turned(&self, steps: i32) -> Option<Dial> {
        let places = (self.value - self.min) / self.step;
        let whole = f64::from((places + NEAR) as i32);
        let is_between = places - whole > NEAR;
        let from = if is_between && steps < 0 { whole + 1.0 } else { whole };
        let value = (self.min + (from + f64::from(steps)) * self.step).clamp(self.min, self.max);
        self.moved(value)
    }

    /// What it stands at.
    pub(super) fn to_word(&self) -> String {
        match self.options.get(self.value as usize).filter(|_| self.kind == Kind::Option) {
            Some(option) => option.clone(),
            None => format!("{}{}", to_text(self.value), self.unit),
        }
    }

    /// How far it is turned, in hundredths.
    pub(super) fn to_level(&self) -> u8 {
        ((self.value - self.min) / (self.max - self.min) * WHOLE) as u8
    }

    pub(super) fn to_knob(&self) -> Knob {
        match self.kind {
            Kind::Option => {
                let is_chosen = |at: usize| at == self.value as usize;
                Knob::Options(
                    self.options.iter().cloned().enumerate().map(|(at, name)| (name, is_chosen(at))).collect(),
                )
            }
            Kind::Temperature => Knob::Step,
            _ => Knob::Slide(((self.value - self.min) / (self.max - self.min)) as f32),
        }
    }

    /// The dial at that share of its range, on the nearest step; none where it stands there.
    pub(super) fn at_share(&self, share: f32) -> Option<Dial> {
        let steps = f64::from(share.clamp(0.0, 1.0)) * (self.max - self.min) / self.step;
        let value = (self.min + f64::from(round(steps as f32)) * self.step).clamp(self.min, self.max);
        self.moved(value)
    }

    pub(super) fn at_option(&self, at: usize) -> Option<Dial> {
        if self.kind == Kind::Option && at < self.options.len() { self.moved(at as f64) } else { None }
    }

    fn moved(&self, value: f64) -> Option<Dial> {
        ((value - self.value).abs() > NEAR * self.step).then(|| Dial { value, ..self.clone() })
    }

    /// The call that sets `entity` to it.
    pub(super) fn to_call(&self, entity: &Entity) -> Call {
        let (id, domain, value) = (entity.id.as_str(), entity.domain(), to_text(self.value));
        let set =
            |service: &str, name: &str, value: &str| Call::on(domain, service, id, &format!(r#""{name}":{value}"#));
        match self.kind {
            Kind::Light if self.value == 0.0 => Call::on(domain, "turn_off", id, ""),
            Kind::Light => set("turn_on", "brightness_pct", &value),
            Kind::Cover => set("set_cover_position", "position", &value),
            Kind::Fan => set("set_percentage", "percentage", &value),
            Kind::Humidity => set("set_humidity", "humidity", &value),
            Kind::Volume => set("volume_set", "volume_level", &to_text(self.value / WHOLE)),
            Kind::Temperature => set("set_temperature", "temperature", &value),
            Kind::Number => set("set_value", "value", &to_exact(self.value)),
            Kind::Option => set("select_option", "option", &format!("\"{}\"", escape(&self.to_word()))),
        }
    }
}

// To a millionth, which hides what adding steps leaves behind.
fn to_exact(number: f64) -> String {
    format!("{number:.6}").trim_end_matches('0').trim_end_matches('.').into()
}

/// What a click on an entity comes to by its kind: the call, and whether it is asked twice.
pub(super) fn to_press(entity: &Entity) -> Option<(Call, bool)> {
    let (id, domain, state) = (entity.id.as_str(), entity.domain(), entity.state.as_str());
    let call = |service: &str| Some((Call::on(domain, service, id, ""), false));
    let has_state = |states: &[&str]| states.contains(&state);
    if !entity.is_there() {
        return None;
    }
    match domain {
        "light" | "switch" | "input_boolean" | "fan" | "humidifier" | "siren" | "automation" | "remote" => {
            call(if has_state(&["on"]) { "turn_off" } else { "turn_on" })
        }
        "group" => {
            let service = if has_state(&["on", "open", "home"]) { "turn_off" } else { "turn_on" };
            Some((Call::on("homeassistant", service, id, ""), false))
        }
        "scene" | "script" => call("turn_on"),
        "button" | "input_button" => call("press"),
        "cover" => {
            let is_entrance = entity.text("device_class").is_some_and(|class| ENTRANCES.contains(&class.as_str()));
            match state {
                "opening" | "closing" => call("stop_cover"),
                "open" => call("close_cover"),
                _ => Some((Call::on(domain, "open_cover", id, ""), is_entrance)),
            }
        }
        "valve" => call(if has_state(&["open", "opening"]) { "close_valve" } else { "open_valve" }),
        "lock" if has_state(&["locked", "locking"]) => Some((Call::on(domain, "unlock", id, ""), true)),
        "lock" => call("lock"),
        "media_player" => call(if has_state(&["off", "standby"]) { "turn_on" } else { "media_play_pause" }),
        "vacuum" => call(if has_state(&["cleaning"]) { "return_to_base" } else { "start" }),
        "lawn_mower" => call(if has_state(&["mowing"]) { "dock" } else { "start_mowing" }),
        "timer" => call(if has_state(&["active"]) { "pause" } else { "start" }),
        "counter" => call("increment"),
        _ => None,
    }
}

pub(super) fn is_at_work(entity: &Entity) -> bool {
    let is_told =
        matches!(entity.domain(), "sensor" | "select" | "input_select" | "number" | "input_number" | "weather");
    !is_told && AT_WORK.contains(&entity.state.as_str())
}

// A binary sensor's state by its class, as Home Assistant words it.
fn sensed(class: &str, is_on: bool) -> Option<&'static str> {
    let (on, off) = match class {
        "door" | "window" | "opening" | "garage_door" => ("open", "closed"),
        "motion" | "occupancy" | "smoke" | "gas" | "sound" | "vibration" | "carbon_monoxide" => ("detected", "clear"),
        "presence" => ("home", "away"),
        "lock" => ("unlocked", "locked"),
        "moisture" => ("wet", "dry"),
        "battery" => ("low", "normal"),
        "problem" | "safety" | "tamper" => ("problem", "ok"),
        "connectivity" => ("connected", "disconnected"),
        "running" => ("running", "not running"),
        "plug" => ("plugged in", "unplugged"),
        "battery_charging" => ("charging", "not charging"),
        "update" => ("update available", "up to date"),
        "cold" => ("cold", "normal"),
        "heat" => ("hot", "normal"),
        "light" => ("light", "dark"),
        "moving" => ("moving", "stopped"),
        _ => return None,
    };
    Some(if is_on { on } else { off })
}

/// What a tile tells of its entity.
pub(super) fn to_word(entity: &Entity) -> String {
    let state = to_words(&entity.state);
    if !entity.is_known() {
        return match entity.domain() {
            "button" | "input_button" | "scene" if entity.is_there() => String::new(),
            _ => state,
        };
    }
    let with = |value: String| format!("{state}, {value}");
    match entity.domain() {
        "scene" | "button" | "input_button" | "event" => String::new(),
        "script" => {
            if entity.state == "on" {
                "running".into()
            } else {
                String::new()
            }
        }
        "light" | "cover" | "fan" | "humidifier" if is_at_work(entity) => match Dial::of(entity) {
            Some(dial) if dial.value > 0.0 => with(dial.to_word()),
            _ => state,
        },
        "climate" | "water_heater" => {
            let degrees = |name: &str| entity.number(name).map(|degrees| format!("{}°", to_text(degrees)));
            match (degrees("current_temperature"), degrees("temperature")) {
                (Some(current), Some(target)) => format!("{current}, set to {target}"),
                (Some(current), None) => format!("{current}, {state}"),
                (None, Some(target)) => with(target),
                (None, None) => state,
            }
        }
        "media_player" => entity.text("media_title").filter(|_| is_at_work(entity)).unwrap_or(state),
        "binary_sensor" => {
            let class = entity.text("device_class").unwrap_or_default();
            sensed(&class, entity.state == "on").map_or(state, String::from)
        }
        "sensor" | "number" | "input_number" | "counter" => {
            let value = entity.state.parse::<f64>().ok().filter(|number| number.is_finite()).map_or(state, to_text);
            match entity.text("unit_of_measurement") {
                Some(unit) if unit == "%" || unit.starts_with('°') => format!("{value}{unit}"),
                Some(unit) => format!("{value} {unit}"),
                None => value,
            }
        }
        _ => state,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(id: &str, state: &str, attributes: &str) -> Option<(String, bool)> {
        to_press(&Entity::of_test(id, state, attributes)).map(|(call, is_asked)| (call.service, is_asked))
    }

    fn told(id: &str, state: &str, attributes: &str) -> String {
        to_word(&Entity::of_test(id, state, attributes))
    }

    #[test]
    fn presses_by_kind() {
        let service = |id: &str, state: &str| press(id, state, "{}").map(|press| press.0);
        for (id, state, expected) in [
            ("light.a", "on", "turn_off"),
            ("light.a", "off", "turn_on"),
            ("cover.a", "open", "close_cover"),
            ("cover.a", "opening", "stop_cover"),
            ("scene.a", "unknown", "turn_on"),
            ("button.a", "unknown", "press"),
            ("media_player.a", "playing", "media_play_pause"),
            ("vacuum.a", "docked", "start"),
        ] {
            assert_eq!(service(id, state).as_deref(), Some(expected), "{id} {state}");
        }
        assert_eq!(
            [service("sensor.a", "5"), service("climate.a", "heat"), service("light.a", "unavailable")],
            [None, None, None]
        );
        assert_eq!(
            press("lock.a", "locked", "{}"),
            Some(("unlock".into(), true)),
            "what lets someone in is asked twice"
        );
        assert_eq!(press("lock.a", "unlocked", "{}"), Some(("lock".into(), false)));
        assert_eq!(press("cover.a", "closed", r#"{"device_class":"garage"}"#), Some(("open_cover".into(), true)));
        assert_eq!(press("cover.a", "closed", r#"{"device_class":"blind"}"#), Some(("open_cover".into(), false)));
    }

    #[test]
    fn values_turned() {
        let light = Entity::of_test("light.a", "on", r#"{"brightness":128,"supported_color_modes":["color_temp"]}"#);
        let dial = Dial::of(&light).unwrap();
        assert_eq!((dial.to_word().as_str(), dial.to_level()), ("50%", 50));
        assert_eq!(dial.turned(1).unwrap().to_word(), "55%");
        let call = dial.turned(2).unwrap().to_call(&light);
        assert_eq!(
            call.to_frame(7),
            r#"{"id":7,"type":"call_service","domain":"light","service":"turn_on","service_data":{"entity_id":"light.a","brightness_pct":60}}"#
        );
        assert_eq!(dial.turned(-99).unwrap().to_call(&light).service, "turn_off");
        assert_eq!(Dial { value: 100.0, ..dial.clone() }.turned(1), None);
        let between = Dial { value: 52.0, ..dial };
        assert_eq!([1, -1].map(|steps| between.turned(steps).unwrap().value), [55.0, 50.0]);
        assert!(Dial::of(&Entity::of_test("light.a", "on", r#"{"supported_color_modes":["onoff"]}"#)).is_none());
        let climate = Entity::of_test(
            "climate.a",
            "heat",
            r#"{"temperature":20.5,"min_temp":5,"max_temp":30,"target_temp_step":0.5}"#,
        );
        let warmer = Dial::of(&climate).unwrap().turned(1).unwrap();
        assert_eq!(
            (warmer.to_word().as_str(), warmer.to_call(&climate).data.unwrap().as_str()),
            ("21°", r#"{"entity_id":"climate.a","temperature":21}"#)
        );
        let select = Entity::of_test("select.a", "eco", r#"{"options":["off","eco","high \"x\""]}"#);
        let high = Dial::of(&select).unwrap().turned(1).unwrap();
        assert_eq!(high.to_call(&select).data.unwrap(), r#"{"entity_id":"select.a","option":"high \"x\""}"#);
        assert_eq!(high.turned(1), None);
        let volume = Entity::of_test("media_player.a", "playing", r#"{"volume_level":0.3}"#);
        assert!(
            Dial::of(&volume)
                .unwrap()
                .turned(1)
                .unwrap()
                .to_call(&volume)
                .data
                .unwrap()
                .ends_with(r#""volume_level":0.35}"#)
        );
        let number = Entity::of_test("input_number.a", "0.2", r#"{"min":0,"max":1,"step":0.1}"#);
        assert!(
            Dial::of(&number).unwrap().turned(1).unwrap().to_call(&number).data.unwrap().ends_with(r#""value":0.3}"#)
        );
    }

    #[test]
    fn states_told() {
        assert_eq!(told("light.a", "on", r#"{"brightness":255,"supported_color_modes":["brightness"]}"#), "on, 100%");
        assert_eq!(told("light.a", "off", r#"{"supported_color_modes":["brightness"]}"#), "off");
        assert_eq!(told("sensor.a", "21.50", r#"{"unit_of_measurement":"°C"}"#), "21.5°C");
        assert_eq!(told("sensor.a", "120", r#"{"unit_of_measurement":"W"}"#), "120 W");
        assert_eq!(told("climate.a", "heat", r#"{"temperature":21,"current_temperature":19.5}"#), "19.5°, set to 21°");
        assert_eq!(told("binary_sensor.a", "on", r#"{"device_class":"window"}"#), "open");
        assert_eq!(
            [told("scene.a", "2026-12-28T00:00:00", "{}"), told("person.a", "not_home", "{}")],
            ["", "not home"]
        );
        assert_eq!(told("scene.a", "unavailable", "{}"), "unavailable");
        assert!(
            is_at_work(&Entity::of_test("light.a", "on", "{}"))
                && !is_at_work(&Entity::of_test("sensor.a", "on", "{}"))
        );
    }
}
