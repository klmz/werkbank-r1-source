use super::act::Act;
use super::flow::{Flow, cut, face, wrap};
use crate::base::math::round;
use crate::base::pixel::Color;
use crate::gfx::Rect;
use crate::gfx::font::Font;
use crate::gfx::mask::Mask;
use crate::gfx::palette::Roles;
use crate::gfx::pen::Pen;
use crate::ui::kit::{Kit, mix_colour};
use crate::ui::picture::finder::draw_picture;
use crate::ui::ruler::Ruler;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub(super) const MARGIN: i32 = 20;
pub(super) const GAP: i32 = 12;
pub(super) const ROW: i32 = 72;
pub(super) const BUTTON: i32 = 76;
pub(super) const LABEL: i32 = 50;
const STAR: i32 = 28;
const DISC: i32 = 14;
const RING: i32 = 2;
const HALO: f32 = 0.16;
// The points of a rounded corner, as shares of its radius.
const CORNER: [(f32, f32); 10] = [
    (0.0, 1.0),
    (0.015, 0.826),
    (0.06, 0.658),
    (0.134, 0.5),
    (0.234, 0.357),
    (0.357, 0.234),
    (0.5, 0.134),
    (0.658, 0.06),
    (0.826, 0.015),
    (1.0, 0.0),
];
const PRESSED: f32 = 0.16;
const VEIL: f32 = 0.72;

/// How large a text is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    // A page's name.
    Title,
    Strong,
    Read,
    Small,
    // The one large figure of a page.
    Figure,
}

impl Size {
    const fn scale(self) -> i32 {
        if matches!(self, Size::Figure) { 2 } else { 1 }
    }
}

pub(super) const fn font(ruler: &Ruler, size: Size) -> &Font {
    match size {
        Size::Title | Size::Figure => &ruler.title,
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
    // A star that is lit, or the ring of one that is not.
    Star { is_lit: bool, colour: Color },
    // The outline of what is pressed.
    Frame { colour: Color },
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
    // How far a sheet rises from the foot.
    pub(super) rise: i32,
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
    let (left, top, right, foot) = (area.x as f32, area.y as f32, (area.x + area.w) as f32, (area.y + area.h) as f32);
    let radius = radius as f32;
    for (x, y, across, down) in
        [(left, top, 1.0, 1.0), (right, top, -1.0, 1.0), (left, foot, 1.0, -1.0), (right, foot, -1.0, -1.0)]
    {
        let points = CORNER.iter().chain([&(1.0, 1.0)]);
        mask.outline(points.map(move |(along, up)| (x + across * along * radius, y + down * up * radius)));
    }
}

/// Draws parts between two rows, moved by a scroll.
pub(super) struct Painter<'a> {
    pub(super) kit: Kit<'a>,
    pub(super) pressed: Option<&'a Act>,
    // How much of a sheet stands over it.
    pub(super) veil: f32,
    pub(super) camera: (&'a [u32], u64),
    pub(super) levels: &'a [f32],
}

impl Painter<'_> {
    pub(super) fn colour(&self, colour: Color) -> Color {
        if self.veil > 0.0 { mix_colour(colour, self.kit.roles.background, VEIL * self.veil) } else { colour }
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

    fn draw_star(&self, pen: &mut Pen<'_, '_>, area: Rect, (is_lit, colour): (bool, Color), room: Rect) {
        let ground = self.kit.roles.background;
        let mut disc = |side: i32, colour: Color| {
            let (x, y) = (area.x + (area.w - side) / 2, area.y + (area.h - side) / 2);
            self.draw_plate(pen, Rect::new(x, y, side, side), colour, side / 2, room);
        };
        if is_lit {
            disc(STAR, mix_colour(self.kit.roles.surface(), colour, HALO));
            disc(DISC, colour);
        } else {
            disc(DISC + 2 * RING, colour);
            disc(DISC, ground);
        }
    }

    fn draw_frame(&self, pen: &mut Pen<'_, '_>, area: Rect, colour: Color, room: Rect) {
        let Rect { x, y, w, h } = area;
        for side in
            [Rect::new(x, y, w, 1), Rect::new(x, y + h - 1, w, 1), Rect::new(x, y, 1, h), Rect::new(x + w - 1, y, 1, h)]
        {
            self.fill(pen, side, colour, room);
        }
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
        const STEP: i32 = 36;
        const BLOCK: i32 = 16;
        let left = area.x + (area.w - self.levels.len() as i32 * STEP + STEP - BLOCK) / 2;
        for (at, level) in self.levels.iter().enumerate() {
            let height = 6 + round(level.clamp(0.0, 1.0) * (area.h - 6) as f32);
            let block = Rect::new(left + at as i32 * STEP, area.y + (area.h - height) / 2, BLOCK, height);
            self.fill(pen, block, self.kit.roles.glow, room);
        }
    }

    pub(super) fn draw(&self, pen: &mut Pen<'_, '_>, parts: &[Part], (across, down): (i32, i32), room: Rect) {
        for part in parts {
            let area = Rect { x: part.area.x + across, y: part.area.y + down, ..part.area };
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
                    pen.text(Some(room), font(self.kit.ruler, *size), (area.x, area.y), text, colour, size.scale());
                }
                Look::Star { is_lit, colour } => self.draw_star(pen, area, (*is_lit, *colour), room),
                Look::Frame { colour } => self.draw_frame(pen, area, *colour, room),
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

/// A line of a list, from edge to edge.
pub(super) struct Row<'a> {
    pub(super) name: &'a str,
    pub(super) word: &'a str,
    // A star before the name, lit or not.
    pub(super) star: Option<bool>,
    // How far it is filled, in place of a slider.
    pub(super) share: f32,
    pub(super) ink: Color,
    pub(super) word_ink: Color,
    pub(super) act: Option<Act>,
}

impl Row<'_> {
    pub(super) fn of<'a>(roles: &Roles, name: &'a str, word: &'a str, act: Option<Act>) -> Row<'a> {
        Row { name, word, star: None, share: 0.0, ink: roles.text, word_ink: roles.text_dim, act }
    }
}

/// Lays parts one under another.
pub(super) struct Stack<'a> {
    pub(super) ruler: &'a Ruler,
    pub(super) roles: Roles,
    pub(super) parts: Vec<Part>,
    pub(super) left: i32,
    pub(super) width: i32,
    pub(super) y: i32,
    // What the rows lie on, and how far all but one line of them steps back.
    pub(super) ground: Color,
    pub(super) fade: f32,
}

impl<'a> Stack<'a> {
    pub(super) fn new(ruler: &'a Ruler, roles: Roles, y: i32) -> Stack<'a> {
        let (width, ground) = (ruler.width - 2 * MARGIN, roles.background);
        Stack { ruler, roles, parts: Vec::new(), left: MARGIN, width, y, ground, fade: 0.0 }
    }

    pub(super) fn add(&mut self, area: Rect, look: Look, act: Option<Act>) {
        self.parts.push(Part { area, look, act });
    }

    fn faded(&self, colour: Color) -> Color {
        if self.fade > 0.0 { mix_colour(colour, self.ground, self.fade) } else { colour }
    }

    pub(super) fn plate(&mut self, area: Rect, colour: Color, act: Option<Act>) {
        self.add(area, Look::Plate { colour, radius: 0 }, act);
    }

    pub(super) fn rule(&mut self, y: i32) {
        let colour = self.faded(self.roles.neatline());
        self.plate(Rect::new(0, y, self.ruler.width, 1), colour, None);
    }

    // Writes a line cut to the room it has; returns its width.
    pub(super) fn line(&mut self, (x, y): (i32, i32), room: i32, size: Size, text: &str, colour: Color) -> i32 {
        let (font, scale) = (font(self.ruler, size), size.scale());
        let text = if scale == 1 { cut(font, text, room) } else { text.into() };
        let width = font.width_at(&text, scale);
        self.add(Rect::new(x, y, width, font.height as i32 * scale), Look::Text { size, text, colour }, None);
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
            self.y += font.height as i32;
        }
    }

    pub(super) fn heading(&mut self, text: &str) {
        let colour = self.faded(self.roles.text_dim);
        self.line((self.left, self.y + LABEL - 32), self.width, Size::Small, text, colour);
        self.y += LABEL;
    }

    // An empty page's words, in place of what it will show.
    pub(super) fn notice(&mut self, title: &str, words: &str) {
        self.y += 24;
        self.text(Size::Title, title, self.roles.text);
        self.y += 6;
        self.text(Size::Read, words, self.roles.text_dim);
        self.y += 24;
    }

    /// A line from edge to edge, with what it holds at its right.
    pub(super) fn row(&mut self, row: Row<'_>) {
        let (width, right) = (self.ruler.width, self.ruler.width - self.left);
        let left = self.left + row.star.map_or(0, |_| STAR + 16);
        let word = cut(&self.ruler.prose, row.word, (right - left) * 3 / 5);
        let word_width = self.ruler.prose.text_width(&word);
        let room = right - left - if word.is_empty() { 0 } else { word_width + 16 };
        let names = wrap(&self.ruler.prose_heading, row.name, room, 2);
        let height = ROW.max(names.len() as i32 * 32 + 16);
        let area = Rect::new(0, self.y, width, height);
        self.plate(area, self.ground, row.act);
        if row.share > 0.0 {
            let share = crate::base::math::round(width as f32 * row.share.min(1.0));
            let colour = self.faded(mix_colour(self.roles.surface(), self.roles.glow, 0.09));
            self.plate(Rect { w: share, ..area }, colour, None);
        }
        self.rule(self.y);
        if let Some(is_lit) = row.star {
            let colour = self.faded(if is_lit { self.roles.glow } else { self.roles.rule });
            self.add(
                Rect::new(self.left, self.y + (height - STAR) / 2, STAR, STAR),
                Look::Star { is_lit, colour },
                None,
            );
        }
        let mut y = self.y + (height - names.len() as i32 * 32) / 2;
        let (ink, word_ink) = (self.faded(row.ink), self.faded(row.word_ink));
        for name in names {
            self.line((left, y), room, Size::Strong, &name, ink);
            y += 32;
        }
        self.line((right - word_width, self.y + (height - 24) / 2), word_width, Size::Small, &word, word_ink);
        self.y += height;
    }

    /// A line of a list with small words over its name.
    pub(super) fn entry(&mut self, (over, mark): (&str, &str), size: Size, title: &str, ink: Color, act: Act) {
        let (dim, right) = (self.roles.text_dim, self.left + self.width);
        let font = font(self.ruler, size);
        let names = wrap(font, title, self.width, 3);
        let step = font.height as i32 - if size == Size::Title { 4 } else { 0 };
        let height = 18 + 24 + 4 + names.len() as i32 * step + 18;
        self.plate(Rect::new(0, self.y, self.ruler.width, height), self.ground, Some(act));
        let mark_width = self.ruler.prose.text_width(mark);
        self.line((self.left, self.y + 18), self.width - mark_width - 16, Size::Small, over, dim);
        self.line((right - mark_width, self.y + 18), mark_width, Size::Small, mark, dim);
        for (at, name) in names.iter().enumerate() {
            self.line((self.left, self.y + 46 + at as i32 * step), self.width, size, name, ink);
        }
        self.y += height;
        self.rule(self.y - 1);
    }

    pub(super) fn button_at(&mut self, area: Rect, text: &str, tone: Tone, act: Option<Act>) {
        let roles = self.roles;
        let (ground, ink) = match tone {
            _ if act.is_none() => (roles.raised(), roles.text_dim),
            Tone::Strong => (roles.text, roles.background),
            Tone::Plain => (self.ground, roles.text),
            Tone::Warning => (self.ground, roles.alert),
        };
        let has_frame = act.is_some() && tone != Tone::Strong;
        self.plate(area, ground, act);
        if has_frame {
            self.add(area, Look::Frame { colour: roles.rule }, None);
        }
        let text = cut(&self.ruler.prose_heading, text, area.w - 16);
        self.centred(area, Size::Strong, &text, ink);
    }

    pub(super) fn button(&mut self, text: &str, tone: Tone, act: Option<Act>) {
        self.button_at(Rect::new(self.left, self.y, self.width, BUTTON), text, tone, act);
        self.y += BUTTON + GAP;
    }

    pub(super) fn flow(&mut self, flow: Arc<Flow>, colour: Color) {
        let area = Rect::new(self.left, self.y, self.width, flow.height);
        self.y += flow.height;
        self.add(area, Look::Flow { flow, colour }, None);
    }
}
