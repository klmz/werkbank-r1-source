//! How one page makes way for another, under the finger or by itself.

use super::Flows;
use super::act::Column;
use super::page::Page;
use crate::gfx::motion::{Edge, PULL, REST_DISTANCE};
use crate::ui::Ui;
use crate::ui::screen::Screen;

/// How deep a page lies: the columns, what they lead to, and over them what is pulled down from the top.
pub(super) const COLUMNS: u8 = 0;
pub(super) const PAGE: u8 = 1;
const PIN: u8 = 2;
pub(super) const SHADE: u8 = 3;
const LEAF: u8 = 4;
const DEEPEST: u8 = 5;

/// Which page moves, and where from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    // Two columns move as one.
    Beside,
    // The page that shows, over the other, from the right.
    Own,
    // The other over the page that shows, to the right.
    Other,
    // The two of the page pulled down from the top.
    OwnDown,
    OtherDown,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Shift {
    pub(super) way: Way,
    // How far the page that moves stands from its place.
    pub(super) at: Edge,
    // A finger has it.
    pub(super) is_held: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Spot {
    pub(super) rank: u8,
    column: Column,
}

impl Ui {
    pub(super) fn spot(&self) -> Spot {
        let rank = match self.screen {
            Some(Screen::DeskPage) => PAGE,
            Some(Screen::Remote) if self.remote.panel.sub_title().is_some() => PAGE,
            Some(Screen::DeskPin) => PIN,
            Some(Screen::Setup) if self.front.leaf.is_none() => SHADE,
            Some(Screen::Setup | Screen::Networks) => LEAF,
            Some(Screen::Known | Screen::Keyboard | Screen::Pin | Screen::Key | Screen::HouseKeys) => DEEPEST,
            _ => COLUMNS,
        };
        Spot { rank, column: self.front.column }
    }

    pub(super) const fn columns(&self) -> &'static [Column] {
        Column::all(self.settings.has_desk_pages)
    }

    /// Where the column that shows stands among the others, from the left.
    pub(super) fn column_place(&self) -> i32 {
        self.columns().iter().position(|column| *column == self.front.column).unwrap_or(0) as i32
    }

    /// The column so many swipes to the right.
    pub(super) fn column_beside(&self, by: i32) -> Option<Column> {
        self.columns().get(usize::try_from(self.column_place() + by).ok()?).copied()
    }

    /// Has the settings lie over Home where they were pulled down over a page of werkbank's.
    pub(super) fn leave_desk(&mut self) {
        if self.front.column.is_desk() {
            if self.remote.panel.sub_title().is_some() {
                self.remote.panel.back();
            }
            // The page of the settings stays where it is.
            (self.front.column, self.front.spot.column) = (Column::Home, Column::Home);
            self.front.below = Some(Screen::Remote);
        }
    }

    const fn away(&self, way: Way) -> f32 {
        match way {
            Way::Beside | Way::Own | Way::OwnDown => 0.0,
            Way::Other => self.ruler.width as f32,
            Way::OtherDown => -self.ruler.height as f32,
        }
    }

    // Has the page that shows now take the place of the one that did.
    pub(super) fn begin_shift(&mut self, last: Page, now_ns: u64) {
        let to = self.spot();
        let from = core::mem::replace(&mut self.front.spot, to);
        if from == to {
            return;
        }
        let kept = self.front.shift.take();
        self.front.other = None;
        if last.parts.is_empty() && last.fixed.is_empty() {
            return;
        }
        let stood = |way: Way, or: f32| kept.filter(|shift| shift.way == way).map_or(or, |shift| shift.at.at);
        let (width, height) = (self.ruler.width as f32, self.ruler.height as f32);
        let (way, at) = match (from.rank, to.rank) {
            (COLUMNS, COLUMNS) => {
                let by = (to.column as i32 - from.column as i32).signum() as f32;
                (Way::Beside, stood(Way::Beside, 0.0) + by * width)
            }
            (from, SHADE) if from < SHADE => (Way::OwnDown, stood(Way::OtherDown, -height)),
            (SHADE, to) if to < SHADE => (Way::OtherDown, stood(Way::OwnDown, 0.0)),
            (from, to) if to > from => (Way::Own, stood(Way::Other, width)),
            _ => (Way::Other, stood(Way::Own, 0.0)),
        };
        self.front.shift = Some(Shift { way, at: Edge::still(at), is_held: false });
        self.front.other = Some(last);
        self.front.glide.stir_at(now_ns);
    }

    // Has a finger move the page, with the one it uncovers or brings; false where there is nothing to move.
    pub(super) fn grab(&mut self, (way, other): (Way, Option<Page>)) {
        let at = self.front.shift.filter(|shift| shift.way == way).map_or(self.away(way), |shift| shift.at.at);
        self.front.shift = Some(Shift { way, at: Edge::still(at), is_held: true });
        self.front.other = other;
    }

    pub(super) fn release_shift(&mut self, now_ns: u64) {
        if let Some(shift) = &mut self.front.shift {
            shift.is_held = false;
            self.front.glide.stir_at(now_ns);
        }
    }

    // Carries the page a millisecond on; true while it moves.
    pub(super) fn step_shift(&mut self) -> bool {
        let Some(mut shift) = self.front.shift else { return false };
        if shift.is_held {
            return false;
        }
        let is_moving = shift.at.settle(self.away(shift.way), PULL, REST_DISTANCE);
        self.front.shift = is_moving.then_some(shift);
        if !is_moving {
            self.front.other = None;
        }
        is_moving
    }

    /// The column beside the one that shows, as far as it is in sight.
    pub(super) fn ready_beside(&mut self) {
        if let Some(Shift { way: Way::Beside, at, .. }) = self.front.shift {
            let by = if at.at < 0.0 { 1 } else { -1 };
            let column = self.column_beside(by).filter(|_| at.at != 0.0);
            self.front.other = column.map(|column| self.column_page(column));
        }
    }

    pub(super) fn column_page(&self, column: Column) -> Page {
        match column {
            Column::Home => self.home_page(&self.remote.panel.main_rooms(), 0),
            Column::Proposals => self.proposals_page(),
            Column::Chats => self.chats_page(),
            Column::Computer => self.computer_page(0),
        }
    }

    /// The page that lies under the one that shows, which a swipe to the right goes back to.
    pub(super) fn page_under(&self, flows: &mut Flows, now_ns: u64) -> Option<Page> {
        Some(match self.spot().rank {
            COLUMNS | SHADE => return None,
            PAGE => self.column_page(self.front.column),
            PIN => self.desk_words_page(flows, now_ns),
            LEAF => self.shade_page(),
            _ => match self.screen {
                Some(Screen::Known | Screen::Keyboard) => self.networks_page(),
                Some(Screen::Key | Screen::HouseKeys) if self.front.origin == Some(Screen::DeskPage) => {
                    self.desk_words_page(flows, now_ns)
                }
                _ => self.base_page(),
            },
        })
    }

    // What the pages of the settings and of the columns stand on.
    fn base_page(&self) -> Page {
        match (self.front.below, self.front.leaf) {
            (None, _) => self.column_page(self.front.column),
            (Some(_), None) => self.shade_page(),
            (Some(_), Some(leaf)) => self.leaf_page(leaf),
        }
    }

    /// The page the settings were pulled down over.
    pub(super) fn page_below(&self, flows: &mut Flows, now_ns: u64) -> Page {
        match self.front.below {
            Some(Screen::DeskPage) => self.desk_words_page(flows, now_ns),
            Some(Screen::Remote) => self.home_page(&self.remote.panel.rooms(), now_ns),
            _ => self.column_page(self.front.column),
        }
    }
}
