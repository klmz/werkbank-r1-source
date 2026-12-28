use super::act::Act;
use super::home::SCAN_ICON;
use super::page::{GAP, Look, MARGIN, Page, RADIUS, Row, Size, Tail, Tone};
use super::{Flows, key_of};
use crate::domain::desk::{Entry, Fault, SayingState};
use crate::domain::scene::Scan;
use crate::domain::voice::Phase;
use crate::gfx::Rect;
use crate::ui::Ui;
use crate::ui::kit::mix_colour;
use crate::ui::screen::desk::fault_word;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;

const PROJECT_ICON: &str = icon!("workspaces");
const REVIEW_ICON: &str = icon!("approval");
const THREAD_ICON: &str = icon!("forum");
const TICKET_ICON: &str = icon!("task_alt");
const MIC_ICON: &str = icon!("mic");
const TYPE_ICON: &str = icon!("keyboard");
const SEND_ICON: &str = icon!("send");
pub(super) const ICONS: [&str; 7] =
    [PROJECT_ICON, REVIEW_ICON, THREAD_ICON, TICKET_ICON, MIC_ICON, TYPE_ICON, SEND_ICON];

pub(super) const COMPOSER: i32 = 92;
const BUBBLE_PAD: i32 = 14;
// The lines of what is typed that show.
const TYPED_LINES: usize = 3;

fn to_waiting(reviews: u64, questions: u64) -> String {
    let count = |count: u64, one: &str| match count {
        0 => String::new(),
        1 => format!("1 {one}"),
        _ => format!("{count} {one}s"),
    };
    let (reviews, questions) = (count(reviews, "review"), count(questions, "question"));
    let and = if reviews.is_empty() || questions.is_empty() { "" } else { ", " };
    let words = format!("{reviews}{and}{questions}");
    if words.is_empty() { "Nothing waits for you".into() } else { words }
}

impl Ui {
    fn desk_fault(&self) -> Option<String> {
        let words = |fault: &Fault| match fault {
            Fault::Told(words) => words.clone(),
            fault => to_phrase(fault_word(fault)),
        };
        self.desk.failure.as_ref().or(self.desk.fault.as_ref()).map(words)
    }

    pub(super) fn desk_page(&self) -> Page {
        let (book, roles) = (&self.desk.book, self.roles);
        let mut stack = self.to_stack(4);
        let project = book.project_name().filter(|_| self.is_desk_paired());
        let key = key_of("desk", &[project.unwrap_or_default()]);
        let title = (project.unwrap_or("Werkbank"), project.is_some());
        if !self.is_desk_paired() {
            stack.notice(PROJECT_ICON, "Pair with werkbank", "Open Settings, R1 on werkbank and scan the code there.");
            stack.button((Some(SCAN_ICON), "Scan the code"), Tone::Strong, Some(Act::Scan(Scan::Desk)));
            return self.to_page(key, title, stack, None);
        }
        if let Some(fault) = &self.desk.fault {
            stack.text(Size::Small, &to_phrase(fault_word(fault)), roles.alert);
            stack.y += GAP;
        }
        if !book.is_read() {
            stack.notice(PROJECT_ICON, "One moment", "Asking werkbank.");
        } else if book.entry_count() == 0 {
            stack.notice(PROJECT_ICON, "Nothing here", "Nothing waits for you.");
        }
        let mut section = "";
        for at in 0..book.entry_count() {
            let Some((entry, place)) = book.entry(at).zip(book.stands_for(at)) else { continue };
            let (heading, icon, name, word, is_due) = match entry {
                Entry::Project { name, reviews, questions } => {
                    ("", PROJECT_ICON, name, to_waiting(reviews, questions), reviews + questions > 0)
                }
                Entry::Review { id, title } => ("To review", REVIEW_ICON, title, format!("Proposal #{id}"), true),
                Entry::Thread { title } => ("Chats", THREAD_ICON, title, String::new(), false),
                Entry::Ticket { title, proposal, number, column } => {
                    ("Tickets", TICKET_ICON, title, format!("#{proposal} T{number}, {column}"), false)
                }
            };
            if section != heading {
                stack.heading(heading);
                section = heading;
            }
            let colour = if is_due { roles.glow } else { roles.text_dim };
            stack.row(Row { icon: Some(icon), name, word: &word, tail: Tail::Leads, colour, act: Some(Act::Place(place)) });
        }
        self.to_page(key, title, stack, None)
    }

    pub(super) fn desk_words_page(&self, flows: &mut Flows, now_ns: u64) -> Page {
        if self.desk.book.thread().is_some() { self.thread_page(flows, now_ns) } else { self.proposal_page(flows) }
    }

    fn thread_page(&self, flows: &mut Flows, now_ns: u64) -> Page {
        let (book, roles) = (&self.desk.book, self.roles);
        let mut stack = self.to_stack(8);
        let sayings = book.sayings();
        if sayings.is_empty() {
            let words = if book.is_page_read() { "Hold the microphone and talk." } else { "Asking werkbank." };
            let title = if book.is_page_read() { "Nothing said yet" } else { "One moment" };
            stack.notice(THREAD_ICON, title, words);
        }
        let most = stack.width - 48;
        let mut last = None;
        for saying in &sayings {
            let who = if saying.is_mine { "" } else { saying.from };
            if last != Some(who) && !who.is_empty() {
                stack.line((MARGIN + 4, stack.y), most, Size::Small, who, roles.text_dim);
                stack.y += 28;
            }
            last = Some(who);
            let flow = flows.lay(&self.ruler, saying.text, most - 2 * BUBBLE_PAD);
            let (width, height) = (flow.width + 2 * BUBBLE_PAD, flow.height + 2 * (BUBBLE_PAD - 4));
            let x = if saying.is_mine { stack.left + stack.width - width } else { stack.left };
            let ground = if saying.is_mine { mix_colour(roles.background, roles.glow, 0.2) } else { roles.surface() };
            stack.add(Rect::new(x, stack.y, width, height), Look::Plate { colour: ground, radius: RADIUS }, None);
            let words = Rect::new(x + BUBBLE_PAD, stack.y + BUBBLE_PAD - 4, flow.width, flow.height);
            stack.add(words, Look::Flow { flow, colour: roles.text }, None);
            stack.y += height + 6;
            let state = match saying.state {
                SayingState::There => None,
                SayingState::UnderWay => Some(("Sending\u{2026}", roles.text_dim)),
                SayingState::Failed => Some(("Not sent", roles.alert)),
            };
            if let Some((word, colour)) = state {
                let left = stack.left + stack.width - self.ruler.prose.text_width(word);
                stack.line((left, stack.y), most, Size::Small, word, colour);
                stack.y += 26;
            }
            stack.y += 6;
        }
        if let Some(fault) = self.desk_fault() {
            stack.text(Size::Small, &fault, roles.alert);
        }
        let foot = if self.desk.page.is_typing { self.typing_composer() } else { self.talk_composer(now_ns) };
        let key = key_of("thread", &[&format!("{:?}", book.thread())]);
        let page = self.to_page(key, (book.title(), true), stack, Some(foot));
        Page { is_from_foot: page.height > page.foot - page.top, ..page }
    }

    // The microphone to hold, and the keys to type on instead.
    fn talk_composer(&self, now_ns: u64) -> (i32, super::Stack<'_>) {
        let (top, roles, voice) = (self.ruler.height - COMPOSER, self.roles, &self.desk.page.voice);
        let mut foot = self.to_stack(top + 8);
        let (left, width, high) = (foot.left, foot.width, COMPOSER - 16);
        let talk = Rect::new(left + 92, foot.y, width - 92, high);
        if voice.is_talking {
            foot.add(Rect { x: left, w: width, ..talk }, Look::Plate { colour: roles.surface(), radius: high / 2 }, Some(Act::Talk));
            let is_leaving = self.is_talk_leaving();
            let word = if is_leaving { "Let go to cancel" } else { "Let go to send" };
            foot.line((left + 28, foot.y + 23), 230, Size::Strong, word, if is_leaving { roles.alert } else { roles.text });
            foot.add(Rect::new(left + width - 190, foot.y + 18, 160, high - 36), Look::Meter, None);
            return (top, foot);
        }
        foot.button_at(Rect::new(left, foot.y, 82, high), (Some(TYPE_ICON), ""), Tone::Plain, Some(Act::Type));
        let mut word = String::new();
        if voice.write_word(now_ns, &mut word) {
            let colour = if matches!(voice.phase, Phase::Failed(_)) { roles.alert } else { roles.text_dim };
            let status = to_phrase(&word);
            foot.add(talk, Look::Plate { colour: roles.surface(), radius: high / 2 }, Some(Act::Talk));
            foot.centred(talk, Size::Strong, &status, colour);
        } else {
            foot.add(talk, Look::Plate { colour: roles.glow, radius: high / 2 }, Some(Act::Talk));
            let text = "Hold to talk";
            let wide = self.ruler.prose_heading.text_width(text) + 42;
            let x = talk.x + (talk.w - wide) / 2;
            foot.icon((x, talk.y + (high - 32) / 2), 32, MIC_ICON, roles.background);
            foot.line((x + 42, talk.y + (high - 32) / 2), talk.w, Size::Strong, text, roles.background);
        }
        (top, foot)
    }

    // What is typed, over the keys, with the button that sends it.
    fn typing_composer(&self) -> (i32, super::Stack<'_>) {
        let keys = &self.desk.page.keys;
        let mut foot = self.to_stack(0);
        let width = foot.width - 82;
        let height = self.typed_height(keys.text(), width, TYPED_LINES);
        let top = keys.top() - height - 16;
        self.add_typed(&mut foot, Rect::new(MARGIN, top + 8, width, height), (keys.text(), "Message"), TYPED_LINES);
        let has_words = !keys.text().trim().is_empty();
        let send = Rect::new(MARGIN + width + GAP, top + 8 + height - 60, 72, 60);
        foot.button_at(send, (Some(SEND_ICON), ""), Tone::Strong, has_words.then_some(Act::Send));
        (top, foot)
    }

    fn proposal_page(&self, flows: &mut Flows) -> Page {
        let (book, roles) = (&self.desk.book, self.roles);
        let mut stack = self.to_stack(8);
        if let Some(fault) = self.desk_fault() {
            stack.text(Size::Strong, &fault, roles.alert);
            stack.y += GAP;
        }
        match book.proposal_words() {
            None => stack.notice(REVIEW_ICON, "One moment", "Asking werkbank."),
            Some((title, words)) => {
                stack.text(Size::Title, title, roles.text);
                stack.y += GAP;
                let flow = flows.lay(&self.ruler, &words, stack.width);
                stack.flow(flow, roles.text);
            }
        }
        let top = self.ruler.height - COMPOSER;
        let mut foot = self.to_stack(top + 8);
        let area = Rect::new(foot.left, foot.y, foot.width, COMPOSER - 16);
        let has_foot = if self.desk.is_approving {
            foot.button_at(area, (None, "Approving\u{2026}"), Tone::Strong, None);
            true
        } else if book.is_approved() {
            foot.centred(area, Size::Strong, "You approved it", roles.saved);
            true
        } else if book.approvable().is_some() {
            foot.button_at(area, (Some(REVIEW_ICON), "Approve"), Tone::Strong, Some(Act::Approve));
            true
        } else if book.needs_page() {
            foot.centred(area, Size::Small, "Approve this one on werkbank's page", roles.text_dim);
            true
        } else {
            false
        };
        let title = format!("Proposal {}", book.title());
        let key = key_of("proposal", &[book.title(), book.project_name().unwrap_or_default()]);
        self.to_page(key, (&title, true), stack, has_foot.then_some((top, foot)))
    }
}
