use super::act::{Act, Choice, Slider};
use super::page::{GAP, Look, MARGIN, Page, Row as ListRow, Size, Stack, Tail, Tone};
use super::key_of;
use crate::domain::remote::{Knob, Line, Link, Row, Tile};
use crate::domain::scene::Scan;
use crate::gfx::Rect;
use crate::ui::Ui;
use crate::ui::kit::mix_colour;
use crate::ui::screen::Screen;
use crate::ui::screen::house::fault_word;
use crate::ui::screen::remote::icons;
use crate::ui::speech::to_phrase;
use alloc::string::String;

const HOUSE_ICON: &str = icon!("home_iot_device");
pub(super) const SCAN_ICON: &str = icon!("qr_code_scanner");
pub(super) const KEYS_ICON: &str = icon!("keyboard");
const BOARD_ICON: &str = icon!("dashboard");
const LESS_ICON: &str = icon!("remove");
const MORE_ICON: &str = icon!("add");
pub(super) const CHOSEN_ICON: &str = icon!("check");
const OPTIONS_ICON: &str = icon!("keyboard_arrow_down");
pub(super) const ICONS: [&str; 8] =
    [HOUSE_ICON, SCAN_ICON, KEYS_ICON, BOARD_ICON, LESS_ICON, MORE_ICON, CHOSEN_ICON, OPTIONS_ICON];

const CHIP: i32 = 56;
const HALF: i32 = 124;
const HEADED: i32 = 80;
const BAR: i32 = 56;
const CONFIRM: &str = "Tap again to confirm";

impl Ui {
    fn add_chips(&self, stack: &mut Stack<'_>) {
        let views = self.remote.panel.views();
        let (mut x, roles) = (stack.left, self.roles);
        for (at, title, is_shown) in &views {
            let width = (self.ruler.prose_heading.text_width(title) + 36).min(stack.width);
            if x > stack.left && x + width > stack.left + stack.width {
                (x, stack.y) = (stack.left, stack.y + CHIP + GAP);
            }
            let area = Rect::new(x, stack.y, width, CHIP);
            let (ground, ink) =
                if *is_shown { (roles.glow, roles.background) } else { (roles.surface(), roles.text) };
            stack.add(area, Look::Plate { colour: ground, radius: CHIP / 2 }, Some(Act::View(*at)));
            stack.centred(Rect::new(x + 14, stack.y, width - 28, CHIP), Size::Strong, title, ink);
            x += width + GAP;
        }
        if !views.is_empty() {
            stack.y += CHIP + GAP + 4;
        }
    }

    // A tile's plate with its icon, its name and what it is at.
    fn add_tile(&self, stack: &mut Stack<'_>, area: Rect, (row, tile): (Row, &Tile), room: i32) {
        let roles = self.roles;
        let act = Act::Tile(self.remote.panel.sheet(), row);
        let is_waiting = self.remote.waiting.is_some_and(|waiting| waiting.0 == row);
        let ground = if tile.is_on { mix_colour(roles.background, roles.glow, 0.24) } else { roles.surface() };
        let word = match tile.is_there {
            _ if self.front.is_armed(&act) => CONFIRM,
            _ if is_waiting => "One moment",
            true => tile.word.as_str(),
            false => "Unavailable",
        };
        let (ink, dim) = if tile.is_there { (roles.text, roles.text_dim) } else { (roles.text_dim, roles.text_dim) };
        let colour = if tile.is_on { roles.glow } else { dim };
        let word_colour = if self.front.is_armed(&act) { roles.alert } else { dim };
        stack.plate(area, ground, Some(act));
        if room == 0 {
            stack.icon((area.x + 14, area.y + 12), 38, icons::of(&tile.glyph), colour);
            stack.line((area.x + 14, area.y + 58), area.w - 24, Size::Strong, &tile.name, ink);
            stack.line((area.x + 14, area.y + 90), area.w - 24, Size::Small, word, word_colour);
        } else {
            let left = area.x + 66;
            stack.icon((area.x + 14, area.y + 21), 38, icons::of(&tile.glyph), colour);
            stack.line((left, area.y + 12), room - 66, Size::Strong, &tile.name, ink);
            stack.line((left, area.y + 44), room - 66, Size::Small, word, word_colour);
        }
    }

    fn add_wide_tile(&self, stack: &mut Stack<'_>, row: Row, tile: &Tile, knob: &Knob) {
        let (roles, sheet) = (self.roles, self.remote.panel.sheet());
        let (left, top, width) = (stack.left, stack.y, stack.width);
        match knob {
            Knob::Slide(share) => {
                let height = HEADED + BAR + 12;
                self.add_tile(stack, Rect::new(left, top, width, height), (row, tile), width - 14);
                let bar = Rect::new(left + 12, top + HEADED, width - 24, BAR);
                let colour = if tile.is_on { roles.glow } else { roles.text_dim };
                stack.bar(bar, *share, colour, Act::Slide(Slider::Tile(sheet, row)));
                stack.y += height + GAP;
            }
            Knob::Step => {
                let height = HEADED + 8;
                self.add_tile(stack, Rect::new(left, top, width, height), (row, tile), width - 180);
                for (at, (icon, steps)) in [(LESS_ICON, -1), (MORE_ICON, 1)].into_iter().enumerate() {
                    let area = Rect::new(left + width - 170 + at as i32 * 82, top + 10, 74, height - 20);
                    stack.button_at(area, (Some(icon), ""), Tone::Plain, Some(Act::Step(sheet, row, steps)));
                }
                stack.y += height + GAP;
            }
            Knob::Options(_) => {
                let height = HEADED + 8;
                self.add_tile(stack, Rect::new(left, top, width, height), (row, tile), width - 60);
                stack.icon((left + width - 50, top + (height - 34) / 2), 34, OPTIONS_ICON, roles.text_dim);
                stack.y += height + GAP;
            }
        }
    }

    fn add_tiles(&self, stack: &mut Stack<'_>) {
        let half = (stack.width - GAP) / 2;
        let mut is_right = false;
        for line in 0..self.remote.panel.line_count() {
            let Some((row, Line::Tile(tile))) = self.remote.panel.anchor(line).zip(self.remote.panel.line(line)) else {
                continue;
            };
            let knob = self.remote.panel.knob(row);
            if is_right && (knob.is_some() || tile.heading.is_some()) {
                (stack.y, is_right) = (stack.y + HALF + GAP, false);
            }
            if let Some(heading) = &tile.heading {
                stack.heading(heading);
            }
            if let Some(knob) = knob {
                self.add_wide_tile(stack, row, &tile, &knob);
                continue;
            }
            let x = stack.left + if is_right { half + GAP } else { 0 };
            self.add_tile(stack, Rect::new(x, stack.y, half, HALF), (row, &tile), 0);
            if is_right {
                stack.y += HALF + GAP;
            }
            is_right = !is_right;
        }
        if is_right {
            stack.y += HALF + GAP;
        }
    }

    // How to reach Home Assistant, while it is not known.
    pub(super) fn add_house_setup(&self, stack: &mut Stack<'_>) {
        stack.button((Some(SCAN_ICON), "Scan the code"), Tone::Strong, Some(Act::Scan(Scan::House)));
        stack.button((Some(KEYS_ICON), "Type the address"), Tone::Plain, Some(Act::Address));
    }

    pub(super) fn home_page(&self) -> Page {
        let (panel, roles) = (&self.remote.panel, self.roles);
        let mut stack = self.to_stack(4);
        let (sub, sheet) = (panel.sub_title(), alloc::format!("{}", panel.sheet()));
        let title = sub.as_deref().unwrap_or("Home");
        let key = key_of("home", &[&sheet]);
        if !self.is_house_ready() {
            stack.notice(HOUSE_ICON, "Connect Home Assistant", &to_phrase(self.house_need()));
            self.add_house_setup(&mut stack);
            return self.to_page(key, (title, false), stack, None);
        }
        let status = match self.remote.link {
            _ if self.remote.is_refused => Some(String::from("Home Assistant did not do it.")),
            Link::Failed(fault) => Some(to_phrase(fault_word(fault))),
            Link::Connecting if panel.has_plan() => Some("Connecting to Home Assistant\u{2026}".into()),
            _ => None,
        };
        if let Some(status) = status {
            stack.line((MARGIN + 2, stack.y), stack.width, Size::Small, &status, roles.alert);
            stack.y += 24 + GAP;
        }
        if sub.is_none() {
            self.add_chips(&mut stack);
        }
        if panel.is_choosing() {
            stack.heading("Which dashboard shows here?");
            self.add_boards(&mut stack);
        } else if !panel.has_plan() {
            stack.notice(HOUSE_ICON, "One moment", "Asking Home Assistant for your dashboard.");
        } else if panel.is_bare() {
            stack.notice(BOARD_ICON, "Nothing here yet", "Put tiles on this view in Home Assistant.");
        } else {
            self.add_tiles(&mut stack);
        }
        self.to_page(key, (title, sub.is_some()), stack, None)
    }

    fn add_boards(&self, stack: &mut Stack<'_>) {
        for (at, (title, is_chosen)) in self.remote.panel.board_titles().into_iter().enumerate() {
            let tail = if is_chosen { Tail::Mark(CHOSEN_ICON) } else { Tail::Nothing };
            let act = Some(Act::Pick(at, title.clone()));
            stack.row(ListRow { icon: Some(BOARD_ICON), name: &title, word: "", tail, colour: self.roles.glow, act });
        }
    }

    // The options of what was touched, on a sheet over its page.
    pub(super) fn choice_sheet(&self) -> Option<Page> {
        let (title, options) = match self.front.choice.as_ref()? {
            Choice::Tile(sheet, row) => {
                if *sheet != self.remote.panel.sheet() || self.screen != Some(Screen::Remote) {
                    return None;
                }
                let Knob::Options(options) = self.remote.panel.knob(*row)? else { return None };
                let Line::Tile(tile) = self.remote.panel.line(self.remote.panel.find(*row)?)? else { return None };
                (tile.name, options)
            }
            Choice::Card(anchor) => {
                let line = self.house.panel.find(anchor)?;
                let label = match self.house.panel.line(line)? {
                    crate::domain::house::Line::Select { label, .. } => String::from(label),
                    _ => return None,
                };
                (label, self.house.panel.options(line)?)
            }
            Choice::Boards => (String::from("Dashboard"), self.remote.panel.board_titles()),
        };
        let mut stack = self.to_stack(0);
        for (at, (name, is_chosen)) in options.iter().enumerate() {
            let tail = if *is_chosen { Tail::Mark(CHOSEN_ICON) } else { Tail::Nothing };
            let act = Some(Act::Pick(at, name.clone()));
            stack.row(ListRow { icon: None, name, word: "", tail, colour: self.roles.text, act });
        }
        let mut foot = self.to_stack(0);
        foot.button((None, "Cancel"), Tone::Plain, Some(Act::CloseSheet));
        Some(self.to_sheet(key_of("choice", &[&title]), (&title, ""), stack, foot))
    }
}
