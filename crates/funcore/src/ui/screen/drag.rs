use super::Screen;
use super::action::Action;
use super::input::{STEP_LINES, Touch, tapped};
use crate::base::math::round;
use crate::base::time::NANOS_PER_SECOND;
use crate::domain::gallery::Kind;
use crate::ui::Ui;
use crate::ui::list::ListForm;
use crate::ui::view::rooms::TextRoomId;

// Pixels a finger may stray and still tap, those it goes for a page of lines or the next picture, those for each page after it, and those for a step of a value.
const TAP_REACH: i32 = 14;
const PAGE_TRAVEL: i32 = 56;
const NEXT_PAGE_TRAVEL: i32 = 150;
const VALUE_TRAVEL: i32 = 28;
// A text let go of in motion goes on as far as its speed takes it in this share of a second, at the most as many pixels.
const GLIDE_SECONDS: f32 = 0.3;
const MOST_GLIDE: f32 = 1200.0;
// How long a finger may rest before it lifts and the text still goes on.
const GLIDE_REST_NS: u64 = 60_000_000;
// How much of the speed between two reports counts at once.
const SPEED_SHARE: f32 = 0.5;

/// A finger that has gone further than a tap: where and when it was last, how fast the text under it goes, and the pixels it has gone since what it last turned.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    last: (i32, i32),
    last_ns: u64,
    speed: f32,
    run: i32,
    has_turned: bool,
}

/// What a finger drawn over the screen turns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pull {
    Text(TextRoomId),
    Pages,
    Value,
    Pictures,
    // The translator's remarks, which scroll by whole lines.
    Remarks,
}

impl Touch {
    /// Whether the finger has stayed where it came down.
    pub(super) const fn is_tap(&self) -> bool {
        self.drag.is_none() && self.has_stayed()
    }

    /// Takes a finger that rested as one that draws from here on, and taps nothing as it lifts.
    pub(super) const fn hold(&mut self, now_ns: u64) {
        self.drag = Some(Drag { last: self.at, last_ns: now_ns, speed: 0.0, run: 0, has_turned: false });
    }

    const fn has_stayed(&self) -> bool {
        let (across, down) = (self.at.0 - self.start.0, self.at.1 - self.start.1);
        across * across + down * down <= TAP_REACH * TAP_REACH
    }
}

impl Ui {
    fn pull(&self, screen: Option<Screen>) -> Option<Pull> {
        if self.staged_shown().is_some() || self.is_remote_turning() {
            return Some(Pull::Value);
        }
        match screen {
            Some(Screen::Talk) => Some(Pull::Remarks),
            Some(screen) if let Some(room) = TextRoomId::of(screen) => Some(Pull::Text(room)),
            _ if self.keys_up().is_some() => None,
            Some(Screen::Brightness | Screen::Volume | Screen::Clock) => Some(Pull::Value),
            Some(Screen::Roll(_)) => Some(Pull::Pictures),
            None if self.do_stages_show() => Some(Pull::Pages),
            _ => self.visible_grid().map(|_| Pull::Pages),
        }
    }

    // A finger that came down in the middle of the screen moves: what is under it goes with it. True where that changed the screen.
    pub(super) fn drag(&mut self, screen: Option<Screen>, now_ns: u64) -> (bool, Option<Action>) {
        let nothing = (false, None);
        let Some(pull) = self.pull(screen) else {
            return nothing;
        };
        let remarks_travel = STEP_LINES * self.ruler.small();
        let Some(touch) = self.touch.as_mut().filter(|touch| touch.may_drag()) else {
            return nothing;
        };
        if touch.drag.is_none() && touch.has_stayed() {
            return nothing;
        }
        let at = touch.at;
        let drag = touch.drag.get_or_insert(Drag { last: at, last_ns: now_ns, speed: 0.0, run: 0, has_turned: false });
        let (across, down) = (at.0 - drag.last.0, at.1 - drag.last.1);
        let seconds = now_ns.saturating_sub(drag.last_ns) as f32 / NANOS_PER_SECOND as f32;
        if seconds > 0.0 {
            drag.speed += (down as f32 / seconds - drag.speed) * SPEED_SHARE;
        }
        (drag.last, drag.last_ns) = (at, now_ns);
        drag.run += if pull == Pull::Pictures { across } else { down };
        let (run, way) = (drag.run, drag.run.signum());
        match pull {
            Pull::Text(room) => {
                self.pull_text(room, down);
                (down != 0, None)
            }
            Pull::Value if run.abs() >= VALUE_TRAVEL => {
                drag.run -= way * VALUE_TRAVEL;
                (true, self.wheel(way, screen, now_ns))
            }
            Pull::Remarks if run.abs() >= remarks_travel => {
                drag.run -= way * remarks_travel;
                (true, self.wheel(way, screen, now_ns))
            }
            Pull::Pages if run.abs() >= if drag.has_turned { NEXT_PAGE_TRAVEL } else { PAGE_TRAVEL } => {
                (drag.run, drag.has_turned) = (0, true);
                self.turn_page(-way, screen, now_ns);
                (true, None)
            }
            Pull::Pictures if run.abs() >= PAGE_TRAVEL => {
                // One picture for each time the finger is drawn across.
                touch.is_spent = true;
                self.wheel(way, screen, now_ns);
                (true, None)
            }
            Pull::Value | Pull::Pages | Pull::Pictures | Pull::Remarks => nothing,
        }
    }

    // Moves a text with the finger, down by so many pixels.
    fn pull_text(&mut self, room: TextRoomId, down: i32) {
        if down == 0 {
            return;
        }
        let (max_scroll, way) = self.scroll_extent(room);
        let (at, scroll) = self.scroll_parts(room);
        *at = (*at + way * down).clamp(0, max_scroll);
        (scroll.at, scroll.speed) = (*at as f32, 0.0);
        if room == TextRoomId::Chat {
            self.note_chat_wheeled(down.signum());
        }
    }

    // The finger lifts: a text it moved goes on for a while.
    pub(super) fn end_drag(&mut self, touch: &Touch, screen: Option<Screen>, now_ns: u64) {
        let Some(drag) = touch.drag.filter(|drag| now_ns.saturating_sub(drag.last_ns) <= GLIDE_REST_NS) else {
            return;
        };
        if let Some(Pull::Text(room)) = self.pull(screen) {
            let glide = round((drag.speed * GLIDE_SECONDS).clamp(-MOST_GLIDE, MOST_GLIDE));
            let (max_scroll, way) = self.scroll_extent(room);
            let (at, _) = self.scroll_parts(room);
            *at = (*at + way * glide).clamp(0, max_scroll);
            if room == TextRoomId::Chat && glide != 0 {
                self.note_chat_wheeled(glide.signum());
            }
        }
    }

    fn chosen_line(&self) -> Option<(usize, usize)> {
        self.visible_grid().map(|grid| (grid.page(), grid.selection))
    }

    // Steps line by line, as the wheel does, until the next page shows, or to the last line that way.
    fn turn_page(&mut self, way: i32, screen: Option<Screen>, now_ns: u64) {
        let Some((page, _)) = self.chosen_line() else {
            self.wheel(way, screen, now_ns);
            return;
        };
        while let Some(before) = self.chosen_line().filter(|line| line.0 == page) {
            self.wheel(way, screen, now_ns);
            if self.chosen_line() == Some(before) {
                break;
            }
        }
    }

    // A tap on a line stands on it and clicks it, as the wheel and the button do.
    pub(super) fn tap_line(&mut self, touch: &Touch, screen: Option<Screen>, now_ns: u64) -> Option<Action> {
        let look = self.look();
        let is_laid = look.list.form != ListForm::Dial && !look.has_rail && self.keys_up().is_none();
        if !is_laid || !touch.is_tap() || matches!(screen, Some(Screen::Roll(Kind::Photo | Kind::Video))) {
            return None;
        }
        let item = self.visible_grid().and_then(|grid| tapped(grid, touch))?;
        if self.chosen_line().is_some_and(|(_, selection)| selection != item) {
            self.let_go_staged();
        }
        while let Some(before) = self.chosen_line().filter(|(_, selection)| *selection != item) {
            self.wheel(if item > before.1 { 1 } else { -1 }, screen, now_ns);
            if self.chosen_line() == Some(before) {
                return None;
            }
        }
        self.pick(screen, now_ns)
    }
}

#[cfg(test)]
mod tests {
    use super::super::memos::Text;
    use super::*;
    use crate::base::pixel::PixelFormat;
    use crate::domain::chat::tools::Destination;
    use crate::domain::memos::Memo;
    use crate::domain::uses::Use;
    use crate::gfx::theme::Theme;
    use crate::input::Event;
    use alloc::vec::Vec;

    const FRAME: u64 = 16_666_667;

    struct Hand {
        ui: Ui,
        now: u64,
    }

    impl Hand {
        fn new() -> Hand {
            let mut ui = Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new());
            ui.settings.theme = Theme::Werkbank;
            ui.relayout();
            let mut hand = Hand { ui, now: FRAME };
            hand.ui.run_action(Use::Open(Destination::Themes), 0);
            hand.ui.go_home(0);
            hand.rest();
            hand
        }

        fn rest(&mut self) {
            for _ in 0..240 {
                self.now += FRAME;
                self.ui.tick(self.now);
            }
        }

        // Draws a finger from one place to another in so many frames, and lifts it.
        fn draw(&mut self, (from, to): ((i32, i32), (i32, i32)), frames: i32) -> Option<Action> {
            for step in 0..=frames {
                let between = |from: i32, to: i32| from + (to - from) * step / frames.max(1);
                self.ui.handle(Event::TouchAt { x: between(from.0, to.0), y: between(from.1, to.1) }, self.now);
                self.now += FRAME;
                self.ui.tick(self.now);
            }
            let action = self.ui.handle(Event::TouchUp, self.now);
            self.rest();
            action
        }

        fn middle_of(&self, item: usize) -> (i32, i32) {
            self.ui.visible_grid().and_then(|grid| grid.area_of(item)).unwrap().middle()
        }

        fn tap(&mut self, item: usize) -> Option<Action> {
            let at = self.middle_of(item);
            self.draw((at, at), 2)
        }

        fn line_named(&self, name: &str) -> usize {
            let level = self.ui.tree.level();
            (0..level.visible.len()).find(|line| level.node(*line).unwrap().name == name).unwrap()
        }

        fn page(&self) -> usize {
            self.ui.visible_grid().unwrap().page()
        }
    }

    #[test]
    fn lines_tapped_and_pages_drawn() {
        let mut hand = Hand::new();
        assert!(hand.ui.is_menu_home(), "{:?} {:?}", hand.ui.screen, hand.ui.tree.path);
        let first = hand.page();
        hand.draw(((240, 500), (240, 380)), 8);
        assert!(hand.page() > first && hand.ui.is_menu_home(), "drawn up, the next lines come and none is opened");
        hand.draw(((240, 380), (240, 500)), 8);
        assert_eq!(hand.page(), first, "drawn down, they go back");
        hand.draw(((240, 380), (240, 500)), 8);
        assert_eq!(hand.page(), first);
        while !hand.ui.visible_grid().unwrap().visible().any(|item| item == hand.line_named("SETTINGS")) {
            hand.draw(((240, 500), (240, 380)), 8);
        }
        hand.tap(hand.line_named("SETTINGS"));
        assert!(!hand.ui.is_menu_home() && hand.ui.screen.is_none(), "a tap opens the level");
        hand.tap(hand.line_named("BRIGHTNESS"));
        assert_eq!(hand.ui.screen, Some(Screen::Brightness));
        let brightness = hand.ui.settings.brightness;
        hand.draw(((240, 500), (240, 380)), 8);
        assert!(hand.ui.settings.brightness > brightness, "drawn up, a value rises");
        assert_eq!(hand.ui.screen, Some(Screen::Brightness));
        hand.draw(((5, 300), (120, 300)), 8);
        assert!(hand.ui.screen.is_none(), "a swipe from the edge still goes back");
    }

    #[test]
    fn text_goes_with_finger() {
        let mut hand = Hand::new();
        let memo = Memo {
            stem: "20261015_101500".into(),
            seconds: 250,
            words: None,
            summary: Some("One more line of a long text.\n\n".repeat(80)),
            rundowns: Vec::new(),
        };
        hand.ui.memos.open_entry = Some(memo.stem.clone());
        hand.ui.memos.entries = Some(Vec::from([memo]));
        hand.ui.open_reader(Text::Summary);
        hand.rest();
        let at = |hand: &Hand| hand.ui.reader.room.at;
        assert_eq!(at(&hand), 0);
        for y in [500, 480, 460, 440] {
            hand.ui.handle(Event::TouchAt { x: 240, y }, hand.now);
            hand.now += FRAME;
        }
        assert_eq!(at(&hand), 40, "from where it left the tap's reach");
        hand.now += 10 * FRAME;
        hand.ui.handle(Event::TouchUp, hand.now);
        assert_eq!(at(&hand), 40, "a finger that rested leaves it there");
        hand.draw(((240, 500), (240, 440)), 3);
        assert!(at(&hand) > 80, "let go of in motion, it goes on");
        hand.draw(((240, 200), (240, 560)), 3);
        assert_eq!(at(&hand), 0);
    }
}
