use super::bar::BarWords;
use super::typing::KeyboardId;
use super::{Screen, Stopwatch, View, desk, pokedex, seconds_since, web};
use crate::base::time::write_duration;
use crate::domain::gallery::Kind;
use crate::domain::scene::KEYS;
use crate::domain::voice::{Bid, Phase};
use crate::gfx::Picture;
use crate::gfx::motion::Edge;
use crate::hw::sound::loudness;
use crate::ui::gauge::lit_blocks;
use crate::ui::item::ASIDE_BLOCKS;
use crate::ui::keys::{Keyboard, raise};
use crate::ui::robot::Reaction;
use crate::ui::textroom::{Plate, TextRoom, TextRows};
use crate::ui::view::lines::List;
use crate::ui::words::{CONNECTING, HOLD_TO_TALK, LISTENING, READING, TRANSCRIBING, VOICE, cause_word};
use crate::ui::{HOLD_TO_TALK_NS, Ui};
use alloc::string::String;
use alloc::vec::Vec;

const SEARCHING: &str = "SEARCHING";
const DRAWING: &str = "DRAWING";
const THINKING: &str = "THINKING";
const WAKING: &str = "WAKING UP";

// The microphone's level: the largest sample of the block it recorded last, and the blocks that show it.
#[derive(Default)]
pub(crate) struct Meter {
    peak: u32,
    pub(in crate::ui) blocks: [Edge; ASIDE_BLOCKS],
}

// A screen of one page under the bar that a request said or typed brings: the Pokédex's or the browser's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum PageId {
    Pokedex,
    Web,
    // A thread or a proposal of werkbank's.
    Desk,
}

// What such a screen tells by itself: its name, and while no page shows its line's word, the bar's with the keys up, and what stands in the room.
pub(super) struct PageWords {
    pub(super) name: &'static str,
    pub(super) line: &'static str,
    pub(super) typing: &'static str,
    pub(super) start: Option<&'static str>,
}

impl PageId {
    const fn words(self) -> PageWords {
        match self {
            PageId::Pokedex => pokedex::WORDS,
            PageId::Web => web::WORDS,
            PageId::Desk => desk::WORDS,
        }
    }

    const fn screen(self) -> Screen {
        match self {
            PageId::Pokedex => Screen::Pokedex,
            PageId::Web => Screen::Web,
            PageId::Desk => Screen::DeskPage,
        }
    }

    const fn voice(self) -> VoiceId {
        match self {
            PageId::Pokedex => VoiceId::Pokedex,
            PageId::Web => VoiceId::Web,
            PageId::Desk => VoiceId::Desk,
        }
    }

    pub(in crate::ui) const fn keys(self) -> KeyboardId {
        match self {
            PageId::Pokedex => KeyboardId::Pokedex,
            PageId::Web => KeyboardId::Web,
            PageId::Desk => KeyboardId::Desk,
        }
    }
}

// The page such a screen shows: its name on the bar, its words as its room lays them out, the picture over them where it has one, and its words as a reading aloud says them.
pub(super) struct ScreenPage {
    pub(super) title: String,
    pub(super) text: String,
    pub(super) picture: Option<Picture>,
    pub(super) spoken: String,
}

// What such a screen keeps: its voice, whether its keys are up, the keys and how far their band stands down, the bids it made, its page, and its rows in their room.
pub(crate) struct PageScreen {
    pub(crate) voice: Voice,
    pub(in crate::ui) is_typing: bool,
    pub(in crate::ui) keys: Keyboard,
    pub(crate) band: Edge,
    pub(in crate::ui) bids: Vec<Bid>,
    pub(super) page: Option<ScreenPage>,
    pub(in crate::ui) rows: TextRows,
    pub(in crate::ui) room: TextRoom<i32>,
}

impl PageScreen {
    pub(crate) fn new(keys: Keyboard) -> PageScreen {
        PageScreen {
            voice: Voice::default(),
            is_typing: false,
            keys,
            band: Edge::still(0.0),
            bids: Vec::new(),
            page: None,
            rows: TextRows::default(),
            room: TextRoom::default(),
        }
    }

    // The picture that stands over the page's rows.
    pub(in crate::ui) fn picture(&self) -> Option<&Picture> {
        self.page.as_ref().and_then(|page| page.picture.as_ref()).filter(|picture| picture.width > 0)
    }

    // Lets go of a recording that runs, as the press it began with or the screen is let go.
    pub(in crate::ui) fn let_go(&mut self) {
        self.voice.discard(&mut self.bids);
    }
}

#[derive(Default)]
pub(crate) struct Voice {
    pub(in crate::ui) phase: Phase,
    pub(crate) stopwatch: Stopwatch,
    pub(crate) is_talking: bool,
}

impl Voice {
    pub(in crate::ui) fn is_listening(&self) -> bool {
        self.phase == Phase::Listening
    }

    pub(super) fn keeps_awake(&self) -> bool {
        self.is_talking || self.phase == Phase::Listening || self.phase.is_working()
    }

    // The press records for the job.
    pub(in crate::ui) fn listen<C>(&mut self, bids: &mut Vec<Bid<C>>) {
        self.is_talking = true;
        bids.push(Bid::Listen);
    }

    // What was said goes to the job; true where something was said.
    pub(in crate::ui) fn send<C>(&mut self, bids: &mut Vec<Bid<C>>) -> bool {
        let was_talking = core::mem::take(&mut self.is_talking);
        if was_talking {
            bids.push(Bid::Send);
        }
        was_talking
    }

    // A recording that runs is given up; true where one ran.
    pub(in crate::ui) fn discard<C>(&mut self, bids: &mut Vec<Bid<C>>) -> bool {
        let was_talking = core::mem::take(&mut self.is_talking);
        if was_talking {
            bids.push(Bid::Drop);
        }
        was_talking
    }

    pub(in crate::ui) fn write_word(&self, now_ns: u64, text: &mut String) -> bool {
        let word = match self.phase {
            Phase::Idle => return false,
            Phase::Failed(cause) => cause_word(cause),
            Phase::Listening => {
                text.push_str(LISTENING);
                text.push(' ');
                write_duration(text, self.stopwatch.start_ns.map_or(0, |start_ns| seconds_since(start_ns, now_ns)));
                return true;
            }
            Phase::Writing => TRANSCRIBING,
            Phase::Thinking => THINKING,
            Phase::Searching => SEARCHING,
            Phase::Drawing => DRAWING,
            Phase::Speaking => READING,
            Phase::Waking => WAKING,
            Phase::Connecting => CONNECTING,
        };
        text.push_str(word);
        true
    }
}

// The voice of a list whose first line takes a request said, and the bids the list made: `C` is what a request is read against, as the list stands when it begins.
pub(super) struct RequestLine<C> {
    pub(super) voice: Voice,
    bids: Vec<Bid<C>>,
}

impl<C> RequestLine<C> {
    pub(super) fn new() -> RequestLine<C> {
        RequestLine { voice: Voice::default(), bids: Vec::new() }
    }

    pub(super) fn take_bids(&mut self) -> Vec<Bid<C>> {
        core::mem::take(&mut self.bids)
    }

    // The press that may become a hold records from its beginning, unless a click on the request's line records already.
    fn overhear(&mut self, standing: C) {
        if !self.voice.is_talking {
            self.bids.extend([Bid::Job(standing), Bid::Overhear]);
        }
    }

    // The request's line takes the recording a hold or a click on it begins.
    fn press(&mut self, standing: C) {
        self.bids.push(Bid::Job(standing));
        self.voice.listen(&mut self.bids);
    }

    // Sends what was said as the button or the request's line is let go; true where something was said.
    fn release(&mut self) -> bool {
        self.voice.send(&mut self.bids)
    }

    // A press that was no hold recorded for nothing, unless a click on the request's line records.
    fn drop_press(&mut self) {
        if !self.voice.is_talking {
            self.bids.push(Bid::Drop);
        }
    }

    // Lets go of a recording that runs, as the list is left.
    fn let_go(&mut self) {
        self.voice.discard(&mut self.bids);
    }

    // Takes a request in words.
    pub(super) fn ask(&mut self, standing: C, request: String) {
        self.bids.extend([Bid::Job(standing), Bid::Text(request)]);
    }
}

// A list whose first line takes a request said: the bell's or the rundowns'.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum RequestList {
    Bell,
    Rundowns,
}

impl RequestList {
    pub(in crate::ui) const ALL: [RequestList; 2] = [RequestList::Bell, RequestList::Rundowns];

    pub(in crate::ui) const fn list(self) -> List {
        match self {
            RequestList::Bell => List::Bell,
            RequestList::Rundowns => List::Rundowns,
        }
    }

    const fn voice(self) -> VoiceId {
        match self {
            RequestList::Bell => VoiceId::Bell,
            RequestList::Rundowns => VoiceId::Rundowns,
        }
    }
}

// A voice the interface keeps, by the job said that it serves.
#[derive(Clone, Copy)]
pub(in crate::ui) enum VoiceId {
    Chat,
    Pokedex,
    Signal,
    Web,
    Bell,
    Rundowns,
    Desk,
    Computer,
    House,
}

impl VoiceId {
    const ALL: [VoiceId; 9] = [
        VoiceId::Chat,
        VoiceId::Pokedex,
        VoiceId::Signal,
        VoiceId::Web,
        VoiceId::Bell,
        VoiceId::Rundowns,
        VoiceId::Desk,
        VoiceId::Computer,
        VoiceId::House,
    ];

    // The voice of a screen that has one.
    const fn of(screen: Screen) -> Option<VoiceId> {
        match screen {
            Screen::Chat => Some(VoiceId::Chat),
            Screen::Pokedex => Some(VoiceId::Pokedex),
            Screen::Conversation => Some(VoiceId::Signal),
            Screen::Web => Some(VoiceId::Web),
            Screen::Bell => Some(VoiceId::Bell),
            Screen::Rundowns => Some(VoiceId::Rundowns),
            Screen::DeskPage => Some(VoiceId::Desk),
            Screen::Computer => Some(VoiceId::Computer),
            _ => None,
        }
    }

    // A voice whose screen a press out of a sleep leaves to talk to the robot: a job's of its own, not the robot's or a list's.
    const fn is_left_waking(self) -> bool {
        match self {
            VoiceId::Pokedex | VoiceId::Signal | VoiceId::Web | VoiceId::Desk | VoiceId::Computer | VoiceId::House => {
                true
            }
            VoiceId::Chat | VoiceId::Bell | VoiceId::Rundowns => false,
        }
    }
}

impl Ui {
    const fn voice(&self, id: VoiceId) -> &Voice {
        match id {
            VoiceId::Chat => &self.chat.voice,
            VoiceId::Pokedex => &self.pokedex.voice,
            VoiceId::Signal => &self.signal.voice,
            VoiceId::Web => &self.web.voice,
            VoiceId::Bell => &self.bells.request.voice,
            VoiceId::Rundowns => &self.rundowns.request.voice,
            VoiceId::Desk => &self.desk.page.voice,
            VoiceId::Computer => &self.computer.voice,
            VoiceId::House => &self.remote.speech.voice,
        }
    }

    const fn voice_mut(&mut self, id: VoiceId) -> &mut Voice {
        match id {
            VoiceId::Chat => &mut self.chat.voice,
            VoiceId::Pokedex => &mut self.pokedex.voice,
            VoiceId::Signal => &mut self.signal.voice,
            VoiceId::Web => &mut self.web.voice,
            VoiceId::Bell => &mut self.bells.request.voice,
            VoiceId::Rundowns => &mut self.rundowns.request.voice,
            VoiceId::Desk => &mut self.desk.page.voice,
            VoiceId::Computer => &mut self.computer.voice,
            VoiceId::House => &mut self.remote.speech.voice,
        }
    }

    // True while the screen a voice serves shows.
    fn does_voice_show(&self, id: VoiceId) -> bool {
        match id {
            VoiceId::Chat => self.does_chat_show(),
            VoiceId::Pokedex => self.does_paged_show(PageId::Pokedex),
            VoiceId::Signal => self.does_conversation_show(),
            VoiceId::Web => self.does_paged_show(PageId::Web),
            VoiceId::Bell => self.does_bell_list_show(),
            VoiceId::Rundowns => self.does_rundown_list_show(),
            VoiceId::Desk => self.does_paged_show(PageId::Desk),
            VoiceId::Computer => self.screen == Some(Screen::Computer),
            VoiceId::House => self.does_house_hear(),
        }
    }

    pub(crate) fn voices(&self) -> [(&Voice, bool); 9] {
        VoiceId::ALL.map(|id| (self.voice(id), self.does_voice_show(id)))
    }

    // Counts the seconds of each voice that listens on the screen that shows; true where one of them has a new second.
    pub(in crate::ui) fn count_voice_seconds(&mut self, now_ns: u64) -> bool {
        VoiceId::ALL.into_iter().fold(false, |has_new, id| {
            let does_show = self.does_voice_show(id);
            self.voice_mut(id).stopwatch.update(does_show, now_ns) | has_new
        })
    }

    // True while a list that takes a request shows and its first line hears what is said.
    pub(in crate::ui) fn is_hearing_request(&self, list: RequestList) -> bool {
        self.does_voice_show(list.voice()) && self.voice(list.voice()).is_listening()
    }

    fn overhear_request(&mut self, list: RequestList) {
        match list {
            RequestList::Bell => {
                let standing = self.bell_standing();
                self.bells.request.overhear(standing);
            }
            RequestList::Rundowns => {
                let standing = self.rundowns_standing();
                self.rundowns.request.overhear(standing);
            }
        }
    }

    // The list stands on its first line, which takes what is said from now on.
    pub(super) fn press_request(&mut self, list: RequestList) {
        self.grid_of_mut(list.list()).choose(0);
        match list {
            RequestList::Bell => {
                let standing = self.bell_standing();
                self.bells.request.press(standing);
            }
            RequestList::Rundowns => {
                let standing = self.rundowns_standing();
                self.rundowns.request.press(standing);
            }
        }
        self.deal_lines(list.list(), |_| true);
    }

    // Sends what was said to a list's first line; true where something was said.
    pub(super) fn release_request(&mut self, list: RequestList) -> bool {
        match list {
            RequestList::Bell => self.bells.request.release(),
            RequestList::Rundowns => self.rundowns.request.release(),
        }
    }

    fn drop_request_press(&mut self, list: RequestList) {
        match list {
            RequestList::Bell => self.bells.request.drop_press(),
            RequestList::Rundowns => self.rundowns.request.drop_press(),
        }
    }

    pub(in crate::ui) fn leave_request_list(&mut self, list: RequestList) {
        if self.does_voice_show(list.voice()) {
            self.let_go_request(list);
        }
    }

    // A request's line is let go of once its list shows no more, whatever took the list's place.
    pub(in crate::ui) fn let_go_requests(&mut self) {
        for list in RequestList::ALL {
            if !self.does_voice_show(list.voice()) {
                self.let_go_request(list);
            }
        }
    }

    pub(in crate::ui) fn let_go_request(&mut self, list: RequestList) {
        match list {
            RequestList::Bell => self.bells.request.let_go(),
            RequestList::Rundowns => self.rundowns.request.let_go(),
        }
    }

    pub(in crate::ui) const fn paging(&self, paged: PageId) -> &PageScreen {
        match paged {
            PageId::Pokedex => &self.pokedex,
            PageId::Web => &self.web,
            PageId::Desk => &self.desk.page,
        }
    }

    pub(in crate::ui) const fn paging_mut(&mut self, paged: PageId) -> &mut PageScreen {
        match paged {
            PageId::Pokedex => &mut self.pokedex,
            PageId::Web => &mut self.web,
            PageId::Desk => &mut self.desk.page,
        }
    }

    pub(in crate::ui) fn does_paged_show(&self, paged: PageId) -> bool {
        self.screen == Some(paged.screen())
    }

    // Stands a page's screen as it opens: where it was scrolled to, its keys up where it types.
    pub(super) fn open_paged(&mut self, paged: PageId) {
        let (max_scroll, band_aim) = (self.paged_max_scroll(paged), self.band_aim_of(paged.keys()));
        let size = self.ruler.room_size();
        let paging = self.paging_mut(paged);
        paging.room.at = paging.room.at.min(max_scroll);
        (paging.room.scroll, paging.band) = (Edge::still(paging.room.at as f32), Edge::still(band_aim));
        paging.room.plate.make_room(size);
        if paging.is_typing {
            self.raise_paged_keys(paged, true);
        }
    }

    fn raise_paged_keys(&mut self, paged: PageId, is_up: bool) {
        let line = self.ruler.text_cells().0.0;
        raise(&mut self.paging_mut(paged).keys, is_up, line);
    }

    pub(in crate::ui) fn toggle_paged_keys(&mut self, paged: PageId, now_ns: u64) {
        let is_typing = !self.paging(paged).is_typing;
        self.paging_mut(paged).is_typing = is_typing;
        self.raise_paged_keys(paged, is_typing);
        let max_scroll = self.paged_max_scroll(paged);
        let room = self.paged_room_mut(paged);
        room.at = room.at.min(max_scroll);
        self.hush_robot(is_typing, now_ns);
    }

    // Lets go of what a page's screen holds as it is left: its keys, a recording, and a reading of its page.
    pub(in crate::ui) fn leave_paged(&mut self, paged: PageId) {
        if self.does_paged_show(paged) {
            let paging = self.paging_mut(paged);
            paging.keys.release();
            paging.let_go();
            self.hush();
        }
    }

    pub(in crate::ui) fn land_paged(&mut self, paged: PageId) {
        self.paging_mut(paged).keys.land();
        let band_aim = self.band_aim_of(paged.keys());
        let paging = self.paging_mut(paged);
        (paging.room.scroll, paging.band) = (Edge::still(paging.room.at as f32), Edge::still(band_aim));
        paging.room.plate.land();
    }

    // Lays a page's rows anew: its page's words, or what the browser's room tells while no page shows.
    pub(in crate::ui) fn lay_paged(&mut self, paged: PageId) {
        let (cells, heights) = self.ruler.text_cells();
        let paging = self.paging_mut(paged);
        paging.rows.clear();
        if let Some(text) = paging.page.as_ref().map(|page| page.text.as_str()).or(paged.words().start) {
            paging.rows.add_more(text, cells, heights, i32::MAX);
        }
        paging.room.plate.key = None;
        let max_scroll = self.paged_max_scroll(paged);
        let room = self.paged_room_mut(paged);
        room.at = room.at.min(max_scroll);
    }

    // Shows a page a job brought, from its top, its room's picture unfolding over the one before.
    pub(super) fn show_page(&mut self, paged: PageId, page: ScreenPage, now_ns: u64) {
        self.paging_mut(paged).page = Some(page);
        self.lay_paged(paged);
        let (size, does_show) = (self.ruler.room_size(), self.does_paged_show(paged));
        let top = -self.read_step() as f32;
        let room = self.paged_room_mut(paged);
        room.plate.renew(size, does_show);
        (room.at, room.scroll) = (0, Edge::still(top));
        self.react(Reaction::Nod, now_ns);
    }

    // Takes the phase of a page's voice: the page stays where it showed as the microphone's row comes or goes over it, and the scroll then brings the row in from the top or takes it out. True if the phase is new.
    pub(super) fn take_paged_phase(&mut self, paged: PageId, phase: Phase, now_ns: u64) -> bool {
        let (meter_height, page_top) = (self.paged_meter_height(paged), self.paged_top(paged));
        let has_new_phase = self.take_phase(paged.voice(), phase, now_ns);
        if self.paged_meter_height(paged) != meter_height {
            let shift = (self.paged_top(paged) - page_top) as f32;
            let room = self.paged_room_mut(paged);
            if meter_height == 0 {
                room.at = 0;
            }
            room.scroll.at += shift;
            room.plate.key = None;
        }
        has_new_phase
    }

    // What the line that opens a page's screen tells: its page's name, or what may be asked.
    pub(super) fn paged_word(&self, paged: PageId) -> &str {
        self.paging(paged).page.as_ref().map_or(paged.words().line, |page| page.title.as_str())
    }

    pub(super) fn view_paged<'a>(&'a self, paged: PageId, word: &'a mut String, now_ns: u64) -> View<'a> {
        let (paging, words) = (self.paging(paged), paged.words());
        let subject = paging.page.as_ref().map(|page| page.title.as_str());
        if !paging.voice.write_word(now_ns, word) {
            let idle = if paging.is_typing { words.typing } else { HOLD_TO_TALK };
            word.push_str(self.aloud_word().unwrap_or(if subject.is_none() { idle } else { "" }));
        }
        let status: &'a str = word;
        let bar_words = BarWords {
            status: Some(status).filter(|status| !status.is_empty()),
            subject,
            state: Some(if paging.is_typing { KEYS } else { VOICE }),
            ..BarWords::default()
        };
        let keys = Some((paged.keys(), paging.band.at));
        View::Text { name: words.name, words: bar_words, room: paging.room.plate.as_room(), keys }
    }

    /// Takes the largest sample of the block the microphone recorded last; true if the screen changed.
    #[must_use]
    pub fn set_microphone(&mut self, peak: u32) -> bool {
        let has_new_level = loudness(core::mem::replace(&mut self.microphone.peak, peak)) != loudness(peak);
        has_new_level && self.is_microphone_heard()
    }

    // True while the screen that shows records what the microphone hears: a note, a job said, the translator's session as it listens, or a call.
    fn is_microphone_heard(&self) -> bool {
        self.is_hearing_note()
            || self.voices().iter().any(|(voice, does_show)| *does_show && voice.is_listening())
            || self.screen == Some(Screen::Talk) && self.translator.session == Phase::Listening
            || self.is_hearing_call()
    }

    pub(in crate::ui) fn microphone_aims(&self) -> [f32; ASIDE_BLOCKS] {
        lit_blocks(if self.is_microphone_heard() { loudness(self.microphone.peak) } else { 0 })
    }

    pub(super) fn take_phase(&mut self, id: VoiceId, phase: Phase, now_ns: u64) -> bool {
        let voice = self.voice_mut(id);
        if voice.phase == phase {
            return false;
        }
        (voice.phase, voice.stopwatch) =
            (phase, Stopwatch { start_ns: (phase == Phase::Listening).then_some(now_ns), seconds: None });
        if matches!(phase, Phase::Failed(_)) {
            self.react(Reaction::Slump, now_ns);
        }
        self.used_at = Some(now_ns);
        true
    }

    // True where the held button talks to the robot, on a screen of no voice of its own: on home, the stages and menus and every screen where a hold does nothing else.
    fn holds_to_talk(&self, screen: Option<Screen>) -> bool {
        match screen {
            None => true,
            Some(
                Screen::Finder(Kind::Video)
                | Screen::Talk
                | Screen::Keyboard
                | Screen::Pin
                | Screen::Spelling
                | Screen::CallSearch
                | Screen::DeskPin
                | Screen::Key
                | Screen::Safe
                | Screen::Ring
                | Screen::Call
                | Screen::Incoming,
            ) => false,
            Some(Screen::Memos | Screen::Memo) => {
                self.memos.recording.start_ns.is_none() && self.memos.playing.is_none()
            }
            Some(_) => true,
        }
    }

    // The voice a held press records for, none where a hold talks to nothing: the screen's own where it has one, the one of the screen the rail opened where that has one, else the robot's.
    pub(super) fn talk_voice(&self) -> Option<VoiceId> {
        let entered = self.entered_screen();
        match entered.and_then(VoiceId::of) {
            Some(own) => Some(own),
            None if !self.holds_to_talk(entered) => None,
            None => Some(self.screen.and_then(VoiceId::of).unwrap_or(VoiceId::Chat)),
        }
    }

    // Whether that voice records: the robot's unmuted, the Pokédex's, the browser's and a Signal conversation's with their keys down, a list's always.
    fn does_hear(&self, voice: VoiceId) -> bool {
        match voice {
            VoiceId::Chat => !self.chat.is_muted,
            VoiceId::Pokedex => !self.pokedex.is_typing,
            VoiceId::Signal => !self.signal.is_typing,
            VoiceId::Web => !self.web.is_typing,
            VoiceId::Bell | VoiceId::Rundowns => true,
            VoiceId::Desk => self.does_desk_hear(),
            // Their pages are the finger's alone.
            VoiceId::Computer | VoiceId::House => false,
        }
    }

    pub(super) fn press_home(&mut self, voice: VoiceId, now_ns: u64) {
        self.talk_start = Some((now_ns, voice));
        if !self.does_hear(voice) {
            return;
        }
        match voice {
            VoiceId::Chat => self.chat.bids.push(Bid::Overhear),
            VoiceId::Pokedex => self.pokedex.bids.push(Bid::Overhear),
            VoiceId::Signal => self.signal.bids.push(Bid::Overhear),
            VoiceId::Web => self.web.bids.push(Bid::Overhear),
            VoiceId::Bell => self.overhear_request(RequestList::Bell),
            VoiceId::Rundowns => self.overhear_request(RequestList::Rundowns),
            VoiceId::Desk => self.desk.page.bids.push(Bid::Overhear),
            VoiceId::Computer | VoiceId::House => {}
        }
    }

    fn hold_home(&mut self, voice: VoiceId, now_ns: u64) {
        if matches!(voice, VoiceId::Chat) && self.hold_remote(now_ns) {
            self.hold_start = None;
            self.squeeze(false, now_ns);
            return self.let_go_home();
        }
        let press_ns = self.talk_start.map_or(now_ns, |(start_ns, _)| start_ns);
        (self.talk_start, self.hold_start) = (None, None);
        self.squeeze(false, now_ns);
        let is_heard = self.does_hear(voice);
        match voice {
            VoiceId::Chat => {
                self.open_chat_over(now_ns);
                if is_heard {
                    self.press_chat(now_ns);
                }
            }
            VoiceId::Pokedex => {
                self.enter_rail_screen();
                if is_heard {
                    self.press_pokedex(now_ns);
                }
            }
            // A Signal conversation tells a hold from a click by the press's beginning.
            VoiceId::Signal => {
                if is_heard {
                    self.press_conversation(press_ns);
                }
            }
            // The browser tells a hold from a click by the press's beginning too.
            VoiceId::Web => {
                self.enter_rail_screen();
                if is_heard {
                    self.press_web(press_ns);
                }
            }
            // A list that takes a request stays: its first line takes what is said.
            VoiceId::Bell => {
                self.enter_rail_screen();
                self.press_request(RequestList::Bell);
            }
            VoiceId::Rundowns => {
                self.enter_rail_screen();
                self.press_request(RequestList::Rundowns);
            }
            VoiceId::Computer | VoiceId::House => {}
            VoiceId::Desk => {
                self.enter_rail_screen();
                if is_heard {
                    self.press_desk(press_ns);
                }
            }
        }
    }

    // The press that turns the screen on, out of a sleep where `has_slept`, else out of the dark: it clicks nothing, and held as long as a hold to talk takes it talks, out of a sleep to the robot from the screen that woke, out of the dark as a hold on the screen that shows does.
    pub(super) fn press_waking(&mut self, has_slept: bool, now_ns: u64) {
        let is_shut = self.safe.is_shut || self.keying.window.is_open;
        if !self.is_button_down || self.is_touch() || is_shut || matches!(self.screen, Some(Screen::Key | Screen::Safe))
        {
            return;
        }
        let is_left = self.entered_screen().and_then(VoiceId::of).is_some_and(VoiceId::is_left_waking);
        if has_slept && is_left {
            self.leave_screen();
            self.go_back(now_ns);
        }
        let voice = if has_slept { Some(VoiceId::Chat) } else { self.talk_voice() };
        if let Some(voice) = voice {
            self.pressed_on = Some(self.screen);
            self.press_home(voice, now_ns);
        }
    }

    pub(crate) fn tick_home(&mut self, now_ns: u64) {
        let Some((start_ns, voice)) = self.talk_start else {
            return;
        };
        if self.pressed_on != Some(self.screen) {
            return self.let_go(now_ns);
        }
        if now_ns.saturating_sub(start_ns) >= HOLD_TO_TALK_NS {
            self.hold_home(voice, now_ns);
        }
    }

    pub(crate) fn let_go_home(&mut self) {
        let Some((_, voice)) = self.talk_start.take().filter(|(_, voice)| self.does_hear(*voice)) else {
            return;
        };
        match voice {
            VoiceId::Chat => self.chat.bids.push(Bid::Drop),
            VoiceId::Pokedex => self.pokedex.bids.push(Bid::Drop),
            VoiceId::Signal => self.signal.bids.push(Bid::Drop),
            VoiceId::Web => self.web.bids.push(Bid::Drop),
            VoiceId::Bell => self.drop_request_press(RequestList::Bell),
            VoiceId::Rundowns => self.drop_request_press(RequestList::Rundowns),
            VoiceId::Desk => self.desk.page.bids.push(Bid::Drop),
            VoiceId::Computer | VoiceId::House => {}
        }
    }
}
