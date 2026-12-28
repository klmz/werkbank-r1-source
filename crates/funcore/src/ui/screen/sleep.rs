use super::Screen;
use super::action::Action;
use super::typing::KeyboardId;
use crate::domain::chat::tools::Destination;
use crate::domain::rundown;
use crate::domain::settings::Start;
use crate::domain::uses::Use;
use crate::hw::power::doze::Doze;
use crate::input::Event;
use crate::ui::Ui;
use alloc::string::String;

pub(crate) const IDLE_TO_SLEEP_NS: u64 = 60_000_000_000;
// How long a sleep lasts after which the device wakes on the screen the owner starts on, not where it was left.
const LEFT_NS: u64 = 120_000_000_000;
pub(crate) const DARK_UNDER_TASK_NS: u64 = 15_000_000_000;

impl Ui {
    pub(crate) fn is_kept_awake(&self) -> bool {
        self.charge.is_plugged || self.is_in_use()
    }

    pub(crate) fn is_in_use(&self) -> bool {
        let does_sound = self.is_playing()
            || self.memos.playing.is_some()
            || self.is_signal_sounding()
            || self.is_voiced()
            || self.signal_reading().is_some()
            || self.does_ring()
            || self.does_call_stand()
            || self.voices().iter().any(|voice| voice.0.keeps_awake());
        self.finder.recording.is_some() || self.memos.recording.start_ns.is_some() || does_sound || self.is_rundown_on()
    }

    pub const fn is_awake(&self) -> bool {
        self.doze.is_none()
    }

    /// The device's doze, for the kernel's part of it.
    pub const fn doze_mut(&mut self) -> Option<&mut Doze> {
        self.doze.as_mut()
    }

    /// Notes the device's wake; returns the wake's log line.
    pub fn note_wake(&mut self, now_ns: u64, is_for_cable: bool) -> Option<String> {
        let doze = self.doze.take();
        let was_left = doze.as_ref().is_some_and(|doze| doze.length_ns(now_ns) >= LEFT_NS);
        let wake_line = doze.map(|doze| doze.to_wake_line(now_ns));
        (self.used_at, self.input_at) = (Some(now_ns), Some(now_ns));
        (self.is_dark, self.is_touch_swallowed) = (false, false);
        let is_kept = self.computer.kept_until_ns.take().is_some();
        self.wake_front();
        if is_for_cable {
            self.robot.rouse(now_ns);
        } else {
            self.robot.wake(now_ns);
            if was_left && !is_kept {
                self.return_to_start(now_ns);
            }
            self.press_waking(true, now_ns);
            if is_kept {
                self.press_kept(now_ns);
            }
        }
        wake_line
    }

    // The screen the device starts and wakes on, where that is not home.
    fn start_destination(&self) -> Option<Destination> {
        match self.settings.start {
            Start::Home => None,
            Start::Remote => Some(Destination::Remote),
            Start::Desk => Some(Destination::Desk),
        }
    }

    fn walk_to_start(&mut self, now_ns: u64) {
        if self.is_touch() {
            return self.show_column(self.start_column());
        }
        if let Some(destination) = self.start_destination() {
            self.reach(&|content| content.runs(Use::Open(destination)), true, now_ns);
        }
    }

    // Opens the start screen once the settings count and the safe is open, unless the owner went elsewhere meanwhile.
    pub(in crate::ui) fn open_start(&mut self, now_ns: u64) {
        if !self.is_start_due || !self.are_settled() || self.is_rise_barred() {
            return;
        }
        self.is_start_due = false;
        let is_on_first_tab = self.is_touch() && self.screen == Some(Screen::Remote);
        if self.is_at_home() || is_on_first_tab {
            self.walk_to_start(now_ns);
        }
    }

    // Shows the start screen in place of the one left long ago, unless that is in use or holds what is typed.
    fn return_to_start(&mut self, now_ns: u64) {
        let is_held =
            matches!(self.screen, Some(Screen::Key | Screen::Safe | Screen::Ring | Screen::Incoming | Screen::Call));
        let is_there = match self.settings.start {
            _ if self.is_touch() => false,
            Start::Home => true,
            Start::Remote => self.screen == Some(Screen::Remote),
            Start::Desk => self.screen == Some(Screen::Desk),
        };
        if is_held || is_there || self.is_rise_barred() || self.keys_up().is_some() || self.is_in_use() {
            return;
        }
        self.leave_screen();
        self.walk_to_start(now_ns);
        self.passage = None;
    }

    pub(crate) fn fall_asleep(&mut self, now_ns: u64) -> Action {
        self.keep_computer(now_ns);
        self.doze = Some(Doze::new(self.is_button_down, self.charge.is_plugged, now_ns));
        self.let_go(now_ns);
        self.let_go_staged();
        (self.used_at, self.touch, self.passage, self.finder.is_looking) = (Some(now_ns), None, None, false);
        self.end_debug();
        self.debug.rundown = rundown::Status::Off;
        KeyboardId::ALL.into_iter().for_each(|id| self.keyboard_mut(id).release());
        self.console_radio.clear();
        self.is_camera_held = false;
        Action::Sleep
    }

    pub const fn is_dark(&self) -> bool {
        self.is_dark
    }

    pub(crate) fn is_unwatched(&self) -> bool {
        self.is_voiced()
            || self.memos.recording.start_ns.is_some()
            || self.memos.playing.is_some()
            || self.is_talking()
            || self.is_chat_unwatched()
            || self.is_call_unwatched()
    }

    pub(crate) fn darken(&mut self, now_ns: u64) {
        let input_ns = *self.input_at.get_or_insert(now_ns);
        let is_due = self.is_unwatched() && now_ns.saturating_sub(input_ns) >= DARK_UNDER_TASK_NS;
        self.is_dark = !self.charge.is_plugged && (self.is_dark || is_due);
    }

    pub(super) fn swallow(&mut self, event: Event) -> Option<bool> {
        let was_dark = core::mem::replace(&mut self.is_dark, false);
        let (is_down, is_up) = (matches!(event, Event::TouchAt { .. }), event == Event::TouchUp);
        self.is_touch_swallowed |= was_dark && is_down;
        let is_swallowed = self.is_touch_swallowed && (is_down || is_up);
        self.is_touch_swallowed &= !is_up;
        (was_dark || is_swallowed).then_some(was_dark)
    }
}
