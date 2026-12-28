//! Home Assistant's dashboards: the one the owner made there for the device, read into tiles with their entities' states, what a press or a turn on one asks, and the conversation with Home Assistant that brings all of it.

mod control;
mod entity;
mod panel;
mod plan;
mod state;
mod talk;

pub(crate) use control::Knob;
pub(crate) use panel::{Click, Glyph, Line, Panel, Room, Row, Tile, capitalized};
pub(crate) use state::Link;
pub use state::{Next, Order, Report, State};
pub(crate) use talk::Answer;
pub use talk::Talk;

/// The file the chosen dashboard is kept in, beside the connection.
pub const FILE: &str = "dashboard";
const KEY_PATH: &str = "path";

/// The chosen dashboard's path a kept file holds.
pub fn read_choice(text: &str) -> Option<alloc::string::String> {
    crate::base::lines::value(text, KEY_PATH).map(|path| path.trim().into())
}

/// The text of the kept file.
pub fn to_choice_text(path: &str) -> alloc::string::String {
    alloc::format!("{KEY_PATH} {path}\n")
}

/// A dashboard Home Assistant has.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Board {
    /// The path it stands at; empty for the one Home Assistant opens on.
    path: alloc::string::String,
    title: alloc::string::String,
}

// True for the name of what the owner made for the device, which it then takes without being told.
fn is_for_device(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "r1" || name.starts_with("r1-") || name.starts_with("r1 ") || name.contains("rabbit")
}

impl Board {
    // True for one made for the device, which is shown without being chosen.
    fn is_for_device(&self) -> bool {
        [&self.path, &self.title].into_iter().any(|name| is_for_device(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_kept_and_read() {
        assert_eq!(read_choice(&to_choice_text("r1-remote")).as_deref(), Some("r1-remote"));
        assert_eq!(read_choice(&to_choice_text("")).as_deref(), Some(""), "the one Home Assistant opens on");
        assert_eq!(read_choice(""), None);
        let is_for_device = |path: &str, title: &str| Board { path: path.into(), title: title.into() }.is_for_device();
        assert!(is_for_device("r1-remote", "Remote") && is_for_device("dashboard-one", "R1"));
        assert!(!is_for_device("r12-room", "Garage 1"));
    }
}
