use super::bar::BarWords;
use super::typing::KeyboardId;
use super::voice::{PageId, PageScreen, PageWords, ScreenPage};
use super::{BACKWARD, FORWARD, Screen, View};
use crate::domain::cause::Cause;
use crate::domain::chat::tools::Destination;
use crate::domain::desk::{Book, Entry, Fault, MAX_VOICE_KEY, Order, PIN_DIGITS, Piece, Place, Report, Said, Standing};
use crate::domain::scene::{FORGET, WERKBANK};
use crate::domain::uses::Use;
use crate::domain::voice::{Bid, Phase};
use crate::gfx::motion::Edge;
use crate::ui::grid::Grid;
use crate::ui::item::Item;
use crate::ui::keys::{Keyboard, take_typed};
use crate::ui::robot::Reaction;
use crate::ui::view::lines::List;
use crate::ui::words::cause_word;
use crate::ui::{HOLD_TO_TALK_NS, Ui};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

const SCAN_ICON: &str = icon!("qr_code_scanner");
const VOICE_ICON: &str = icon!("key");
const FORGET_ICON: &str = icon!("link_off");
const PROJECT_ICON: &str = icon!("dashboard");
const REVIEW_ICON: &str = icon!("check_circle");
const THREAD_ICON: &str = icon!("forum");
const TICKET_ICON: &str = icon!("notes");
pub(super) const ICONS: [&str; 7] =
    [SCAN_ICON, VOICE_ICON, FORGET_ICON, PROJECT_ICON, REVIEW_ICON, THREAD_ICON, TICKET_ICON];
pub(super) const WORDS: PageWords =
    PageWords { name: WERKBANK, line: "CHAT AND BOARD", typing: "TYPE A MESSAGE", start: None };
pub(super) const PAIRING_OR_KEY: &str = "TO PAIR, OR OF THE VOICE KEY";
const NOT_PAIRED: &str = "NOT PAIRED";
const VOICE_KEY: &str = "VOICE KEY";
const NO_VOICE_KEY: &str = "NO VOICE KEY";
const PIN: &str = "PIN TO APPROVE";
const NONE_YET: &str = "NONE YET";
const KEPT: &str = "KEPT";
const APPROVING: &str = "APPROVING";
const APPROVED: &str = "APPROVED";
const READING: &str = "READING";
const NOTHING_HERE: &str = "NOTHING HERE";
const CLICK_TO_FORGET: &str = "CLICK TO FORGET IT";
const PAIRING_AND_KEY: &str = "THE PAIRING AND THE KEY";
// The lines after the projects: the scan's, the voice key's and the one that forgets.
const SCAN_LINE: usize = 0;
const VOICE_LINE: usize = 1;
const FORGET_LINE: usize = 2;
// How long the button is held to approve: longer than to talk, so that no word said by mistake is taken for it.
const HOLD_TO_APPROVE_NS: u64 = 3 * HOLD_TO_TALK_NS;

pub(super) const fn fault_word(fault: &Fault) -> &'static str {
    match fault {
        Fault::Offline => cause_word(Cause::NoNetwork),
        Fault::NoAnswer => cause_word(Cause::NoAnswer),
        Fault::Unpaired => "PAIR IT AGAIN",
        Fault::Told(_) => "WERKBANK SAYS NO",
    }
}

pub(crate) struct Desk {
    standing: Standing,
    book: Book,
    fault: Option<Fault>,
    // Why the last thing done on the page came to nothing.
    failure: Option<Fault>,
    is_approving: bool,
    pub(super) orders: Vec<Order>,
    pub(crate) list: Grid,
    // The keys of the PIN and the voice key.
    pub(in crate::ui) keys: Keyboard,
    pub(super) is_shown: bool,
    pub(in crate::ui) page: PageScreen,
}

impl Desk {
    pub(crate) fn new(keys: Keyboard, page_keys: Keyboard) -> Desk {
        Desk {
            standing: Standing::default(),
            book: Book::default(),
            fault: None,
            failure: None,
            is_approving: false,
            orders: Vec::new(),
            list: Grid::empty(),
            keys,
            is_shown: false,
            page: PageScreen::new(page_keys),
        }
    }
}

fn write_list_speech(ui: &Ui, text: &mut String) {
    let _ = match (ui.desk.standing.is_paired, ui.desk.book.waiting()) {
        (false, _) => text.write_str("Show me the code on werkbank's page."),
        (true, None) => text.write_str("I ask werkbank."),
        (true, Some(0)) => text.write_str("Nothing waits for you."),
        (true, Some(1)) => text.write_str("One thing waits for you."),
        (true, Some(count)) => write!(text, "{count} things wait for you."),
    };
}

fn write_pin_speech(_: &Ui, text: &mut String) {
    text.push_str("Your PIN?");
}

fn write_key_speech(_: &Ui, text: &mut String) {
    text.push_str("The key, please.");
}

fn write_waiting(reviews: u64, questions: u64) -> String {
    let count = |count: u64, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {one}S")),
    };
    let words: Vec<String> = [count(reviews, "REVIEW"), count(questions, "QUESTION")].into_iter().flatten().collect();
    words.join(", ")
}

fn to_item(entry: &Entry<'_>) -> Item {
    match entry {
        Entry::Project { name, reviews, questions } => {
            Item::lead(*name, write_waiting(*reviews, *questions)).with_icon(PROJECT_ICON)
        }
        Entry::Review { id, title } => Item::lead(*title, format!("REVIEW #{id}")).with_icon(REVIEW_ICON),
        Entry::Thread { title } => Item::lead(*title, "CHAT").with_icon(THREAD_ICON),
        Entry::Ticket { title, proposal, number, column } => {
            Item::lead(*title, format!("#{proposal} T{number} {}", column.to_uppercase())).with_icon(TICKET_ICON)
        }
    }
}

impl Ui {
    /// What of werkbank shows while the device is awake and paired with it; none else, so that nothing is asked unseen.
    pub fn desk_place(&self) -> Option<Place> {
        let is_page = match self.screen {
            Some(Screen::Desk | Screen::DeskKey) => false,
            Some(Screen::DeskPage | Screen::DeskPin) => true,
            _ => return None,
        };
        (self.is_awake() && self.desk.standing.is_paired).then(|| self.desk.book.place(is_page))
    }

    /// The thread that shows, which what is said goes to.
    pub fn desk_thread(&self) -> Option<Place> {
        self.desk.book.thread().filter(|_| self.is_desk_heard())
    }

    /// True while a page of werkbank's shows and the device is awake.
    pub fn is_desk_heard(&self) -> bool {
        self.is_awake() && self.does_paged_show(PageId::Desk)
    }

    /// What the screens asked of werkbank's thread since this was last asked.
    pub fn take_desk_orders(&mut self) -> Vec<Order> {
        core::mem::take(&mut self.desk.orders)
    }

    /// The bids the page of a thread made since this was last taken.
    pub fn take_desk_bids(&mut self) -> Vec<Bid> {
        core::mem::take(&mut self.desk.page.bids)
    }

    /// Takes the report of werkbank's thread; true if the screen changed.
    #[must_use]
    pub fn take_desk_report(&mut self, report: Report, now_ns: u64) -> bool {
        let Report { standing, found, kept, said, approved, fault } = report;
        let mut has_changed = standing.is_some() || fault.is_some();
        if let Some(standing) = standing {
            if !standing.is_paired {
                self.desk.book.clear();
            }
            self.desk.standing = standing;
        }
        if let Some(fault) = fault {
            self.desk.fault = fault;
        }
        let anchor = self.desk.book.stands_for(self.desk.list.selection);
        let mut has_page_changed = false;
        for found in found {
            let is_new = self.desk.book.take(found);
            has_changed |= is_new;
            has_page_changed |= is_new;
        }
        for result in said {
            self.react(if result.is_ok() { Reaction::Nod } else { Reaction::Slump }, now_ns);
            self.desk.failure = result.as_ref().err().cloned();
            self.desk.book.end_saying(result);
            has_page_changed = true;
        }
        if let Some(result) = approved {
            self.react(if result.is_ok() { Reaction::Nod } else { Reaction::Slump }, now_ns);
            (self.desk.is_approving, self.desk.failure) = (false, result.as_ref().err().cloned());
            self.desk.book.end_approving(result);
            has_page_changed = true;
        }
        if has_changed {
            self.stand_on_desk(anchor.as_ref());
        }
        let does_page_show = has_page_changed && self.show_desk_page();
        let is_window_changed = kept.is_some_and(|result| self.note_desk_kept(&result, now_ns));
        has_changed && self.note_desk_change() || does_page_show || is_window_changed
    }

    // Takes the phase of what is said to a thread, and the words written down, which go to the thread they were said in.
    #[must_use]
    pub fn take_desk_said(&mut self, said: Said, now_ns: u64) -> bool {
        let has_new_phase = self.take_paged_phase(PageId::Desk, said.phase, now_ns);
        let has_words = !said.words.is_empty();
        for (place, words) in said.words {
            self.say_to_desk(place, words);
        }
        (has_new_phase || has_words) && self.does_paged_show(PageId::Desk)
    }

    fn say_to_desk(&mut self, place: Place, text: String) {
        if let Place::Thread { project, thread } = &place {
            self.desk.orders.push(Order::Say { project: project.clone(), thread: *thread, text: text.clone() });
            self.desk.failure = None;
            self.desk.book.begin_saying(place, text);
            self.show_desk_page();
        }
    }

    // Keeps the chosen line on what it stood on as lines come and go around it, so that a click never lands on what moved there.
    fn stand_on_desk(&mut self, anchor: Option<&Place>) {
        self.armed.take_if(|(list, _)| *list == List::Desk);
        let line = anchor.and_then(|place| self.desk.book.find(place));
        if let Some(line) = line.filter(|line| self.screen == Some(Screen::Desk) && *line != self.desk.list.selection) {
            self.show_lines(List::Desk, self.desk_line_count(), Some(line));
        }
    }

    fn note_desk_change(&mut self) -> bool {
        let does_show = self.screen == Some(Screen::Desk);
        if does_show {
            self.lay_desk();
        }
        self.redeal_lines(&[Use::Open(Destination::Desk)]) || does_show
    }

    pub(super) const fn is_desk_paired(&self) -> bool {
        self.desk.standing.is_paired
    }

    pub(super) const fn desk_need(&self) -> &'static str {
        match (self.desk.standing.is_paired, self.desk.standing.has_voice) {
            (true, true) => "PAIRED, WITH A VOICE KEY",
            (true, false) => "PAIRED. TO TALK: A VOICE KEY",
            (false, _) => "NOT PAIRED YET",
        }
    }

    pub(super) fn write_desk_word(&self, text: &mut String) {
        let _ = match (self.desk.standing.is_paired, self.desk.book.waiting()) {
            (false, _) => text.write_str(NOT_PAIRED),
            (true, None | Some(0)) => text.write_str(WORDS.line),
            (true, Some(count)) => write!(text, "{count} WAITING"),
        };
    }

    // The lines after the entries, which a project's list has none of.
    fn desk_tail(&self) -> usize {
        match (self.desk.book.project_name(), self.desk.standing) {
            (Some(_), _) => 0,
            (None, Standing { is_paired: false, has_voice: false }) => FORGET_LINE,
            (None, _) => FORGET_LINE + 1,
        }
    }

    fn desk_line_count(&self) -> usize {
        // A list with nothing in it tells so on a line.
        (self.desk.book.entry_count() + self.desk_tail()).max(1)
    }

    pub(super) fn open_desk(&mut self) {
        self.armed = None;
        self.show_lines(List::Desk, self.desk_line_count(), None);
        self.screen = Some(Screen::Desk);
    }

    pub(super) fn lay_desk(&mut self) {
        let count = self.desk_line_count();
        self.armed.take_if(|(list, at)| *list == List::Desk && *at >= count);
        let selection = self.desk.list.selection.min(count - 1);
        self.desk.list.choose(selection);
        self.lay_lines(List::Desk, count);
    }

    pub(crate) fn desk_item(&self, index: usize) -> Option<Item> {
        if let Some(entry) = self.desk.book.entry(index) {
            return Some(to_item(&entry));
        }
        let tail = index - self.desk.book.entry_count();
        if self.desk_tail() == 0 {
            let word = if self.desk.book.is_read() { NOTHING_HERE } else { READING };
            return (index == 0).then(|| Item::new(word, "").with_faint(true));
        }
        let is_armed = self.armed == Some((List::Desk, index));
        match tail {
            _ if tail >= self.desk_tail() => None,
            SCAN_LINE => Some(Item::lead("SCAN QR CODE", PAIRING_OR_KEY).with_icon(SCAN_ICON)),
            VOICE_LINE => {
                let word = if self.desk.standing.has_voice { KEPT } else { NONE_YET };
                Some(Item::lead(VOICE_KEY, word).with_icon(VOICE_ICON))
            }
            _ => {
                let word = if is_armed { CLICK_TO_FORGET } else { PAIRING_AND_KEY };
                Some(Item::new(FORGET, word).with_icon(FORGET_ICON))
            }
        }
    }

    pub(super) fn pick_desk(&mut self, now_ns: u64) {
        let at = self.desk.list.selection;
        let was_armed = self.armed.take() == Some((List::Desk, at));
        if at < self.desk.book.entry_count() {
            return match self.desk.book.open(at) {
                Some(true) => self.open_desk_page(),
                Some(false) => {
                    self.depart(FORWARD);
                    self.show_lines(List::Desk, self.desk_line_count(), None);
                }
                None => {}
            };
        }
        if self.desk_tail() == 0 {
            return self.swing_line();
        }
        match at - self.desk.book.entry_count() {
            SCAN_LINE => self.open_desk_scan(),
            VOICE_LINE => {
                self.depart(FORWARD);
                self.desk.keys.begin(1, MAX_VOICE_KEY);
                self.screen = Some(Screen::DeskKey);
            }
            _ if !was_armed => self.arm(List::Desk, at),
            _ => {
                self.desk.orders.push(Order::Forget);
                self.react(Reaction::Shake, now_ns);
            }
        }
    }

    // Goes from a project's list back to the projects'; false where those show.
    pub(super) fn desk_back(&mut self) -> bool {
        if self.screen != Some(Screen::Desk) {
            return false;
        }
        let Some(line) = self.desk.book.close_project() else { return false };
        self.depart(BACKWARD);
        self.show_lines(List::Desk, self.desk_line_count(), Some(line));
        true
    }

    fn open_desk_page(&mut self) {
        self.depart(FORWARD);
        self.hush();
        (self.desk.failure, self.desk.is_approving) = (None, false);
        (self.desk.page.page, self.desk.page.is_typing, self.desk.page.room.at) = (None, false, 0);
        self.screen = Some(Screen::DeskPage);
        self.show_desk_page();
        self.open_paged(PageId::Desk);
    }

    // Lays the page's words anew: a thread's from its foot where it stood there, a proposal's where it was read. True where the page shows.
    fn show_desk_page(&mut self) -> bool {
        let was_blank = self.desk.page.page.as_ref().is_none_or(|page| page.text.is_empty());
        let was_at_foot = self.desk.page.room.at >= self.paged_max_scroll(PageId::Desk);
        let (title, text) = (String::from(self.desk.book.title()), self.desk.book.page_text());
        self.desk.page.page = Some(ScreenPage { title, text, picture: None, spoken: String::new() });
        self.lay_paged(PageId::Desk);
        if self.desk.book.thread().is_some() && (was_blank || was_at_foot) {
            let foot = self.paged_max_scroll(PageId::Desk);
            self.desk.page.room.at = foot;
            if was_blank {
                self.desk.page.room.scroll = Edge::still(foot as f32);
            }
        } else if self.desk.failure.is_some() {
            // werkbank's words for why not stand over a proposal's.
            self.desk.page.room.at = 0;
        }
        self.does_paged_show(PageId::Desk)
    }

    // A hold talks to a thread; on a proposal it asks for the PIN, once it has been held long enough.
    pub(super) fn press_desk(&mut self, now_ns: u64) {
        self.hold_start = Some(now_ns);
        if self.does_desk_hear() {
            self.desk.failure = None;
            self.desk.page.voice.listen(&mut self.desk.page.bids);
        }
    }

    pub(super) fn does_desk_hear(&self) -> bool {
        !self.desk.page.is_typing && self.desk.book.thread().is_some()
    }

    // A click raises a thread's keys, and with the keys up sends what is typed or, with nothing typed, lowers them.
    pub(super) fn release_desk(&mut self, now_ns: u64) {
        let hold_ns = self.hold_start.take().map(|start_ns| now_ns.saturating_sub(start_ns));
        if self.desk.page.is_typing {
            if hold_ns.is_some() {
                self.send_desk(now_ns);
            }
            return;
        }
        if self.desk.book.thread().is_none() {
            if hold_ns.is_some_and(|hold_ns| hold_ns >= HOLD_TO_APPROVE_NS) {
                self.ask_desk_pin();
            }
            return;
        }
        if !self.desk.page.voice.is_talking {
            return;
        }
        if hold_ns.is_some_and(|hold_ns| hold_ns < HOLD_TO_TALK_NS) {
            self.desk.page.voice.discard(&mut self.desk.page.bids);
            self.toggle_paged_keys(PageId::Desk, now_ns);
        } else {
            self.desk.page.voice.send(&mut self.desk.page.bids);
        }
    }

    pub(super) fn send_desk(&mut self, now_ns: u64) {
        let typed = take_typed(&mut self.desk.page.keys);
        self.toggle_paged_keys(PageId::Desk, now_ns);
        if let Some((text, place)) = typed.zip(self.desk.book.thread()) {
            self.say_to_desk(place, text);
        }
    }

    fn ask_desk_pin(&mut self) {
        if self.desk.is_approving || self.desk.book.approvable().is_none() {
            return;
        }
        self.depart(FORWARD);
        self.desk.keys.begin_digits(PIN_DIGITS, PIN_DIGITS);
        (self.screen, self.desk.is_shown) = (Some(Screen::DeskPin), false);
    }

    // Done on the keys: the PIN approves the revision that was read, or the voice key is kept; a text that is no key shakes.
    pub(super) fn enter_desk(&mut self, now_ns: u64) {
        if self.screen == Some(Screen::DeskPin) {
            let pin = self.desk.keys.take_text();
            if let Some((project, id, revision)) = self.desk.book.approvable() {
                self.desk.orders.push(Order::Approve { project, id, revision, pin });
                (self.desk.is_approving, self.desk.failure) = (true, None);
            }
            self.screen = Some(Screen::DeskPage);
        } else {
            let Some(piece @ Piece::Voice(_)) = Piece::parse(self.desk.keys.text()) else {
                return self.desk.keys.refuse();
            };
            self.desk.keys.take_text();
            self.desk.orders.push(Order::Keep(piece));
            self.screen = Some(Screen::Desk);
            self.lay_desk();
        }
        self.depart(BACKWARD);
        self.react(Reaction::Nod, now_ns);
    }

    pub(super) fn view_desk(&self) -> View<'_> {
        let count = self.desk.book.entry_count();
        let words = BarWords {
            status: self.desk.fault.as_ref().map(fault_word),
            place: self.entry_place(List::Desk, 0, count),
            subject: match self.desk.standing.is_paired {
                false => Some(NOT_PAIRED),
                true => self.desk.book.project_name(),
            },
            speech: Some(write_list_speech),
            ..BarWords::default()
        };
        View::Lines { list: List::Desk, name: WERKBANK, words }
    }

    pub(super) fn view_desk_page<'a>(&'a self, word: &'a mut String, now_ns: u64) -> View<'a> {
        let own = match (&self.desk.failure, &self.desk.fault) {
            _ if self.desk.is_approving => Some(APPROVING),
            _ if self.desk.book.is_approved() => Some(APPROVED),
            (Some(fault), _) | (None, Some(fault)) => Some(fault_word(fault)),
            _ if !self.desk.book.is_page_read() => Some(READING),
            _ => None,
        };
        let is_thread = self.desk.book.thread().is_some();
        // The key that is missing here is another service's than the one the robot talks through.
        let missing = (self.desk.page.voice.phase == Phase::Failed(Cause::NoKey)).then_some(NO_VOICE_KEY);
        match self.view_paged(PageId::Desk, word, now_ns) {
            View::Text { name, words, room, keys } => {
                let state = words.state.filter(|_| is_thread);
                let words = BarWords { status: missing.or(words.status).or(own), state, ..words };
                View::Text { name, words, room, keys }
            }
            view => view,
        }
    }

    pub(super) fn view_desk_keys(&self) -> View<'_> {
        let is_pin = self.screen == Some(Screen::DeskPin);
        let (subject, speech): (_, fn(&Ui, &mut String)) =
            if is_pin { (PIN, write_pin_speech) } else { (VOICE_KEY, write_key_speech) };
        let words = BarWords { subject: Some(subject), speech: Some(speech), ..BarWords::default() };
        let secret = is_pin.then_some(self.desk.is_shown);
        View::Typed { name: WERKBANK, words, keys: KeyboardId::DeskKeys, secret }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::pixel::PixelFormat;
    use crate::domain::desk::{Access, Next, State, Task};
    use crate::input::Event;

    const SECOND: u64 = 1_000_000_000;
    const PROJECTS: &str = r#"{"projects":[{"id":"app-a","name":"Maple","waiting":{"reviews":1,"questions":2}},{"id":"app-b","name":"Birch"}]}"#;
    const BOARD: &str = r#"{"reviews":[{"id":72,"title":"A door for the device"}],"tickets":[{"proposal":70,"ticket":2,"title":"Draw the page","column":"claimed"}]}"#;
    const THREADS: &str = r#"{"threads":[{"id":3,"title":"Main"},{"id":4,"title":"Colours"}]}"#;
    const MESSAGES: &str = r#"{"messages":[{"seq":8,"from":"me","mine":true,"text":"Is the new firmware done?"},{"seq":9,"from":"Claude","mine":false,"text":"Yes, **all** of it:\n\n- the board\n- the chat\n\nShall I start on the next one?"}]}"#;
    const PROPOSAL: &str = r#"{"id":72,"title":"A door for the device","summary":"What it is.","status":"review","revision":1,"body":"How it is done.","needsPage":false}"#;

    // werkbank's thread and the screen, as the main loop goes between them.
    struct Bench {
        ui: Ui,
        state: State,
        now: u64,
    }

    impl Bench {
        fn new() -> Bench {
            let mut state = State::default();
            let token = format!(r#"{{"token":"wbr_{}"}}"#, "a".repeat(43));
            state.end_read(Access::default().with_pairing("https://desk.example.org/r1", token.as_bytes()).unwrap());
            let mut bench = Bench { ui: Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new()), state, now: 10 * SECOND };
            bench.ui.run_action(Use::Open(Destination::Desk), bench.now);
            bench.pass();
            bench
        }

        fn report(&mut self) {
            let report = self.state.take_report();
            let _ = self.ui.take_desk_report(report, self.now);
        }

        // One round: the reports, then what shows is asked for and answered.
        fn pass(&mut self) {
            self.report();
            self.state.want(self.ui.desk_place());
            while let Next::Do(Task::Look(look)) = self.state.next(self.now / SECOND) {
                let answers = match look.place {
                    Place::Projects => Vec::from([PROJECTS]),
                    Place::Project(_) => Vec::from([BOARD, THREADS]),
                    Place::Thread { .. } => Vec::from([MESSAGES]),
                    Place::Proposal { .. } => Vec::from([PROPOSAL]),
                };
                let answers: Vec<Vec<u8>> = answers.into_iter().map(|answer| answer.as_bytes().to_vec()).collect();
                self.state.end_look(Ok(look.read(&answers).unwrap()), self.now / SECOND);
            }
            self.report();
        }

        fn hold(&mut self, hold_ns: u64) {
            self.now += SECOND;
            self.ui.handle(Event::PttDown, self.now);
            self.now += hold_ns;
            self.ui.handle(Event::PttUp, self.now);
            self.pass();
        }

        fn pick(&mut self, line: usize) {
            self.ui.desk.list.choose(line);
            self.hold(SECOND / 10);
        }

        fn name(&self, line: usize) -> String {
            self.ui.desk_item(line).unwrap().name
        }

        fn text(&self) -> &str {
            self.ui.desk.page.page.as_ref().map_or("", |page| page.text.as_str())
        }
    }

    #[test]
    fn unpaired_asks_nothing() {
        let mut ui = Ui::new(480, 640, PixelFormat::XRGB8888, Vec::new());
        ui.run_action(Use::Open(Destination::Desk), 0);
        assert_eq!((ui.desk_place(), ui.desk_line_count()), (None, 2));
        let mut word = String::new();
        ui.write_desk_word(&mut word);
        assert_eq!(word, NOT_PAIRED);
        ui.desk.list.choose(SCAN_LINE);
        ui.pick_desk(0);
        let code = format!("https://desk.example.org/r1 wbp_{}", "b".repeat(43));
        assert!(ui.take_scan(b"nonsense", 0).is_some() && ui.take_desk_orders().is_empty());
        assert!(ui.take_scan(code.as_bytes(), 0).is_some());
        assert_eq!(ui.take_desk_orders().len(), 1);
        let mut state = State::default();
        state.end_keep(Err(Fault::Told("Too old.".into())));
        assert!(ui.take_desk_report(state.take_report(), 0));
    }

    #[test]
    fn lists_open_and_go_back() {
        let mut bench = Bench::new();
        assert_eq!((bench.name(0), bench.name(1), bench.ui.desk_line_count()), ("Maple".into(), "Birch".into(), 5));
        assert_eq!(bench.ui.desk_item(0).unwrap().word, "1 REVIEW, 2 QUESTIONS");
        bench.pick(0);
        assert_eq!((bench.name(0), bench.name(1)), ("A door for the device".into(), "Main".into()));
        assert_eq!((bench.ui.desk_line_count(), bench.ui.desk_item(4)), (4, None));
        bench.pick(1);
        assert!(bench.ui.screen == Some(Screen::DeskPage) && bench.text().contains("Shall I start"));
        bench.ui.go_back(bench.now);
        assert_eq!((bench.ui.screen, bench.ui.desk.list.selection), (Some(Screen::Desk), 1));
        bench.ui.go_back(bench.now);
        assert_eq!((bench.ui.screen, bench.name(0)), (Some(Screen::Desk), "Maple".into()));
        bench.ui.go_back(bench.now);
        assert_eq!((bench.ui.screen, bench.ui.desk_place()), (None, None));
    }

    #[test]
    fn hold_talks_to_the_thread() {
        let mut bench = Bench::new();
        bench.pick(0);
        bench.pick(1);
        bench.hold(SECOND);
        assert_eq!(bench.ui.take_desk_bids(), [Bid::Listen, Bid::Send]);
        let failed = Said { phase: Phase::Failed(Cause::NoKey), words: Vec::new() };
        assert!(bench.ui.take_desk_said(failed, bench.now));
        let mut word = String::new();
        let View::Text { words, .. } = bench.ui.view_desk_page(&mut word, bench.now) else { panic!("a page of words") };
        assert_eq!(words.status, Some(NO_VOICE_KEY));
        let place = bench.ui.desk_thread().unwrap();
        bench.ui.go_back(bench.now);
        let said = Said { phase: Phase::Idle, words: Vec::from([(place, "Go ahead".into())]) };
        let _ = bench.ui.take_desk_said(said, bench.now);
        let orders = bench.ui.take_desk_orders();
        assert!(
            matches!(&orders[..], [Order::Say { thread: 3, text, .. }] if text == "Go ahead"),
            "though it was left"
        );
        bench.pick(1);
        assert!(bench.text().ends_with("Go ahead\n\n"));
        bench.hold(SECOND / 10);
        assert_eq!((bench.ui.keys_up(), bench.ui.take_desk_bids().len()), (Some(KeyboardId::Desk), 2));
        bench.ui.desk.page.keys.set_text("Typed");
        bench.hold(SECOND / 10);
        assert!(bench.ui.keys_up().is_none() && bench.text().contains("Typed"));
        assert_eq!(bench.ui.take_desk_orders().len(), 1);
    }

    #[test]
    fn approval_takes_a_hold_and_a_pin() {
        let mut bench = Bench::new();
        bench.pick(0);
        bench.pick(0);
        assert!(bench.text().contains("How it is done."));
        for short_ns in [SECOND / 10, SECOND] {
            bench.hold(short_ns);
            assert_eq!(bench.ui.screen, Some(Screen::DeskPage), "no click and no word said by mistake approves");
        }
        bench.hold(2 * SECOND);
        assert_eq!((bench.ui.screen, bench.ui.take_desk_bids().len()), (Some(Screen::DeskPin), 0));
        bench.ui.go_back(bench.now);
        assert!(bench.ui.screen == Some(Screen::DeskPage) && bench.ui.take_desk_orders().is_empty());
        bench.hold(2 * SECOND);
        bench.ui.desk.keys.set_text("123456");
        bench.ui.enter_desk(bench.now);
        let orders = bench.ui.take_desk_orders();
        assert!(matches!(&orders[..], [Order::Approve { id: 72, revision: 1, pin, .. }] if pin == "123456"));
        bench.hold(2 * SECOND);
        assert_eq!(bench.ui.screen, Some(Screen::DeskPage), "one approval at a time");
        bench.state.end_approve(Err(Fault::Told("Wrong PIN, 4 tries left.".into())));
        bench.pass();
        assert!(bench.text().starts_with("**Wrong PIN, 4 tries left.**"));
        bench.state.end_approve(Ok(()));
        bench.pass();
        bench.hold(2 * SECOND);
        assert!(bench.ui.screen == Some(Screen::DeskPage) && bench.text().contains("You approved it."));
    }

    #[test]
    fn voice_key_and_forgetting() {
        let mut bench = Bench::new();
        bench.pick(2 + VOICE_LINE);
        assert_eq!(bench.ui.keys_up(), Some(KeyboardId::DeskKeys));
        bench.ui.desk.keys.set_text("sk-another-service");
        bench.ui.enter_desk(bench.now);
        assert!(bench.ui.take_desk_orders().is_empty() && bench.ui.screen == Some(Screen::DeskKey));
        bench.ui.desk.keys.set_text(&format!("sk_{}", "a".repeat(48)));
        bench.ui.enter_desk(bench.now);
        assert!(matches!(bench.ui.take_desk_orders()[..], [Order::Keep(Piece::Voice(_))]));
        bench.pick(2 + FORGET_LINE);
        assert!(bench.ui.take_desk_orders().is_empty(), "the first click arms");
        bench.pick(2 + FORGET_LINE);
        assert_eq!(bench.ui.take_desk_orders().len(), 1);
        bench.state.end_forget(true);
        bench.pass();
        assert_eq!((bench.ui.desk_line_count(), bench.ui.desk_place()), (2, None));
    }
}
