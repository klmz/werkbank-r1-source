use super::programs::Programs;
use super::session::Wish;
use crate::hw::bluetooth::keys::{Chord, Layout};
use alloc::string::String;
use alloc::vec::Vec;

/// How far the keyboard is.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Stage {
    #[default]
    Off,
    // The chip comes on.
    Starting,
    // Every computer sees it and may pair.
    Pairing,
    // It waits for the computer it is paired with.
    Waiting,
    // A computer is there and does not take what is typed yet.
    Greeting,
    Ready,
    Failed,
}

/// What the main loop knows of the keyboard.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Standing {
    pub(crate) stage: Stage,
    pub(crate) is_paired: bool,
    pub(crate) layout: Layout,
    pub(crate) programs: Programs,
}

/// What the owner asks of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Order {
    Pair,
    Forget,
    // Starts again what failed.
    Retry,
    Press(Chord),
    Type(String),
    Layout(Layout),
    Programs(Programs),
}

/// What the main loop is told: where it changed, how the keyboard stands.
#[derive(Default)]
pub struct Report {
    pub(crate) standing: Option<Standing>,
}

/// The state the thread and the main loop share.
#[derive(Default)]
pub struct State {
    is_wanted: bool,
    is_closed: bool,
    orders: Vec<Order>,
    standing: Standing,
    is_on: bool,
    is_told: bool,
}

impl State {
    /// Sets whether the keyboard is on; true where that is news.
    pub const fn want(&mut self, is_wanted: bool) -> bool {
        core::mem::replace(&mut self.is_wanted, is_wanted) != is_wanted
    }

    pub fn order(&mut self, order: Order) {
        self.orders.push(order);
    }

    /// Ends the thread.
    pub const fn close(&mut self) {
        self.is_closed = true;
    }

    /// True while the chip is off and stays so, so that the device may suspend.
    pub const fn is_off(&self) -> bool {
        !self.is_wanted && !self.is_on && self.orders.is_empty()
    }

    /// What the thread is asked now; the device counts as kept awake until the thread tells how it stands.
    pub fn take_wish(&mut self) -> Wish {
        let orders = core::mem::take(&mut self.orders);
        self.is_on |= !orders.is_empty();
        Wish { is_wanted: self.is_wanted && !self.is_closed, is_closed: self.is_closed, orders }
    }

    /// Takes how the keyboard stands and whether its chip is on; true where the main loop has news.
    pub fn stand(&mut self, standing: Standing, is_on: bool) -> bool {
        let is_news = !self.is_told || self.standing != standing || self.is_on != is_on;
        self.is_on = is_on;
        if self.standing != standing || !self.is_told {
            (self.standing, self.is_told) = (standing, true);
        }
        is_news
    }

    pub fn take_report(&mut self) -> Report {
        Report { standing: if self.is_told { Some(self.standing.clone()) } else { None } }
    }
}
