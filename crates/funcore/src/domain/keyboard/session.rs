use super::{BOND_FILE, LAYOUT_FILE, NAME, Order, PROGRAMS_FILE, Programs, Stage, Standing};
use crate::base::time::NANOS_PER_SECOND;
use crate::hw::bluetooth::att::{HID_SERVICE, Table};
use crate::hw::bluetooth::hci::{self, ADDRESS_BYTES, NEW_CONTROLLER, Packets};
use crate::hw::bluetooth::keys::{self, Layout, RELEASED};
use crate::hw::bluetooth::mgmt::{self, Bond, Command, Event, KEYBOARD};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

const MS: u64 = 1_000_000;
/// How long every computer may pair once that is asked.
const PAIRING_NS: u64 = 120 * NANOS_PER_SECOND;
const ANSWER_NS: u64 = 2 * NANOS_PER_SECOND;
const START_NS: u64 = 15 * NANOS_PER_SECOND;
// How long a key is down as part of a text, and pressed by itself, long enough for a game that looks at its keys once a frame.
const STROKE_NS: u64 = 8 * MS;
const PRESS_NS: u64 = 60 * MS;
// How long a program gets to do what such a key asks before the next one or the words.
const REST_NS: u64 = 100 * MS;
const FULL_NS: u64 = 10 * MS;
// How often the connection's security is looked at until the computer takes what is typed.
const LOOK_NS: u64 = 250 * MS;
// The kernel's own packets on the virtual controller's node.
const VENDOR: u8 = 0xFF;
// How long the chip may keep a report before the next one goes all the same.
const STALL_NS: u64 = 5 * NANOS_PER_SECOND;
// How long a computer that connected must have asked nothing before it takes keys: until then it drops them.
const SETTLE_NS: u64 = 700 * MS;
// How long the rest of a text waits for a computer whose connection broke in the middle of it.
const RESUME_NS: u64 = 10 * NANOS_PER_SECOND;
// A pairing with all that the computer reads first takes some hundred packets.
const TRACES: u32 = 200;

/// What the thread reads from and writes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Port {
    // The Bluetooth chip.
    Chip,
    // The kernel's side of the virtual controller.
    Host,
    // The kernel's management of Bluetooth.
    Manager,
    // The connected computer.
    Computer,
}

impl Port {
    /// Every port, each in the place of its token.
    pub const ALL: [Port; 4] = [Port::Chip, Port::Host, Port::Manager, Port::Computer];

    /// The number the thread waits on the port by.
    pub const fn to_token(self) -> u64 {
        self as u64
    }
}

/// What the main loop wishes, as the thread takes it.
pub struct Wish {
    pub(super) is_wanted: bool,
    pub(super) is_closed: bool,
    pub(super) orders: Vec<Order>,
}

/// What the thread does next.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    // Every port but the computer's, the chip powered up.
    Open,
    Write(Port, Vec<u8>),
    // Ends the computer's port.
    HangUp,
    Close,
    // A file's new text, none to remove it.
    Keep(&'static str, Option<String>),
    Log(String),
    Wait(Option<Duration>),
    End,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Off,
    Opening,
    // The chip is told its address.
    Naming(u64),
    // The kernel gets to know the controller.
    Adding(u64),
    Running(u16),
    // The controller's power goes, which ends the connection in good order.
    Ending(u16, u64),
    Failed,
}

// The connected computer: its address, and whether it is the one the keyboard is paired with.
struct Computer {
    address: Vec<u8>,
    is_known: bool,
}

/// What the thread does and in which order, from the chip's power to the keys.
pub struct Session {
    phase: Phase,
    is_wanted: bool,
    is_closed: bool,
    bond: Bond,
    layout: Layout,
    programs: Programs,
    steps: VecDeque<Step>,
    packets: Packets,
    // The last command the kernel gave the chip, and the last one the chip answered.
    told: Option<u16>,
    answered: Option<u16>,
    // How many more packets of a connection the log tells of.
    traces: u32,
    // The chip's number for the newest connection, while it lasts, and how many packets the chip still has to send there.
    connection: Option<u16>,
    unsent: u32,
    commands: VecDeque<Command>,
    // The command under way, until when it is waited for.
    asked: Option<(Command, u64)>,
    // Whether the keyboard shows to every computer, once it shows.
    shown: Option<bool>,
    pairing_until: Option<u64>,
    computer: Option<Computer>,
    // The connection's attributes and security, once its port is there.
    table: Option<(Table, u8)>,
    // Since when that takes keys or was last asked something, and whether the computer is done asking.
    asked_ns: Option<u64>,
    is_settled: bool,
    strokes: VecDeque<(keys::Report, u64)>,
    // The last one handed over, until the next is due.
    last: Option<(keys::Report, u64)>,
    due_ns: u64,
    sent_ns: u64,
    // Until when what is left to type waits for the computer.
    resume_until_ns: Option<u64>,
    // Where a text is being typed: since when, and by how many reports so far.
    typing: Option<(u64, u32)>,
}

const fn to_layout_text(layout: Layout) -> &'static str {
    match layout {
        Layout::Us => "us",
        Layout::UsInternational => "us-international",
    }
}

fn wait_until(until_ns: u64, now_ns: u64) -> Duration {
    Duration::from_nanos(until_ns.saturating_sub(now_ns))
}

impl Session {
    /// The session with what its files keep.
    pub fn new(bond: &str, layout: &str, programs: &str) -> Session {
        let is_international = layout.trim() == to_layout_text(Layout::UsInternational);
        Session {
            phase: Phase::Off,
            is_wanted: false,
            is_closed: false,
            bond: Bond::parse(bond),
            layout: if is_international { Layout::UsInternational } else { Layout::Us },
            programs: Programs::parse(programs),
            steps: VecDeque::new(),
            packets: Packets::default(),
            told: None,
            answered: None,
            traces: 0,
            connection: None,
            unsent: 0,
            commands: VecDeque::new(),
            asked: None,
            shown: None,
            pairing_until: None,
            computer: None,
            table: None,
            asked_ns: None,
            is_settled: false,
            strokes: VecDeque::new(),
            last: None,
            due_ns: 0,
            sent_ns: 0,
            resume_until_ns: None,
            typing: None,
        }
    }

    fn log(&mut self, text: String) {
        self.steps.push_back(Step::Log(format!("keyboard: {text}")));
    }

    // Tells the log of a connection's packets until the computer takes keys, so that it shows how far a pairing came and nothing of what is typed.
    fn trace(&mut self, way: &str, packet: &[u8]) {
        if self.traces > 0
            && !self.is_ready()
            && let Some(text) = hci::trace(packet)
        {
            self.traces -= 1;
            self.log(format!("{way} the chip: {text}"));
        }
    }

    /// Takes what the main loop wishes.
    pub fn take_wish(&mut self, wish: Wish, now_ns: u64) {
        if !wish.is_wanted {
            self.pairing_until = None;
        }
        if self.phase == Phase::Failed && !wish.is_wanted {
            self.phase = Phase::Off;
        }
        (self.is_wanted, self.is_closed) = (wish.is_wanted, wish.is_closed);
        for order in wish.orders {
            self.take_order(order, now_ns);
        }
    }

    fn take_order(&mut self, order: Order, now_ns: u64) {
        match order {
            Order::Retry if self.phase == Phase::Failed => self.phase = Phase::Off,
            Order::Retry => {}
            Order::Pair => {
                if self.phase == Phase::Failed {
                    self.phase = Phase::Off;
                }
                self.pairing_until = self.is_wanted.then_some(now_ns + PAIRING_NS);
            }
            Order::Forget => {
                (self.bond, self.pairing_until) = (Bond::default(), None);
                self.steps.push_back(Step::Keep(BOND_FILE, None));
                self.log("the computer it was paired with is forgotten".into());
            }
            Order::Layout(layout) => {
                self.layout = layout;
                self.steps.push_back(Step::Keep(LAYOUT_FILE, Some(to_layout_text(layout).into())));
            }
            Order::Programs(programs) => {
                self.steps.push_back(Step::Keep(PROGRAMS_FILE, Some(programs.to_text())));
                self.programs = programs;
            }
            // What nobody takes is not typed later, into whatever shows then.
            Order::Press(_) | Order::Type(_) if !self.is_ready() => {}
            Order::Press(chord) => {
                let reports = keys::press(chord);
                let release = (!reports.is_empty()).then_some((RELEASED, REST_NS));
                self.strokes.extend(reports.into_iter().map(|report| (report, PRESS_NS)).chain(release));
            }
            Order::Type(text) => {
                let reports = keys::type_text(&text, self.layout);
                self.log(format!("types {} characters", text.chars().count()));
                self.typing = self.typing.or(Some((now_ns, 0)));
                self.strokes.extend(reports.into_iter().map(|report| (report, STROKE_NS)));
            }
        }
    }

    // Whether the chip is to be on: without a computer to wait for or to pair with there is nothing to do.
    fn is_due(&self) -> bool {
        self.is_wanted && !self.is_closed && (self.pairing_until.is_some() || !self.bond.is_none())
    }

    fn is_ready(&self) -> bool {
        self.is_settled && self.is_open()
    }

    // Lets a computer that takes keys settle first.
    fn settle(&mut self, now_ns: u64) {
        if self.is_settled || !self.is_open() {
            return;
        }
        self.is_settled = now_ns >= *self.asked_ns.get_or_insert(now_ns) + SETTLE_NS;
    }

    fn is_open(&self) -> bool {
        let is_known = self.computer.as_ref().is_some_and(|computer| computer.is_known);
        is_known && self.table.as_ref().is_some_and(|(table, level)| table.takes_reports(*level))
    }

    /// True while the chip is on, or about to be.
    pub fn is_on(&self) -> bool {
        !matches!(self.phase, Phase::Off | Phase::Failed) || self.is_due() && self.phase == Phase::Off
    }

    /// How the keyboard stands, for the main loop.
    pub fn standing(&self) -> Standing {
        let stage = match self.phase {
            Phase::Failed => Stage::Failed,
            Phase::Off if self.is_due() => Stage::Starting,
            Phase::Off | Phase::Ending(..) => Stage::Off,
            Phase::Running(_) if self.is_ready() => Stage::Ready,
            Phase::Running(_) if self.pairing_until.is_some() && self.shown == Some(true) => Stage::Pairing,
            Phase::Running(_) if self.computer.is_some() => Stage::Greeting,
            Phase::Running(_) if self.shown == Some(false) => Stage::Waiting,
            _ => Stage::Starting,
        };
        Standing { stage, is_paired: !self.bond.is_none(), layout: self.layout, programs: self.programs.clone() }
    }

    /// Takes how the ports' opening went, with the address the factory gave the chip where it is known.
    pub fn end_open(&mut self, is_open: bool, address: Option<[u8; ADDRESS_BYTES]>, now_ns: u64) {
        if !is_open {
            return self.fail("the chip does not come on");
        }
        match address.filter(|address| *address != [0; ADDRESS_BYTES]) {
            Some(address) => {
                self.steps.push_back(Step::Write(Port::Chip, hci::set_address(address)));
                self.phase = Phase::Naming(now_ns + ANSWER_NS);
            }
            None => {
                self.log("the factory's address is unknown, the chip keeps its own".into());
                self.add_controller(now_ns);
            }
        }
    }

    fn add_controller(&mut self, now_ns: u64) {
        self.steps.push_back(Step::Write(Port::Host, NEW_CONTROLLER.into()));
        self.phase = Phase::Adding(now_ns + START_NS);
    }

    fn close(&mut self, phase: Phase) {
        self.lose_computer();
        self.steps.push_back(Step::Close);
        (self.packets, self.shown, self.asked) = (Packets::default(), None, None);
        (self.told, self.answered, self.traces) = (None, None, 0);
        (self.connection, self.unsent) = (None, 0);
        self.commands.clear();
        self.drop_strokes();
        self.phase = phase;
    }

    /// Gives up until the next wish.
    pub fn fail(&mut self, reason: &str) {
        self.log(format!("off, as {reason}"));
        self.pairing_until = None;
        self.close(if self.is_wanted { Phase::Failed } else { Phase::Off });
    }

    /// Takes what came in at a port.
    pub fn hear(&mut self, port: Port, bytes: &[u8], now_ns: u64) {
        match port {
            Port::Chip => {
                self.packets.push(bytes);
                while let Some(packet) = self.packets.next_packet() {
                    self.hear_chip(packet, now_ns);
                }
            }
            Port::Host if bytes.first() != Some(&VENDOR) => {
                self.told = hci::command(bytes).or(self.told);
                self.trace("to", bytes);
                // A report was counted as it was handed over.
                self.unsent += u32::from(
                    hci::data(bytes).is_some_and(|(to, is_report)| !is_report && self.connection == Some(to)),
                );
                self.steps.push_back(Step::Write(Port::Chip, bytes.into()));
            }
            Port::Host => {}
            Port::Manager => self.hear_manager(bytes, now_ns),
            Port::Computer => {
                self.asked_ns = self.asked_ns.map(|_| now_ns);
                let answer = self.table.as_mut().and_then(|(table, level)| table.answer(bytes, *level));
                self.steps.extend(answer.map(|answer| Step::Write(Port::Computer, answer)));
            }
        }
    }

    fn hear_chip(&mut self, mut packet: Vec<u8>, now_ns: u64) {
        if let Phase::Naming(_) = self.phase {
            if let Some(status) = hci::address_status(&packet) {
                self.log(format!("the chip took its address with status {status}"));
                self.add_controller(now_ns);
            }
            return;
        }
        self.follow_connection(&packet);
        self.trace("from", &packet);
        let answer = hci::answer(&packet);
        self.answered = answer.map(|(command, _)| command).or(self.answered);
        let refused = answer.filter(|(command, status)| *command != 0 && *status != 0);
        if let Some((command, status)) = refused {
            self.log(format!("the chip answers command {command:#06x} with status {status:#04x}"));
        }
        // The kernel gives a chip up, and tells nobody, where it refuses one command of its start, be it for something the keyboard has no use for.
        let packet = match refused {
            Some((command, _)) if self.shown.is_none() => hci::empty_answer(command),
            _ => {
                hci::keep_from_asking(&mut packet);
                packet
            }
        };
        self.steps.push_back(Step::Write(Port::Host, packet));
    }

    // What the chip did not get rid of goes first over the next connection.
    fn take_back(&mut self) {
        if self.unsent > 0
            && let Some(stroke) = self.last.take()
        {
            self.strokes.push_front(stroke);
        }
        self.unsent = 0;
    }

    // Takes from the chip's events which connection is the newest, and how far the chip is with what goes there.
    fn follow_connection(&mut self, packet: &[u8]) {
        if let Some(connection) = hci::connection(packet) {
            // The port of the connection before leads nowhere anymore.
            self.lose_computer();
            (self.traces, self.connection, self.unsent) = (TRACES, Some(connection), 0);
        }
        if let Some(interval_us) = hci::interval_us(packet) {
            self.log(format!("the computer listens every {interval_us} us"));
        }
        if hci::ended(packet).is_some_and(|ended| self.connection == Some(ended)) {
            self.connection = None;
        }
        if let Some(connection) = self.connection {
            self.unsent = self.unsent.saturating_sub(hci::sent(packet, connection));
        }
    }

    fn hear_manager(&mut self, message: &[u8], now_ns: u64) {
        let Some(event) = mgmt::read(message, &mut self.bond) else { return };
        match event {
            Event::Added(index) if matches!(self.phase, Phase::Adding(_)) => {
                self.phase = Phase::Running(index);
                self.commands = mgmt::set_up(NAME, &self.bond).into();
                self.log(format!("the kernel has the chip as hci{index}"));
            }
            Event::Ended(number, status) => self.end_command(number, status, now_ns),
            Event::Connected(address) => {
                let is_known = self.bond.is_with(&address);
                self.log(format!("{} computer connected", if is_known { "the paired" } else { "a new" }));
                if !is_known && self.pairing_until.is_none() {
                    self.commands.push_back(mgmt::disconnect(&address));
                }
                self.computer = Some(Computer { address, is_known });
            }
            // A computer comes back before the chip knows that its last connection is dead.
            Event::Disconnected if self.connection.is_some() => self.log("an older connection is gone".into()),
            Event::Disconnected => {
                self.log("the computer is gone".into());
                self.lose_computer();
            }
            Event::Confirm(address) => {
                self.commands.push_back(mgmt::confirm(&address, self.pairing_until.is_some()));
            }
            Event::PairingFailed(status) => self.log(format!("pairing failed with status {status}")),
            Event::Kept => {
                if self.pairing_until.take().is_some() {
                    self.log("paired".into());
                }
                if let Some(computer) = &mut self.computer {
                    computer.is_known = true;
                }
                self.steps.push_back(Step::Keep(BOND_FILE, Some(self.bond.to_text())));
            }
            // A pairing nobody asked for reaches no key.
            Event::Unbonded if self.pairing_until.is_none() => {
                if let Some(computer) = &mut self.computer {
                    computer.is_known = false;
                    self.commands.push_back(mgmt::disconnect(&computer.address));
                }
            }
            Event::Added(_) | Event::Unbonded | Event::Other => {}
        }
    }

    fn end_command(&mut self, number: u16, status: u8, now_ns: u64) {
        let Some((command, _)) = self.asked.take_if(|(command, _)| command.number == number) else { return };
        if status != 0 {
            self.log(format!("the kernel answers command {number:#06x} with status {status}"));
        }
        match self.phase {
            Phase::Ending(..) if self.commands.is_empty() => self.close(Phase::Off),
            Phase::Running(_) if status != 0 && command.is_needed() => self.fail("the kernel refuses to start it"),
            _ => self.due_ns = self.due_ns.max(now_ns),
        }
    }

    /// Takes the connection of a computer, whose port is there from now on.
    pub fn greet(&mut self) {
        self.table = Some((Table::new(NAME, KEYBOARD), 0));
        (self.asked_ns, self.is_settled) = (None, false);
    }

    /// Takes the security of the computer's connection, as the kernel tells it.
    pub const fn set_level(&mut self, now: u8) {
        if let Some((_, level)) = &mut self.table {
            *level = now;
        }
    }

    /// Takes that the computer's port has ended.
    pub fn lose_computer(&mut self) {
        if self.table.take().is_some() {
            self.steps.push_back(Step::HangUp);
        }
        self.take_back();
        (self.computer, self.last) = (None, None);
        (self.asked_ns, self.is_settled) = (None, false);
    }

    /// Takes back the keys last handed over, as the connection has no room for them yet.
    pub fn put_back(&mut self, now_ns: u64) {
        if let Some(stroke) = self.last.take() {
            self.strokes.push_front(stroke);
            self.unsent = self.unsent.saturating_sub(1);
            self.due_ns = now_ns + FULL_NS;
        }
    }

    fn show(&mut self) {
        let is_pairing = self.pairing_until.is_some();
        if self.shown != Some(is_pairing) {
            self.shown = Some(is_pairing);
            self.commands.extend(mgmt::show(is_pairing, HID_SERVICE));
        }
    }

    fn drop_strokes(&mut self) {
        self.strokes.clear();
        (self.typing, self.resume_until_ns) = (None, None);
    }

    fn await_computer(&mut self, now_ns: u64) {
        if self.strokes.is_empty() || self.is_ready() {
            self.resume_until_ns = None;
        } else if now_ns >= *self.resume_until_ns.get_or_insert(now_ns + RESUME_NS) {
            self.log(format!("{} reports are given up, as the computer stays away", self.strokes.len()));
            self.drop_strokes();
        }
    }

    // What the clock and the wishes bring on.
    fn go_on(&mut self, now_ns: u64) {
        if self.pairing_until.is_some_and(|until_ns| now_ns >= until_ns) {
            self.pairing_until = None;
            self.log("nobody paired".into());
        }
        match self.phase {
            Phase::Off if self.is_due() => {
                self.phase = Phase::Opening;
                self.steps.push_back(Step::Open);
            }
            Phase::Naming(_) | Phase::Adding(_) if !self.is_due() => self.close(Phase::Off),
            Phase::Naming(until_ns) if now_ns >= until_ns => {
                self.log("the chip says nothing to its address".into());
                self.add_controller(now_ns);
            }
            Phase::Adding(until_ns) if now_ns >= until_ns => {
                let to_word = |command: Option<u16>| command.map_or("none".into(), |command| format!("{command:#06x}"));
                let (told, answered) = (to_word(self.told), to_word(self.answered));
                self.log(format!("the last command to the chip was {told}, the last one it answered {answered}"));
                self.fail("the kernel does not get to know the chip");
            }
            Phase::Running(index) if !self.is_due() => {
                self.commands = mgmt::power_off().into();
                (self.asked, self.phase) = (None, Phase::Ending(index, now_ns + ANSWER_NS));
                self.drop_strokes();
            }
            Phase::Running(_) if self.commands.is_empty() && self.asked.is_none() => self.show(),
            Phase::Ending(_, until_ns) if now_ns >= until_ns => self.close(Phase::Off),
            _ => {}
        }
        if let Some((command, _)) = self.asked.take_if(|(_, until_ns)| now_ns >= *until_ns) {
            self.log(format!("the kernel does not answer command {:#06x}", command.number));
            if command.is_needed() {
                self.fail("the kernel is silent");
            }
        }
        self.settle(now_ns);
        self.await_computer(now_ns);
        self.send_command(now_ns);
        self.send_stroke(now_ns);
    }

    fn send_command(&mut self, now_ns: u64) {
        let (Phase::Running(index) | Phase::Ending(index, _)) = self.phase else { return };
        if self.asked.is_none()
            && let Some(command) = self.commands.pop_front()
        {
            self.steps.push_back(Step::Write(Port::Manager, command.to_bytes(index)));
            self.asked = Some((command, now_ns + START_NS));
        }
    }

    fn send_stroke(&mut self, now_ns: u64) {
        if now_ns < self.stroke_ns() || !self.is_ready() {
            return;
        }
        self.end_typing(now_ns);
        self.last = self.strokes.pop_front();
        if let (Some((report, length_ns)), Some((table, _))) = (self.last, &self.table) {
            self.steps.push_back(Step::Write(Port::Computer, table.notification(&report)));
            // Without the connection's number nothing tells when the report is gone.
            self.unsent = u32::from(self.connection.is_some());
            (self.due_ns, self.sent_ns) = (now_ns + length_ns, now_ns);
            self.typing = self.typing.map(|(start_ns, count)| (start_ns, count + 1));
        }
    }

    // When the next report may go: one at a time, as the R1's chip breaks a connection's encryption where many wait in it.
    const fn stroke_ns(&self) -> u64 {
        if self.unsent > 0 { self.sent_ns + STALL_NS } else { self.due_ns }
    }

    fn end_typing(&mut self, now_ns: u64) {
        if self.strokes.is_empty()
            && let Some((start_ns, count)) = self.typing.take()
        {
            self.log(format!("typed by {count} reports in {} ms", (now_ns - start_ns) / MS));
        }
    }

    // When something is due by itself.
    fn wait(&self, now_ns: u64) -> Option<Duration> {
        let phase = match self.phase {
            Phase::Naming(until_ns) | Phase::Adding(until_ns) | Phase::Ending(_, until_ns) => Some(until_ns),
            _ => None,
        };
        let has_stroke = self.is_ready() && (!self.strokes.is_empty() || self.typing.is_some());
        let stroke = has_stroke.then_some(self.stroke_ns());
        let look = (self.table.is_some() && !self.is_ready()).then_some(now_ns + LOOK_NS);
        let asked = self.asked.as_ref().map(|asked| asked.1);
        let due = [phase, stroke, look, asked, self.pairing_until, self.resume_until_ns].into_iter().flatten().min();
        due.map(|until_ns| wait_until(until_ns, now_ns))
    }

    /// What the thread does next.
    pub fn next_step(&mut self, now_ns: u64) -> Step {
        if self.steps.is_empty() && self.phase != Phase::Opening {
            self.go_on(now_ns);
        }
        match self.steps.pop_front() {
            Some(step) => step,
            None if self.is_closed && matches!(self.phase, Phase::Off | Phase::Failed) => Step::End,
            None => Step::Wait(self.wait(now_ns)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::bluetooth::keys::Key;

    const SECOND: u64 = NANOS_PER_SECOND;
    const MAC: [u8; 7] = [1, 2, 3, 4, 5, 6, 1];

    struct Bench {
        session: Session,
        now: u64,
        done: Vec<Step>,
        connection: u8,
        // The chip sends nothing anymore.
        is_stuck: bool,
    }

    fn event(number: u16, content: &[u8]) -> Vec<u8> {
        [&number.to_le_bytes()[..], &[0, 0], &(content.len() as u16).to_le_bytes(), content].concat()
    }

    fn key_told(is_kept: bool) -> Vec<u8> {
        event(0x000A, &[&[u8::from(is_kept)][..], &MAC, &[0; 29]].concat())
    }

    impl Bench {
        fn new(bond: &str) -> Bench {
            Bench { session: Session::new(bond, "", ""), now: SECOND, done: Vec::new(), connection: 0, is_stuck: false }
        }

        fn wish(&mut self, is_wanted: bool, orders: &[Order]) {
            let wish = Wish { is_wanted, is_closed: false, orders: orders.into() };
            self.session.take_wish(wish, self.now);
        }

        // Does what is asked as a chip and a kernel that work do, until there is only waiting left.
        fn run(&mut self) -> Option<Duration> {
            loop {
                let step = self.session.next_step(self.now);
                match &step {
                    Step::Wait(limit) => return *limit,
                    Step::Open => self.session.end_open(true, Some([9; 6]), self.now),
                    Step::Write(Port::Chip, bytes) if bytes[1..3] == [0x1A, 0xFC] => {
                        self.session.hear(Port::Chip, &[4, 0x0E, 4, 1, 0x1A, 0xFC, 0], self.now);
                    }
                    Step::Write(Port::Host, bytes) if bytes[0] == 0xFF => self.manage(4, &[]),
                    Step::Write(Port::Manager, bytes) => self.manage(1, &[bytes[0], bytes[1], 0]),
                    Step::Write(Port::Computer, bytes) if bytes[0] == 0x1B => {
                        let packet = [&[2, self.connection, 0, 15, 0, 11, 0, 4, 0], &bytes[..]].concat();
                        self.session.hear(Port::Host, &packet, self.now);
                        if !self.is_stuck {
                            self.session.hear(Port::Chip, &[4, 0x13, 5, 1, self.connection, 0, 1, 0], self.now);
                        }
                    }
                    _ => {}
                }
                self.done.push(step);
            }
        }

        fn manage(&mut self, number: u16, content: &[u8]) {
            self.session.hear(Port::Manager, &event(number, content), self.now);
        }

        fn stage(&self) -> Stage {
            self.session.standing().stage
        }

        fn connect(&mut self) {
            (self.connection, self.is_stuck) = (self.connection + 1, false);
            let mut packet = [0; 22];
            packet[..8].copy_from_slice(&[4, 0x3E, 19, 1, 0, self.connection, 0, 1]);
            self.session.hear(Port::Chip, &packet, self.now);
            self.manage(0x000B, &[&MAC[..], &[0; 6]].concat());
            self.session.greet();
        }

        // Has the computer encrypt the connection and settle.
        fn encrypt(&mut self) {
            self.session.set_level(2);
            self.run();
            assert_ne!(self.stage(), Stage::Ready, "it may still drop what is typed");
            self.now += SETTLE_NS;
            self.run();
        }

        // The commands of that number sent since last asked.
        fn sent(&mut self, number: u8) -> usize {
            let is_it = |step: &Step| matches!(step, Step::Write(Port::Manager, bytes) if bytes[0] == number);
            core::mem::take(&mut self.done).iter().filter(|step| is_it(step)).count()
        }
    }

    fn paired_text() -> String {
        let mut bond = Bond::default();
        mgmt::read(&key_told(true), &mut bond);
        bond.to_text()
    }

    #[test]
    fn ports_are_found_by_their_tokens() {
        assert!(Port::ALL.iter().enumerate().all(|(place, port)| port.to_token() == place as u64));
    }

    #[test]
    fn pairs_types_and_ends() {
        let mut bench = Bench::new("");
        bench.wish(true, &[]);
        assert_eq!(
            (bench.run(), bench.stage(), bench.session.is_on()),
            (None, Stage::Off, false),
            "nobody to wait for"
        );
        bench.wish(true, &[Order::Pair]);
        assert_eq!((bench.stage(), bench.session.is_on()), (Stage::Starting, true));
        assert_eq!((bench.run(), bench.stage()), (Some(Duration::from_secs(120)), Stage::Pairing));
        bench.connect();
        bench.manage(0x0018, &[1; 30]);
        bench.run();
        assert_eq!(bench.stage(), Stage::Pairing, "an identity is no key yet");
        bench.session.hear(Port::Manager, &key_told(true), bench.now);
        bench.run();
        assert_eq!(bench.stage(), Stage::Greeting, "not encrypted yet");
        let is_whole = |text: &String| text.starts_with(&paired_text()) && text.contains("\nidentity ");
        let is_kept = |step: &Step| matches!(step, Step::Keep(BOND_FILE, Some(text)) if is_whole(text));
        assert!(bench.done.iter().any(is_kept));
        bench.encrypt();
        assert_eq!((bench.stage(), bench.session.standing().is_paired), (Stage::Ready, true));
        bench.done.clear();
        bench.wish(true, &[Order::Press(Key::Letter('b').into()), Order::Type("hi".into())]);
        let mut typed = Vec::new();
        while let Some(limit) = bench.run() {
            bench.now += limit.as_nanos() as u64;
            typed.push(limit.as_millis());
        }
        assert_eq!(typed, [60, 100, 8, 8, 8]);
        let reports = bench.done.iter().filter(|step| matches!(step, Step::Write(Port::Computer, _))).count();
        assert_eq!(reports, 5);
        bench.wish(false, &[]);
        bench.done.clear();
        assert_eq!((bench.run(), bench.stage(), bench.session.is_on()), (None, Stage::Off, false));
        assert_eq!(bench.done.last(), Some(&Step::Close));
        assert_eq!(bench.sent(0x05), 1, "the power goes first");
    }

    #[test]
    fn a_broken_connection_loses_no_key() {
        let mut bench = Bench::new(&paired_text());
        bench.wish(true, &[]);
        bench.run();
        bench.connect();
        bench.encrypt();
        let reports = |bench: &mut Bench| {
            let done = core::mem::take(&mut bench.done);
            done.iter().filter(|step| matches!(step, Step::Write(Port::Computer, _))).count()
        };
        bench.is_stuck = true;
        bench.wish(true, &[Order::Type("abcd".into())]);
        bench.run();
        bench.now += SECOND;
        bench.run();
        assert_eq!(reports(&mut bench), 1, "one waits in the chip at a time");
        bench.connect();
        assert!(bench.done.is_empty());
        bench.run();
        assert_eq!(reports(&mut bench), 0, "nothing goes to the old port");
        bench.encrypt();
        bench.session.hear(Port::Chip, &[4, 0x05, 4, 0, 1, 0, 0x08], bench.now);
        bench.manage(0x000C, &[]);
        assert_eq!(bench.stage(), Stage::Ready, "the end of the connection before is not this one's");
        for _ in 0..5 {
            bench.run();
            bench.now += STROKE_NS;
        }
        assert_eq!(reports(&mut bench), 5, "the lost one again, and the rest");
        bench.is_stuck = true;
        bench.wish(true, &[Order::Type("abcd".into())]);
        bench.run();
        bench.session.hear(Port::Chip, &[4, 0x05, 4, 0, 2, 0, 0x08], bench.now);
        bench.manage(0x000C, &[]);
        assert_eq!((bench.run(), bench.stage()), (Some(Duration::from_secs(10)), Stage::Waiting));
        bench.now += 10 * SECOND;
        bench.run();
        reports(&mut bench);
        bench.connect();
        bench.encrypt();
        bench.run();
        assert_eq!(reports(&mut bench), 0, "nothing is typed late");
    }

    #[test]
    fn strangers_reach_no_key() {
        let mut bench = Bench::new(&paired_text());
        bench.wish(true, &[]);
        assert_eq!((bench.run(), bench.stage()), (None, Stage::Waiting));
        bench.done.clear();
        bench.manage(0x000B, &[7; 13]);
        bench.session.greet();
        bench.encrypt();
        bench.run();
        assert_eq!((bench.sent(0x14), bench.stage()), (1, Stage::Greeting), "sent away");
        bench.wish(true, &[Order::Type("secret".into())]);
        bench.run();
        bench.manage(0x000C, &[]);
        bench.connect();
        bench.encrypt();
        assert_eq!(bench.stage(), Stage::Ready, "the paired one is welcome");
        bench.run();
        assert!(!bench.done.iter().any(|step| matches!(step, Step::Write(Port::Computer, _))), "nothing typed late");
        bench.session.hear(Port::Manager, &key_told(false), bench.now);
        bench.run();
        assert_eq!((bench.sent(0x14), bench.stage()), (1, Stage::Greeting), "one that takes its address is not");
        bench.manage(0x000F, &[7; 12]);
        bench.run();
        assert_eq!((bench.sent(0x1C), bench.stage()), (0, Stage::Greeting), "nor does one pair unasked");
    }

    #[test]
    fn failures_and_ends_of_time() {
        let mut bench = Bench::new("");
        bench.wish(true, &[Order::Pair]);
        assert_eq!(bench.session.next_step(bench.now), Step::Open);
        bench.session.end_open(false, None, bench.now);
        assert_eq!((bench.run(), bench.stage(), bench.session.is_on()), (None, Stage::Failed, false));
        bench.wish(true, &[Order::Pair]);
        bench.run();
        assert_eq!(bench.stage(), Stage::Pairing, "asked again it tries again");
        bench.wish(false, &[]);
        bench.session.fail("the test says so");
        bench.wish(true, &[Order::Pair]);
        bench.run();
        assert_eq!(bench.stage(), Stage::Pairing, "a failure nobody waits for is none");
        bench.now += 121 * SECOND;
        bench.run();
        assert_eq!((bench.stage(), bench.session.is_on()), (Stage::Off, false), "nobody paired");
        bench.wish(true, &[Order::Pair]);
        assert_eq!(bench.session.next_step(bench.now), Step::Open);
        bench.session.end_open(true, None, bench.now);
        while !matches!(bench.session.next_step(bench.now), Step::Wait(_)) {}
        bench.now += 16 * SECOND;
        bench.run();
        assert_eq!(bench.stage(), Stage::Failed, "the kernel never told of it");
    }

    #[test]
    fn refused_commands_of_the_start() {
        let mut bench = Bench::new("");
        bench.wish(true, &[Order::Pair]);
        assert_eq!(bench.session.next_step(bench.now), Step::Open);
        bench.session.end_open(true, None, bench.now);
        let refusal = [4, 0x0F, 4, 0x01, 1, 0x45, 0x0C];
        bench.session.hear(Port::Host, &[1, 0x45, 0x0C, 1, 2], bench.now);
        bench.session.hear(Port::Chip, &refusal, bench.now);
        let told = |bench: &mut Bench| {
            bench.run();
            let done = core::mem::take(&mut bench.done).into_iter();
            done.filter_map(|step| match step {
                Step::Write(Port::Host, bytes) if bytes[0] != 0xFF => Some(bytes),
                _ => None,
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(told(&mut bench), [hci::empty_answer(0x0C45)], "the kernel goes on");
        assert_eq!(bench.stage(), Stage::Pairing);
        bench.session.hear(Port::Chip, &refusal, bench.now);
        assert_eq!(told(&mut bench), [refusal], "once it runs the kernel hears it as it is");
        let logs = |bench: &mut Bench| {
            bench.session.hear(Port::Host, &[2, 1, 0, 7, 0, 3, 0, 4, 0, 0x1B, 0, 0], bench.now);
            bench.run();
            let done = core::mem::take(&mut bench.done);
            done.iter().filter(|step| matches!(step, Step::Log(line) if line.contains("channel 4"))).count()
        };
        assert_eq!(logs(&mut bench), 0, "no computer yet");
        bench.connect();
        assert_eq!(logs(&mut bench), 1);
        bench.session.hear(Port::Manager, &key_told(true), bench.now);
        bench.encrypt();
        assert_eq!(logs(&mut bench), 0, "no keys");
    }

    #[test]
    fn full_and_forgotten() {
        let mut bench = Bench::new(&paired_text());
        bench.wish(true, &[Order::Layout(Layout::UsInternational)]);
        bench.run();
        assert!(bench.done.contains(&Step::Keep(LAYOUT_FILE, Some("us-international".into()))));
        assert_eq!(Session::new("", "us-international\n", "").layout, Layout::UsInternational);
        bench.connect();
        bench.encrypt();
        bench.wish(true, &[Order::Press(Key::Enter.into())]);
        let mut steps = core::iter::repeat_with(|| bench.session.next_step(bench.now));
        let first = steps.find(|step| matches!(step, Step::Write(Port::Computer, _))).unwrap();
        bench.session.put_back(bench.now);
        assert_eq!(bench.run(), Some(Duration::from_millis(10)));
        bench.now += 10 * MS;
        assert_eq!(bench.session.next_step(bench.now), first, "the same keys again");
        bench.wish(true, &[Order::Forget]);
        bench.run();
        assert_eq!((bench.stage(), bench.session.standing().is_paired), (Stage::Off, false));
        assert!(bench.done.contains(&Step::Keep(BOND_FILE, None)));
    }
}
