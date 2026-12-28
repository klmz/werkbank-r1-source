use super::control::Call;
use super::entity::{Change, read_changes};
use super::plan::Plan;
use super::{Board, is_for_device};
use crate::base::json::{escape, items, text_at, unescape, value_at};
use crate::domain::house::Fault;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

// How long Home Assistant may be silent before it is asked whether it is there, and how long it then has to answer.
const PING_AFTER_MS: u64 = 25_000;
const SILENT_AFTER_MS: u64 = 40_000;
const OVERVIEW: &str = "Overview";
// The path newer versions list the dashboard Home Assistant opens on by.
const OVERVIEW_PATH: &str = "lovelace";
// How long Home Assistant's assistant may take over what was said, in seconds.
const RUN_S: u32 = 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ask {
    Boards,
    Config,
    Entities,
    Call,
    Pipelines,
    Run,
}

/// What Home Assistant's assistant answered to what was said; nothing where it was not reached.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Answer {
    pub(crate) words: String,
    pub(crate) is_done: bool,
}

// The assistants Home Assistant has, as far as they are known.
enum Pipeline {
    Unknown,
    Asked,
    // The one made for the device; none for the one Home Assistant prefers.
    Known(Option<String>),
}

/// What a conversation brought since this was last taken.
#[derive(Default)]
pub(super) struct News {
    pub(super) boards: Option<Vec<Board>>,
    // The dashboard made for the device, where none was chosen.
    pub(super) choice: Option<String>,
    pub(super) plan: Option<Plan>,
    pub(super) changes: Vec<Change>,
    pub(super) is_live: bool,
    pub(super) is_refused: bool,
    pub(super) answers: Vec<Answer>,
}

/// A conversation with Home Assistant over its WebSocket: the dashboards, the chosen one as it is set, its entities as they change, and the calls the owner makes.
pub struct Talk {
    token: String,
    choice: Option<String>,
    is_let_in: bool,
    number: u32,
    asked: Vec<(u32, Ask)>,
    frames: Vec<String>,
    entities: Vec<String>,
    // The number the entities' events come under.
    watch: Option<u32>,
    heard_ms: u64,
    is_pinged: bool,
    pipeline: Pipeline,
    // What was said and waits for the pipeline to be known or for the answer before it.
    said: VecDeque<String>,
    // The number of what the assistant works on.
    run: Option<u32>,
    // What the assistant calls the talk so far, so that "and the other one" is understood.
    thread: Option<String>,
    news: News,
}

// The token is told by no log.
impl core::fmt::Debug for Talk {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Talk({:?})", self.choice)
    }
}

// The text at a path as it is read, empty where there is none.
fn told(text: &str, path: &[&str]) -> String {
    text_at(text, path).map(unescape).unwrap_or_default()
}

impl Talk {
    pub(super) const fn new(token: String, choice: Option<String>, now_ms: u64) -> Talk {
        Talk {
            token,
            choice,
            is_let_in: false,
            number: 0,
            asked: Vec::new(),
            frames: Vec::new(),
            entities: Vec::new(),
            watch: None,
            heard_ms: now_ms,
            is_pinged: false,
            pipeline: Pipeline::Unknown,
            said: VecDeque::new(),
            run: None,
            thread: None,
            news: News {
                boards: None,
                choice: None,
                plan: None,
                changes: Vec::new(),
                is_live: false,
                is_refused: false,
                answers: Vec::new(),
            },
        }
    }

    // Sends a message of that type with more members, each after a comma.
    fn send(&mut self, kind: &str, more: &str) -> u32 {
        self.number += 1;
        self.frames.push(format!(r#"{{"id":{},"type":"{kind}"{more}}}"#, self.number));
        self.number
    }

    fn ask(&mut self, ask: Ask, kind: &str, more: &str) {
        let number = self.send(kind, more);
        self.asked.push((number, ask));
    }

    fn ask_config(&mut self) {
        let Some(path) = &self.choice else {
            return;
        };
        let more = if path.is_empty() { String::new() } else { format!(r#","url_path":"{}""#, escape(path)) };
        // An answer to an earlier ask would be of the dashboard as it was.
        self.asked.retain(|asked| asked.1 != Ask::Config);
        self.ask(Ask::Config, "lovelace/config", &more);
    }

    fn enter(&mut self) {
        self.is_let_in = true;
        self.ask(Ask::Boards, "lovelace/dashboards/list", "");
        self.send("subscribe_events", r#","event_type":"lovelace_updated""#);
        self.ask_config();
    }

    fn take_boards(&mut self, answer: &str) {
        let board = |item: &str| {
            let path = unescape(text_at(item, &["url_path"])?);
            let title = text_at(item, &["title"]).map_or_else(|| path.clone(), unescape);
            Some(Board { path, title })
        };
        let mut boards: Vec<Board> = items(answer, &["result"]).filter_map(board).collect();
        if !boards.iter().any(|board| board.path == OVERVIEW_PATH) {
            boards.push(Board { path: String::new(), title: OVERVIEW.into() });
        }
        if self.choice.is_none()
            && let Some(board) = boards.iter().find(|board| board.is_for_device())
        {
            self.news.choice = Some(board.path.clone());
            self.choice.clone_from(&self.news.choice);
            self.ask_config();
        }
        self.news.boards = Some(boards);
    }

    // Asks for the states of the dashboard's entities, where they are others than those asked for.
    fn watch(&mut self, entities: Vec<String>) {
        if self.watch.is_some() && self.entities == entities {
            return;
        }
        if let Some(watch) = self.watch.take() {
            self.send("unsubscribe_events", &format!(r#","subscription":{watch}"#));
        }
        if entities.is_empty() {
            // Asked for none, Home Assistant would tell of all.
            self.news.is_live = true;
        } else {
            let list: Vec<String> = entities.iter().map(|id| format!("\"{id}\"")).collect();
            self.ask(Ask::Entities, "subscribe_entities", &format!(r#","entity_ids":[{}]"#, list.join(",")));
            self.watch = Some(self.number);
        }
        self.entities = entities;
    }

    fn take_result(&mut self, number: u32, text: &str) {
        let Some(at) = self.asked.iter().position(|asked| asked.0 == number) else {
            return;
        };
        let (_, ask) = self.asked.remove(at);
        let is_done = value_at(text, &["success"]) == Some("true");
        match ask {
            Ask::Boards => self.take_boards(text),
            Ask::Config => {
                // One that is not there, or that Home Assistant makes up as it shows it, has nothing to show here.
                let plan = value_at(text, &["result"]).filter(|_| is_done).map(Plan::read).unwrap_or_default();
                self.watch(plan.entities());
                self.news.plan = Some(plan);
            }
            Ask::Entities | Ask::Call => self.news.is_refused |= !is_done,
            Ask::Pipelines => {
                let mut pipelines = items(text, &["result", "pipelines"]);
                let own =
                    pipelines.find(|item| text_at(item, &["name"]).is_some_and(|name| is_for_device(&unescape(name))));
                self.pipeline = Pipeline::Known(own.and_then(|item| text_at(item, &["id"])).map(unescape));
                self.run_next();
            }
            Ask::Run if !is_done => self.end_run(Answer { words: told(text, &["error", "message"]), is_done: false }),
            Ask::Run => {}
        }
    }

    fn take_event(&mut self, number: u32, text: &str) {
        let Some(event) = value_at(text, &["event"]) else {
            return;
        };
        if self.run == Some(number) {
            self.take_run(event);
        } else if self.watch == Some(number) {
            self.news.changes.extend(read_changes(event));
            self.news.is_live = true;
        } else if text_at(event, &["event_type"]) == Some("lovelace_updated") {
            let path = text_at(event, &["data", "url_path"]).map(unescape).unwrap_or_default();
            if self.choice.as_ref().is_some_and(|choice| *choice == path || choice == OVERVIEW_PATH && path.is_empty())
            {
                self.ask_config();
            }
            self.ask(Ask::Boards, "lovelace/dashboards/list", "");
        }
    }

    // Takes a step of the assistant's.
    fn take_run(&mut self, event: &str) {
        match text_at(event, &["type"]).unwrap_or_default() {
            "intent-end" => {
                let output = ["data", "intent_output"];
                let at = |path: &[&str]| told(event, &[&output, path].concat());
                self.thread = Some(at(&["conversation_id"])).filter(|thread| !thread.is_empty());
                let words = at(&["response", "speech", "plain", "speech"]);
                self.end_run(Answer { words, is_done: at(&["response", "response_type"]) != "error" });
            }
            "error" => self.end_run(Answer { words: told(event, &["data", "message"]), is_done: false }),
            "run-end" => self.end_run(Answer::default()),
            _ => {}
        }
    }

    fn end_run(&mut self, answer: Answer) {
        self.run = None;
        self.news.answers.push(answer);
        self.run_next();
    }

    // Has the assistant do the next of what was said, one after another, as each may hang on the one before.
    fn run_next(&mut self) {
        if self.run.is_some() || self.said.is_empty() {
            return;
        }
        let Pipeline::Known(own) = &self.pipeline else {
            if matches!(self.pipeline, Pipeline::Unknown) {
                self.pipeline = Pipeline::Asked;
                self.ask(Ask::Pipelines, "assist_pipeline/pipeline/list", "");
            }
            return;
        };
        let Some(words) = self.said.pop_front() else { return };
        let member = |name: &str, value: &Option<String>| {
            value.as_ref().map(|value| format!(r#","{name}":"{}""#, escape(value))).unwrap_or_default()
        };
        let more = format!(
            r#","start_stage":"intent","end_stage":"intent","input":{{"text":"{}"}},"timeout":{RUN_S}{}{}"#,
            escape(&words),
            member("pipeline", own),
            member("conversation_id", &self.thread)
        );
        self.ask(Ask::Run, "assist_pipeline/run", &more);
        self.run = Some(self.number);
    }

    /// Has Home Assistant's assistant do what the words ask.
    pub(super) fn say(&mut self, words: String) {
        self.said.push_back(words);
        self.run_next();
    }

    /// Takes a message of Home Assistant's; a fault where it does not let the device in.
    pub fn take(&mut self, text: &str, now_ms: u64) -> Result<(), Fault> {
        (self.heard_ms, self.is_pinged) = (now_ms, false);
        let number = value_at(text, &["id"]).and_then(|id| id.parse().ok()).unwrap_or(0);
        match text_at(text, &["type"]).unwrap_or_default() {
            "auth_required" => {
                self.frames.push(format!(r#"{{"type":"auth","access_token":"{}"}}"#, escape(&self.token)));
            }
            "auth_ok" => self.enter(),
            "auth_invalid" => return Err(Fault::Refused),
            "result" => self.take_result(number, text),
            "event" => self.take_event(number, text),
            _ => {}
        }
        Ok(())
    }

    pub(super) fn choose(&mut self, path: &str) {
        self.choice = Some(path.to_string());
        if self.is_let_in {
            // The same entities are told anew, as the screen let go of theirs.
            if let Some(watch) = self.watch.take() {
                self.send("unsubscribe_events", &format!(r#","subscription":{watch}"#));
            }
            self.ask_config();
        }
    }

    pub(super) const fn is_let_in(&self) -> bool {
        self.is_let_in
    }

    pub(super) fn call(&mut self, call: &Call) {
        self.number += 1;
        self.frames.push(call.to_frame(self.number));
        self.asked.push((self.number, Ask::Call));
    }

    /// Moves time on: a silent Home Assistant is asked whether it is there; a fault where it does not answer.
    pub(super) fn tick(&mut self, now_ms: u64) -> Result<u64, Fault> {
        let silent_ms = now_ms.saturating_sub(self.heard_ms);
        if silent_ms >= SILENT_AFTER_MS {
            return Err(Fault::NoAnswer);
        }
        if silent_ms >= PING_AFTER_MS && self.is_let_in && !self.is_pinged {
            self.is_pinged = true;
            self.send("ping", "");
        }
        let due_ms = if self.is_pinged || !self.is_let_in { SILENT_AFTER_MS } else { PING_AFTER_MS };
        Ok(due_ms - silent_ms.min(due_ms - 1))
    }

    /// The messages to be sent, in their order.
    pub fn take_frames(&mut self) -> Vec<String> {
        core::mem::take(&mut self.frames)
    }

    pub(super) fn take_news(&mut self) -> News {
        core::mem::take(&mut self.news)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::domain::remote) const BOARDS: &str = r#"{"id":1,"type":"result","success":true,"result":[{"id":"x","url_path":"dashboard-cast","title":"Cast"},{"id":"y","url_path":"r1-remote","title":"Remote"}]}"#;
    const CONFIG: &str = r#""success":true,"result":{"views":[{"cards":[{"type":"tile","entity":"light.hall"}]}]}}"#;

    fn talk(choice: Option<&str>) -> Talk {
        let mut talk = Talk::new("secret".into(), choice.map(String::from), 0);
        talk.take(r#"{"type":"auth_required","ha_version":"2026.12.1"}"#, 0).unwrap();
        assert_eq!(talk.take_frames(), [r#"{"type":"auth","access_token":"secret"}"#]);
        talk.take(r#"{"type":"auth_ok"}"#, 0).unwrap();
        talk
    }

    // Answers the last ask for a config, and gives the messages that follow it.
    fn answer_config(talk: &mut Talk, rest: &str) -> Vec<String> {
        let number = talk.asked.iter().find(|asked| asked.1 == Ask::Config).unwrap().0;
        talk.take(&format!(r#"{{"id":{number},"type":"result",{rest}"#), 0).unwrap();
        talk.take_frames()
    }

    #[test]
    fn dashboard_for_the_device_is_found_and_followed() {
        let mut talk = talk(None);
        let frames = talk.take_frames();
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert!(frames[0].contains("lovelace/dashboards/list") && frames[1].contains("lovelace_updated"));
        talk.take(BOARDS, 0).unwrap();
        let news = talk.take_news();
        assert_eq!((news.boards.unwrap().len(), news.choice.as_deref()), (3, Some("r1-remote")));
        assert_eq!(talk.take_frames(), [r#"{"id":3,"type":"lovelace/config","url_path":"r1-remote"}"#]);
        assert_eq!(
            answer_config(&mut talk, CONFIG),
            [r#"{"id":4,"type":"subscribe_entities","entity_ids":["light.hall"]}"#]
        );
        assert!(talk.take_news().plan.is_some());
        talk.take(r#"{"id":4,"type":"result","success":true,"result":null}"#, 0).unwrap();
        talk.take(r#"{"id":4,"type":"event","event":{"a":{"light.hall":{"s":"on","a":{}}}}}"#, 0).unwrap();
        let news = talk.take_news();
        assert!(news.is_live && news.changes.len() == 1 && !news.is_refused);
        talk.take(
            r#"{"id":2,"type":"event","event":{"event_type":"lovelace_updated","data":{"url_path":"r1-remote"}}}"#,
            0,
        )
        .unwrap();
        assert!(talk.take_frames()[0].contains("lovelace/config"), "changed there, it is read anew");
        assert!(answer_config(&mut talk, CONFIG).is_empty(), "the same entities are asked for once");
        let more = CONFIG.replace("light.hall", "light.back");
        talk.ask_config();
        talk.take_frames();
        let frames = answer_config(&mut talk, &more);
        assert!(frames[0].contains(r#""subscription":4"#) && frames[1].contains("light.back"), "{frames:?}");
    }

    #[test]
    fn nothing_there() {
        let mut talk = talk(Some(""));
        assert!(talk.take_frames()[2].ends_with(r#""type":"lovelace/config"}"#), "the overview has no path");
        assert!(answer_config(&mut talk, r#""success":false,"error":{"code":"config_not_found"}}"#).is_empty());
        let news = talk.take_news();
        assert_eq!((news.plan, news.is_live), (Some(Plan::default()), true));
    }

    #[test]
    fn faults() {
        let mut refused = Talk::new("secret".into(), None, 0);
        assert_eq!(refused.take(r#"{"type":"auth_invalid","message":"no"}"#, 0), Err(Fault::Refused));
        assert!(!format!("{refused:?}").contains("secret"));
        let mut talk = talk(None);
        talk.take_frames();
        assert_eq!((talk.tick(1_000), talk.take_frames().len()), (Ok(24_000), 0));
        assert_eq!((talk.tick(25_000), talk.take_frames().len()), (Ok(15_000), 1));
        assert_eq!((talk.tick(26_000), talk.take_frames().len()), (Ok(14_000), 0), "asked once");
        assert_eq!(talk.tick(40_000), Err(Fault::NoAnswer));
        talk.take(r#"{"id":3,"type":"pong"}"#, 40_000).unwrap();
        assert_eq!(talk.tick(41_000), Ok(24_000));
    }

    #[test]
    fn calls_answered() {
        let mut talk = talk(None);
        talk.take_frames();
        let data = Some(String::from("{}"));
        talk.call(&Call { domain: "light".into(), service: "toggle".into(), data, target: None });
        assert!(talk.take_frames()[0].starts_with(r#"{"id":3,"type":"call_service""#));
        talk.take(r#"{"id":3,"type":"result","success":false,"error":{"code":"not_found"}}"#, 0).unwrap();
        assert!(talk.take_news().is_refused && !talk.take_news().is_refused);
    }

    const DONE: &str = r#""type":"event","event":{"type":"intent-end","data":{"intent_output":{"response":{"speech":{"plain":{"speech":"The \"lamp\" is on."}},"response_type":"action_done"},"conversation_id":"c1"}}}}"#;

    #[test]
    fn what_is_said_is_done_by_the_devices_own_assistant() {
        let mut talk = talk(None);
        talk.take_frames();
        talk.say("lamp \"on\"".into());
        talk.say("and off".into());
        assert_eq!(talk.take_frames(), [r#"{"id":3,"type":"assist_pipeline/pipeline/list"}"#], "asked once");
        let list = r#"{"id":3,"type":"result","success":true,"result":{"pipelines":[{"id":"p0","name":"Home"},{"id":"p1","name":"R1"}],"preferred_pipeline":"p0"}}"#;
        talk.take(list, 0).unwrap();
        assert_eq!(
            talk.take_frames(),
            [
                r#"{"id":4,"type":"assist_pipeline/run","start_stage":"intent","end_stage":"intent","input":{"text":"lamp \"on\""},"timeout":30,"pipeline":"p1"}"#
            ]
        );
        talk.take(r#"{"id":4,"type":"result","success":true,"result":null}"#, 0).unwrap();
        talk.take(r#"{"id":4,"type":"event","event":{"type":"intent-start","data":{}}}"#, 0).unwrap();
        assert!(talk.take_news().answers.is_empty() && talk.take_frames().is_empty(), "one after another");
        talk.take(&format!(r#"{{"id":4,{DONE}"#), 0).unwrap();
        assert_eq!(talk.take_news().answers, [Answer { words: r#"The "lamp" is on."#.into(), is_done: true }]);
        let frames = talk.take_frames();
        assert!(frames[0].contains("and off") && frames[0].contains(r#""conversation_id":"c1""#), "{frames:?}");
        talk.take(r#"{"id":4,"type":"event","event":{"type":"run-end","data":null}}"#, 0).unwrap();
        assert!(talk.take_news().answers.is_empty(), "the end of one answered already");
        talk.take(
            r#"{"id":5,"type":"event","event":{"type":"error","data":{"code":"timeout","message":"Too slow"}}}"#,
            0,
        )
        .unwrap();
        assert_eq!(talk.take_news().answers, [Answer { words: "Too slow".into(), is_done: false }]);
    }

    #[test]
    fn without_an_assistant_of_its_own() {
        let mut talk = talk(None);
        talk.take_frames();
        talk.say("lamp on".into());
        talk.take(r#"{"id":3,"type":"result","success":false,"error":{"code":"unknown_command"}}"#, 0).unwrap();
        assert!(!talk.take_frames()[1].contains(r#""pipeline":"#), "Home Assistant's preferred one does it");
        talk.take(r#"{"id":4,"type":"result","success":false,"error":{"code":"x","message":"No"}}"#, 0).unwrap();
        assert_eq!(talk.take_news().answers, [Answer { words: "No".into(), is_done: false }]);
    }
}
