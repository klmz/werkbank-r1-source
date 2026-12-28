//! The packets between the chip and its host, each behind the byte that tells its kind (Bluetooth Core, volume 4, part A), and the ones asked of the chip before the kernel has it.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const COMMAND: u8 = 1;
const DATA: u8 = 2;
const VOICE: u8 = 3;
const EVENT: u8 = 4;
const COMMAND_COMPLETE: u8 = 0x0E;
const COMMAND_STATUS: u8 = 0x0F;
const DISCONNECTED: u8 = 0x05;
const PACKETS_SENT: u8 = 0x13;
const LOW_ENERGY: u8 = 0x3E;
const ATTRIBUTES: u8 = 4;
const NOTIFICATION: u8 = 0x1B;
// MediaTek's command that gives the chip its address.
const SET_ADDRESS: u16 = 0xFC1A;
// The command that asks the chip what it can do over Low Energy, where its answer holds the first byte of that, and the bit there for asking a computer the same.
const READ_FEATURES: u16 = 0x2003;
const FEATURES_AT: usize = 7;
const ASKS_COMPUTER: u8 = 1 << 3;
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

/// Has the kernel ask no computer what it can do: it holds back all that the computer sends until the chip tells the answer, which the R1's never does.
pub(crate) fn keep_from_asking(packet: &mut [u8]) {
    if answer(packet) == Some((READ_FEATURES, 0))
        && let Some(features) = packet.get_mut(FEATURES_AT)
    {
        *features &= !ASKS_COMPUTER;
    }
}

const fn handle(low: u8, high: u8) -> u16 {
    u16::from_le_bytes([low, high & 0x0F])
}

/// The number the chip gives the connection of a computer that connected.
pub(crate) const fn connection(packet: &[u8]) -> Option<u16> {
    match packet {
        [EVENT, LOW_ENERGY, _, 0x01 | 0x0A, 0, low, high, ..] => Some(handle(*low, *high)),
        _ => None,
    }
}

/// The number of a connection that ended.
pub(crate) const fn ended(packet: &[u8]) -> Option<u16> {
    match packet {
        [EVENT, DISCONNECTED, _, 0, low, high, ..] => Some(handle(*low, *high)),
        _ => None,
    }
}

/// How often the two sides of a connection meet from now on, in microseconds.
pub(crate) fn interval_us(packet: &[u8]) -> Option<u32> {
    let at = match packet {
        [EVENT, LOW_ENERGY, _, 0x01, 0, ..] => 15,
        [EVENT, LOW_ENERGY, _, 0x0A, 0, ..] => 27,
        [EVENT, LOW_ENERGY, _, 0x03, 0, ..] => 7,
        _ => return None,
    };
    Some(u32::from(u16::from_le_bytes([*packet.get(at)?, *packet.get(at + 1)?])) * 1250)
}

/// The connection a packet of data goes over, and whether it is a report of the keys.
pub(crate) const fn data(packet: &[u8]) -> Option<(u16, bool)> {
    match packet {
        [DATA, low, high, _, _, rest @ ..] => {
            Some((handle(*low, *high), matches!(rest, [_, _, ATTRIBUTES, 0, NOTIFICATION, ..])))
        }
        _ => None,
    }
}

/// How many packets of data the chip says it is through with on that connection.
pub(crate) fn sent(packet: &[u8], connection: u16) -> u32 {
    let [EVENT, PACKETS_SENT, _, _, entries @ ..] = packet else { return 0 };
    let its = entries.as_chunks::<4>().0.iter().filter(|[low, high, ..]| handle(*low, *high) == connection);
    its.map(|[_, _, low, high]| u32::from(u16::from_le_bytes([*low, *high]))).sum()
}

/// A packet's kind for the log, without what it holds; none for the ones that only count or answer.
pub(crate) fn trace(packet: &[u8]) -> Option<String> {
    Some(match packet {
        [DATA, _, flags, _, _, ..] if flags >> 4 & 3 == 1 => format!("{} bytes more", packet.len() - 5),
        [DATA, _, _, _, _, _, _, channel, _, kind, ..] => {
            format!("{} bytes, channel {channel}, message {kind:#04x}", packet.len() - 5)
        }
        [EVENT, COMMAND_COMPLETE | COMMAND_STATUS | PACKETS_SENT, ..] => return None,
        [EVENT, DISCONNECTED, _, _, _, _, reason, ..] => format!("disconnected, reason {reason:#04x}"),
        [EVENT, LOW_ENERGY, _, kind, status, ..] => format!("event 0x3e, {kind:#04x}, status {status:#04x}"),
        [EVENT, kind, _, status, ..] => format!("event {kind:#04x}, status {status:#04x}"),
        _ => format!("command {:#06x}", command(packet)?),
    })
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
        let mut features = [4, 0x0E, 12, 1, 0x03, 0x20, 0, 0x2F, 8, 0, 0, 0, 0, 0, 0];
        keep_from_asking(&mut features);
        assert_eq!(features[6..9], [0, 0x27, 8]);
        let mut other = [4, 0x0E, 12, 1, 0x02, 0x20, 0, 0x2F];
        keep_from_asking(&mut other);
        assert_eq!(other[7], 0x2F, "another command's");
    }

    #[test]
    fn packets_traced() {
        let told = |packet: &[u8]| trace(packet).unwrap();
        assert_eq!(told(&[2, 1, 0x20, 7, 0, 3, 0, 4, 0, 0x02, 0xF7, 0]), "7 bytes, channel 4, message 0x02");
        assert_eq!(told(&[2, 1, 0x10, 5, 0, 1, 2, 3, 4, 5]), "5 bytes more");
        assert_eq!(told(&[4, 0x05, 4, 0, 1, 0, 0x13]), "disconnected, reason 0x13");
        assert_eq!(told(&[4, 0x3E, 19, 1, 0, 1]), "event 0x3e, 0x01, status 0x00");
        assert_eq!(told(&[4, 0x08, 4, 6, 1, 0, 0]), "event 0x08, status 0x06");
        assert_eq!(told(&[1, 0x16, 0x20, 2, 1, 0]), "command 0x2016");
        assert_eq!(trace(&[4, 0x13, 5, 1, 1, 0, 1, 0]), None);
    }

    #[test]
    fn connections() {
        assert_eq!(connection(&[4, 0x3E, 19, 1, 0, 0x01, 0x02, 1]), Some(0x201));
        assert_eq!(connection(&[4, 0x3E, 19, 1, 2, 0x01, 0x02, 1]), None, "one that came to nothing");
        assert_eq!(ended(&[4, 0x05, 4, 0, 0x01, 0x02, 0x13]), Some(0x201));
        assert_eq!(interval_us(&[4, 0x3E, 10, 3, 0, 1, 2, 12, 0, 0, 0, 72, 0]), Some(15_000));
        assert_eq!(data(&[2, 0x01, 0x02, 7, 0, 3, 0, 4, 0, 0x1B, 1, 0]), Some((0x201, true)));
        assert_eq!(data(&[2, 0x01, 0x22, 7, 0, 3, 0, 4, 0, 0x03, 1, 0]), Some((0x201, false)));
        let done = [4, 0x13, 9, 2, 0x01, 0x02, 3, 0, 0x02, 0x02, 1, 0];
        assert_eq!([0x201, 0x202, 0x203].map(|connection| sent(&done, connection)), [3, 1, 0]);
    }
}
