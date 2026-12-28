use super::{Aside, CHEVRON, DISC, Item, Role, paint_blocks, paint_under, split_value};
use crate::base::math::round;
use crate::gfx::icon::Point;
use crate::gfx::measures::PHI;
use crate::gfx::palette::Roles;
use crate::gfx::{Rect, Surface};
use crate::ui::field::{paint_field, paint_lines};
use crate::ui::kit::{Kit, draw_card, draw_frame};
use crate::ui::words::write_palette_name;
use alloc::string::String;

// The width of the line beside what is chosen.
const CHOSEN: i32 = 3;
// The stars about the robot's on home's plate, by their places on it and their sizes in shares of its height, and the lines between them: the Hyades as they stand about Aldebaran.
const STARS: [((f32, f32), f32); 9] = [
    ((0.18, 0.30), 0.012),
    ((0.24, 0.52), 0.016),
    ((0.31, 0.70), 0.014),
    ((0.44, 0.80), 0.012),
    ((0.13, 0.78), 0.008),
    ((0.42, 0.16), 0.010),
    ((0.08, 0.50), 0.007),
    ((0.36, 0.90), 0.006),
    ((0.05, 0.14), 0.008),
];
const LINKS: [(usize, usize); 4] = [(0, 1), (1, 2), (2, 3), (5, 0)];
const CORNER_MARK: i32 = 10;

fn to_name(item: &Item) -> String {
    let Some(at) = item.palette else {
        return item.name.clone();
    };
    let mut name = String::new();
    write_palette_name(at, &mut name);
    name
}

// A line of a list as werkbank sets one: its name over what it holds, lifted with a line at its left where it is chosen.
pub(super) fn paint_sheet(kit: &Kit<'_>, plate: &mut Surface<'_>, item: &Item, is_lit: bool) {
    let (ruler, roles) = (kit.ruler, kit.roles);
    let bounds = plate.bounds();
    let ground = if is_lit { roles.surface() } else { roles.background };
    plate.fill(bounds, roles.background);
    if is_lit {
        draw_card(plate, bounds, ground);
        plate.fill(Rect::new(0, 0, CHOSEN, bounds.h), roles.glow);
    }
    let (width, height, gap) = (bounds.w, bounds.h, ruler.gap);
    let (large, small) = (ruler.large(), ruler.small());
    let (inset, side) = (2 * gap, large);
    let is_figure = matches!(item.role, Role::Figure | Role::Primary(_));
    let is_alone = item.word.is_empty() && item.text.is_empty() && !is_figure;
    let mut left = inset;
    if item.is_recording {
        kit.paint_icon(plate, DISC, (left, (height - small) / 2), small, (roles.alert, ground));
        left += small + gap;
    }
    if let Some(icon) = item.icon {
        let ink = if is_lit || item.role == Role::Action { roles.glow } else { roles.text_dim };
        kit.paint_icon(plate, icon, (left, (height - side) / 2), side, (ink, ground));
        left += side + inset;
    }
    let mut right = width - inset;
    if item.has_lead {
        kit.paint_icon(plate, CHEVRON, (right - small, (height - small) / 2), small, (roles.text_dim, ground));
        right -= small + gap;
    }
    if item.aside != Aside::Nothing {
        right = paint_blocks(kit, plate, item, (right, height / 2), None);
    }
    let room = right - left;
    let ink = item.ink(&roles);
    let top = (height - large - small) / 2;
    if is_figure {
        let (value, rest) = split_value(&item.word);
        paint_field(kit, plate, &ruler.label, (left, top), &item.name, room, roles.text_dim);
        let end = paint_field(kit, plate, &ruler.heading, (left, top + small), value, room, ink) + gap;
        let rest_top = top + small + (large - small) / 2 + 1;
        paint_field(kit, plate, &ruler.body, (end, rest_top), rest, (right - end).max(0), roles.text_dim);
        return;
    }
    let top = if is_alone { (height - large) / 2 } else { top };
    paint_field(kit, plate, &ruler.heading, (left, top), &to_name(item), room, ink);
    if !is_alone {
        paint_under(kit, plate, item, (left, top + large), room, roles.text_dim);
    }
}

fn paint_disc(kit: &Kit<'_>, plate: &mut Surface<'_>, (x, y): (f32, f32), radius: f32, ink: crate::base::pixel::Color) {
    let side = round(2.0 * radius).max(2);
    let at = (round(x - radius), round(y - radius));
    kit.paint_icon(plate, DISC, at, side, (ink, plate_ground(&kit.roles)));
}

const fn plate_ground(roles: &Roles) -> crate::base::pixel::Color {
    roles.raised()
}

fn paint_link(kit: &Kit<'_>, plate: &mut Surface<'_>, from: (f32, f32), to: (f32, f32)) {
    let (across, down) = (to.0 - from.0, to.1 - from.1);
    let length = crate::base::math::sqrt(across * across + down * down).max(1.0);
    let (x, y) = (-down / length * 0.6, across / length * 0.6);
    let corners = [
        Point { x: from.0 + x, y: from.1 + y },
        Point { x: to.0 + x, y: to.1 + y },
        Point { x: to.0 - x, y: to.1 - y },
        Point { x: from.0 - x, y: from.1 - y },
    ];
    let mut mask = kit.mask.borrow_mut();
    mask.clear();
    mask.outline(corners.iter().map(|corner| (corner.x, corner.y)));
    plate.cover(0, 0, &mut mask, kit.roles.rule, plate_ground(&kit.roles));
}

// Home's plate of the sky: the robot's star among the others, and beside them its name, what it waits for, and what it said last.
pub(super) fn paint_plate(kit: &Kit<'_>, plate: &mut Surface<'_>, item: &Item, side: i32, is_lit: bool) {
    let (ruler, roles) = (kit.ruler, kit.roles);
    let bounds = plate.bounds();
    plate.fill(bounds, plate_ground(&roles));
    let edge = if is_lit { roles.rule } else { roles.neatline() };
    draw_frame(plate, bounds, 1, edge);
    for (x, y) in [(0, 0), (bounds.w - CORNER_MARK, 0), (0, bounds.h - 1), (bounds.w - CORNER_MARK, bounds.h - 1)] {
        plate.fill(Rect::new(x, y, CORNER_MARK, 1), roles.text_dim);
    }
    for (x, y) in [(0, 0), (bounds.w - 1, 0), (0, bounds.h - CORNER_MARK), (bounds.w - 1, bounds.h - CORNER_MARK)] {
        plate.fill(Rect::new(x, y, 1, CORNER_MARK), roles.text_dim);
    }
    let (across, down) = (bounds.h as f32 * PHI, bounds.h as f32);
    let place = |at: usize| (STARS[at].0.0 * across, STARS[at].0.1 * down);
    for (from, to) in LINKS {
        paint_link(kit, plate, place(from), place(to));
    }
    for (at, (_, size)) in STARS.iter().enumerate() {
        paint_disc(kit, plate, place(at), size * down, roles.text_dim);
    }
    let left = ruler.gap + side + 2 * ruler.gap;
    let room = bounds.w - left - 2 * ruler.gap;
    let (small, title) = (ruler.small(), ruler.title.height as i32);
    let mut y = 3 * ruler.gap / 2;
    paint_field(kit, plate, &ruler.title, (left, y), &item.name, room, roles.text);
    y += title;
    let state = if is_lit { roles.glow } else { roles.text_dim };
    paint_field(kit, plate, &ruler.label, (left, y), &item.word, room, state);
    y += small + ruler.gap;
    let lines = ((bounds.h - y - ruler.gap) / small).max(0);
    paint_lines(kit, plate, (left, y), (room, lines * small), &item.text, roles.text_dim);
}
