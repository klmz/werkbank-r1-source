use super::act::Act;
use super::key_of;
use super::page::{BUTTON, GAP, MARGIN, Page, Size, Stack, Tone};
use crate::domain::keyboard::{Order, Stage};
use crate::gfx::Rect;
use crate::hw::bluetooth::keys::Key;
use crate::ui::Ui;

// The one button that is found without looking.
const TALK: i32 = 128;

impl Ui {
    /// The computer the device types on, or how to pair with one.
    pub(super) fn computer_page(&self, now_ns: u64) -> Page {
        let mut stack = self.to_stack(0);
        let stage = self.computer_stage();
        if self.computer.standing.is_none() {
            stack.notice("One moment", "Looking for your computer.");
        } else if stage == Stage::Failed {
            stack.notice("Bluetooth did not start", "Try again. If it keeps failing, restart the R1.");
            stack.button("Try again", Tone::Strong, Some(Act::Keyboard(Order::Retry)));
        } else if self.is_computer_paired() {
            self.add_computer(&mut stack, stage);
            let foot = if self.computer.voice.is_talking {
                self.talking_foot("type it", self.computer.is_hands_free)
            } else {
                self.resting_foot(&self.computer.voice, ("Hold anywhere to type where the cursor is", None), now_ns)
            };
            return self.to_page(key_of("computer", &[]), stack, Some(foot));
        } else {
            self.add_pairing(&mut stack, stage);
        }
        self.to_page(key_of("computer", &[]), stack, None)
    }

    fn add_pairing(&self, stack: &mut Stack<'_>, stage: Stage) {
        match stage {
            Stage::Off => {
                stack.notice("Type on your computer", "You talk, and the R1 types it there as a Bluetooth keyboard.");
                stack.button("Pair a computer", Tone::Strong, Some(Act::Keyboard(Order::Pair)));
            }
            Stage::Pairing => {
                let words =
                    "Open Bluetooth in the computer's settings and connect to Rabbit R1. It shows for two minutes.";
                stack.notice("Look for Rabbit R1", words);
            }
            Stage::Greeting => stack.notice("Pairing", "Your computer may ask whether you want this."),
            _ => stack.notice("One moment", "Bluetooth is starting."),
        }
    }

    fn add_computer(&self, stack: &mut Stack<'_>, stage: Stage) {
        let is_ready = stage == Stage::Ready;
        let (word, colour) = match stage {
            Stage::Ready => ("Connected to your computer", self.roles.saved),
            Stage::Greeting => ("Connecting\u{2026}", self.roles.text_dim),
            Stage::Waiting => ("Waiting for your computer. Is its Bluetooth on?", self.roles.text_dim),
            _ => ("Bluetooth is starting\u{2026}", self.roles.text_dim),
        };
        stack.y = 20;
        stack.text(Size::Small, word, colour);
        stack.y += 4;
        // What is said before the computer is there is typed once it is.
        let may_talk = !self.computer.voice.is_talking;
        let is_free = is_ready && may_talk;
        let ready = |act: Act| is_free.then_some(act);
        self.add_program(stack, may_talk);
        stack.y += GAP;
        let talk = Rect::new(MARGIN, stack.y, stack.width, TALK);
        stack.button_at(talk, "Talk", Tone::Strong, may_talk.then_some(Act::Talk));
        stack.y += TALK + GAP;
        let half = (stack.width - GAP) / 2;
        for (x, word, key) in [(MARGIN, "Enter", Key::Enter), (MARGIN + half + GAP, "Escape", Key::Escape)] {
            let act = ready(Act::Keyboard(Order::Press(key.into())));
            stack.button_at(Rect::new(x, stack.y, half, BUTTON), word, Tone::Plain, act);
        }
        stack.y += BUTTON + GAP;
        if self.computer.words.is_empty() {
            return;
        }
        let (word, colour) =
            if self.computer.is_untyped { ("Not typed yet", self.roles.alert) } else { ("Typed", self.roles.text_dim) };
        stack.text(Size::Small, word, colour);
        stack.text(Size::Read, &self.computer.words, self.roles.text);
        stack.y += GAP;
        let word = if self.computer.is_untyped { "Type it now" } else { "Type it again" };
        stack.button(word, Tone::Plain, ready(Act::Retype));
    }
}
