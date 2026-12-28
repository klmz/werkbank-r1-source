//! The device as a computer's wireless keyboard, which types what its owner says.

mod session;
mod state;
mod talk;

pub use session::{Port, Session, Step, Wish};
pub use state::{Order, Report, Stage, Standing, State};
pub use talk::{Said, Talk};

/// Where what the keyboard keeps lies, and its files there: the paired computer's keys and the layout.
pub const DIRECTORY: &str = ".r1metal/keyboard";
/// The paired computer's keys.
pub const BOND_FILE: &str = "bond";
/// The layout the computer reads the keys by.
pub const LAYOUT_FILE: &str = "layout";
/// The name a computer finds the device by.
pub(crate) const NAME: &str = "Rabbit R1";
