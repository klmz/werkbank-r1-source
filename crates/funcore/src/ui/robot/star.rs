use super::{Activity, Mood, Robot, Seat};
use crate::base::math::sine_cosine;
use crate::base::pixel::Color;
use crate::gfx::mask::Mask;
use crate::gfx::palette::Roles;
use crate::gfx::pen::Pen;
use crate::ui::kit::mix_colour;

const CORNERS: usize = 48;
// Shares of the seat's height: the light, the rays' reach and half their width, the ring and half its width.
const CORE: f32 = 0.20;
const RAY: f32 = 0.50;
const RAY_WIDTH: f32 = 0.045;
const RING: f32 = 0.31;
const RING_WIDTH: f32 = 0.018;
// The halo's discs, from the outside in, by their radius and how much of the light's colour they have.
const HALO: [(f32, f32); 3] = [(0.46, 0.07), (0.36, 0.16), (0.28, 0.30)];
// How far the light goes with the eyes, how much it grows as the mouth opens, and what is left of it with the eyes shut.
const DRIFT: f32 = 0.04;
const SWELL: f32 = 0.22;
const EMBER: f32 = 0.55;

/// The robot as a star of hyad's: its eyes are how bright it burns, its mouth how large, and its colour what it is at.
#[derive(Clone, Copy)]
pub(super) struct Star {
    brightness: f32,
    swell: f32,
    drift: (f32, f32),
    ripple: f32,
    is_ringed: bool,
    colour: fn(&Roles) -> Color,
}

fn disc((x, y): (f32, f32), radius: f32, is_hole: bool) -> impl DoubleEndedIterator<Item = (f32, f32)> + Clone {
    (0..CORNERS).map(move |corner| {
        let turn = corner as f64 / CORNERS as f64 * core::f64::consts::TAU;
        let (sine, cosine) = sine_cosine(if is_hole { -turn } else { turn });
        (x + radius * cosine as f32, y + radius * sine as f32)
    })
}

impl Robot {
    pub(super) fn star(&self) -> Star {
        let look = &self.look;
        let brightness = ((look.eyes[0] + look.eyes[1]) / 2.0).clamp(0.0, 1.2);
        let colour: fn(&Roles) -> Color = match (self.mood, self.activity) {
            (Mood::Worried, _) => |roles| roles.alert,
            (_, Activity::Thinking | Activity::Searching | Activity::Painting) => |roles| roles.saved,
            (_, Activity::Filming) => |roles| roles.mark,
            _ => |roles| roles.glow,
        };
        Star {
            brightness,
            swell: (look.mouth - 1.0).clamp(-1.0, 1.5) + self.glow.clamp(0.0, 1.0),
            drift: look.gaze,
            ripple: look.ripple.clamp(0.0, 1.0),
            is_ringed: self.activity != Activity::Idle,
            colour,
        }
    }
}

impl Star {
    pub(super) fn draw(self, pen: &mut Pen<'_, '_>, roles: &Roles, seat: &Seat) {
        let size = seat.height.min(seat.width);
        let middle = (seat.x + seat.width / 2.0, seat.y + seat.height / 2.0);
        let light = (self.colour)(roles);
        let burning = EMBER + (1.0 - EMBER) * self.brightness;
        for (radius, share) in HALO {
            let ink = mix_colour(roles.background, light, (share * burning).clamp(0.0, 1.0));
            pen.cover_over(ink, |mask| {
                mask.outline(disc(middle, radius * size * (1.0 + self.swell * SWELL / 2.0), false))
            });
        }
        if self.is_ringed {
            let radius = (RING + self.ripple * (RAY - RING)) * size;
            pen.cover_over(light, |mask| {
                mask.outline(disc(middle, radius + RING_WIDTH * size, false));
                mask.outline(disc(middle, radius - RING_WIDTH * size, true));
            });
        }
        let (x, y) = (middle.0 + self.drift.0 * DRIFT * size, middle.1 + self.drift.1 * DRIFT * size);
        let radius = CORE * size * burning * (1.0 + self.swell * SWELL);
        let reach = RAY * size * self.brightness.min(1.0);
        pen.cover_over(mix_colour(light, roles.text, 0.5), |mask| {
            if !self.is_ringed && reach > radius {
                trace_rays(mask, (x, y), reach, RAY_WIDTH * size);
            }
        });
        pen.cover_over(mix_colour(light, roles.text, 0.35), |mask| mask.outline(disc((x, y), radius, false)));
    }
}

// Two thin diamonds across each other.
fn trace_rays(mask: &mut Mask, (x, y): (f32, f32), reach: f32, half: f32) {
    let diamond = |across: f32, down: f32| [(x, y - down), (x + across, y), (x, y + down), (x - across, y)].into_iter();
    mask.outline(diamond(half, reach));
    mask.outline(diamond(reach * 0.7, half));
}
