//! The packets between the chip and its host, each behind the byte that tells its kind (Bluetooth Core, volume 4, part A), and the ones asked of the chip before the kernel has it.

use alloc::vec::Vec;

const COMMAND: u8 = 1;
const DATA: u8 = 2;
const VOICE: u8 = 3;
const EVENT: u8 = 4;
const COMMAND_COMPLETE: u8 = 0x0E;
const COMMAND_STATUS: u8 = 0x0F;
// MediaTek's command that gives the chip its address.
const SET_ADDRESS: u16 = 0xFC1A;
/// The bytes of a device's address.
pub const ADDRESS_BYTES: usize = 6;
// The longest event there is, with room for whatever the host reads out of an answer.
const ANSWER_BYTES: usize = 3 + u8::MAX as usize;
/// What a write to the virtual controller's node asks for: a primary controller.
pub(crate) const NEW_CONTROLLER: [u8; 2] = [0xFF, 0x00];
/// The most bytes one read of the chip's or the virtual controller's node gives.
pub const READ_BYTES: usize = 2048;

// Where a packet of that kind tells its length, in how many bytes, and what comes before what it counts.
const fn length_field(kind: u8) -> Option<(usize, usize)> {
    match kind {
        DATA => Some((3, 2)),
        VOICE => Some((3, 1)),
        EVENT => Some((2, 1)),
        _ => None,
    }
}

/// The chip's bytes put together to packets, as a read may end within one or hold several.
#[derive(Default)]
pub struct Packets {
    bytes: Vec<u8>,
}

impl Packets {
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// The next whole packet; bytes no packet begins with are passed over.
    pub(crate) fn next_packet(&mut self) -> Option<Vec<u8>> {
        let start = self.bytes.iter().position(|&kind| length_field(kind).is_some()).unwrap_or(self.bytes.len());
        self.bytes.drain(..start);
        let (at, width) = length_field(*self.bytes.first()?)?;
        let field = self.bytes.get(at..at + width)?;
        let length = field.iter().rev().fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        let end = at + width + length;
        (self.bytes.len() >= end).then(|| self.bytes.drain(..end).collect())
    }
}

/// The command that gives the chip the address the factory wrote, which NVRAM keeps the other way round than the wire.
pub(crate) fn set_address(mut address: [u8; ADDRESS_BYTES]) -> Vec<u8> {
    address.reverse();
    let mut packet = Vec::from([COMMAND]);
    packet.extend(SET_ADDRESS.to_le_bytes());
    packet.push(ADDRESS_BYTES as u8);
    packet.extend(address);
    packet
}

/// The status a packet tells of that command, where it is the answer to it.
pub(crate) fn address_status(packet: &[u8]) -> Option<u8> {
    let [low, high] = SET_ADDRESS.to_le_bytes();
    match packet {
        [EVENT, COMMAND_COMPLETE, _, _, of_low, of_high, status, ..] if (*of_low, *of_high) == (low, high) => {
            Some(*status)
        }
        _ => None,
    }
}

/// The number of the command a packet of the host's holds.
pub(crate) fn command(packet: &[u8]) -> Option<u16> {
    match packet {
        [COMMAND, low, high, ..] => Some(u16::from_le_bytes([*low, *high])),
        _ => None,
    }
}

/// The command a packet of the chip's answers and the status it tells, 0 for done or begun.
pub(crate) fn answer(packet: &[u8]) -> Option<(u16, u8)> {
    match packet {
        [EVENT, COMMAND_COMPLETE, _, _, low, high, status, ..]
        | [EVENT, COMMAND_STATUS, _, status, _, low, high, ..] => Some((u16::from_le_bytes([*low, *high]), *status)),
        _ => None,
    }
}

/// The answer that a command is done, which tells nothing but zeros.
pub(crate) fn empty_answer(command: u16) -> Vec<u8> {
    let [low, high] = command.to_le_bytes();
    let mut packet = Vec::from([EVENT, COMMAND_COMPLETE, u8::MAX, 1, low, high]);
    packet.resize(ANSWER_BYTES, 0);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_put_together() {
        let event = [EVENT, 0x0E, 4, 1, 0x1A, 0xFC, 0];
        let data = [DATA, 0x40, 0x20, 3, 0, 7, 8, 9];
        let mut packets = Packets::default();
        packets.push(&[0, 0xFF]);
        packets.push(&event[..2]);
        assert_eq!(packets.next_packet(), None, "the length is not there yet");
        packets.push(&event[2..]);
        packets.push(&data[..6]);
        assert_eq!(packets.next_packet().unwrap(), event);
        assert_eq!(packets.next_packet(), None);
        packets.push(&data[6..]);
        packets.push(&event);
        assert_eq!(packets.next_packet().unwrap(), data);
        assert_eq!(packets.next_packet().unwrap(), event);
        assert_eq!(packets.next_packet(), None);
    }

    #[test]
    fn address_command_and_answer() {
        assert_eq!(set_address([1, 2, 3, 4, 5, 6]), [1, 0x1A, 0xFC, 6, 6, 5, 4, 3, 2, 1]);
        assert_eq!(address_status(&[4, 0x0E, 4, 1, 0x1A, 0xFC, 0]), Some(0));
        assert_eq!(address_status(&[4, 0x0E, 4, 1, 0x03, 0x0C, 0]), None, "another command's");
        assert_eq!(answer(&[4, 0x0E, 4, 1, 0x03, 0x0C, 0x12]), Some((0x0C03, 0x12)));
        assert_eq!(answer(&[4, 0x0F, 4, 0x01, 1, 0x45, 0x0C]), Some((0x0C45, 0x01)));
        assert_eq!(answer(&[4, 0x3E, 4, 1, 0x03, 0x0C, 0]), None, "no answer");
        assert_eq!((command(&[1, 0x45, 0x0C, 1, 2]), command(&[2, 0x45, 0x0C])), (Some(0x0C45), None));
        let mut packets = Packets::default();
        packets.push(&empty_answer(0x0C45));
        assert_eq!(answer(&packets.next_packet().unwrap()), Some((0x0C45, 0)), "a whole packet");
    }
}
