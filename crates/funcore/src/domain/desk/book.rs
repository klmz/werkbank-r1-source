use super::state::{Content, Found};
use super::{Contents, Fault, Message, Place, Progress, Project, Proposal};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

// The newest messages of a thread the page holds.
const MAX_MESSAGES: usize = 30;
const IN_REVIEW: &str = "review";

/// A line of the list: a project, or what stands in the one that is open.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Entry<'a> {
    Project { name: &'a str, reviews: u64, questions: u64 },
    Review { id: u64, title: &'a str },
    Thread { title: &'a str },
    Ticket { title: &'a str, proposal: u64, number: u64, column: &'a str },
}

// How a message the owner said here stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sending {
    UnderWay,
    // werkbank has it; the next look brings it back.
    Sent,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SayingState {
    // Another's, or one that was answered.
    There,
    UnderWay,
    Sent,
    // Claude has read it.
    Read,
    Failed,
}

/// A message of a thread.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Saying<'a> {
    pub(crate) from: &'a str,
    pub(crate) is_mine: bool,
    pub(crate) text: &'a str,
    pub(crate) state: SayingState,
}

/// A proposal or a thread in a list that spans every project.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Paper<'a> {
    pub(crate) project: &'a str,
    pub(crate) title: &'a str,
    pub(crate) place: Place,
    pub(crate) is_approved: bool,
}

struct Outgoing {
    place: Place,
    text: String,
    sending: Sending,
}

/// What of werkbank the screens hold: the projects, what stands in the open one, and the page of a thread or a proposal.
#[derive(Default)]
pub(crate) struct Book {
    projects: Option<Vec<Project>>,
    // What stands in each project that was read, by its id.
    contents: Vec<(String, Contents)>,
    // The proposals approved here, until their project is read anew.
    approved: Vec<Place>,
    open: Option<(Project, Option<Contents>)>,
    page: Option<Place>,
    title: String,
    messages: Option<Vec<Message>>,
    progress: Progress,
    proposal: Option<Proposal>,
    is_approved: bool,
    // werkbank's words on the last thing done on the page.
    note: Option<String>,
    outgoing: Vec<Outgoing>,
}

impl Book {
    /// What of werkbank shows, while its page is on the screen where `is_page`, else its list.
    pub(crate) fn place(&self, is_page: bool) -> Place {
        match (&self.page, &self.open) {
            (Some(page), _) if is_page => page.clone(),
            (_, Some((project, _))) => Place::Project(project.id.clone()),
            _ => Place::Projects,
        }
    }

    /// The name of the project that is open.
    pub(crate) fn project_name(&self) -> Option<&str> {
        self.open.as_ref().map(|(project, _)| project.name.as_str())
    }

    /// True once what the list shows has been read.
    pub(crate) fn is_read(&self) -> bool {
        match &self.open {
            Some((_, contents)) => contents.is_some(),
            None => self.projects.is_some(),
        }
    }

    /// The proposals and questions that wait for the owner, over every project.
    pub(crate) fn waiting(&self) -> Option<u64> {
        Some(self.projects.as_ref()?.iter().map(|project| project.reviews + project.questions).sum())
    }

    pub(crate) fn entry_count(&self) -> usize {
        match &self.open {
            Some((_, contents)) => contents
                .as_ref()
                .map_or(0, |contents| contents.reviews.len() + contents.threads.len() + contents.tickets.len()),
            None => self.projects.as_ref().map_or(0, Vec::len),
        }
    }

    pub(crate) fn entry(&self, at: usize) -> Option<Entry<'_>> {
        let Some((_, contents)) = &self.open else {
            let project = self.projects.as_ref()?.get(at)?;
            let Project { name, reviews, questions, .. } = project;
            return Some(Entry::Project { name, reviews: *reviews, questions: *questions });
        };
        let contents = contents.as_ref()?;
        let reviews = contents.reviews.iter().map(|review| Entry::Review { id: review.id, title: &review.title });
        let threads = contents.threads.iter().map(|thread| Entry::Thread { title: &thread.title });
        let tickets = contents.tickets.iter().map(|ticket| Entry::Ticket {
            title: &ticket.title,
            proposal: ticket.proposal,
            number: ticket.number,
            column: &ticket.column,
        });
        reviews.chain(threads).chain(tickets).nth(at)
    }

    // What the line stands for, whatever its place in the list.
    fn stand(&self, at: usize) -> Option<Place> {
        let Some((project, contents)) = &self.open else {
            return self.projects.as_ref()?.get(at).map(|project| Place::Project(project.id.clone()));
        };
        let (contents, project) = (contents.as_ref()?, &project.id);
        let proposal = |id| Place::Proposal { project: project.clone(), id };
        if let Some(review) = contents.reviews.get(at) {
            return Some(proposal(review.id));
        }
        let at = at - contents.reviews.len();
        if let Some(thread) = contents.threads.get(at) {
            return Some(Place::Thread { project: project.clone(), thread: thread.id });
        }
        contents.tickets.get(at - contents.threads.len()).map(|ticket| proposal(ticket.proposal))
    }

    /// Opens what the line stands for: true where that is a page, false where it is a project's list; none where nothing stands there.
    pub(crate) fn open(&mut self, at: usize) -> Option<bool> {
        let place = self.stand(at)?;
        if let Place::Project(_) = place {
            self.open = Some((self.projects.as_ref()?.get(at)?.clone(), None));
            return Some(false);
        }
        self.title = match self.entry(at)? {
            Entry::Thread { title } => title.into(),
            Entry::Review { id, .. } | Entry::Ticket { proposal: id, .. } => format!("#{id}"),
            Entry::Project { .. } => String::new(),
        };
        self.turn_to(place);
        Some(true)
    }

    fn turn_to(&mut self, place: Place) {
        if self.page.replace(place.clone()) != Some(place) {
            self.outgoing.retain(|outgoing| outgoing.sending == Sending::UnderWay);
        }
        (self.messages, self.proposal, self.is_approved, self.note) = (None, None, false, None);
        self.progress = Progress::default();
    }

    // The projects with what stands in each, as far as that was read.
    fn read_projects(&self) -> impl Iterator<Item = (&Project, &Contents)> {
        let contents = |id: &str| self.contents.iter().find(|(known, _)| known == id).map(|(_, contents)| contents);
        self.projects.iter().flatten().filter_map(move |project| Some((project, contents(&project.id)?)))
    }

    /// The proposals that wait for the owner, over every project.
    pub(crate) fn reviews(&self) -> Vec<Paper<'_>> {
        let mut papers = Vec::new();
        for (project, contents) in self.read_projects() {
            papers.extend(contents.reviews.iter().map(|review| {
                let place = Place::Proposal { project: project.id.clone(), id: review.id };
                let is_approved = self.approved.contains(&place);
                Paper { project: &project.name, title: &review.title, place, is_approved }
            }));
        }
        papers
    }

    /// The threads the owner talks to Claude in, over every project.
    pub(crate) fn threads(&self) -> Vec<Paper<'_>> {
        let mut papers = Vec::new();
        for (project, contents) in self.read_projects() {
            papers.extend(contents.threads.iter().map(|thread| {
                let place = Place::Thread { project: project.id.clone(), thread: thread.id };
                Paper { project: &project.name, title: &thread.title, place, is_approved: false }
            }));
        }
        papers
    }

    /// True once every project was read.
    pub(crate) fn is_all_read(&self) -> bool {
        self.projects.as_ref().is_some_and(|projects| projects.len() == self.read_projects().count())
    }

    /// Opens a thread or a proposal of any project; false where it is not known.
    pub(crate) fn open_page(&mut self, place: &Place) -> bool {
        let title = match place {
            Place::Proposal { id, .. } => Some(format!("#{id}")),
            Place::Thread { .. } => {
                self.threads().into_iter().find(|paper| paper.place == *place).map(|paper| paper.title.into())
            }
            Place::Projects | Place::Project(_) | Place::Everything => None,
        };
        let Some(title) = title else { return false };
        self.title = title;
        self.turn_to(place.clone());
        true
    }

    /// The name of the project the page belongs to.
    pub(crate) fn page_project(&self) -> Option<&str> {
        let (Place::Thread { project: id, .. } | Place::Proposal { project: id, .. }) = self.page.as_ref()? else {
            return None;
        };
        self.projects.iter().flatten().find(|project| project.id == *id).map(|project| project.name.as_str())
    }

    fn keep_contents(&mut self, place: &Place, contents: &Contents) -> bool {
        let Place::Project(id) = place else { return false };
        self.approved.retain(|approved| !matches!(approved, Place::Proposal { project, .. } if project == id));
        match self.contents.iter_mut().find(|(known, _)| known == id) {
            Some((_, kept)) if kept == contents => false,
            Some((_, kept)) => {
                kept.clone_from(contents);
                true
            }
            None => {
                self.contents.push((id.clone(), contents.clone()));
                true
            }
        }
    }

    /// Goes from a project's list back to the projects'; returns the line of the one left, none where the projects show already.
    pub(crate) fn close_project(&mut self) -> Option<usize> {
        let (left, _) = self.open.take()?;
        let at = self.projects.iter().flatten().position(|project| project.id == left.id);
        Some(at.unwrap_or(0))
    }

    /// The line that stands for the same as the line `at` did in `before`, so that a click never lands on what moved there.
    pub(crate) fn find(&self, place: &Place) -> Option<usize> {
        (0..self.entry_count()).find(|at| self.stand(*at).as_ref() == Some(place))
    }

    pub(crate) fn stands_for(&self, at: usize) -> Option<Place> {
        self.stand(at)
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    /// The thread the page shows, which what is said goes to.
    pub(crate) fn thread(&self) -> Option<Place> {
        self.page.clone().filter(|page| matches!(page, Place::Thread { .. }))
    }

    /// The proposal the page shows with the revision that was read, where the owner may approve it here.
    pub(crate) fn approvable(&self) -> Option<(String, u64, u64)> {
        let Some(Place::Proposal { project, .. }) = &self.page else { return None };
        let proposal = self.proposal.as_ref().filter(|_| !self.is_approved)?;
        let may_approve = proposal.status == IN_REVIEW && !proposal.needs_page;
        may_approve.then(|| (project.clone(), proposal.id, proposal.revision))
    }

    /// Takes what a look found; true where what shows changed.
    pub(crate) fn take(&mut self, found: Found) -> bool {
        match found.content {
            Content::Projects(projects) => {
                let projects = Some(projects);
                let has_changed = self.projects != projects;
                self.projects = projects;
                let is_there = |id: &String| self.projects.iter().flatten().any(|project| project.id == *id);
                self.contents.retain(|(id, _)| is_there(id));
                has_changed && self.open.is_none()
            }
            Content::Project(contents) => {
                let has_news = self.keep_contents(&found.place, &contents);
                if self.open.is_none() {
                    return has_news;
                }
                let Some((project, kept)) = &mut self.open else { return false };
                if found.place != Place::Project(project.id.clone()) || kept.as_ref() == Some(&contents) {
                    return false;
                }
                *kept = Some(contents);
                true
            }
            Content::Messages { is_whole, messages, progress } => {
                if self.page.as_ref() != Some(&found.place) {
                    return false;
                }
                let is_further = core::mem::replace(&mut self.progress, progress) != progress;
                let has_news = is_further || !messages.is_empty() || self.messages.is_none();
                let kept = self.messages.get_or_insert_default();
                if is_whole {
                    kept.clear();
                }
                kept.extend(messages);
                let surplus = kept.len().saturating_sub(MAX_MESSAGES);
                kept.drain(..surplus);
                let count = self.outgoing.len();
                self.outgoing.retain(|out| out.place != found.place || out.sending != Sending::Sent);
                has_news || count != self.outgoing.len()
            }
            Content::Proposal(proposal) => {
                let is_shown = self.page.as_ref() == Some(&found.place);
                if is_shown {
                    self.proposal = Some(proposal);
                }
                is_shown
            }
        }
    }

    /// Shows a message on its way to a thread.
    pub(crate) fn begin_saying(&mut self, place: Place, text: String) {
        self.note = None;
        self.outgoing.push(Outgoing { place, text, sending: Sending::UnderWay });
    }

    /// Takes what saying the oldest message under way came to.
    pub(crate) fn end_saying(&mut self, result: Result<(), Fault>) {
        if let Some(outgoing) = self.outgoing.iter_mut().find(|out| out.sending == Sending::UnderWay) {
            outgoing.sending = if result.is_ok() { Sending::Sent } else { Sending::Failed };
        }
        self.note_fault(result.err());
    }

    fn note_fault(&mut self, fault: Option<Fault>) {
        self.note = match fault {
            Some(Fault::Told(words)) => Some(words),
            _ => None,
        };
    }

    /// Takes what an approval came to.
    pub(crate) fn end_approving(&mut self, result: Result<(), Fault>) {
        self.is_approved = result.is_ok();
        self.approved.extend(self.page.clone().filter(|_| self.is_approved));
        self.note_fault(result.err());
    }

    pub(crate) const fn is_approved(&self) -> bool {
        self.is_approved
    }

    /// True where the page's words have been read.
    pub(crate) const fn is_page_read(&self) -> bool {
        self.messages.is_some() || self.proposal.is_some()
    }

    fn write_thread(&self, page: &Place, text: &mut String) {
        for message in self.messages.iter().flatten() {
            let from = if message.is_mine { "You" } else { message.from.as_str() };
            text.push_str(&format!("**{from}**\n\n{}\n\n", message.text.trim()));
        }
        for outgoing in self.outgoing.iter().filter(|outgoing| outgoing.place == *page) {
            let from = match outgoing.sending {
                Sending::UnderWay | Sending::Sent => "You",
                Sending::Failed => "You, not sent",
            };
            text.push_str(&format!("**{from}**\n\n{}\n\n", outgoing.text.trim()));
        }
        if text.is_empty() && self.messages.is_some() {
            text.push_str("Nobody has said anything here yet. Hold the button to talk.");
        }
    }

    fn write_proposal(&self, text: &mut String) {
        let Some(proposal) = &self.proposal else { return };
        text.push_str(&format!("# {}\n\n{}\n\n{}\n\n", proposal.title, proposal.summary.trim(), proposal.body.trim()));
        text.push_str(match (self.is_approved, proposal.status.as_str()) {
            (true, _) => "**You approved it.**",
            (false, IN_REVIEW) if proposal.needs_page => {
                "**Approve this one on werkbank's page: it touches who may reach what, or a secret.**"
            }
            (false, IN_REVIEW) => "**Hold the button to approve it with your PIN.**",
            (false, _) => "",
        });
    }

    /// What was said in the thread the page shows, oldest first, with what is still on its way there.
    pub(crate) fn sayings(&self) -> Vec<Saying<'_>> {
        let own = self.outgoing.iter().filter(|out| Some(&out.place) == self.page.as_ref()).map(|out| {
            let state = match out.sending {
                Sending::UnderWay => SayingState::UnderWay,
                Sending::Sent => SayingState::Sent,
                Sending::Failed => SayingState::Failed,
            };
            Saying { from: "", is_mine: true, text: &out.text, state }
        });
        let messages = self.messages.as_deref().unwrap_or_default();
        // Up to the last answer nobody asks any more what became of a message.
        let answered = messages.iter().rposition(|message| !message.is_mine).map_or(0, |at| at + 1);
        let told = messages.iter().enumerate().map(|(at, message)| {
            let state = match message.seq {
                _ if at < answered => SayingState::There,
                seq if seq <= self.progress.read => SayingState::Read,
                _ => SayingState::Sent,
            };
            Saying { from: &message.from, is_mine: message.is_mine, text: &message.text, state }
        });
        told.chain(own).collect()
    }

    /// True while Claude works on an answer in the thread the page shows.
    pub(crate) fn is_claude_working(&self) -> bool {
        self.progress.is_working && self.thread().is_some()
    }

    /// The proposal the page shows: its title, and its summary and body.
    pub(crate) fn proposal_words(&self) -> Option<(&str, String)> {
        let proposal = self.proposal.as_ref()?;
        Some((&proposal.title, format!("{}\n\n{}", proposal.summary.trim(), proposal.body.trim())))
    }

    /// True where the proposal waits for the owner, who may approve it on werkbank's page alone.
    pub(crate) fn needs_page(&self) -> bool {
        self.proposal.as_ref().is_some_and(|proposal| proposal.status == IN_REVIEW && proposal.needs_page)
    }

    /// The page's words, as a room of text lays them.
    pub(crate) fn page_text(&self) -> String {
        let mut text = String::new();
        if let Some(note) = &self.note {
            text.push_str(&format!("**{note}**\n\n"));
        }
        match &self.page {
            Some(page @ Place::Thread { .. }) => {
                let mut thread = String::new();
                self.write_thread(page, &mut thread);
                // The words of a thread stand at its foot, where the page is read.
                thread + &text
            }
            _ => {
                self.write_proposal(&mut text);
                text
            }
        }
    }

    /// Lets go of all of it, as the pairing goes.
    pub(crate) fn clear(&mut self) {
        *self = Book::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::desk::state::Look;

    const PROJECTS: &str = r#"{"projects":[{"id":"app-a","name":"Maple","waiting":{"reviews":1,"questions":2}},{"id":"app-b","name":"Birch","waiting":{"reviews":0,"questions":0}}]}"#;
    const BOARD: &str = r#"{"reviews":[{"id":72,"title":"A door for the device"}],"tickets":[{"proposal":70,"ticket":2,"title":"Draw the page","column":"claimed","blockers":[]}]}"#;
    const THREADS: &str = r#"{"threads":[{"id":3,"title":"Main","proposal":null,"seq":9},{"id":4,"title":"Colours","proposal":70,"seq":1}]}"#;
    const MESSAGES: &str = r#"{"messages":[{"seq":8,"from":"owner@example.org","mine":true,"text":"Is it done?","at":1},{"seq":9,"from":"Claude","mine":false,"text":"Yes, **all** of it.","at":2}]}"#;
    const PROPOSAL: &str = r#"{"id":72,"title":"A door for the device","summary":"What it is.","status":"review","revision":1,"body":"How it is done.","needsPage":false}"#;

    fn found(place: Place, answers: &[&str]) -> Found {
        let answers: Vec<Vec<u8>> = answers.iter().map(|answer| answer.as_bytes().to_vec()).collect();
        let mut found = Look { place, calls: Vec::new() }.read(&answers).unwrap();
        if let Content::Messages { is_whole, .. } = &mut found.content {
            *is_whole = true;
        }
        found
    }

    fn project() -> Book {
        let mut book = Book::default();
        assert!(book.take(found(Place::Projects, &[PROJECTS])));
        assert_eq!((book.entry_count(), book.waiting()), (2, Some(3)));
        assert_eq!(book.open(0), Some(false));
        assert!(!book.is_read() && book.entry_count() == 0);
        assert!(book.take(found(Place::Project("app-a".into()), &[BOARD, THREADS])));
        assert!(!book.take(found(Place::Project("app-a".into()), &[BOARD, THREADS])), "nothing new");
        assert!(!book.take(found(Place::Project("app-b".into()), &[BOARD, THREADS])), "another project's");
        book
    }

    #[test]
    fn lists() {
        let mut book = project();
        assert_eq!(book.entry(0), Some(Entry::Review { id: 72, title: "A door for the device" }));
        assert_eq!(book.entry(1), Some(Entry::Thread { title: "Main" }));
        assert!(matches!(book.entry(3), Some(Entry::Ticket { number: 2, .. })) && book.entry(4).is_none());
        let main = book.stands_for(1).unwrap();
        assert_eq!((book.find(&main), book.open(9)), (Some(1), None));
        assert_eq!(book.place(false), Place::Project("app-a".into()));
        assert_eq!((book.close_project(), book.close_project()), (Some(0), None));
        assert_eq!(book.place(false), Place::Projects);
    }

    #[test]
    fn lists_of_every_project() {
        let mut book = Book::default();
        assert!(!book.is_all_read());
        book.take(found(Place::Projects, &[PROJECTS]));
        assert!(book.take(found(Place::Project("app-a".into()), &[BOARD, THREADS])));
        assert!(!book.take(found(Place::Project("app-a".into()), &[BOARD, THREADS])), "nothing new");
        assert!(!book.is_all_read());
        book.take(found(Place::Project("app-b".into()), &[r#"{"reviews":[],"tickets":[]}"#, THREADS]));
        assert!(book.is_all_read());
        let titles: Vec<_> = book.threads().iter().map(|paper| (paper.project, paper.title)).collect();
        assert_eq!(titles, [("Maple", "Main"), ("Maple", "Colours"), ("Birch", "Main"), ("Birch", "Colours")]);
        let door = book.reviews()[0].place.clone();
        assert!(book.open_page(&door));
        assert_eq!((book.title(), book.page_project()), ("#72", Some("Maple")));
        book.take(found(door, &[PROPOSAL]));
        book.end_approving(Ok(()));
        assert!(book.reviews()[0].is_approved);
        assert!(!book.open_page(&Place::Thread { project: "gone".into(), thread: 3 }));
        book.take(found(Place::Project("app-a".into()), &[r#"{"reviews":[],"tickets":[]}"#, THREADS]));
        assert!(book.reviews().is_empty(), "werkbank tells it is off the list");
    }

    #[test]
    fn thread_page() {
        let mut book = project();
        assert_eq!((book.open(1), book.title(), book.is_page_read()), (Some(true), "Main", false));
        let thread = book.thread().unwrap();
        assert!(book.take(found(thread.clone(), &[MESSAGES])) && book.approvable().is_none());
        book.begin_saying(thread.clone(), "Good".into());
        let text = book.page_text();
        assert!(text.starts_with("**You**\n\nIs it done?") && text.ends_with("**You**\n\nGood\n\n"));
        book.end_saying(Err(Fault::Told("Claude is not set up here.".into())));
        let text = book.page_text();
        assert!(text.contains("**You, not sent**\n\nGood") && text.contains("Claude is not set up here."));
        book.begin_saying(thread.clone(), "Again".into());
        book.end_saying(Ok(()));
        assert!(book.page_text().contains("Again"));
        assert!(book.take(found(thread, &[MESSAGES])));
        assert!(!book.page_text().contains("Again"), "the look brings it from werkbank");
    }

    #[test]
    fn what_became_of_a_message() {
        let mut book = project();
        book.open(1);
        let thread = book.thread().unwrap();
        let states = |book: &Book| book.sayings().iter().map(|saying| saying.state).collect::<Vec<_>>();
        let answer = |claude: &str| {
            let own =
                r#"{"seq":10,"from":"me","mine":true,"text":"Go"},{"seq":11,"from":"me","mine":true,"text":"on"}"#;
            MESSAGES.replace("\"at\":2}]}", &format!("\"at\":2}},{own}]{claude}}}"))
        };
        book.take(found(thread.clone(), &[&answer("")]));
        let (there, sent, read) = (SayingState::There, SayingState::Sent, SayingState::Read);
        assert_eq!(states(&book), [there, there, sent, sent], "a werkbank that tells no more");
        book.take(found(thread.clone(), &[&answer(r#","claude":{"read":10,"working":false}"#)]));
        assert_eq!((states(&book), book.is_claude_working()), (alloc::vec![there, there, read, sent], false));
        let working = answer(r#","claude":{"read":11,"working":true}"#);
        assert!(book.take(found(thread.clone(), &[&working])));
        assert_eq!((states(&book), book.is_claude_working()), (alloc::vec![there, there, read, read], true));
        let mut news = found(thread, &[r#"{"messages":[],"claude":{"read":11,"working":false}}"#]);
        if let Content::Messages { is_whole, .. } = &mut news.content {
            *is_whole = false;
        }
        assert!(book.take(news.clone()) && !book.is_claude_working(), "told without a new message");
        assert!(!book.take(news));
        book.open(2);
        assert!(!book.is_claude_working(), "another thread's");
    }

    #[test]
    fn proposal_page() {
        let mut book = project();
        assert_eq!((book.open(0), book.thread()), (Some(true), None));
        assert!(book.approvable().is_none(), "what was not read is not approved");
        let place = book.place(true);
        assert!(book.take(found(place.clone(), &[PROPOSAL])));
        assert_eq!(book.approvable(), Some(("app-a".into(), 72, 1)));
        assert!(book.page_text().ends_with("with your PIN.**"));
        book.end_approving(Err(Fault::Told("Wrong PIN, 4 tries left.".into())));
        assert!(book.page_text().starts_with("**Wrong PIN, 4 tries left.**") && book.approvable().is_some());
        book.end_approving(Ok(()));
        assert!(book.is_approved() && book.approvable().is_none());
        for refused in [r#""needsPage":true"#, r#""other":1"#] {
            book.open(0);
            book.take(found(place.clone(), &[&PROPOSAL.replace(r#""needsPage":false"#, refused)]));
            assert!(book.approvable().is_none() && book.page_text().contains("on werkbank's page"));
        }
        book.clear();
        assert!(!book.is_read());
    }
}
