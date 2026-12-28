use crate::domain::desk::Place;
use crate::domain::remote::Row;
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Start};
use alloc::string::String;

/// The pages the tabs at the foot lead to.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(in crate::ui) enum Tab {
    #[default]
    Home,
    Desk,
    Setup,
}

impl Tab {
    pub(super) const ALL: [Tab; 3] = [Tab::Home, Tab::Desk, Tab::Setup];
}

/// A line of a card, found by it as cards come and go.
pub(super) type CardLine = (String, Option<usize>);

/// A value a finger slides.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Slider {
    // A tile of the dashboard, on the view it stands on.
    Tile(usize, Row),
    Card(CardLine),
    Brightness,
    Volume,
    Sounds,
}

/// What offers its options on a sheet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Choice {
    Tile(usize, Row),
    Card(CardLine),
    Boards,
}

/// What a touch does. It names what it is about, not where that stands, so that a touch never lands on what moved there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Act {
    Nothing,
    Tab(Tab),
    Back,
    View(usize),
    Tile(usize, Row),
    Slide(Slider),
    Step(usize, Row, i32),
    Choose(Choice),
    Pick(usize, String),
    CloseSheet,
    Scan(Scan),
    Forget(Scan),
    Address,
    Place(Place),
    Talk,
    Type,
    Send,
    Approve,
    Digit(char),
    Erase,
    Done,
    Eye,
    Networks,
    Listen,
    Network(usize, String),
    Prefer,
    ForgetNetwork,
    Setting(Setting),
    Start(Start),
    Zone(i32),
    SimPin,
    Passphrase,
    Restart,
    PowerOff,
    // The cards put away show again.
    Cards,
    CardLine(CardLine),
    Later(String),
    Dismiss(String),
}
