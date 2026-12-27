//! Philips Hue: the bridge the robot pairs with on the device's network, its key kept in the safe, and the errand of a call, one effect a step, from finding the bridge to its lights changed (CLIP v2).

mod lights;

pub use lights::Change;

use crate::base::json::{items, number_at, text_at, unescape};
use crate::base::lines::value;
use crate::codec::http::{FORBIDDEN, GET, OK, PORT, POST, PUT, Target, UNAUTHORIZED};
use crate::net::dns::multicast;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::net::IpAddr;
use lights::{Home, Kind};

/// Signify's two roots of a bridge's certificate, as hb-hue-tools and openHAB ship them: Philips Hue's `root-bridge`, valid to 19 January 2038, and Signify Hue's `Hue Root CA 01`, valid to 31 December 2050, both of P-256.
pub const ROOTS: [&[u8]; 2] =
    [include_bytes!("../../../assets/hue/root-bridge.cer"), include_bytes!("../../../assets/hue/root-ca-01.cer")];
pub const DIRECTORY: &str = ".r1metal/hue";
pub const FILE: &str = "bridge";
// The function declarations of the tool, in the order the model is told them.
pub(super) const FUNCTIONS: [&str; 4] = [
    r#"{"name":"pair_hue","description":"Pair the device with the user's Philips Hue bridge on the network of its WiFi, right after the user pressed the round button on top of the bridge; it finds the bridge itself. address is the bridge's IPv4 address where the user gives one, as the Hue app shows it, else null. The answer says whether it is paired, or what to do.","input_schema":{"type":"object","properties":{"address":{"type":["string","null"]}},"required":["address"],"additionalProperties":false}}"#,
    r#"{"name":"unpair_hue","description":"Have the device forget the Hue bridge it is paired with, as the user asks.","input_schema":{"type":"object","properties":{},"required":[],"additionalProperties":false}}"#,
    r#"{"name":"read_lights","description":"Read the paired Hue bridge's rooms, zones, lights and scenes, each by its name with how it stands now.","input_schema":{"type":"object","properties":{},"required":[],"additionalProperties":false}}"#,
    r#"{"name":"set_lights","description":"Change a room, a zone or a light of the paired Hue bridge by the name read_lights gives, or all lights by all: on true or false; brightness in percent, 1 to 100; color as #RRGGBB; white as a color temperature in kelvin, 2000 to 6500; or scene, a scene of that room or zone by its name, alone or with a brightness. Each field left as it is is null. A light takes a color or a white only where read_lights says so.","input_schema":{"type":"object","properties":{"target":{"type":"string"},"on":{"type":["boolean","null"]},"brightness":{"type":["integer","null"]},"color":{"type":["string","null"]},"kelvin":{"type":["integer","null"]},"scene":{"type":["string","null"]}},"required":["target","on","brightness","color","kelvin","scene"],"additionalProperties":false}}"#,
];
// The service a bridge tells on the link (hue-ex `discovery.ex`).
const SERVICE: &str = "_hue._tcp.local";
// What the bridge lists the device's key under: an app's name and the instance's (openhue-api `auth.yaml`).
const DEVICE_TYPE: &str = "r1metal#r1";
const KEY_HEADER: &str = "hue-application-key";
const CONTENT_TYPE: (&str, &str) = ("Content-Type", "application/json");
const PAIRING: &str = "/api";
const RESOURCES: &str = "/clip/v2/resource/";
// The pairing's error of a link button not pressed (openhue-api `auth.yaml`, aiohue `errors.py`).
const NOT_PRESSED: u64 = 101;
const KEY_ID: &str = "id";
const KEY_ADDRESS: &str = "address";
const KEY_KEY: &str = "key";
const NOT_PAIRED: &str =
    "No Hue bridge is paired: the user presses the round button on top of the bridge, then you call pair_hue at once.";
const NONE_TO_FORGET: &str = "No Hue bridge is paired.";
const NONE_FOUND: &str = "No Hue bridge answered on the device's network: the device finds it over the WiFi the bridge is on, not over mobile data. With the bridge's address, which the Hue app shows, call pair_hue with it.";
const PRESS: &str = "The bridge's link button was not pressed: the user presses the round button on top of the bridge, then you call pair_hue again at once.";
const KEY_REFUSED: &str =
    "The bridge no longer takes the device's key, as when it was removed in the Hue app: pair again.";
const UNPAIRED: &str = "The device forgot the bridge's key. The bridge lists the device among its apps until the user removes it there, in the Hue app.";
const UNPAIRED_LINE: &str = "hue: the bridge's key is forgotten";

/// What the robot asked of the bridge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Call {
    // Pairing, with the bridge's address where the owner gave one.
    Pair(Option<IpAddr>),
    Unpair,
    Read,
    Set(Change),
}

fn text_field(arguments: &str, name: &str) -> Option<String> {
    text_at(arguments, &[name]).map(unescape).filter(|text| !text.trim().is_empty())
}

// The call of one of the tool's functions, where its arguments are its own.
pub(super) fn parse_call(name: &str, arguments: &str) -> Option<Call> {
    Some(match name {
        "pair_hue" => Call::Pair(match text_field(arguments, "address") {
            Some(address) => Some(address.trim().parse().ok()?),
            None => None,
        }),
        "unpair_hue" => Call::Unpair,
        "read_lights" => Call::Read,
        "set_lights" => Call::Set(Change {
            target: text_field(arguments, "target")?.trim().into(),
            is_on: number_at(arguments, &["on"]),
            brightness: number_at(arguments, &["brightness"]),
            colour: text_field(arguments, "color"),
            kelvin: number_at(arguments, &["kelvin"]),
            scene: text_field(arguments, "scene").map(|scene| scene.trim().into()),
        }),
        _ => return None,
    })
}

// The bridge the device is paired with: its id, as its certificate names it, where it answered last, and the key it gave.
#[derive(Clone, PartialEq, Eq)]
struct Bridge {
    id: String,
    address: IpAddr,
    key: String,
}

// The key is told by no log.
impl core::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Bridge").field("id", &self.id).field("address", &self.address).finish()
    }
}

impl Bridge {
    // The bridge a kept file holds; none where a line is missing or does not read.
    fn parse(text: &str) -> Option<Bridge> {
        let word = |key| value(text, key).map(str::trim).filter(|word| !word.is_empty());
        Some(Bridge { id: word(KEY_ID)?.into(), address: word(KEY_ADDRESS)?.parse().ok()?, key: word(KEY_KEY)?.into() })
    }

    // The text of the kept file.
    fn to_text(&self) -> String {
        format!("{KEY_ID} {}\n{KEY_ADDRESS} {}\n{KEY_KEY} {}\n", self.id, self.address, self.key)
    }

    fn is_named(&self, name: Option<&str>) -> bool {
        name.is_some_and(|name| name.eq_ignore_ascii_case(&self.id))
    }
}

/// True for an answer on the link that tells a bridge.
pub fn is_answer(message: &[u8]) -> bool {
    multicast::is_service_answer(message, SERVICE)
}

/// A request to the bridge.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub target: Target,
    key: Option<String>,
    pub body: Vec<u8>,
}

// The key is told by no log.
impl core::fmt::Debug for Request {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{} {}", self.method, self.target.path)
    }
}

impl Request {
    /// Its headers: the key where it carries one, and the kind of a body where it has one.
    pub fn headers(&self) -> Vec<(&str, &str)> {
        let key = self.key.as_deref().map(|key| (KEY_HEADER, key));
        let kind = (!self.body.is_empty()).then_some(CONTENT_TYPE);
        key.into_iter().chain(kind).collect()
    }
}

/// What the errand's turn does next, one effect each.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    // Asks the link for bridges with this question, and waits `multicast::WAIT` for their answers.
    Find(Vec<u8>),
    // Connects to the bridge at the address under TLS for `Purpose::Hue`, the target's server, in place of any connection before.
    Reach(IpAddr, Target),
    // Asks over the connection reached.
    Ask(Request),
    // Writes the kept file, and the log line once it is written.
    Keep { text: String, line: String },
    // Removes the kept file, and the log line once it is removed.
    Forget(&'static str),
    // Ends the errand with the model's answer, the connection closed.
    Answer(String),
}

/// What a step came to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    // The senders of the answers that tell a bridge.
    Found(Vec<IpAddr>),
    // The common name of the certificate the bridge showed, its chain held to `ROOTS`.
    Reached(Option<String>),
    Answered { status: u16, body: Vec<u8>, is_reusable: bool },
    Done,
    // Why the effect failed.
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Start,
    Finding,
    Reaching(IpAddr),
    Pairing(IpAddr),
    Keeping,
    Moving,
    Fetching(Kind),
    Setting,
    Forgetting,
}

/// A call's errand, which hands its turn one step at a time and takes what each came to.
pub struct Errand {
    call: Call,
    bridge: Option<Bridge>,
    phase: Phase,
    // The id a certificate named at the address being paired.
    named: Option<String>,
    candidates: Vec<IpAddr>,
    has_found: bool,
    is_connected: bool,
    home: Home,
    // The kinds of resources still to read, the one being read first.
    kinds: Vec<Kind>,
}

fn unreached(address: IpAddr, reason: &str) -> String {
    format!("The Hue bridge at {address} did not answer: {reason}.")
}

fn to_paired_line(bridge: &Bridge) -> String {
    format!("hue: paired with the bridge {} at {}", bridge.id, bridge.address)
}

fn to_moved_line(bridge: &Bridge) -> String {
    format!("hue: the bridge {} answers at {} now", bridge.id, bridge.address)
}

// Why the bridge refused a request: the description of its first error, or the status alone.
fn to_refusal(status: u16, body: &str) -> String {
    let first = items(body, &["errors"]).next().or_else(|| items(body, &[]).next());
    let description = first.and_then(|error| {
        text_at(error, &["description"]).or_else(|| text_at(error, &["error", "description"])).map(unescape)
    });
    match description {
        Some(description) => format!("The bridge refused it: {description} (status {status})."),
        None => format!("The bridge refused it with status {status}."),
    }
}

impl Errand {
    /// The errand of `call`, with the bridge the kept file holds.
    pub fn new(call: Call, kept: Option<&str>) -> Errand {
        Errand {
            call,
            bridge: kept.and_then(Bridge::parse),
            phase: Phase::Start,
            named: None,
            candidates: Vec::new(),
            has_found: false,
            is_connected: false,
            home: Home::default(),
            kinds: Vec::new(),
        }
    }

    const fn is_pairing(&self) -> bool {
        matches!(self.call, Call::Pair(_))
    }

    /// The next step, given what the last one came to; none before the first.
    pub fn next(&mut self, outcome: Option<Outcome>) -> Step {
        match (self.phase, outcome) {
            (Phase::Start, _) => self.start(),
            (Phase::Forgetting, Some(Outcome::Done)) => Step::Answer(UNPAIRED.into()),
            (Phase::Forgetting, Some(Outcome::Failed(reason))) => {
                Step::Answer(format!("The device could not forget the bridge's key: {reason}."))
            }
            (Phase::Finding, Some(Outcome::Found(senders))) => self.take_found(senders),
            (Phase::Finding, Some(Outcome::Failed(reason))) => match &self.bridge {
                Some(bridge) if !self.is_pairing() => Step::Answer(unreached(bridge.address, &reason)),
                _ => Step::Answer(format!("No Hue bridge could be sought: {reason}.")),
            },
            (Phase::Reaching(address), Some(Outcome::Reached(name))) => self.take_reached(address, name),
            (Phase::Reaching(address), Some(Outcome::Failed(reason))) => self.take_unreached(address, &reason),
            (Phase::Pairing(address), Some(Outcome::Answered { status, body, .. })) => {
                self.take_pairing(address, status, &String::from_utf8_lossy(&body))
            }
            (Phase::Keeping, Some(Outcome::Done)) => Step::Answer(match &self.bridge {
                Some(bridge) => format!("Paired with the Hue bridge {} at {}.", bridge.id, bridge.address),
                None => NOT_PAIRED.into(),
            }),
            (Phase::Keeping, Some(Outcome::Failed(reason))) => {
                Step::Answer(format!("The bridge gave a key, but the device could not keep it: {reason}."))
            }
            // A new address not kept is found again next time.
            (Phase::Moving, Some(Outcome::Done | Outcome::Failed(_))) => self.fetch(),
            (Phase::Fetching(kind), Some(Outcome::Answered { status, body, is_reusable })) => {
                self.is_connected = is_reusable;
                match status {
                    OK => {
                        self.home.take(kind, &String::from_utf8_lossy(&body));
                        self.kinds.retain(|left| *left != kind);
                        self.fetch()
                    }
                    UNAUTHORIZED | FORBIDDEN => Step::Answer(KEY_REFUSED.into()),
                    _ => Step::Answer(to_refusal(status, &String::from_utf8_lossy(&body))),
                }
            }
            (Phase::Setting, Some(Outcome::Answered { status, body, .. })) => match (status, &self.call) {
                (OK, Call::Set(change)) => Step::Answer(self.home.to_done(change)),
                (UNAUTHORIZED | FORBIDDEN, _) => Step::Answer(KEY_REFUSED.into()),
                _ => Step::Answer(to_refusal(status, &String::from_utf8_lossy(&body))),
            },
            (Phase::Pairing(address), Some(Outcome::Failed(reason))) => Step::Answer(unreached(address, &reason)),
            (Phase::Fetching(_) | Phase::Setting, Some(Outcome::Failed(reason))) => Step::Answer(match &self.bridge {
                Some(bridge) => unreached(bridge.address, &reason),
                None => reason,
            }),
            (_, outcome) => Step::Answer(format!("The bridge's errand ended out of its order, at {outcome:?}.")),
        }
    }

    fn start(&mut self) -> Step {
        match (&self.call, &self.bridge) {
            (Call::Unpair, None) => Step::Answer(NONE_TO_FORGET.into()),
            (Call::Unpair, Some(_)) => {
                self.phase = Phase::Forgetting;
                Step::Forget(UNPAIRED_LINE)
            }
            (Call::Pair(Some(address)), _) => {
                self.candidates = alloc::vec![*address];
                self.reach_next()
            }
            (Call::Pair(None), _) => self.find(),
            (Call::Read | Call::Set(_), None) => Step::Answer(NOT_PAIRED.into()),
            (Call::Read | Call::Set(_), Some(bridge)) => {
                self.kinds = match &self.call {
                    Call::Set(change) if change.scene.is_none() => {
                        alloc::vec![Kind::Room, Kind::Zone, Kind::Light, Kind::Group]
                    }
                    _ => alloc::vec![Kind::Room, Kind::Zone, Kind::Light, Kind::Group, Kind::Scene],
                };
                self.candidates = alloc::vec![bridge.address];
                self.reach_next()
            }
        }
    }

    fn find(&mut self) -> Step {
        self.phase = Phase::Finding;
        match multicast::to_service_question(SERVICE) {
            Some(question) => Step::Find(question),
            None => Step::Answer(NONE_FOUND.into()),
        }
    }

    fn target(address: IpAddr, path: &str) -> Target {
        Target { host: address.to_string(), port: PORT, path: path.into() }
    }

    fn reach_next(&mut self) -> Step {
        if self.candidates.is_empty() {
            return match (&self.bridge, self.has_found || self.is_pairing()) {
                (Some(bridge), true) if !self.is_pairing() => Step::Answer(format!(
                    "The paired Hue bridge did not answer at {}, nor was it found on the device's network: the device reaches it over the WiFi the bridge is on alone.",
                    bridge.address
                )),
                (_, true) => Step::Answer(NONE_FOUND.into()),
                (_, false) => self.find(),
            };
        }
        let address = self.candidates.remove(0);
        self.phase = Phase::Reaching(address);
        self.is_connected = false;
        Step::Reach(address, Errand::target(address, "/"))
    }

    fn take_found(&mut self, senders: Vec<IpAddr>) -> Step {
        self.has_found = true;
        let mut found: Vec<IpAddr> = Vec::new();
        for sender in senders {
            if !found.contains(&sender) {
                found.push(sender);
            }
        }
        if self.is_pairing() && found.len() > 1 {
            let listed: Vec<String> = found.iter().map(ToString::to_string).collect();
            return Step::Answer(format!(
                "Several Hue bridges answered, at {}: ask the user which, by the address the Hue app shows, and call pair_hue with it.",
                listed.join(", ")
            ));
        }
        let tried = self.bridge.as_ref().filter(|_| !self.is_pairing()).map(|bridge| bridge.address);
        self.candidates = found.into_iter().filter(|address| Some(*address) != tried).collect();
        self.reach_next()
    }

    fn take_reached(&mut self, address: IpAddr, name: Option<String>) -> Step {
        self.is_connected = true;
        if self.is_pairing() {
            let Some(name) = name else {
                return Step::Answer(format!("What answered at {address} is no Hue bridge."));
            };
            self.named = Some(name);
            self.phase = Phase::Pairing(address);
            let body = format!("{{\"devicetype\":\"{DEVICE_TYPE}\"}}").into_bytes();
            return Step::Ask(Request { method: POST, target: Errand::target(address, PAIRING), key: None, body });
        }
        match self.bridge.as_mut() {
            Some(bridge) if bridge.is_named(name.as_deref()) && bridge.address != address => {
                bridge.address = address;
                self.phase = Phase::Moving;
                Step::Keep { text: bridge.to_text(), line: to_moved_line(bridge) }
            }
            Some(bridge) if bridge.is_named(name.as_deref()) => self.fetch(),
            _ => self.reach_next(),
        }
    }

    fn take_unreached(&mut self, address: IpAddr, reason: &str) -> Step {
        if self.is_pairing() {
            return Step::Answer(unreached(address, reason));
        }
        self.reach_next()
    }

    fn take_pairing(&mut self, address: IpAddr, status: u16, body: &str) -> Step {
        let first = items(body, &[]).next().unwrap_or_default();
        if let Some(key) = text_at(first, &["success", "username"]) {
            let id = self.named.take().unwrap_or_default();
            let bridge = Bridge { id, address, key: unescape(key) };
            let line = to_paired_line(&bridge);
            let text = bridge.to_text();
            self.bridge = Some(bridge);
            self.phase = Phase::Keeping;
            return Step::Keep { text, line };
        }
        if number_at::<u64>(first, &["error", "type"]) == Some(NOT_PRESSED) {
            return Step::Answer(PRESS.into());
        }
        Step::Answer(to_refusal(status, body))
    }

    // Reads the next kind of resource, reaching the bridge anew where the connection before was not kept; changes what a call asks once all are read.
    fn fetch(&mut self) -> Step {
        let Some(bridge) = &self.bridge else {
            return Step::Answer(NOT_PAIRED.into());
        };
        let address = bridge.address;
        if !self.is_connected {
            self.candidates = alloc::vec![address];
            return self.reach_next();
        }
        if let Some(&kind) = self.kinds.first() {
            self.phase = Phase::Fetching(kind);
            let path = format!("{RESOURCES}{}", kind.to_path());
            let request = Request {
                method: GET,
                target: Errand::target(address, &path),
                key: Some(bridge.key.clone()),
                body: Vec::new(),
            };
            return Step::Ask(request);
        }
        match &self.call {
            Call::Set(change) => match self.home.plan(change) {
                Ok((path, body)) => {
                    self.phase = Phase::Setting;
                    let target = Errand::target(address, &format!("{RESOURCES}{path}"));
                    Step::Ask(Request { method: PUT, target, key: Some(bridge.key.clone()), body: body.into_bytes() })
                }
                Err(answer) => Step::Answer(answer),
            },
            Call::Read | Call::Pair(_) | Call::Unpair => Step::Answer(self.home.to_readout()),
        }
    }
}

#[cfg(test)]
mod tests;
