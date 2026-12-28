use super::{Item, paint_under};
use crate::gfx::{Rect, Surface};
use crate::ui::field::paint_field;
use crate::ui::kit::{Kit, draw_card, draw_frame};

// The width of the frame about the chosen one, and the height of the line that tells how far a value is turned.
const CHOSEN: i32 = 2;
const LEVEL: i32 = 4;
const WHOLE_LEVEL: i32 = 100;

// A tile of what the owner steers: lit while it is at work, a line at its foot as long as its value goes.
pub(super) fn paint_control(
    kit: &Kit<'_>,
    plate: &mut Surface<'_>,
    item: &Item,
    (is_on, level): (bool, Option<u8>),
    is_lit: bool,
) {
    let (ruler, roles, bounds) = (kit.ruler, kit.roles, plate.bounds());
    let ground = if is_on { roles.surface() } else { roles.raised() };
    plate.fill(bounds, roles.background);
    draw_card(plate, bounds, ground);
    let (inset, large, small) = (ruler.card_inset(), ruler.large(), ruler.small());
    let foot = bounds.h - inset - LEVEL - large - small;
    if let Some(icon) = item.icon {
        let ink = if is_on { roles.glow } else { roles.text_dim };
        let side = ruler.card_icon(foot - inset, large);
        kit.paint_icon(plate, icon, (inset, inset), side, (ink, ground));
    }
    let room = bounds.w - 2 * inset;
    let ink = if is_on { roles.text } else { item.ink(&roles) };
    paint_field(kit, plate, &ruler.heading, (inset, foot), &item.name, room, ink);
    paint_under(kit, plate, item, (inset, foot + large), room, roles.text_dim);
    if let Some(level) = level {
        let line = Rect::new(inset, bounds.h - inset / 2 - LEVEL, room, LEVEL);
        plate.fill(line, roles.rule);
        plate.fill(Rect { w: room * i32::from(level).min(WHOLE_LEVEL) / WHOLE_LEVEL, ..line }, roles.glow);
    }
    if is_lit {
        draw_frame(plate, bounds, CHOSEN, roles.glow);
    }
}
