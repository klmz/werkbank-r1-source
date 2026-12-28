use super::act::Act;
use super::flow::Flow;
use super::page::{GAP, Look, MARGIN, Page, Size, Stack, Tone};
use super::{Flows, key_of};
use crate::ai::key::Service;
use crate::domain::cause::Cause;
use crate::domain::desk::{Fault, SayingState};
use crate::domain::scene::Scan;
use crate::domain::voice::Phase;
use crate::gfx::Rect;
use crate::ui::Ui;
use crate::ui::kit::mix_colour;
use crate::ui::screen::Screen;
use crate::ui::screen::desk::fault_word;
use crate::ui::screen::voice::Voice;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;

const FOOT: i32 = 56;
const TALK: i32 = 152;
const PAD: i32 = 14;
const RADIUS: i32 = 6;
const SEND: i32 = 84;
// How far what is said stays from the other side's edge.
const ASIDE: i32 = 40;
// How much of the light is in the ground of what the owner said.
const OWN_TINT: f32 = 0.24;
// How long each dot is lit while Claude works.
const WORKING_STEP_NS: u64 = 400_000_000;
// The lines of what is typed that show.
const TYPED_LINES: usize = 3;

// Why nothing came of what was said, and what helps.
fn failure_words(cause: Cause) -> Option<&'static str> {
    Some(match cause {
        Cause::NoKey(_) => "Talking needs a Gemini key. Hold to scan it",
        Cause::NoNetwork => "No network, so that was not written down",
        Cause::NotHeard => "I heard nothing. Hold on a bit longer",
        Cause::NoAnswer => "Gemini did not answer. Say it again",
        Cause::Refused => "Gemini refused that. Look at your key",
        Cause::Limit => "This month's spending limit is reached",
        _ => return None,
    })
}

impl Ui {
    fn desk_fault(&self) -> Option<String> {
        let words = |fault: &Fault| match fault {
            Fault::Told(words) => words.clone(),
            fault => to_phrase(fault_word(fault)),
        };
        self.desk.failure.as_ref().or(self.desk.fault.as_ref()).map(words)
    }

    // What stands over a list, or in its place while there is none; true where the list may follow.
    fn begin_list(&self, stack: &mut Stack<'_>, is_empty: bool, none: (&str, &str)) -> bool {
        if !self.is_desk_paired() {
            stack.notice("Pair with werkbank", "On werkbank, open Settings, R1 and scan the code there.");
            stack.button("Scan the code", Tone::Strong, Some(Act::Scan(Scan::Desk)));
            return false;
        }
        if let Some(fault) = &self.desk.fault {
            stack.y += GAP;
            stack.text(Size::Small, &to_phrase(fault_word(fault)), self.roles.alert);
        }
        if is_empty && self.desk.book.is_all_read() {
            stack.notice(none.0, none.1);
        } else if is_empty {
            stack.notice("One moment", "Asking werkbank.");
        }
        !is_empty
    }

    /// The proposals that wait, of every project.
    pub(super) fn proposals_page(&self) -> Page {
        let (papers, mut stack) = (self.desk.book.reviews(), self.to_stack(0));
        if self.begin_list(&mut stack, papers.is_empty(), ("All clear", "No proposal waits for you.")) {
            for paper in papers {
                let number = match &paper.place {
                    crate::domain::desk::Place::Proposal { id, .. } => format!("#{id}"),
                    _ => String::new(),
                };
                let mark = if paper.is_approved { "approved" } else { &number };
                let ink = if paper.is_approved { self.roles.text_dim } else { self.roles.text };
                stack.entry((paper.project, mark), Size::Title, paper.title, ink, Act::Place(paper.place));
            }
        }
        self.to_page(key_of("proposals", &[]), stack, None)
    }

    /// The threads there are, of every project.
    pub(super) fn chats_page(&self) -> Page {
        let (papers, mut stack) = (self.desk.book.threads(), self.to_stack(0));
        if self.begin_list(&mut stack, papers.is_empty(), ("No chats", "Start one on werkbank.")) {
            for paper in papers {
                stack.entry((paper.project, ""), Size::Strong, paper.title, self.roles.text, Act::Place(paper.place));
            }
        }
        self.to_page(key_of("chats", &[]), stack, None)
    }

    pub(super) fn desk_words_page(&self, flows: &mut Flows, now_ns: u64) -> Page {
        if self.desk.book.thread().is_some() { self.thread_page(flows, now_ns) } else { self.proposal_page(flows) }
    }

    fn thread_page(&self, flows: &mut Flows, now_ns: u64) -> Page {
        let (book, roles) = (&self.desk.book, self.roles);
        let mut stack = self.to_stack(18);
        let over = format!("{}, {}", book.page_project().unwrap_or("werkbank"), book.title());
        stack.line((MARGIN, stack.y), stack.width, Size::Small, &over, roles.text_dim);
        stack.y += 38;
        let sayings = book.sayings();
        if sayings.is_empty() {
            let is_read = book.is_page_read();
            let words = if is_read { "Hold anywhere and talk." } else { "Asking werkbank." };
            stack.notice(if is_read { "Nothing said yet" } else { "One moment" }, words);
        }
        let mut last = None;
        for saying in &sayings {
            let state = match saying.state {
                SayingState::There => None,
                SayingState::UnderWay => Some(("Sending\u{2026}", roles.text_dim)),
                SayingState::Sent => Some(("Sent", roles.text_dim)),
                SayingState::Read => Some(("Read by Claude", roles.glow)),
                SayingState::Failed => Some(("Not sent", roles.alert)),
            };
            // Who speaks is told once for all they say in a row.
            if !saying.is_mine && last != Some(saying.from) {
                stack.line((stack.left, stack.y), stack.width, Size::Small, saying.from, roles.mark);
                stack.y += 28;
            }
            last = (!saying.is_mine).then_some(saying.from);
            let flow = flows.lay(&self.ruler, saying.text, stack.width - ASIDE - 2 * PAD);
            self.add_bubble(&mut stack, flow, saying.is_mine);
            if let Some((word, colour)) = state {
                let left = stack.left + stack.width - self.ruler.prose.text_width(word);
                stack.line((left, stack.y + 4), stack.width, Size::Small, word, colour);
                stack.y += 28;
            }
            stack.y += 18;
        }
        if book.is_claude_working() {
            self.add_working(&mut stack, now_ns);
        }
        if let Some(fault) = self.desk_fault() {
            stack.text(Size::Small, &fault, roles.alert);
        }
        let foot = if self.desk.page.is_typing {
            self.typing_foot()
        } else if self.desk.page.voice.is_talking {
            self.talking_foot("send", false)
        } else {
            let idle = ("Hold anywhere to talk, tap here to type", Some(Act::Type));
            self.resting_foot(&self.desk.page.voice, idle, now_ns)
        };
        let page = self.to_page(key_of("thread", &[&format!("{:?}", book.thread())]), stack, Some(foot));
        Page { is_from_foot: page.height > page.foot - page.top, ..page }
    }

    // What the owner said stands at the right on its own colour, what they are told at the left.
    fn add_bubble(&self, stack: &mut Stack<'_>, flow: Arc<Flow>, is_mine: bool) {
        let roles = self.roles;
        let (width, height) = (flow.width + 2 * PAD, flow.height + 2 * (PAD - 4));
        let x = stack.left + if is_mine { stack.width - width } else { 0 };
        let colour = if is_mine { mix_colour(roles.surface(), roles.glow, OWN_TINT) } else { roles.surface() };
        stack.add(Rect::new(x, stack.y, width, height), Look::Plate { colour, radius: RADIUS }, None);
        let words = Rect::new(x + PAD, stack.y + PAD - 4, flow.width, flow.height);
        stack.add(words, Look::Flow { flow, colour: roles.text }, None);
        stack.y += height;
    }

    // Three dots, lit one after another, while Claude works on an answer.
    fn add_working(&self, stack: &mut Stack<'_>, now_ns: u64) {
        const DOTS: i32 = 3;
        const DOT: i32 = 10;
        const STEP: i32 = 18;
        const HEIGHT: i32 = 28;
        let roles = self.roles;
        let lit = (now_ns / WORKING_STEP_NS % DOTS as u64) as i32;
        for at in 0..DOTS {
            let colour = if at == lit { roles.mark } else { roles.rule };
            let area = Rect::new(stack.left + at * STEP, stack.y + (HEIGHT - DOT) / 2, DOT, DOT);
            stack.add(area, Look::Plate { colour, radius: DOT / 2 }, None);
        }
        let left = stack.left + DOTS * STEP + 6;
        stack.line((left, stack.y), stack.width, Size::Small, "Claude is working\u{2026}", roles.mark);
        stack.y += HEIGHT + 18;
    }

    /// When the dots of Claude's work next change, while they show.
    pub(super) fn working_due(&self) -> Option<u64> {
        let does_show = self.screen == Some(Screen::DeskPage) && !self.is_dark && self.desk.book.is_claude_working();
        does_show.then(|| (self.ticking.tick_ns / WORKING_STEP_NS + 1) * WORKING_STEP_NS)
    }

    // What a hold does here, or what became of the last one.
    pub(super) fn resting_foot(
        &self,
        voice: &Voice,
        (idle, act): (&str, Option<Act>),
        now_ns: u64,
    ) -> (i32, Stack<'_>) {
        let (top, roles) = (self.ruler.height - FOOT, self.roles);
        let mut foot = self.to_stack(top);
        let area = Rect::new(0, top, self.ruler.width, FOOT);
        foot.plate(area, roles.background, act);
        foot.rule(top);
        let mut word = String::new();
        let (words, colour) = match voice.phase {
            _ if self.is_speech_keyless() && self.is_key_refused(Service::Gemini) => {
                ("Gemini refused the key. Hold to scan one", roles.alert)
            }
            _ if self.is_speech_keyless() => ("No Gemini key: hold to scan it", roles.alert),
            Phase::Failed(cause) if let Some(words) = failure_words(cause) => (words, roles.alert),
            phase if voice.write_word(now_ns, &mut word) => {
                word = to_phrase(&word);
                (word.as_str(), if matches!(phase, Phase::Failed(_)) { roles.alert } else { roles.glow })
            }
            _ => (idle, roles.text_dim),
        };
        foot.centred(area, Size::Small, words, colour);
        (top, foot)
    }

    // The microphone's level, and what ends what is said: letting go, or a tap where nothing is held.
    pub(super) fn talking_foot(&self, deed: &str, is_hands_free: bool) -> (i32, Stack<'_>) {
        let (top, roles) = (self.ruler.height - TALK, self.roles);
        let mut foot = self.to_stack(top);
        let area = Rect::new(0, top, self.ruler.width, TALK);
        foot.plate(area, roles.surface(), is_hands_free.then_some(Act::Said));
        foot.add(Rect::new(MARGIN, top + 24, foot.width, 64), Look::Meter, None);
        let (words, colour) = if is_hands_free {
            (format!("Tap here to {deed}"), roles.text)
        } else if self.is_talk_leaving() {
            (String::from("Let go to throw it away"), roles.alert)
        } else if self.front.button_ns.is_some() {
            (format!("Let go to {deed}"), roles.text)
        } else {
            (format!("Let go to {deed}, slide up to cancel"), roles.text)
        };
        foot.centred(Rect::new(0, top + 96, self.ruler.width, 44), Size::Small, &words, colour);
        (top, foot)
    }

    // What is typed, over the keys, with the button that sends it.
    fn typing_foot(&self) -> (i32, Stack<'_>) {
        let keys = &self.desk.page.keys;
        let width = self.ruler.width - SEND;
        let height = self.typed_height(keys.text(), width, TYPED_LINES);
        let top = keys.top() - height;
        let mut foot = self.to_stack(top);
        self.add_typed(&mut foot, Rect::new(0, top, width, height), (keys.text(), "Message"), TYPED_LINES);
        let has_words = !keys.text().trim().is_empty();
        let send = Rect::new(width, top, SEND, height);
        foot.button_at(send, "Send", Tone::Strong, has_words.then_some(Act::Send));
        (top, foot)
    }

    fn proposal_page(&self, flows: &mut Flows) -> Page {
        let (book, roles) = (&self.desk.book, self.roles);
        let mut stack = self.to_stack(24);
        let over = format!("{} {}", book.page_project().unwrap_or_default(), book.title());
        stack.text(Size::Small, &over, roles.text_dim);
        stack.y += 8;
        if let Some(fault) = self.desk_fault() {
            stack.text(Size::Strong, &fault, roles.alert);
            stack.y += GAP;
        }
        let key = key_of("proposal", &[&over]);
        let Some((title, words)) = book.proposal_words() else {
            stack.notice("One moment", "Asking werkbank.");
            return self.to_page(key, stack, None);
        };
        stack.text(Size::Title, title, roles.text);
        stack.y += GAP;
        stack.flow(flows.lay(&self.ruler, &words, stack.width), roles.text);
        stack.y += 28;
        if self.desk.is_approving {
            stack.button("Approving\u{2026}", Tone::Strong, None);
        } else if book.is_approved() {
            stack.text(Size::Strong, "You approved it", roles.saved);
        } else if book.approvable().is_some() {
            stack.button("Approve", Tone::Strong, Some(Act::Approve));
        } else if book.needs_page() {
            stack.text(Size::Small, "This one is approved on werkbank's own page.", roles.text_dim);
        }
        self.to_page(key, stack, None)
    }
}
