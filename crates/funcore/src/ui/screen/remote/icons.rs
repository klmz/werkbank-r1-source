use crate::domain::remote::Glyph;

macro_rules! icons {
    ($name:ident: $count:literal, $($word:literal => $icon:literal),* $(,)?) => {
        const $name: [(&str, &str); $count] = [$(($word, icon!($icon))),*];
    };
}

// Words of the names Home Assistant's icons go by (Material Design Icons), each with the drawing that comes nearest; the first whose word a name holds counts.
icons! { NAMED: 109,
    "lightbulb-group" => "light_group",
    "lightbulb-night" => "nightlight",
    "lightbulb" => "lightbulb",
    "floor-lamp" => "floor_lamp",
    "desk-lamp" => "table_lamp",
    "lamp" => "table_lamp",
    "led-strip" => "lightstrip",
    "led-strip-variant" => "lightstrip",
    "string-lights" => "lightstrip",
    "ceiling-light" => "light",
    "light" => "light",
    "chandelier" => "light",
    "blinds" => "blinds",
    "roller-shade" => "roller_shades",
    "window-shutter" => "roller_shades",
    "curtains" => "curtains",
    "garage" => "garage_home",
    "gate" => "fence",
    "doorbell" => "doorbell",
    "door" => "door_front",
    "window" => "window",
    "lock" => "lock",
    "key" => "lock",
    "shield" => "shield",
    "alarm" => "alarm",
    "smoke-detector" => "detector_smoke",
    "thermostat" => "thermostat",
    "thermometer" => "thermostat",
    "radiator" => "heat",
    "heating-coil" => "heat",
    "fire" => "local_fire_department",
    "fireplace" => "fireplace",
    "snowflake" => "ac_unit",
    "air-conditioner" => "ac_unit",
    "air-filter" => "air_purifier",
    "air-purifier" => "air_purifier",
    "fan" => "mode_fan",
    "water-percent" => "humidity_percentage",
    "air-humidifier" => "humidity_high",
    "water-boiler" => "water_heater",
    "water" => "water_drop",
    "molecule-co2" => "co2",
    "weather-windy" => "air",
    "weather-sunny" => "sunny",
    "weather-night" => "bedtime",
    "weather-rainy" => "rainy",
    "weather" => "partly_cloudy_day",
    "white-balance-sunny" => "sunny",
    "sun" => "sunny",
    "moon" => "bedtime",
    "sleep" => "bedtime",
    "bed" => "bed",
    "television" => "tv",
    "projector" => "videocam",
    "remote" => "tv_remote",
    "remote-tv" => "tv_remote",
    "speaker" => "speaker",
    "volume" => "volume_up",
    "music" => "music_note",
    "spotify" => "music_note",
    "radio" => "radio",
    "movie" => "movie",
    "movie-open" => "movie",
    "filmstrip" => "movie",
    "netflix" => "movie",
    "youtube" => "play_circle",
    "gamepad" => "sports_esports",
    "controller" => "sports_esports",
    "play" => "play_arrow",
    "pause" => "pause",
    "stop" => "stop",
    "skip-next" => "skip_next",
    "skip-previous" => "skip_previous",
    "robot-vacuum" => "vacuum",
    "vacuum" => "vacuum",
    "robot-mower" => "grass",
    "robot" => "robot_2",
    "sofa" => "chair",
    "couch" => "chair",
    "chair" => "chair_alt",
    "silverware" => "restaurant",
    "stove" => "oven",
    "fridge" => "kitchen",
    "coffee" => "coffee",
    "dishwasher" => "dishwasher",
    "washing-machine" => "laundry",
    "tumble-dryer" => "laundry",
    "shower" => "shower",
    "bathtub" => "bathtub",
    "toilet" => "wc",
    "stairs" => "stairs",
    "tree" => "park",
    "flower" => "yard",
    "sprinkler" => "sprinkler",
    "car" => "directions_car",
    "ev-station" => "ev_station",
    "bike" => "directions_bike",
    "solar-power" => "solar_power",
    "battery" => "battery_full",
    "flash" => "bolt",
    "lightning-bolt" => "bolt",
    "power" => "power_settings_new",
    "home" => "home",
    "account" => "person",
    "walk" => "directions_walk",
    "motion-sensor" => "motion_sensor_active",
    "bell" => "notifications",
    "party-popper" => "celebration",
    "palette" => "palette",
}

// The drawings of an entity's kind, where it goes by no icon the device knows: by its domain, or for sensors by what they measure.
icons! { KINDS: 48,
    "light" => "lightbulb",
    "fan" => "mode_fan",
    "cover" => "blinds",
    "curtain" => "curtains",
    "shade" => "roller_shades",
    "shutter" => "roller_shades",
    "garage" => "garage_home",
    "garage_door" => "garage_home",
    "gate" => "fence",
    "door" => "door_front",
    "window" => "window",
    "opening" => "door_open",
    "valve" => "valve",
    "lock" => "lock",
    "climate" => "thermostat",
    "temperature" => "thermostat",
    "water_heater" => "water_heater",
    "humidifier" => "humidity_high",
    "humidity" => "humidity_percentage",
    "moisture" => "water_drop",
    "carbon_dioxide" => "co2",
    "illuminance" => "sunny",
    "motion" => "motion_sensor_active",
    "occupancy" => "motion_sensor_active",
    "presence" => "home",
    "smoke" => "detector_smoke",
    "power" => "bolt",
    "energy" => "bolt",
    "battery" => "battery_full",
    "media_player" => "speaker",
    "tv" => "tv",
    "vacuum" => "vacuum",
    "lawn_mower" => "grass",
    "scene" => "palette",
    "script" => "play_circle",
    "automation" => "robot_2",
    "button" => "touch_app",
    "input_button" => "touch_app",
    "number" => "tune",
    "input_number" => "tune",
    "select" => "list",
    "input_select" => "list",
    "person" => "person",
    "device_tracker" => "location_on",
    "alarm_control_panel" => "shield",
    "timer" => "timer",
    "weather" => "partly_cloudy_day",
    "sun" => "sunny",
}

const SWITCHES: [&str; 2] = [icon!("toggle_off"), icon!("toggle_on")];
const SWITCHED: [&str; 4] = ["switch", "input_boolean", "group", "binary_sensor"];
const UNLOCKED: &str = icon!("lock_open");
const READING: &str = icon!("sensors");
const BUTTON: &str = icon!("touch_app");
const OWN: [&str; 5] = [SWITCHES[0], SWITCHES[1], UNLOCKED, READING, BUTTON];

pub(super) fn all() -> impl Iterator<Item = &'static str> {
    NAMED.iter().chain(&KINDS).map(|entry| entry.1).chain(OWN)
}

// True where a name in kebab case holds those words of it whole.
fn holds(name: &str, words: &str) -> bool {
    let is_edge = |byte: Option<&u8>| byte.is_none_or(|byte| *byte == b'-');
    let bytes = name.as_bytes();
    name.match_indices(words)
        .any(|(at, _)| is_edge(at.checked_sub(1).and_then(|at| bytes.get(at))) && is_edge(bytes.get(at + words.len())))
}

fn find(table: &[(&str, &'static str)], is_sought: impl Fn(&str) -> bool) -> Option<&'static str> {
    table.iter().find(|entry| is_sought(entry.0)).map(|entry| entry.1)
}

pub(in crate::ui) fn of(glyph: &Glyph) -> &'static str {
    let Glyph { name, domain, class, is_on } = glyph;
    if domain == "lock" && *is_on {
        return UNLOCKED;
    }
    let named = name.as_deref().map(|name| name.split_once(':').map_or(name, |(_, name)| name));
    let kind = |sought: &str| find(&KINDS, |known| known == sought).filter(|_| !sought.is_empty());
    let own = if domain.is_empty() {
        BUTTON
    } else if SWITCHED.contains(&domain.as_str()) {
        SWITCHES[usize::from(*is_on)]
    } else {
        READING
    };
    named
        .and_then(|name| find(&NAMED, |words| holds(name, words)))
        .or_else(|| kind(class))
        .or_else(|| kind(domain))
        .unwrap_or(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_drawing() {
        let of = |name: Option<&str>, domain: &str, class: &str, is_on: bool| {
            of(&Glyph { name: name.map(Into::into), domain: domain.into(), class: class.into(), is_on })
        };
        assert_eq!(of(Some("mdi:floor-lamp-torchiere"), "switch", "", false), icon!("floor_lamp"));
        assert_eq!(of(Some("mdi:card-account"), "sensor", "", false), icon!("person"), "a card is no car");
        assert_eq!(of(Some("mdi:xyz"), "cover", "garage", false), icon!("garage_home"));
        assert_eq!(of(None, "switch", "", true), icon!("toggle_on"));
        assert_eq!(of(Some("mdi:lock"), "lock", "", true), icon!("lock_open"));
        assert_eq!([of(None, "", "", false), of(None, "sensor", "", false)], [icon!("touch_app"), icon!("sensors")]);
    }
}
