//! What the kernel's Bluetooth is asked over its management channel, and what it tells there (the kernel's `include/net/bluetooth/mgmt.h`).

use crate::base::code::{hex, unhex};
use crate::base::lines::values;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const HEADER_BYTES: usize = 6;
const SET_POWERED: u16 = 0x0005;
const SET_BONDABLE: u16 = 0x0009;
const SET_LOW_ENERGY: u16 = 0x000D;
const SET_LOCAL_NAME: u16 = 0x000F;
const LOAD_KEYS: u16 = 0x0013;
const SET_IO_CAPABILITY: u16 = 0x0018;
const DISCONNECT: u16 = 0x0014;
const CONFIRM_REPLY: u16 = 0x001C;
const REFUSE_REPLY: u16 = 0x001D;
const SET_CLASSIC: u16 = 0x002A;
const SET_SECURE_CONNECTIONS: u16 = 0x002D;
const LOAD_IDENTITIES: u16 = 0x0030;
const ADD_ADVERTISING: u16 = 0x003E;
const REMOVE_ADVERTISING: u16 = 0x003F;
const SET_APPEARANCE: u16 = 0x0043;
const COMPLETE: u16 = 0x0001;
const STATUS: u16 = 0x0002;
const INDEX_ADDED: u16 = 0x0004;
const NEW_KEY: u16 = 0x000A;
const CONNECTED: u16 = 0x000B;
const DISCONNECTED: u16 = 0x000C;
const CONFIRM: u16 = 0x000F;
const PAIRING_FAILED: u16 = 0x0011;
const NEW_IDENTITY: u16 = 0x0018;
// A device without a screen or keys to compare a number by, so that a computer pairs without one.
const NO_INPUT_NO_OUTPUT: u8 = 3;
const NAME_BYTES: usize = 249;
const SHORT_NAME_BYTES: usize = 11;
/// What the device is to a computer that looks for one.
pub(crate) const KEYBOARD: u16 = 0x03C1;
const INSTANCE: u8 = 1;
// Flags of an advertisement: connectable, in the open for a pairing or its flags kept, the appearance, the name.
const CONNECTABLE: u32 = 1;
const DISCOVERABLE: u32 = 1 << 1;
const MANAGED_FLAGS: u32 = 1 << 3;
const APPEARANCE: u32 = 1 << 5;
const LOCAL_NAME: u32 = 1 << 6;
const SOME_SERVICES: u8 = 0x02;
const ADDRESS_BYTES: usize = 7;
const KEY_BYTES: usize = 36;
const IDENTITY_BYTES: usize = 23;
const KEY_LINE: &str = "key";
const IDENTITY_LINE: &str = "identity";

/// A command: its number and what it takes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Command {
    pub(crate) number: u16,
    content: Vec<u8>,
}

impl Command {
    fn new(number: u16, content: impl Into<Vec<u8>>) -> Command {
        Command { number, content: content.into() }
    }

    /// True where the keyboard is none without it.
    pub(crate) const fn is_needed(&self) -> bool {
        matches!(self.number, SET_LOW_ENERGY | SET_POWERED | ADD_ADVERTISING)
    }

    /// The command's bytes for the controller of that index.
    pub fn to_bytes(&self, index: u16) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_BYTES + self.content.len());
        for word in [self.number, index, self.content.len() as u16] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(&self.content);
        bytes
    }
}

/// The keys a computer paired by, as the kernel gave them and takes them back at the next start.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Bond {
    keys: Vec<Vec<u8>>,
    identity: Option<Vec<u8>>,
}

impl Bond {
    pub(crate) fn is_none(&self) -> bool {
        self.keys.is_empty()
    }

    /// True for the address the kernel knows the paired computer by.
    pub(crate) fn is_with(&self, address: &[u8]) -> bool {
        self.keys.first().is_some_and(|key| key[..ADDRESS_BYTES] == *address)
    }

    /// The bond as its file's lines.
    pub fn to_text(&self) -> String {
        let keys = self.keys.iter().map(|key| format!("{KEY_LINE} {}\n", hex(key)));
        keys.chain(self.identity.iter().map(|identity| format!("{IDENTITY_LINE} {}\n", hex(identity)))).collect()
    }

    /// The bond a file tells; a line that is none is passed over.
    pub(crate) fn parse(text: &str) -> Bond {
        let read = |key, bytes| values(text, key).filter_map(unhex).filter(move |value| value.len() == bytes);
        Bond { keys: read(KEY_LINE, KEY_BYTES).collect(), identity: read(IDENTITY_LINE, IDENTITY_BYTES).last() }
    }

    // One computer at a time: another's key begins a new bond.
    fn add_key(&mut self, key: &[u8]) {
        if self.keys.iter().any(|kept| kept[..ADDRESS_BYTES] != key[..ADDRESS_BYTES]) {
            self.keys.clear();
        }
        let role = |key: &[u8]| (key[ADDRESS_BYTES], key[ADDRESS_BYTES + 1]);
        self.keys.retain(|kept| role(kept) != role(key));
        self.keys.push(key.to_vec());
    }
}

fn counted(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut content = (entries.len() as u16).to_le_bytes().to_vec();
    content.extend(entries.iter().flatten());
    content
}

fn local_name(name: &str) -> Vec<u8> {
    let mut content = Vec::new();
    for room in [NAME_BYTES, SHORT_NAME_BYTES] {
        // The last byte ends the name.
        let end = content.len() + room;
        content.extend(name.bytes().take(room - 1));
        content.resize(end, 0);
    }
    content
}

/// The commands that make a new controller a keyboard of that name, which the computer of `bond` may come back to; low energy goes on before the classic half goes off, as one of them has to be.
pub(crate) fn set_up(name: &str, bond: &Bond) -> Vec<Command> {
    Vec::from([
        Command::new(SET_LOW_ENERGY, [1]),
        Command::new(SET_CLASSIC, [0]),
        Command::new(SET_SECURE_CONNECTIONS, [1]),
        Command::new(SET_IO_CAPABILITY, [NO_INPUT_NO_OUTPUT]),
        Command::new(SET_BONDABLE, [0]),
        Command::new(SET_LOCAL_NAME, local_name(name)),
        Command::new(SET_APPEARANCE, KEYBOARD.to_le_bytes()),
        Command::new(LOAD_KEYS, counted(&bond.keys)),
        Command::new(LOAD_IDENTITIES, counted(bond.identity.as_slice())),
        Command::new(SET_POWERED, [1]),
    ])
}

/// The commands that show the keyboard to every computer, which may then pair, or to the one it is paired with alone.
pub(crate) fn show(is_pairing: bool, service: u16) -> [Command; 2] {
    let flags = CONNECTABLE | APPEARANCE | LOCAL_NAME | if is_pairing { DISCOVERABLE } else { MANAGED_FLAGS };
    let [low, high] = service.to_le_bytes();
    let services = [3, SOME_SERVICES, low, high];
    let mut advertisement = Vec::from([INSTANCE]);
    advertisement.extend(flags.to_le_bytes());
    // No duration and no end of its own.
    advertisement.extend([0; 4]);
    advertisement.extend([services.len() as u8, 0]);
    advertisement.extend(services);
    [Command::new(SET_BONDABLE, [u8::from(is_pairing)]), Command::new(ADD_ADVERTISING, advertisement)]
}

/// The answer to a computer that asks to pair.
pub(crate) fn confirm(address: &[u8], is_allowed: bool) -> Command {
    Command::new(if is_allowed { CONFIRM_REPLY } else { REFUSE_REPLY }, address)
}

/// The command that ends the connection with a computer.
pub(crate) fn disconnect(address: &[u8]) -> Command {
    Command::new(DISCONNECT, address)
}

/// The commands that end every connection and take the controller's power; it shows to nobody first, so that no computer comes back meanwhile.
pub(crate) fn power_off() -> [Command; 2] {
    [Command::new(REMOVE_ADVERTISING, [INSTANCE]), Command::new(SET_POWERED, [0])]
}

/// What the kernel tells.
#[derive(PartialEq, Eq, Debug)]
pub(crate) enum Event {
    // A controller is there, of that index.
    Added(u16),
    // A command's end, by its number, with its status: 0 for done.
    Ended(u16, u8),
    // By the computer's address.
    Connected(Vec<u8>),
    Disconnected,
    // A computer asks to pair, by its address.
    Confirm(Vec<u8>),
    PairingFailed(u8),
    // A pairing gave a key to keep in the bond.
    Kept,
    // A pairing gave one that is good for this connection alone.
    Unbonded,
    Other,
}

/// Reads one message of the kernel's; the keys it tells go into `bond`.
pub(crate) fn read(message: &[u8], bond: &mut Bond) -> Option<Event> {
    let word = |at: usize| Some(u16::from_le_bytes(message.get(at..at + 2)?.try_into().ok()?));
    let (number, index, length) = (word(0)?, word(2)?, usize::from(word(4)?));
    let content = message.get(HEADER_BYTES..HEADER_BYTES + length)?;
    Some(match number {
        INDEX_ADDED => Event::Added(index),
        COMPLETE | STATUS => Event::Ended(word(HEADER_BYTES)?, *content.get(2)?),
        CONNECTED => Event::Connected(content.get(..ADDRESS_BYTES)?.to_vec()),
        DISCONNECTED => Event::Disconnected,
        CONFIRM => Event::Confirm(content.get(..ADDRESS_BYTES)?.to_vec()),
        PAIRING_FAILED => Event::PairingFailed(*content.get(ADDRESS_BYTES)?),
        // The first byte tells whether the key outlives the connection.
        NEW_KEY if *content.first()? != 0 => {
            bond.add_key(content.get(1..=KEY_BYTES)?);
            Event::Kept
        }
        NEW_KEY => Event::Unbonded,
        // It comes before the key it belongs to, which alone ends a pairing.
        NEW_IDENTITY if *content.first()? != 0 => {
            bond.identity = Some(content.get(ADDRESS_BYTES..ADDRESS_BYTES + IDENTITY_BYTES)?.to_vec());
            Event::Other
        }
        _ => Event::Other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(number: u16, content: &[u8]) -> Vec<u8> {
        Command::new(number, content).to_bytes(3)
    }

    fn key(address: u8, kind: u8) -> Vec<u8> {
        let mut key = Vec::from([address; KEY_BYTES]);
        key[ADDRESS_BYTES] = kind;
        key
    }

    #[test]
    fn command_bytes() {
        let commands = set_up("R1", &Bond::default());
        assert_eq!(commands[0].to_bytes(2), [0x0D, 0, 2, 0, 1, 0, 1]);
        let name = commands.iter().find(|command| command.number == SET_LOCAL_NAME).unwrap();
        assert_eq!(
            (name.content.len(), &name.content[..3], &name.content[249..252]),
            (260, &b"R1\0"[..], &b"R1\0"[..])
        );
        assert_eq!(commands.last().unwrap().number, SET_POWERED);
        let [bondable, shown] = show(true, 0x1812);
        assert_eq!(bondable.content, [1]);
        assert_eq!(shown.content, [1, 0x63, 0, 0, 0, 0, 0, 0, 0, 4, 0, 3, 2, 0x12, 0x18]);
        assert_eq!(show(false, 0x1812)[1].content[1], 0x69, "not discoverable");
    }

    #[test]
    fn events_read() {
        let mut bond = Bond::default();
        let mut read = |number, content: &[u8]| read(&message(number, content), &mut bond);
        assert_eq!(read(INDEX_ADDED, &[]), Some(Event::Added(3)));
        assert_eq!(read(COMPLETE, &[5, 0, 0, 1, 2, 3, 4]), Some(Event::Ended(SET_POWERED, 0)));
        assert_eq!(read(STATUS, &[5, 0, 3]), Some(Event::Ended(SET_POWERED, 3)));
        assert_eq!(
            read(CONFIRM, &[1, 2, 3, 4, 5, 6, 1, 1, 0, 0, 0, 0]),
            Some(Event::Confirm([1, 2, 3, 4, 5, 6, 1].into()))
        );
        assert_eq!(read(CONNECTED, &[9; 13]), Some(Event::Connected([9; ADDRESS_BYTES].into())));
        assert_eq!(read(STATUS, &[5]), None, "cut short");
        assert_eq!(read(0x0006, &[0, 0, 0, 0]), Some(Event::Other));
    }

    #[test]
    fn bond_kept_and_read() {
        let mut bond = Bond::default();
        let stored = |entry: &[u8]| [&[1], entry].concat();
        assert_eq!(read(&message(NEW_KEY, &[&[0], &key(1, 0)[..]].concat()), &mut bond), Some(Event::Unbonded));
        assert!(bond.is_none(), "a key of this connection alone is not kept");
        for (address, kind) in [(1, 0), (1, 2), (1, 2)] {
            assert_eq!(read(&message(NEW_KEY, &stored(&key(address, kind))), &mut bond), Some(Event::Kept));
        }
        assert_eq!(bond.keys.len(), 2, "one of each kind");
        assert!(bond.is_with(&[1; ADDRESS_BYTES]) && !bond.is_with(&[2; ADDRESS_BYTES]));
        let identity = [7; IDENTITY_BYTES];
        let told = [&[1][..], &[9; 6], &identity].concat();
        assert_eq!(read(&message(NEW_IDENTITY, &told), &mut bond), Some(Event::Other));
        assert_eq!(bond.identity.as_deref(), Some(&identity[..]));
        assert!(Bond::parse(&bond.to_text()) == bond && Bond::parse("key 12\nfoo").is_none());
        let load = set_up("R1", &bond).into_iter().find(|command| command.number == LOAD_KEYS).unwrap();
        assert_eq!((load.content.len(), load.content[0]), (2 + 2 * KEY_BYTES, 2));
        read(&message(NEW_KEY, &stored(&key(2, 0))), &mut bond);
        assert_eq!(bond.keys, [key(2, 0)], "another computer takes the first one's place");
    }
}
