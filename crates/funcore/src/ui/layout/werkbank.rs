use super::deck::{clock_on, gauge_on};
use super::stage::LOOK as STAGE;
use super::{HomeSeat, HomeStyle, Layout, Look, Motion};
use crate::gfx::Rect;
use crate::gfx::key::Ids;
use crate::ui::bar::{BarStyle, BarText};
use crate::ui::corner::CornerStyle;
use crate::ui::gauge::{ClockPlace, Gauge, GaugePlace};
use crate::ui::grid::{Band, Grid};
use crate::ui::item::{FIGURE_SCALE, Form};
use crate::ui::keys::KeysStyle;
use crate::ui::list::{Forms, ListStyle, Page, Primary};
use crate::ui::ruler::{Fonts, Ruler};
use crate::ui::textroom::RoomStyle;
use crate::ui::textroom::talk::TalkStyle;

pub(super) struct WerkbankLayout;

const LINES: usize = 7;
const FORMS: Forms = Forms { figure: Form::Sheet, action: Form::Sheet, entry: Form::Sheet, plain: Form::Sheet };

impl Layout for WerkbankLayout {
    fn look(&self) -> Look {
        Look {
            list: ListStyle { page: Page::Lines(LINES), primary: Primary::Line, forms: FORMS, ..STAGE.list },
            bar: BarStyle { text: BarText::Titled, has_figure: true, has_selection: false, has_pager: false },
            fonts: Fonts::Faces,
            room: RoomStyle { talk: TalkStyle::Notes, ..STAGE.room },
            keys: KeysStyle { is_carded: true },
            motion: Motion::Slide,
            corner: CornerStyle::Top,
            home: HomeStyle { has_stages: false, seat: HomeSeat::Plate, ..STAGE.home },
            has_star: true,
            ..STAGE
        }
    }

    // The plate the star stands on, over the lines.
    fn home_grid(&self, ids: &Ids, ruler: &Ruler, _count: usize) -> Grid {
        let (gap, top) = (ruler.gap, ruler.top_line_height() + ruler.gap / 2);
        let area = Rect::new(gap, top, ruler.width - 2 * gap, ruler.height - top - gap);
        let plate = Band { items: 1, columns: 1, height: ruler.plate_height() as f32, caption: 0.0 };
        let room = area.h - ruler.plate_height() - gap;
        let line = ruler.large() + ruler.small() + gap;
        let rows = ((room + gap) / (line + gap)).max(1) as usize;
        let lines = Band::even(usize::MAX, 1, room as f32, gap as f32, rows);
        Grid::with_bands(ids, area, ruler.height, gap, &[plate, lines]).with_pins().with_fill()
    }

    fn place_gauge(&self, ruler: &Ruler, gauge: &Gauge<'_>, at: usize, _count: usize) -> GaugePlace {
        let (room, height) = (ruler.under_bar(), ruler.tile_height() + ruler.large());
        gauge_on(ruler, gauge, Rect::new(room.x, room.y + at as i32 * (height + ruler.gap), room.w, height))
    }

    fn place_clock(&self, ruler: &Ruler) -> ClockPlace {
        let height = ruler.time_height(FIGURE_SCALE) + ruler.tile_height() + ruler.tick_height() - ruler.small();
        clock_on(ruler, Rect { h: height, ..ruler.under_bar() })
    }
}
