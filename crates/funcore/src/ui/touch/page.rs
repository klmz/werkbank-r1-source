use super::act::Act;
use super::flow::{Flow, cut, face, wrap};
use crate::base::math::round;
use crate::base::pixel::Color;
use crate::gfx::Rect;
use crate::gfx::font::Font;
use crate::gfx::mask::Mask;
use crate::gfx::palette::Roles;
use crate::gfx::pen::Pen;
use crate::ui::kit::{IconPlace, Kit, find_glyph, mix_colour, trace};
use crate::ui::picture::finder::draw_picture;
use crate::ui::ruler::Ruler;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub(super) const MARGIN: i32 = 14;
pub(super) const GAP: i32 = 10;
pub(super) const HEAD: i32 = 72;
pub(super) const TABS: i32 = 84;
pub(super) const RADIUS: i32 = 14;
const ROW: i32 = 80;
const BUTTON: i32 = 72;
const ICON: i32 = 32;
const SWITCH: (i32, i32) = (64, 36);
// The points of a rounded corner, as shares of its radius.
const CORNER: [(f32, f32); 10] = [(0.0, 1.0), (0.015, 0.826), (0.06, 0.658), (0.134, 0.5), (0.234, 0.357), (0.357, 0.234), (0.5, 0.134), (0.658, 0.06), (0.826, 0.015), (1.0, 0.0)];
const PRESSED: f32 = 0.16;
const VEIL: f32 = 0.72;

const CHEVRON: &str = icon!("chevron_right");
pub(super) const ICONS: [&str; 1] = [CHEVRON];

/// How large a text is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    // A page's name.
    Title,
    Strong,
    Read,
    Small,
}

pub(super) const fn font(ruler: &Ruler, size: Size) -> &Font {
    match size {
        Size::Title => &ruler.title,
        Size::Strong => &ruler.prose_heading,
        Size::Read => &ruler.reading,
        Size::Small => &ruler.prose,
    }
}

#[derive(Clone, Debug)]
pub(super) enum Look {
    Nothing,
    Plate { colour: Color, radius: i32 },
    Text { size: Size, text: String, colour: Color },
    Icon { svg: &'static str, colour: Color },
    // A bar filled up to that share.
    Bar { share: f32, colour: Color },
    Switch { is_on: bool },
    Flow { flow: Arc<Flow>, colour: Color },
    // The camera's picture.
    Camera,
    // The microphone's level.
    Meter,
}

/// One thing a page shows, and what a touch on it does.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) area: Rect,
    pub(super) look: Look,
    pub(super) act: Option<Act>,
}

/// What the screen shows, as it is drawn and as a finger finds it.
#[derive(Clone, Debug, Default)]
pub(super) struct Page {
    // What it is a page of, by which its scroll is kept.
    pub(super) key: u64,
    // The rows between which its parts scroll, and how tall they stand.
    pub(super) top: i32,
    pub(super) foot: i32,
    pub(super) height: i32,
    // True for what is read from its end, as a conversation is.
    pub(super) is_from_foot: bool,
    pub(super) parts: Vec<Part>,
    pub(super) fixed: Vec<Part>,
    // What stands under them all.
    pub(super) ground: Vec<Part>,
}

impl Page {
    pub(super) fn max_scroll(&self) -> i32 {
        (self.height - (self.foot - self.top)).max(0)
    }

    /// The part under a finger that does something, with where it stands on the screen.
    pub(super) fn part_at(&self, (x, y): (i32, i32), scroll: i32) -> Option<(&Act, Rect)> {
        let fixed = self.fixed.iter().rev().map(|part| (part, part.area));
        let is_within = (self.top..self.foot).contains(&y);
        let moved = |part: &'_ Part| Rect { y: part.area.y + self.top - scroll, ..part.area };
        let scrolled = self.parts.iter().rev().filter(|_| is_within).map(|part| (part, moved(part)));
        let ground = self.ground.iter().map(|part| (part, part.area));
        let mut parts = fixed.chain(scrolled).chain(ground).filter(|(_, area)| area.contains(x, y));
        parts.find_map(|(part, area)| Some((part.act.as_ref()?, area)))
    }

    #[cfg(test)]
    pub(super) fn area_of(&self, act: &Act, scroll: i32) -> Option<Rect> {
        let is_it = |part: &&Part| part.act.as_ref() == Some(act);
        let fixed = self.fixed.iter().find(is_it).map(|part| part.area);
        let moved = |part: &Part| Rect { y: part.area.y + self.top - scroll, ..part.area };
        fixed.or_else(|| self.parts.iter().find(is_it).map(moved))
    }
}

fn trace_corners(mask: &mut Mask, area: Rect, radius: i32) {
    let (left, top, right, foot) =
        (area.x as f32, area.y as f32, (area.x + area.w) as f32, (area.y + area.h) as f32);
    let radius = radius as f32;
    for (x, y, across, down) in [(left, top, 1.0, 1.0), (right, top, -1.0, 1.0), (left, foot, 1.0, -1.0), (right, foot, -1.0, -1.0)]
    {
        let points = CORNER.iter().chain([&(1.0, 1.0)]);
        mask.outline(points.map(move |(along, up)| (x + across * along * radius, y + down * up * radius)));
    }
}

/// Draws parts between two rows, moved by a scroll.
pub(super) struct Painter<'a> {
    pub(super) kit: Kit<'a>,
    pub(super) pressed: Option<&'a Act>,
    // True for what stands behind a sheet.
    pub(super) is_veiled: bool,
    pub(super) camera: (&'a [u32], u64),
    pub(super) levels: &'a [f32],
}

impl Painter<'_> {
    fn colour(&self, colour: Color) -> Color {
        if self.is_veiled { mix_colour(colour, self.kit.roles.background, VEIL) } else { colour }
    }

    fn fill(&self, pen: &mut Pen<'_, '_>, area: Rect, colour: Color, room: Rect) {
        if let Some(area) = area.clip(room) {
            pen.fill(area, self.colour(colour));
        }
    }

    fn draw_plate(&self, pen: &mut Pen<'_, '_>, area: Rect, colour: Color, radius: i32, room: Rect) {
        let radius = radius.min(area.w / 2).min(area.h / 2).max(0);
        let Rect { x, y, w, h } = area;
        self.fill(pen, Rect::new(x + radius, y, w - 2 * radius, h), colour, room);
        self.fill(pen, Rect::new(x, y + radius, radius, h - 2 * radius), colour, room);
        self.fill(pen, Rect::new(x + w - radius, y + radius, radius, h - 2 * radius), colour, room);
        if radius > 0 && w > 0 {
            pen.cover_over(self.colour(colour), |mask| trace_corners(mask, area, radius));
        }
    }

    fn draw_bar(&self, pen: &mut Pen<'_, '_>, area: Rect, (share, colour): (f32, Color), room: Rect) {
        let roles = &self.kit.roles;
        self.draw_plate(pen, area, mix_colour(roles.background, colour, 0.22), RADIUS, room);
        let width = round(area.w as f32 * share.clamp(0.0, 1.0)).max(2 * RADIUS);
        self.draw_plate(pen, Rect { w: width, ..area }, mix_colour(roles.background, colour, 0.78), RADIUS, room);
        let grip = Rect::new(area.x + width - 13, area.y + area.h / 4, 4, area.h / 2);
        self.fill(pen, grip, roles.text, room);
    }

    fn draw_switch(&self, pen: &mut Pen<'_, '_>, area: Rect, is_on: bool, room: Rect) {
        let roles = &self.kit.roles;
        let (ground, knob) = if is_on { (roles.glow, roles.background) } else { (roles.neatline(), roles.text_dim) };
        self.draw_plate(pen, area, ground, area.h / 2, room);
        let side = area.h - 10;
        let x = if is_on { area.x + area.w - side - 5 } else { area.x + 5 };
        self.draw_plate(pen, Rect::new(x, area.y + 5, side, side), knob, side / 2, room);
    }

    fn draw_flow(&self, pen: &mut Pen<'_, '_>, area: Rect, (flow, colour): (&Flow, Color), room: Rect) {
        for line in flow.visible(room.y - area.y, room.y + room.h - area.y) {
            if line.runs.is_empty() {
                self.fill(pen, Rect::new(area.x, area.y + line.y, area.w, 1), self.kit.roles.rule, room);
            }
            for run in &line.runs {
                let at = (area.x + run.x, area.y + line.y);
                pen.text(Some(room), face(self.kit.ruler, run.is_strong), at, &run.text, self.colour(colour), 1);
            }
        }
    }

    fn draw_meter(&self, pen: &mut Pen<'_, '_>, area: Rect, room: Rect) {
        let step = area.w / self.levels.len().max(1) as i32;
        for (at, level) in self.levels.iter().enumerate() {
            let height = 6 + round(level.clamp(0.0, 1.0) * (area.h - 6) as f32);
            let block = Rect::new(area.x + at as i32 * step, area.y + (area.h - height) / 2, step - 5, height);
            self.fill(pen, block, self.kit.roles.glow, room);
        }
    }

    pub(super) fn draw(&self, pen: &mut Pen<'_, '_>, parts: &[Part], by: i32, room: Rect) {
        for part in parts {
            let area = Rect { y: part.area.y + by, ..part.area };
            if area.clip(room).is_none() {
                continue;
            }
            match &part.look {
                Look::Nothing => {}
                Look::Plate { colour, radius } => {
                    let is_pressed = part.act.is_some() && part.act.as_ref() == self.pressed;
                    let colour = if is_pressed { mix_colour(*colour, self.kit.roles.text, PRESSED) } else { *colour };
                    self.draw_plate(pen, area, colour, *radius, room);
                }
                Look::Text { size, text, colour } => {
                    let colour = self.colour(*colour);
                    pen.text(Some(room), font(self.kit.ruler, *size), (area.x, area.y), text, colour, 1);
                }
                Look::Icon { svg, colour } => {
                    if let Some(icon) = find_glyph(self.kit.glyphs, svg) {
                        let place = IconPlace::at((area.x, area.y), area.w);
                        pen.cover_over(self.colour(*colour), |mask| trace(mask, icon, place.left, place.top, place.side));
                    }
                }
                Look::Bar { share, colour } => self.draw_bar(pen, area, (*share, *colour), room),
                Look::Switch { is_on } => self.draw_switch(pen, area, *is_on, room),
                Look::Flow { flow, colour } => self.draw_flow(pen, area, (flow, *colour), room),
                Look::Camera => draw_picture(pen, &self.kit, self.camera, area),
                Look::Meter => self.draw_meter(pen, area, room),
            }
        }
    }
}

/// How a button is meant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    Strong,
    Plain,
    Warning,
}

/// What stands at the end of a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tail {
    Nothing,
    Leads,
    Switch(bool),
    Mark(&'static str),
}

/// A line of a list.
pub(super) struct Row<'a> {
    pub(super) icon: Option<&'static str>,
    pub(super) name: &'a str,
    pub(super) word: &'a str,
    pub(super) tail: Tail,
    pub(super) colour: Color,
    pub(super) act: Option<Act>,
}

/// Lays parts one under another.
pub(super) struct Stack<'a> {
    pub(super) ruler: &'a Ruler,
    pub(super) roles: Roles,
    pub(super) parts: Vec<Part>,
    pub(super) left: i32,
    pub(super) width: i32,
    pub(super) y: i32,
}

impl<'a> Stack<'a> {
    pub(super) fn new(ruler: &'a Ruler, roles: Roles, y: i32) -> Stack<'a> {
        Stack { ruler, roles, parts: Vec::new(), left: MARGIN, width: ruler.width - 2 * MARGIN, y }
    }

    pub(super) fn add(&mut self, area: Rect, look: Look, act: Option<Act>) {
        self.parts.push(Part { area, look, act });
    }

    pub(super) fn plate(&mut self, area: Rect, colour: Color, act: Option<Act>) {
        self.add(area, Look::Plate { colour, radius: RADIUS }, act);
    }

    pub(super) fn icon(&mut self, (x, y): (i32, i32), side: i32, svg: &'static str, colour: Color) {
        self.add(Rect::new(x, y, side, side), Look::Icon { svg, colour }, None);
    }

    // Writes a line cut to the room it has; returns its width.
    pub(super) fn line(&mut self, (x, y): (i32, i32), room: i32, size: Size, text: &str, colour: Color) -> i32 {
        let font = font(self.ruler, size);
        let (text, height) = (cut(font, text, room), font.height as i32);
        let width = font.text_width(&text);
        self.add(Rect::new(x, y, width, height), Look::Text { size, text, colour }, None);
        width
    }

    pub(super) fn centred(&mut self, area: Rect, size: Size, text: &str, colour: Color) {
        let font = font(self.ruler, size);
        let width = font.text_width(text).min(area.w);
        let at = (area.x + (area.w - width) / 2, area.y + (area.h - font.height as i32) / 2);
        self.line(at, area.w, size, text, colour);
    }

    pub(super) fn text(&mut self, size: Size, text: &str, colour: Color) {
        let font = font(self.ruler, size);
        for line in wrap(font, text, self.width, usize::MAX) {
            self.line((self.left, self.y), self.width, size, &line, colour);
            self.y += font.height as i32 + 2;
        }
    }

    pub(super) fn heading(&mut self, text: &str) {
        self.y += GAP;
        self.line((self.left + 2, self.y), self.width, Size::Small, text, self.roles.text_dim);
        self.y += 24 + GAP;
    }

    // An empty page's words, a third down it.
    pub(super) fn notice(&mut self, icon: &'static str, title: &str, words: &str) {
        self.y += 40;
        self.icon((self.left + (self.width - 56) / 2, self.y), 56, icon, self.roles.text_dim);
        self.y += 56 + 2 * GAP;
        for (size, text, colour) in [(Size::Strong, title, self.roles.text), (Size::Small, words, self.roles.text_dim)] {
            for line in wrap(font(self.ruler, size), text, self.width - 40, usize::MAX) {
                let height = font(self.ruler, size).height as i32;
                self.centred(Rect::new(self.left, self.y, self.width, height), size, &line, colour);
                self.y += height + 2;
            }
            self.y += GAP;
        }
        self.y += GAP;
    }

    pub(super) fn row(&mut self, row: Row<'_>) {
        let Row { icon, name, word, tail, colour, act } = row;
        let tail_width = match tail {
            Tail::Nothing => 0,
            Tail::Leads | Tail::Mark(_) => 28 + GAP,
            Tail::Switch(_) => SWITCH.0 + GAP,
        };
        let text_left = self.left + 16 + icon.map_or(0, |_| ICON + 16);
        let room = self.left + self.width - 12 - tail_width - text_left;
        let names = wrap(&self.ruler.prose_heading, name, room, 2);
        let words = wrap(&self.ruler.prose, word, room, 2);
        let text_height = names.len() as i32 * 32 + words.len() as i32 * 24;
        let height = ROW.max(text_height + 22);
        let area = Rect::new(self.left, self.y, self.width, height);
        self.plate(area, self.roles.surface(), act);
        if let Some(svg) = icon {
            self.icon((self.left + 16, self.y + (height - ICON) / 2), ICON, svg, colour);
        }
        let mut y = self.y + (height - text_height) / 2;
        for name in names {
            self.line((text_left, y), room, Size::Strong, &name, self.roles.text);
            y += 32;
        }
        for word in words {
            self.line((text_left, y), room, Size::Small, &word, self.roles.text_dim);
            y += 24;
        }
        let right = self.left + self.width - 12;
        match tail {
            Tail::Nothing => {}
            Tail::Leads => self.icon((right - 28, self.y + (height - 28) / 2), 28, CHEVRON, self.roles.text_dim),
            Tail::Mark(svg) => self.icon((right - 28, self.y + (height - 28) / 2), 28, svg, self.roles.glow),
            Tail::Switch(is_on) => {
                let (width, high) = SWITCH;
                let area = Rect::new(right - width, self.y + (height - high) / 2, width, high);
                self.add(area, Look::Switch { is_on }, None);
            }
        }
        self.y += height + GAP;
    }

    pub(super) fn button_at(&mut self, area: Rect, (icon, text): (Option<&'static str>, &str), tone: Tone, act: Option<Act>) {
        let roles = self.roles;
        let (ground, ink) = match tone {
            _ if act.is_none() => (roles.raised(), roles.text_dim),
            Tone::Strong => (roles.glow, roles.background),
            Tone::Plain => (roles.surface(), roles.text),
            Tone::Warning => (mix_colour(roles.background, roles.alert, 0.24), roles.alert),
        };
        self.plate(area, ground, act);
        let icon_room = icon.map_or(0, |_| if text.is_empty() { 30 } else { 30 + 10 });
        let text = cut(&self.ruler.prose_heading, text, area.w - icon_room - 16);
        let width = icon_room + self.ruler.prose_heading.text_width(&text);
        let x = area.x + (area.w - width) / 2;
        if let Some(svg) = icon {
            self.icon((x, area.y + (area.h - 30) / 2), 30, svg, ink);
        }
        self.line((x + icon_room, area.y + (area.h - 32) / 2), area.w, Size::Strong, &text, ink);
    }

    pub(super) fn button(&mut self, face: (Option<&'static str>, &str), tone: Tone, act: Option<Act>) {
        self.button_at(Rect::new(self.left, self.y, self.width, BUTTON), face, tone, act);
        self.y += BUTTON + GAP;
    }

    pub(super) fn flow(&mut self, flow: Arc<Flow>, colour: Color) {
        let area = Rect::new(self.left, self.y, self.width, flow.height);
        self.y += flow.height;
        self.add(area, Look::Flow { flow, colour }, None);
    }

    // A name with its value, over the bar that sets it.
    pub(super) fn slider(&mut self, (name, value): (&str, &str), share: f32, act: Act) {
        const HEIGHT: i32 = 112;
        let roles = self.roles;
        self.plate(Rect::new(self.left, self.y, self.width, HEIGHT), roles.surface(), None);
        let wide = self.ruler.prose_heading.text_width(value);
        self.line((self.left + 16, self.y + 8), self.width - wide - 48, Size::Strong, name, roles.text);
        self.line((self.left + self.width - 16 - wide, self.y + 8), wide, Size::Strong, value, roles.text_dim);
        self.bar(Rect::new(self.left + 12, self.y + 46, self.width - 24, 54), share, roles.glow, act);
        self.y += HEIGHT + GAP;
    }

    pub(super) fn bar(&mut self, area: Rect, share: f32, colour: Color, act: Act) {
        self.add(area, Look::Bar { share, colour }, Some(act));
    }
}
