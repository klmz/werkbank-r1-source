//! The attributes a computer reads of the keyboard and the reports it is told of (Bluetooth Core, volume 3, parts F and G; HID over GATT Profile 1.0).

use super::keys::{REPORT_BYTES, REPORT_MAP, Report};
use alloc::vec::Vec;

/// The service a computer knows a keyboard by.
pub(crate) const HID_SERVICE: u16 = 0x1812;
/// The security level at which the kernel has encrypted a connection (`BT_SECURITY_MEDIUM`).
const ENCRYPTED: u8 = 2;
const LEAST_MTU: usize = 23;
/// The most bytes a message to or from a computer has.
pub(crate) const MOST_MTU: usize = 247;

const ERROR: u8 = 0x01;
const MTU_REQUEST: u8 = 0x02;
const MTU_ANSWER: u8 = 0x03;
const FIND_INFORMATION: u8 = 0x04;
const FIND_BY_VALUE: u8 = 0x06;
const READ_BY_TYPE: u8 = 0x08;
const READ: u8 = 0x0A;
const READ_BLOB: u8 = 0x0C;
const READ_BY_GROUP: u8 = 0x10;
const WRITE: u8 = 0x12;
const WRITE_ANSWER: u8 = 0x13;
const NOTIFICATION: u8 = 0x1B;
const CONFIRMATION: u8 = 0x1E;
const WRITE_COMMAND: u8 = 0x52;
// A message with this bit asks for no answer.
const IS_COMMAND: u8 = 0x40;

const INVALID_HANDLE: u8 = 0x01;
const WRITE_NOT_PERMITTED: u8 = 0x03;
const INVALID_MESSAGE: u8 = 0x04;
const NOT_AUTHENTICATED: u8 = 0x05;
const NOT_SUPPORTED: u8 = 0x06;
const INVALID_OFFSET: u8 = 0x07;
const NOT_FOUND: u8 = 0x0A;
const UNSUPPORTED_GROUP: u8 = 0x10;

const PRIMARY_SERVICE: u16 = 0x2800;
const CHARACTERISTIC: u16 = 0x2803;
const CONFIGURATION: u16 = 0x2902;
const REPORT_REFERENCE: u16 = 0x2908;
const NAME: u16 = 0x2A00;
const APPEARANCE: u16 = 0x2A01;
const PNP_ID: u16 = 0x2A50;
const BATTERY_LEVEL: u16 = 0x2A19;
const HID_INFORMATION: u16 = 0x2A4A;
const REPORT_MAP_VALUE: u16 = 0x2A4B;
const CONTROL_POINT: u16 = 0x2A4C;
const REPORT: u16 = 0x2A4D;
const PROTOCOL_MODE: u16 = 0x2A4E;

const CAN_READ: u8 = 0x02;
const CAN_COMMAND: u8 = 0x04;
const CAN_WRITE: u8 = 0x08;
const CAN_NOTIFY: u8 = 0x10;

// The Linux Foundation's by the USB register, as the gadget's.
const PNP: [u8; 7] = [2, 0x6b, 0x1d, 0x46, 0x02, 0, 1];
// Version 1.11, no country, wakes a computer and can be connected to.
const INFORMATION: [u8; 4] = [0x11, 0x01, 0, 0x03];
const INPUT_REFERENCE: [u8; 2] = [1, 1];
const LIGHTS_REFERENCE: [u8; 2] = [1, 2];
const REPORT_MODE: u8 = 1;
const NOTIFY: [u8; 2] = [1, 0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Guard {
    Open,
    Encrypted,
}

struct Attribute {
    kind: u16,
    value: Vec<u8>,
    guard: Guard,
    is_writable: bool,
}

/// The keyboard's attributes, the handle of each its place counted from 1, with what the connected computer set.
pub(crate) struct Table {
    attributes: Vec<Attribute>,
    input: u16,
    mtu: usize,
}

fn u16_at(message: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(message.get(at..at + 2)?.try_into().ok()?))
}

fn error(request: u8, handle: u16, code: u8) -> Vec<u8> {
    let [low, high] = handle.to_le_bytes();
    Vec::from([ERROR, request, low, high, code])
}

impl Table {
    pub(crate) fn new(name: &str, appearance: u16) -> Table {
        let mut table = Table { attributes: Vec::new(), input: 0, mtu: LEAST_MTU };
        table.service(0x1800);
        table.characteristic(NAME, CAN_READ, name.as_bytes(), Guard::Open);
        table.characteristic(APPEARANCE, CAN_READ, &appearance.to_le_bytes(), Guard::Open);
        table.service(0x1801);
        table.service(0x180A);
        table.characteristic(PNP_ID, CAN_READ, &PNP, Guard::Open);
        table.service(0x180F);
        table.characteristic(BATTERY_LEVEL, CAN_READ, &[100], Guard::Open);
        table.service(HID_SERVICE);
        table.characteristic(PROTOCOL_MODE, CAN_READ | CAN_COMMAND, &[REPORT_MODE], Guard::Encrypted);
        table.characteristic(HID_INFORMATION, CAN_READ, &INFORMATION, Guard::Encrypted);
        table.characteristic(REPORT_MAP_VALUE, CAN_READ, &REPORT_MAP, Guard::Encrypted);
        table.characteristic(CONTROL_POINT, CAN_COMMAND, &[0], Guard::Encrypted);
        table.input = table.characteristic(REPORT, CAN_READ | CAN_NOTIFY, &[0; REPORT_BYTES], Guard::Encrypted);
        // A paired computer that comes back counts on what it set before: the reports are told unless it says no.
        table.add(CONFIGURATION, &NOTIFY, Guard::Encrypted, true);
        table.add(REPORT_REFERENCE, &INPUT_REFERENCE, Guard::Encrypted, false);
        table.characteristic(REPORT, CAN_READ | CAN_WRITE | CAN_COMMAND, &[0], Guard::Encrypted);
        table.add(REPORT_REFERENCE, &LIGHTS_REFERENCE, Guard::Encrypted, false);
        table
    }

    fn add(&mut self, kind: u16, value: &[u8], guard: Guard, is_writable: bool) -> u16 {
        self.attributes.push(Attribute { kind, value: value.to_vec(), guard, is_writable });
        self.attributes.len() as u16
    }

    fn service(&mut self, uuid: u16) {
        self.add(PRIMARY_SERVICE, &uuid.to_le_bytes(), Guard::Open, false);
    }

    // A characteristic's declaration and its value, whose handle it gives.
    fn characteristic(&mut self, uuid: u16, properties: u8, value: &[u8], guard: Guard) -> u16 {
        let [low, high] = (self.attributes.len() as u16 + 2).to_le_bytes();
        let [uuid_low, uuid_high] = uuid.to_le_bytes();
        self.add(CHARACTERISTIC, &[properties, low, high, uuid_low, uuid_high], Guard::Open, false);
        self.add(uuid, value, guard, properties & (CAN_WRITE | CAN_COMMAND) != 0)
    }

    // The attributes of those handles, with their handles.
    fn range(&self, first: u16, last: u16) -> impl Iterator<Item = (u16, &Attribute)> {
        (1u16..).zip(&self.attributes).filter(move |(handle, _)| (first..=last).contains(handle))
    }

    // The last handle of the service that begins at `handle`; the last service's goes to the end of all handles.
    fn service_end(&self, handle: u16) -> u16 {
        let next = self.range(handle + 1, u16::MAX).find(|(_, attribute)| attribute.kind == PRIMARY_SERVICE);
        next.map_or(u16::MAX, |(next, _)| next - 1)
    }

    fn readable(&self, handle: u16, level: u8) -> Result<&[u8], u8> {
        let attribute = handle.checked_sub(1).and_then(|at| self.attributes.get(usize::from(at)));
        let attribute = attribute.ok_or(INVALID_HANDLE)?;
        if attribute.guard == Guard::Encrypted && level < ENCRYPTED {
            Err(NOT_AUTHENTICATED)
        } else {
            Ok(&attribute.value)
        }
    }

    // Entries of one length behind an answer's number and that length, as many as fit.
    fn list(&self, answer: u8, entries: impl Iterator<Item = Vec<u8>>) -> Option<Vec<u8>> {
        let mut entries = entries.peekable();
        let length = entries.peek()?.len().min(self.mtu - 2);
        let mut message = Vec::from([answer, length as u8]);
        for entry in entries.take_while(|entry| entry.len().min(self.mtu - 2) == length) {
            if message.len() + length > self.mtu {
                break;
            }
            message.extend(&entry[..length]);
        }
        Some(message)
    }

    fn write(&mut self, message: &[u8], level: u8) -> Result<(), (u16, u8)> {
        let handle = u16_at(message, 1).ok_or((0, INVALID_MESSAGE))?;
        self.readable(handle, level).map_err(|code| (handle, code))?;
        let attribute = &mut self.attributes[usize::from(handle) - 1];
        if !attribute.is_writable {
            return Err((handle, WRITE_NOT_PERMITTED));
        }
        let value = &message[3..];
        if value.len() != attribute.value.len() {
            return Err((handle, INVALID_MESSAGE));
        }
        attribute.value.copy_from_slice(value);
        Ok(())
    }

    // The attributes of one kind whose value a computer reads by it; one it may not read yet ends the list, or is the answer where it is the first.
    fn read_by_type(&self, first: u16, last: u16, kind: u16, level: u8) -> Result<Vec<u8>, (u16, u8)> {
        let mut found = self.range(first, last).filter(|(_, attribute)| attribute.kind == kind).peekable();
        let handle = found.peek().map(|(handle, _)| *handle).ok_or((first, NOT_FOUND))?;
        self.readable(handle, level).map_err(|code| (handle, code))?;
        let entries = found.map_while(|(handle, _)| {
            let value = self.readable(handle, level).ok()?;
            Some([&handle.to_le_bytes(), value].concat())
        });
        self.list(READ_BY_TYPE + 1, entries).ok_or((first, NOT_FOUND))
    }

    fn answer_request(&mut self, message: &[u8], level: u8) -> Result<Vec<u8>, (u16, u8)> {
        let request = message[0];
        let first = u16_at(message, 1).ok_or((0, INVALID_MESSAGE))?;
        let last = || {
            let last = u16_at(message, 3).ok_or((0, INVALID_MESSAGE))?;
            if first == 0 || first > last { Err((first, INVALID_HANDLE)) } else { Ok(last) }
        };
        let cut = |value: &[u8]| value[..value.len().min(self.mtu - 1)].to_vec();
        match request {
            MTU_REQUEST => {
                self.mtu = usize::from(first).clamp(LEAST_MTU, MOST_MTU);
                let [low, high] = (MOST_MTU as u16).to_le_bytes();
                Ok(Vec::from([MTU_ANSWER, low, high]))
            }
            FIND_INFORMATION => {
                let last = last()?;
                let mut answer = Vec::from([FIND_INFORMATION + 1, 1]);
                for (handle, attribute) in self.range(first, last).take((self.mtu - 2) / 4) {
                    answer.extend(handle.to_le_bytes());
                    answer.extend(attribute.kind.to_le_bytes());
                }
                if answer.len() == 2 { Err((first, NOT_FOUND)) } else { Ok(answer) }
            }
            FIND_BY_VALUE => {
                let last = last()?;
                let (kind, value) = (u16_at(message, 5).ok_or((0, INVALID_MESSAGE))?, &message[7..]);
                let mut answer = Vec::from([FIND_BY_VALUE + 1]);
                let is_sought = |attribute: &Attribute| {
                    kind == PRIMARY_SERVICE && attribute.kind == kind && attribute.value == value
                };
                let found = self.range(first, last).filter(|(_, attribute)| is_sought(attribute));
                for (handle, _) in found.take((self.mtu - 1) / 4) {
                    answer.extend(handle.to_le_bytes());
                    answer.extend(self.service_end(handle).to_le_bytes());
                }
                if answer.len() == 1 { Err((first, NOT_FOUND)) } else { Ok(answer) }
            }
            READ_BY_TYPE | READ_BY_GROUP => {
                let last = last()?;
                // A name of 16 bytes is none of the keyboard's.
                let kind = if message.len() == 7 { u16_at(message, 5) } else { None };
                match (request, kind) {
                    (READ_BY_TYPE, Some(kind)) => self.read_by_type(first, last, kind, level),
                    (READ_BY_TYPE, None) => Err((first, NOT_FOUND)),
                    (_, Some(PRIMARY_SERVICE)) => {
                        let services =
                            self.range(first, last).filter(|(_, attribute)| attribute.kind == PRIMARY_SERVICE);
                        let entries = services.map(|(handle, attribute)| {
                            [&handle.to_le_bytes()[..], &self.service_end(handle).to_le_bytes(), &attribute.value]
                                .concat()
                        });
                        self.list(READ_BY_GROUP + 1, entries).ok_or((first, NOT_FOUND))
                    }
                    _ => Err((first, UNSUPPORTED_GROUP)),
                }
            }
            READ => {
                let value = self.readable(first, level).map_err(|code| (first, code))?;
                Ok([&[READ + 1], &cut(value)[..]].concat())
            }
            READ_BLOB => {
                let offset = usize::from(u16_at(message, 3).ok_or((0, INVALID_MESSAGE))?);
                let value = self.readable(first, level).map_err(|code| (first, code))?;
                let rest = value.get(offset..).ok_or((first, INVALID_OFFSET))?;
                Ok([&[READ_BLOB + 1], &cut(rest)[..]].concat())
            }
            WRITE => self.write(message, level).map(|()| Vec::from([WRITE_ANSWER])),
            _ => Err((0, NOT_SUPPORTED)),
        }
    }

    /// The answer to a computer's message, where it asks for one; `level` is the connection's security as the kernel tells it.
    pub(crate) fn answer(&mut self, message: &[u8], level: u8) -> Option<Vec<u8>> {
        let request = *message.first()?;
        if request == WRITE_COMMAND {
            // A command that fails is told to nobody.
            let _ = self.write(message, level);
            return None;
        }
        if request & IS_COMMAND != 0 || request == CONFIRMATION {
            return None;
        }
        Some(self.answer_request(message, level).unwrap_or_else(|(handle, code)| error(request, handle, code)))
    }

    /// True where the connected computer takes what is typed.
    pub(crate) fn takes_reports(&self, level: u8) -> bool {
        level >= ENCRYPTED && self.attributes[usize::from(self.input)].value == NOTIFY
    }

    /// The message that tells the computer which keys are down.
    pub(crate) fn notification(&self, report: &Report) -> Vec<u8> {
        let [low, high] = self.input.to_le_bytes();
        [&[NOTIFICATION, low, high], &report[..]].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        Table::new("R1", 0x03C1)
    }

    #[test]
    fn services_and_characteristics_found() {
        let mut table = table();
        let services = table.answer(&[READ_BY_GROUP, 1, 0, 0xFF, 0xFF, 0x00, 0x28], 1).unwrap();
        assert_eq!(services[..8], [READ_BY_GROUP + 1, 6, 1, 0, 5, 0, 0x00, 0x18]);
        assert_eq!(services.len(), 2 + 3 * 6, "as many as the least size holds");
        let found = table.answer(&[FIND_BY_VALUE, 1, 0, 0xFF, 0xFF, 0, 0x28, 0x12, 0x18], 1).unwrap();
        assert_eq!(found[3..], [0xFF, 0xFF], "the last service goes to the end");
        let (start, mut handle, mut kinds) = (u16_at(&found, 1).unwrap(), 0, Vec::new());
        assert_eq!(table.attributes[usize::from(start) - 1].value, HID_SERVICE.to_le_bytes());
        while let Some(answer) = {
            let [low, high] = (handle + 1u16).to_le_bytes();
            let answer = table.answer(&[READ_BY_TYPE, low, high, 0xFF, 0xFF, 0x03, 0x28], 1).unwrap();
            (answer[0] == READ_BY_TYPE + 1).then_some(answer)
        } {
            for entry in answer[2..].chunks(usize::from(answer[1])) {
                handle = u16_at(entry, 0).unwrap();
                let (value, kind) = (u16_at(entry, 3).unwrap(), u16_at(entry, 5).unwrap());
                assert_eq!(table.attributes[usize::from(value) - 1].kind, kind, "a declaration names its value");
                kinds.push(kind);
            }
        }
        assert_eq!(kinds.iter().filter(|&&kind| kind == REPORT).count(), 2);
        assert_eq!(kinds.len(), 10);
        let end = table.answer(&[FIND_INFORMATION, 0xF0, 0, 0xFF, 0xFF], 1).unwrap();
        assert_eq!(end, [ERROR, FIND_INFORMATION, 0xF0, 0, NOT_FOUND]);
        assert_eq!(table.answer(&[READ_BY_GROUP, 5, 0, 1, 0, 0, 0x28], 1).unwrap()[4], INVALID_HANDLE);
    }

    #[test]
    fn report_map_only_once_encrypted() {
        let mut table = table();
        let at = 1 + table.attributes.iter().position(|attribute| attribute.kind == REPORT_MAP_VALUE).unwrap() as u8;
        assert_eq!(table.answer(&[READ, at, 0], 1).unwrap(), [ERROR, READ, at, 0, NOT_AUTHENTICATED]);
        let mut map = table.answer(&[READ, at, 0], 2).unwrap()[1..].to_vec();
        assert_eq!(map.len(), LEAST_MTU - 1);
        while map.len() < REPORT_MAP.len() {
            map.extend(&table.answer(&[READ_BLOB, at, 0, map.len() as u8, 0], 2).unwrap()[1..]);
        }
        assert_eq!(map, REPORT_MAP);
        assert_eq!(table.answer(&[MTU_REQUEST, 0, 2], 2).unwrap(), [MTU_ANSWER, MOST_MTU as u8, 0]);
        assert_eq!(table.answer(&[READ, at, 0], 2).unwrap()[1..], REPORT_MAP, "in one with room for it");
    }

    #[test]
    fn reports_told() {
        let mut table = table();
        assert!(!table.takes_reports(1) && table.takes_reports(2), "a paired computer need not ask again");
        let [low, high] = (table.input + 1).to_le_bytes();
        assert_eq!(table.answer(&[WRITE, low, high, 0, 0], 1).unwrap()[4], NOT_AUTHENTICATED);
        assert_eq!(table.answer(&[WRITE, low, high, 0, 0], 2).unwrap(), [WRITE_ANSWER]);
        assert!(!table.takes_reports(2));
        assert_eq!(table.answer(&[WRITE, low, high, 1, 0], 2).unwrap(), [WRITE_ANSWER]);
        assert!(table.takes_reports(2));
        assert_eq!(table.answer(&[WRITE, low, high, 1], 2).unwrap()[4], INVALID_MESSAGE);
        assert_eq!(table.answer(&[WRITE, 1, 0, 0, 0], 2).unwrap()[4], WRITE_NOT_PERMITTED);
        assert_eq!(table.answer(&[WRITE_COMMAND, 1, 0, 0, 0], 2), None);
        let told = table.notification(&[2, 0, 5, 0, 0, 0, 0, 0]);
        assert_eq!((told[0], told.len()), (NOTIFICATION, 11));
        assert_eq!(table.answer(&[0x16, 1, 0], 2).unwrap(), [ERROR, 0x16, 0, 0, NOT_SUPPORTED]);
    }
}
