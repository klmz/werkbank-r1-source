use crate::ai::key::Service;
use crate::domain::camera::Outcome;
use crate::domain::cause::Cause;
use crate::gfx::palette;
use crate::gfx::theme::Theme;
use alloc::string::String;

pub(super) const HOLD_TO_TALK: &str = "HOLD TO TALK";
pub(super) const TRANSCRIBING: &str = "TRANSCRIBING";
pub(super) const READING: &str = "READING";
pub(super) const LISTENING: &str = "LISTENING";
pub(super) const CONNECTING: &str = "CONNECTING";
pub(super) const STARTING: &str = "STARTING";
pub(super) const JOINING: &str = "JOINING";
pub(super) const OFF: &str = "OFF";
pub(super) const ON: &str = "ON";
pub(super) const VOICE: &str = "VOICE";
pub(super) const WAITING: &str = "WAITING";
pub(super) const WHAT_YOU_SAY: &str = "WHAT YOU SAY";
// The first line of a list that adds to what it lists.
pub(super) const NEW: &str = "NEW";
pub(super) const NONE_KEPT: &str = "NONE KEPT";
// An armed line's word: the next click on it takes away what it stands for.
pub(super) const CLICK_TO_REMOVE: &str = "CLICK AGAIN TO REMOVE";
pub(super) const RINGING: &str = "RINGING";
pub(super) const ENDED: &str = "ENDED";
pub(super) const ENDING: &str = "ENDING";
// Before a line's word, of what the owner has not read or seen yet.
pub(super) const NEW_MARK: &str = "NEW: ";
pub(super) const NO_CONTACTS: &str = "NO CONTACTS";
pub(super) const UNREADABLE: &str = "UNREADABLE";
// An entry nothing is written of yet, as a card, the robot and a typed table tell it, and how long one lasts as the robot does.
pub(super) const UNWRITTEN: &str = "NOT WRITTEN DOWN YET";
pub(super) const UNWRITTEN_SENTENCE: &str = "I have not written it down yet.";
pub(super) const UNWRITTEN_SMALL: &str = "not written down yet";
pub(super) const LONG: &str = " long";
// The heads of a typed table's columns.
pub(super) const WHEN: &str = "WHEN";
pub(super) const LENGTH: &str = "LEN";
pub(super) const WHAT: &str = "WHAT";
const SAVED: &str = "SAVED";
pub(super) const NO_TIME: &str = "NO TIME";
pub(super) const CLOCK_SET: &str = "CLOCK SET";
pub(super) const CLOCK_RIGHT: &str = "CLOCK IS RIGHT";

pub(super) const fn cause_word(cause: Cause) -> &'static str {
    match cause {
        Cause::NoKey(Service::Claude) => "NO CLAUDE KEY",
        Cause::NoKey(Service::Gemini) => "NO GEMINI KEY",
        Cause::Limit => "LIMIT REACHED",
        Cause::NoNetwork => "NO NETWORK",
        Cause::NoAnswer => "NO ANSWER",
        Cause::Refused => "REFUSED",
        Cause::NotWritten => "NOT WRITTEN",
        Cause::SessionFailed => "FAILED",
        Cause::NoStorage => "NO STORAGE",
        Cause::StorageFull => "STORAGE FULL",
        Cause::NotDeleted => "NOT DELETED",
        Cause::NotRecorded => "NOT RECORDED",
        Cause::NotPlayed => "NOT PLAYED",
        Cause::NotHeard => "NOT HEARD",
        Cause::NoFeed => "NO FEED FOUND",
        Cause::PixelsRefused => "PIXELS REFUSED",
        Cause::NoPixels => "NO PIXELS",
        Cause::CodeExpired => "CODE EXPIRED",
        Cause::TooOld => "TOO OLD",
        Cause::TooManyDevices => "TOO MANY DEVICES",
    }
}

pub(super) const fn outcome_word(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Saved(_) => SAVED,
        Outcome::NoPhoto => "PHOTO FAILED",
        Outcome::NoVideo => "VIDEO FAILED",
        Outcome::Full => cause_word(Cause::StorageFull),
        Outcome::TooWarm => "CAMERA TOO WARM",
        Outcome::LowBattery => "BATTERY TOO LOW",
        Outcome::Failed => "CAMERA FAILED",
    }
}

pub(super) const fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Stage => "STAGE",
        Theme::Dial => "DIAL",
        Theme::Deck => "DECK",
        Theme::Terminal => "TERMINAL",
        Theme::Companion => "COMPANION",
        Theme::Rail => "RAIL",
        Theme::Pads => "PADS",
        Theme::Werkbank => "WERKBANK",
    }
}

pub(super) const PALETTE_NAMES: [&str; palette::PALETTES.len()] = [
    "SAND", "SLATE", "AMBER", "GRAPHITE", "SUNSET", "NIXIE", "CORAL", "ROSE", "ORCHID", "IRIS", "ICE", "ARCTIC",
    "LAGOON", "AURORA", "PHOSPHOR", "MOSS", "ALLOY", "COBALT", "FERN", "FLARE", "WERKBANK",
];

pub(super) fn write_palette_name(at: usize, text: &mut String) {
    text.push(palette::letter(at));
    text.push(' ');
    text.push_str(PALETTE_NAMES[at]);
}

pub(super) const fn theme_summary(theme: Theme) -> &'static str {
    match theme {
        Theme::Stage => "ONE LARGE ICON AT A TIME",
        Theme::Dial => "THE WHEEL ROLLS EVERYTHING",
        Theme::Deck => "EVERYTHING ON A CARD",
        Theme::Terminal => "MENUS MADE OF TYPE",
        Theme::Companion => "THE ROBOT LEADS",
        Theme::Rail => "THE RAIL KEEPS YOUR PLACE",
        Theme::Pads => "A DISPLAY OVER NINE PADS",
        Theme::Werkbank => "THE WORKBENCH AT NIGHT",
    }
}
