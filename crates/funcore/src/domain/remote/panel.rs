use super::Board;
use super::control::{Call, Dial, Knob, is_at_work, to_press, to_word};
use super::entity::{Change, Entities, Entity, to_words};
use super::plan::{Plan, Sheet, Spec, Tap};
use super::state::{Link, Order, Report};
use super::talk::Answer;
use alloc::string::String;
use alloc::vec::Vec;

/// What tells a tile's icon: the one the owner set, else its entity's kind.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Glyph {
    pub(crate) name: Option<String>,
    pub(crate) domain: String,
    pub(crate) class: String,
    pub(crate) is_on: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Tile {
    pub(crate) name: String,
    pub(crate) word: String,
    pub(crate) glyph: Glyph,
    pub(crate) is_on: bool,
    // How far its value is turned, in hundredths.
    pub(crate) level: Option<u8>,
    pub(crate) is_there: bool,
    // The heading it is the first to stand under.
    pub(crate) heading: Option<String>,
}

/// What a line of the screen shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Line {
    Tile(Tile),
    // Another view of the dashboard.
    View(String),
    // The dashboard, which a click chooses anew.
    Dashboard(String),
    Choice { title: String, is_chosen: bool },
}

// What a line stands for, which it is found by as others come and go around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Row {
    Tile(usize),
    View(usize),
    Dashboard,
    Choice(usize),
}

/// A view of the dashboard as a finger scrolls through it.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Room {
    pub(crate) sheet: usize,
    // Its name, where there is more than one.
    pub(crate) title: Option<String>,
    pub(crate) tiles: Vec<(Row, Tile, Option<Knob>)>,
}

/// What a click on a line comes to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Click {
    Nothing,
    // Other lines show now.
    Moved,
    // It is done once this is confirmed.
    Ask,
    // The wheel turns its value from now on.
    Turn,
    Order(Order),
}

// A value being turned, which its tile shows in place of what Home Assistant told.
struct Turn {
    entity: String,
    dial: Dial,
}

/// The dashboard on show, with its entities as they were told last.
#[derive(Default)]
pub(crate) struct Panel {
    boards: Option<Vec<Board>>,
    choice: Option<String>,
    plan: Option<Plan>,
    entities: Entities,
    sheet: usize,
    is_choosing: bool,
    rows: Vec<Row>,
    turn: Option<Turn>,
}

pub(crate) fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn dial_of(entity: &Entity, turn: Option<&Turn>) -> Option<Dial> {
    turn.filter(|turn| turn.entity == entity.id).map(|turn| turn.dial.clone()).or_else(|| Dial::of(entity))
}

impl Panel {
    fn shown_sheet(&self) -> Option<&Sheet> {
        self.plan.as_ref()?.sheets.get(self.sheet)
    }

    fn does_show(&self, spec: &Spec) -> bool {
        let state_of = |id: &str| self.entities.get(id).map(|entity| entity.state.clone());
        !spec.conditions.iter().any(|condition| condition.holds(&state_of) == Some(false))
    }

    fn tiles_of(&self, sheet: &Sheet) -> Vec<usize> {
        (0..sheet.tiles.len()).filter(|at| self.does_show(&sheet.tiles[*at])).collect()
    }

    fn lay(&mut self) {
        let boards = self.boards.as_deref().unwrap_or_default();
        self.rows = if self.is_choosing {
            (0..boards.len()).map(Row::Choice).collect()
        } else if let Some(plan) = &self.plan {
            let tiles = self.shown_sheet().into_iter().flat_map(|sheet| self.tiles_of(sheet)).map(Row::Tile);
            let is_other = |(at, sheet): &(usize, &Sheet)| *at != self.sheet && !sheet.is_sub;
            let views = plan.sheets.iter().enumerate().filter(is_other).map(|(at, _)| Row::View(at));
            tiles.chain(views).chain([Row::Dashboard]).collect()
        } else if self.choice.is_some() {
            Vec::from([Row::Dashboard])
        } else {
            Vec::new()
        };
    }

    /// Takes what the thread reports; how the conversation stands, where that is news, whether something asked was not done, and the answers to what was said.
    pub(crate) fn take(&mut self, report: Report) -> (Option<Link>, bool, Vec<Answer>) {
        let Report { boards, choice, plan, changes, link, is_refused, answers } = report;
        if let Some(choice) = choice {
            self.take_choice(choice);
        }
        if let Some(boards) = boards {
            self.take_boards(boards);
        }
        if let Some(plan) = plan {
            self.take_plan(plan);
        }
        if !changes.is_empty() {
            self.take_changes(changes);
        }
        (link, is_refused, answers)
    }

    // Takes the dashboards there are; none are chosen from until they are known.
    fn take_boards(&mut self, boards: Vec<Board>) {
        self.boards = Some(boards);
        self.is_choosing |= self.choice.is_none();
        self.lay();
    }

    // Takes the path of the dashboard shown from now on, none where none is chosen.
    fn take_choice(&mut self, choice: Option<String>) {
        if self.choice != choice {
            (self.plan, self.sheet, self.turn) = (None, 0, None);
            self.entities.clear();
        }
        self.is_choosing = choice.is_none() && self.boards.is_some();
        self.choice = choice;
        self.lay();
    }

    // Takes the chosen dashboard as it is set now; the view that showed stays where it is still there.
    fn take_plan(&mut self, plan: Plan) {
        if self.sheet >= plan.sheets.len() {
            self.sheet = 0;
        }
        self.plan = Some(plan);
        self.lay();
    }

    // Takes what Home Assistant told of the entities.
    fn take_changes(&mut self, changes: Vec<Change>) {
        changes.into_iter().for_each(|change| self.entities.take(change));
        self.lay();
    }

    pub(crate) const fn is_choosing(&self) -> bool {
        self.is_choosing
    }

    pub(crate) const fn has_plan(&self) -> bool {
        self.plan.is_some()
    }

    /// True where the view that shows has no tile.
    pub(crate) fn is_bare(&self) -> bool {
        !self.rows.iter().any(|row| matches!(row, Row::Tile(_)))
    }

    pub(crate) const fn line_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn anchor(&self, line: usize) -> Option<Row> {
        self.rows.get(line).copied()
    }

    pub(crate) fn find(&self, row: Row) -> Option<usize> {
        self.rows.iter().position(|known| *known == row)
    }

    /// The chosen dashboard's title, its path until that is known.
    pub(crate) fn title(&self) -> Option<&str> {
        let path = self.choice.as_deref()?;
        let board = self.boards.iter().flatten().find(|board| board.path == path);
        Some(board.map_or(path, |board| board.title.as_str()))
    }

    fn sheet_title(&self, at: usize) -> String {
        let sheet = self.plan.as_ref().and_then(|plan| plan.sheets.get(at));
        let words = sheet.and_then(|sheet| {
            sheet.title.clone().or_else(|| sheet.path.as_deref().map(|path| capitalized(&to_words(path))))
        });
        words.unwrap_or_else(|| alloc::format!("View {}", at + 1))
    }

    /// The title of the view that shows, where the dashboard has more than one.
    pub(crate) fn view_title(&self) -> Option<String> {
        self.plan
            .as_ref()
            .filter(|plan| plan.sheets.len() > 1 && !self.is_choosing)
            .map(|_| self.sheet_title(self.sheet))
    }

    // A sheet's tile, which stands behind the one `above`.
    fn tile(&self, sheet: &Sheet, at: usize, above: Option<usize>) -> Option<Tile> {
        let spec = sheet.tiles.get(at)?;
        let above = above.and_then(|above| sheet.tiles[above].heading);
        let heading = spec.heading.filter(|heading| above != Some(*heading)).map(|at| sheet.headings[at].clone());
        let id = spec.entity.as_deref().unwrap_or_default();
        let entity = self.entities.get(id);
        let turned = self.turn.as_ref().filter(|turn| turn.entity == id);
        let is_on = turned.map_or_else(|| entity.is_some_and(is_at_work), |turn| turn.dial.value > 0.0);
        let own_name = || entity.and_then(|entity| entity.text("friendly_name"));
        let from_id = || capitalized(&to_words(id.split('.').next_back().unwrap_or_default()));
        let glyph = Glyph {
            name: spec.icon.clone().or_else(|| entity.and_then(|entity| entity.text("icon"))),
            domain: id.split('.').next().unwrap_or_default().into(),
            class: entity.and_then(|entity| entity.text("device_class")).unwrap_or_default(),
            is_on,
        };
        let word = match turned {
            Some(turn) => turn.dial.to_word(),
            None => entity.map(to_word).unwrap_or_default(),
        };
        let does_level = is_on || turned.is_some();
        Some(Tile {
            name: spec.name.clone().or_else(own_name).unwrap_or_else(from_id),
            word: capitalized(&word),
            glyph,
            is_on,
            level: entity
                .filter(|_| does_level)
                .and_then(|entity| dial_of(entity, self.turn.as_ref()))
                .map(|dial| dial.to_level()),
            is_there: spec.entity.is_none() || entity.is_some_and(Entity::is_there),
            heading,
        })
    }

    pub(crate) fn line(&self, line: usize) -> Option<Line> {
        Some(match *self.rows.get(line)? {
            Row::Tile(at) => {
                let above = line.checked_sub(1).and_then(|above| match self.rows[above] {
                    Row::Tile(above) => Some(above),
                    _ => None,
                });
                Line::Tile(self.tile(self.shown_sheet()?, at, above)?)
            }
            Row::View(at) => Line::View(self.sheet_title(at)),
            Row::Dashboard => Line::Dashboard(self.title().unwrap_or_default().into()),
            Row::Choice(at) => {
                let board = self.boards.as_ref()?.get(at)?;
                Line::Choice { title: board.title.clone(), is_chosen: self.choice.as_ref() == Some(&board.path) }
            }
        })
    }

    fn show_sheet(&mut self, at: usize) -> Click {
        if at == self.sheet {
            return Click::Nothing;
        }
        (self.sheet, self.turn) = (at, None);
        self.lay();
        Click::Moved
    }

    /// Goes back from what a click led to: the dashboards to the one chosen, a view to the first; false where nothing did.
    pub(crate) fn back(&mut self) -> bool {
        if self.is_choosing && self.choice.is_some() {
            self.is_choosing = false;
            self.lay();
            return true;
        }
        self.has_plan() && !self.is_choosing && self.show_sheet(0) == Click::Moved
    }

    // A tile's own entity, or what a click on it comes to.
    fn click_tile(&mut self, at: usize, is_confirmed: bool) -> Click {
        let Some(spec) = self.shown_sheet().and_then(|sheet| sheet.tiles.get(at)) else {
            return Click::Nothing;
        };
        let entity = spec.entity.as_deref().and_then(|id| self.entities.get(id));
        let turn = if entity.is_some_and(|entity| Dial::of(entity).is_some()) { Click::Turn } else { Click::Nothing };
        let ask = |call: Call, is_asked: bool| {
            if (is_asked || spec.is_confirmed) && !is_confirmed { Click::Ask } else { Click::Order(Order::Call(call)) }
        };
        match &spec.tap {
            Tap::Nothing => Click::Nothing,
            Tap::Turn => turn,
            Tap::View(path) => {
                let sheets = self.plan.as_ref().map_or(&[][..], |plan| &plan.sheets);
                let is_path =
                    |(at, sheet): (usize, &Sheet)| sheet.path.as_ref() == Some(path) || path.parse() == Ok(at);
                match sheets.iter().enumerate().position(is_path) {
                    Some(at) => self.show_sheet(at),
                    None => Click::Nothing,
                }
            }
            Tap::Perform { domain, service, data, target } => {
                let (domain, service) = (domain.clone(), service.clone());
                ask(Call { domain, service, data: data.clone(), target: target.clone() }, false)
            }
            Tap::Default => match entity.and_then(to_press) {
                Some((call, is_asked)) => ask(call, is_asked),
                None => turn,
            },
        }
    }

    pub(crate) fn click(&mut self, line: usize, is_confirmed: bool) -> Click {
        match self.rows.get(line).copied() {
            None => Click::Nothing,
            Some(Row::Tile(at)) => self.click_tile(at, is_confirmed),
            Some(Row::View(at)) => self.show_sheet(at),
            Some(Row::Dashboard) if self.boards.is_none() => Click::Nothing,
            Some(Row::Dashboard) => {
                (self.is_choosing, self.turn) = (true, None);
                self.lay();
                Click::Moved
            }
            Some(Row::Choice(at)) => match self.boards.as_ref().and_then(|boards| boards.get(at)) {
                Some(board) => Click::Order(Order::Choose(board.path.clone())),
                None => Click::Nothing,
            },
        }
    }

    fn to_turn(&self, line: usize) -> Option<Turn> {
        let Row::Tile(at) = self.rows.get(line)? else {
            return None;
        };
        let entity = self.entities.get(self.shown_sheet()?.tiles.get(*at)?.entity.as_deref()?)?;
        Some(Turn { entity: entity.id.clone(), dial: dial_of(entity, self.turn.as_ref())? })
    }

    /// True for a line whose value can be turned.
    pub(crate) fn has_dial(&self, line: usize) -> bool {
        self.to_turn(line).is_some()
    }

    /// Begins a turn of the line's value; false where it has none.
    pub(crate) fn begin_turn(&mut self, line: usize) -> bool {
        let turn = self.to_turn(line);
        let has_begun = turn.is_some();
        self.turn = turn.or(self.turn.take());
        has_begun
    }

    /// Turns the value so many steps; none where it stands at that end.
    pub(crate) fn turn(&mut self, steps: i32) -> Option<Order> {
        let turn = self.turn.as_mut()?;
        turn.dial = turn.dial.turned(steps)?;
        let call = turn.dial.to_call(self.entities.get(&turn.entity)?);
        Some(Order::Set(turn.entity.clone(), call))
    }

    /// How the value of a row's tile is set by a finger; none where it has none.
    pub(crate) fn knob(&self, row: Row) -> Option<Knob> {
        Some(self.to_turn(self.find(row)?)?.dial.to_knob())
    }

    pub(crate) fn has_options(&self, row: Row) -> bool {
        matches!(self.knob(row), Some(Knob::Options(_)))
    }

    /// Sets the value of a row's tile to that share of its range; none where it stands there already.
    pub(crate) fn set_share(&mut self, row: Row, share: f32) -> Option<Order> {
        let line = self.find(row)?;
        self.set_dial(line, |dial| dial.at_share(share))
    }

    /// Sets a row's tile to one of its options.
    pub(crate) fn set_option(&mut self, row: Row, at: usize) -> Option<Order> {
        let line = self.find(row)?;
        self.set_dial(line, |dial| dial.at_option(at))
    }

    /// Turns the value of a row's tile so many steps; none where it stands at that end.
    pub(crate) fn step(&mut self, row: Row, steps: i32) -> Option<Order> {
        let line = self.find(row)?;
        self.set_dial(line, |dial| dial.turned(steps))
    }

    fn set_dial(&mut self, line: usize, set: impl FnOnce(&Dial) -> Option<Dial>) -> Option<Order> {
        if !self.begin_turn(line) {
            return None;
        }
        let turn = self.turn.as_mut()?;
        turn.dial = set(&turn.dial)?;
        let call = turn.dial.to_call(self.entities.get(&turn.entity)?);
        Some(Order::Set(turn.entity.clone(), call))
    }

    // The tiles of a view under its title, which goes with its first heading where it has one.
    fn room(&self, at: usize, does_name: bool) -> Option<Room> {
        let sheet = self.plan.as_ref()?.sheets.get(at)?;
        let mut above = None;
        let mut tiles = Vec::new();
        for spot in self.tiles_of(sheet) {
            let tile = self.tile(sheet, spot, above)?;
            let entity = sheet.tiles[spot].entity.as_deref().and_then(|id| self.entities.get(id));
            let knob = entity.and_then(|entity| dial_of(entity, self.turn.as_ref())).map(|dial| dial.to_knob());
            tiles.push((Row::Tile(spot), tile, knob));
            above = Some(spot);
        }
        Some(Room { sheet: at, title: does_name.then(|| self.sheet_title(at)), tiles })
    }

    /// What shows for the finger: the view a tile alone led to, else every view under the other.
    pub(crate) fn rooms(&self) -> Vec<Room> {
        if self.sub_title().is_some() { self.room(self.sheet, false).into_iter().collect() } else { self.main_rooms() }
    }

    pub(crate) fn main_rooms(&self) -> Vec<Room> {
        let sheets = self.plan.as_ref().map_or(&[][..], |plan| &plan.sheets);
        let views: Vec<usize> = (0..sheets.len()).filter(|at| !sheets[*at].is_sub).collect();
        let rooms = views.iter().filter_map(|at| self.room(*at, views.len() > 1));
        rooms.filter(|room| !room.tiles.is_empty()).collect()
    }

    /// Has the view of a tile a finger touches be the one its rows count in.
    pub(crate) fn stand_on(&mut self, sheet: usize) {
        if self.plan.as_ref().is_some_and(|plan| sheet < plan.sheets.len()) && sheet != self.sheet {
            self.sheet = sheet;
            self.lay();
        }
    }

    /// The title of the view that shows, where it is one a tile alone leads to.
    pub(crate) fn sub_title(&self) -> Option<String> {
        self.shown_sheet().filter(|sheet| sheet.is_sub).map(|_| self.sheet_title(self.sheet))
    }

    pub(crate) const fn sheet(&self) -> usize {
        self.sheet
    }

    /// The titles of the dashboards there are, each with whether it is the chosen one.
    pub(crate) fn board_titles(&self) -> Vec<(String, bool)> {
        let is_chosen = |board: &Board| self.choice.as_ref() == Some(&board.path);
        self.boards.iter().flatten().map(|board| (board.title.clone(), is_chosen(board))).collect()
    }

    pub(crate) fn choose_board(&self, at: usize) -> Option<Order> {
        self.boards.as_ref()?.get(at).map(|board| Order::Choose(board.path.clone()))
    }

    /// Lets go of the turned value: its tile tells again what Home Assistant does. True where there was one.
    pub(crate) fn end_turn(&mut self) -> bool {
        self.turn.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::entity::read_changes;
    use super::*;

    const CONFIG: &str = r#"{"views":[{"title":"Home","path":"home","cards":[
        {"type":"heading","heading":"Hall"},
        {"type":"tile","entity":"light.hall","name":"Lamp"},
        {"type":"tile","entity":"switch.fan","visibility":[{"condition":"state","entity":"light.hall","state":"on"}]},
        {"type":"tile","entity":"lock.door"},
        {"type":"button","name":"Films","tap_action":{"action":"navigate","navigation_path":"films"}}]},
        {"path":"films","subview":true,"cards":[{"type":"tile","entity":"climate.room"}]},
        {"path":"living_room","cards":[]}]}"#;
    const STATES: &str = r#"{"a":{
        "light.hall":{"s":"off","a":{"supported_color_modes":["brightness"],"friendly_name":"Hall lamp"}},
        "switch.fan":{"s":"on","a":{"friendly_name":"Fan"}},
        "lock.door":{"s":"locked","a":{}},
        "climate.room":{"s":"heat","a":{"temperature":20,"current_temperature":19}}}}"#;

    fn board(path: &str, title: &str) -> Board {
        Board { path: path.into(), title: title.into() }
    }

    fn panel() -> Panel {
        let mut panel = Panel::default();
        panel.take_choice(Some("r1-remote".into()));
        panel.take_boards(Vec::from([board("r1-remote", "Remote"), board("", "Overview")]));
        panel.take_plan(Plan::read(CONFIG));
        panel.take_changes(read_changes(STATES));
        panel
    }

    fn names(panel: &Panel) -> Vec<String> {
        let name = |line| match panel.line(line).unwrap() {
            Line::Tile(tile) => tile.name,
            Line::View(title) | Line::Dashboard(title) | Line::Choice { title, .. } => title,
        };
        (0..panel.line_count()).map(name).collect()
    }

    #[test]
    fn lines_follow_states() {
        let mut panel = panel();
        assert_eq!(names(&panel), ["Lamp", "Door", "Films", "Living room", "Remote"]);
        assert_eq!(panel.view_title().as_deref(), Some("Home"));
        let Some(Line::Tile(lamp)) = panel.line(0) else { panic!("a tile") };
        assert_eq!(
            (lamp.heading.as_deref(), lamp.word.as_str(), lamp.is_on, lamp.level),
            (Some("Hall"), "Off", false, None)
        );
        let door = panel.anchor(1).unwrap();
        panel.take_changes(read_changes(r#"{"c":{"light.hall":{"+":{"s":"on","a":{"brightness":255}}}}}"#));
        assert_eq!(names(&panel)[..3], ["Lamp", "Fan", "Door"], "what the condition hid shows");
        assert_eq!(panel.find(door), Some(2));
        let Some(Line::Tile(lamp)) = panel.line(0) else { panic!("a tile") };
        assert_eq!((lamp.word.as_str(), lamp.level, lamp.is_on), ("On, 100%", Some(100), true));
    }

    #[test]
    fn rooms_hold_every_view() {
        let mut panel = panel();
        let titles = |rooms: &[Room]| rooms.iter().map(|room| room.title.clone()).collect::<Vec<_>>();
        let rooms = panel.rooms();
        assert_eq!(
            titles(&rooms),
            [Some("Home".into())],
            "one with no tiles is left out, and so is one a tile leads to"
        );
        assert_eq!(
            rooms[0].tiles.iter().map(|tile| tile.1.name.as_str()).collect::<Vec<_>>(),
            ["Lamp", "Door", "Films"]
        );
        panel.stand_on(1);
        assert_eq!(panel.sub_title().as_deref(), Some("Films"));
        assert_eq!((panel.rooms()[0].tiles.len(), panel.main_rooms()), (1, rooms));
        panel.stand_on(9);
        assert_eq!(panel.sheet(), 1);
    }

    #[test]
    fn clicks() {
        let mut panel = panel();
        let Click::Order(Order::Call(call)) = panel.click(0, false) else { panic!("a lamp is switched") };
        assert_eq!(call.service, "turn_on");
        assert_eq!(panel.click(1, false), Click::Ask);
        assert!(matches!(panel.click(1, true), Click::Order(Order::Call(call)) if call.service == "unlock"));
        assert_eq!((panel.click(2, false), names(&panel)[0].as_str()), (Click::Moved, "Room"));
        assert_eq!(panel.click(0, false), Click::Turn, "what cannot be switched is turned");
        assert!(panel.back() && !panel.back());
        assert_eq!(panel.click(4, false), Click::Moved);
        assert_eq!(names(&panel), ["Remote", "Overview"]);
        assert_eq!(panel.click(1, false), Click::Order(Order::Choose(String::new())));
        assert!(panel.back() && names(&panel).len() == 5);
    }

    #[test]
    fn turns() {
        let mut panel = panel();
        assert!(!panel.begin_turn(1), "a lock has no value");
        assert!(panel.begin_turn(0));
        assert_eq!(panel.turn(-1), None);
        for _ in 0..3 {
            assert!(matches!(panel.turn(1), Some(Order::Set(id, _)) if id == "light.hall"));
        }
        let Some(Line::Tile(lamp)) = panel.line(0) else { panic!("a tile") };
        assert_eq!(
            (lamp.word.as_str(), lamp.level, lamp.is_on),
            ("15%", Some(15), true),
            "told before the lamp answers"
        );
        assert!(panel.end_turn() && !panel.end_turn());
        assert!(matches!(panel.line(0), Some(Line::Tile(lamp)) if lamp.word == "Off"));
    }

    #[test]
    fn nothing_chosen() {
        let mut panel = Panel::default();
        assert!(panel.is_bare() && panel.line_count() == 0);
        panel.take_boards(Vec::from([board("one", "One")]));
        assert!(panel.is_choosing() && !panel.back(), "until one is chosen there is nothing to go back to");
        panel.take_choice(Some("one".into()));
        assert_eq!(names(&panel), ["One"], "its line stands while it is on its way");
    }
}
