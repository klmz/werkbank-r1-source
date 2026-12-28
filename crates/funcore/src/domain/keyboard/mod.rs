//! The device as a computer's wireless keyboard, which types what its owner says.

mod programs;
mod session;
mod state;

pub use programs::Programs;
pub(crate) use programs::{MOST_NAME, Program, Sequence};
pub use session::{Port, Session, Step, Wish};
pub use state::{Order, Report, Stage, Standing, State};

/// Where what the keyboard keeps lies, and its files there.
pub const DIRECTORY: &str = ".r1metal/keyboard";
/// The paired computer's keys.
pub const BOND_FILE: &str = "bond";
/// The layout the computer reads the keys by.
pub const LAYOUT_FILE: &str = "layout";
/// The programs the owner types in, with the keys pressed around what is said there.
pub const PROGRAMS_FILE: &str = "programs";
// The name a computer finds the device by.
const NAME: &str = "Rabbit R1";
