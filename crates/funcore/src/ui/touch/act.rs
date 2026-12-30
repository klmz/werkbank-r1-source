use crate::domain::desk::Place;
use crate::domain::keyboard::Order;
use crate::domain::remote::Row;
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Start};
use crate::hw::bluetooth::keys::Chord;
use alloc::string::String;

/// The pages that stand side by side, a swipe apart.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(in crate::ui) enum Column {
    #[default]
    Home,
    Proposals,
    Chats,
    // The computer the device types on.
    Computer,
}

impl Column {
    /// The columns there are, from the left, with werkbank's or without.
    pub(super) const fn all(has_desk: bool) -> &'static [Column] {
        if has_desk {
            &[Column::Home, Column::Proposals, Column::Chats, Column::Computer]
        } else {
            &[Column::Home, Column::Computer]
        }
    }

    pub(super) const fn is_desk(self) -> bool {
        matches!(self, Column::Proposals | Column::Chats)
    }
}

/// The pages the settings pulled down from the top lead to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Leaf {
    Pairing,
    Device,
}

/// A line of a card, found by it as cards come and go.
pub(super) type CardLine = (String, Option<usize>);

/// A value a finger drags.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Slider {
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
    // The programs on the computer, the chosen one, and the keys pressed there.
    Programs,
    Program,
    Chord(Moment),
}

/// When a program's keys are pressed: as the owner begins to talk, or once the words are typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Moment {
    Before,
    After,
}

/// What a touch does. It names what it is about, not where that stands, so that a touch never lands on what moved there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Act {
    Nothing,
    Back,
    // A tile of the dashboard, on the view it stands on.
    Tile(usize, Row),
    // A drag alone sets it.
    Slide(Slider),
    Choose(Choice),
    Pick(usize, String),
    CloseSheet,
    Scan(Scan),
    Forget(Scan),
    Address,
    Leaf(Leaf),
    Place(Place),
    Type,
    Send,
    Approve,
    Column(Column),
    Keyboard(Order),
    // Listens without a hold.
    Talk,
    // Ends what is said without a hold.
    Said,
    Retype,
    Use(Option<usize>),
    NewProgram,
    NameProgram,
    RemoveProgram,
    // The step being chosen becomes that, another one follows it, or it goes.
    Chord(Moment, Chord),
    NextChord(Moment),
    DropChord(Moment),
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
    // Shows werkbank's columns, or hides them.
    DeskPages,
    Zone(i32),
    SimPin,
    Passphrase,
    Restart,
    PowerOff,
    // The cards put away show again.
    Cards,
    CardLine(CardLine),
    Dismiss(String),
}
