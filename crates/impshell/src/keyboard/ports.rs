use crate::storage::nvram;
use crate::sys::{self, check, check_count};
use crate::wifi::radio::open_bluetooth;
use r1_funcore::domain::device::BLUETOOTH_FILE;
use r1_funcore::domain::keyboard::Port;
use r1_funcore::hw::bluetooth::hci::{ADDRESS_BYTES, READ_BYTES};
use r1_funcore::storage::NVRAM;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::thread;
use std::time::Duration;

const HOST: &str = "/dev/vhci";
const PROTOCOL_L2CAP: libc::c_int = 0;
const PROTOCOL_HCI: libc::c_int = 1;
const NO_CONTROLLER: u16 = 0xFFFF;
const CONTROL_CHANNEL: u16 = 3;
const ATTRIBUTES: u16 = 4;
const LOW_ENERGY_PUBLIC: u8 = 1;
const SECURITY_LEVEL: libc::c_int = 274;
const SECURITY: libc::c_int = 4;
const FULL_WAIT: Duration = Duration::from_millis(30);
const FULL_TRIES: u32 = 100;

#[repr(C)]
struct HciAddress {
    family: u16,
    device: u16,
    channel: u16,
}

#[repr(C)]
#[derive(Default)]
struct L2capAddress {
    family: u16,
    service: u16,
    address: [u8; ADDRESS_BYTES],
    channel: u16,
    address_type: u8,
}

#[repr(C)]
#[derive(Default)]
struct Security {
    level: u8,
    key_bytes: u8,
}

fn bind<T>(socket: &OwnedFd, address: &T) -> io::Result<()> {
    let length = size_of::<T>() as libc::socklen_t;
    check(unsafe { libc::bind(socket.as_raw_fd(), std::ptr::from_ref(address).cast(), length) }).map(drop)
}

fn open_manager() -> io::Result<OwnedFd> {
    let socket = sys::socket(libc::AF_BLUETOOTH, libc::SOCK_RAW | libc::SOCK_NONBLOCK, PROTOCOL_HCI)?;
    let family = libc::AF_BLUETOOTH as u16;
    bind(&socket, &HciAddress { family, device: NO_CONTROLLER, channel: CONTROL_CHANNEL })?;
    Ok(socket)
}

// Computers connect to the attributes' own channel.
fn open_door() -> io::Result<OwnedFd> {
    let socket = sys::socket(libc::AF_BLUETOOTH, libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK, PROTOCOL_L2CAP)?;
    let family = libc::AF_BLUETOOTH as u16;
    let address =
        L2capAddress { family, channel: ATTRIBUTES, address_type: LOW_ENERGY_PUBLIC, ..L2capAddress::default() };
    bind(&socket, &address)?;
    check(unsafe { libc::listen(socket.as_raw_fd(), 1) })?;
    Ok(socket)
}

fn read_socket(socket: &OwnedFd, buffer: &mut [u8]) -> io::Result<usize> {
    check_count(unsafe { libc::recv(socket.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), 0) })
}

fn write_socket(socket: &OwnedFd, bytes: &[u8]) -> io::Result<()> {
    let sent = unsafe { libc::send(socket.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), libc::MSG_NOSIGNAL) };
    check_count(sent).map(drop)
}

// The chip's driver takes a packet whole or, while its buffer is full, not at all.
fn write_chip(mut chip: &File, bytes: &[u8]) -> io::Result<()> {
    for _ in 0..FULL_TRIES {
        match chip.write(bytes) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(FULL_WAIT),
            result => return result.map(drop),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

/// The address the factory gave the chip's Bluetooth.
pub(super) fn read_address() -> io::Result<[u8; ADDRESS_BYTES]> {
    let file = nvram::files(NVRAM)?.read(BLUETOOTH_FILE)?;
    file.first_chunk().copied().ok_or_else(|| sys::invalid("the file is too short"))
}

/// What the keyboard's thread reads from and writes to, while the chip is on.
pub(super) struct Ports {
    computer: Option<OwnedFd>,
    door: OwnedFd,
    manager: OwnedFd,
    // The virtual controller goes before the chip's power, and the driver's node last.
    host: File,
    chip: File,
    _driver: File,
}

impl Ports {
    /// Powers the chip's Bluetooth up and opens the kernel's.
    pub fn open() -> io::Result<Ports> {
        let (chip, driver) = open_bluetooth()?;
        Ports::over(chip, driver)
    }

    fn over(chip: File, driver: File) -> io::Result<Ports> {
        let named = |name: &'static str| move |e: io::Error| io::Error::new(e.kind(), format!("{name}: {e}"));
        let (manager, door) = (open_manager().map_err(named("mgmt"))?, open_door().map_err(named("l2cap"))?);
        let host = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(HOST);
        Ok(Ports { computer: None, door, manager, host: host.map_err(named(HOST))?, chip, _driver: driver })
    }

    /// The descriptors to wait on, by what each brings.
    pub(super) fn fds(&self) -> [(RawFd, Port); 3] {
        let (chip, host) = (self.chip.as_raw_fd(), self.host.as_raw_fd());
        [(chip, Port::Chip), (host, Port::Host), (self.manager.as_raw_fd(), Port::Manager)]
    }

    /// Readable once a computer connects.
    pub(super) fn door_fd(&self) -> RawFd {
        self.door.as_raw_fd()
    }

    /// Takes the connection of a computer in the place of any before; gives its descriptor.
    pub(super) fn greet(&mut self) -> io::Result<RawFd> {
        let flags = libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
        let (address, length) = (std::ptr::null_mut(), std::ptr::null_mut());
        let fd = check(unsafe { libc::accept4(self.door.as_raw_fd(), address, length, flags) })?;
        self.computer = Some(unsafe { OwnedFd::from_raw_fd(fd) });
        Ok(fd)
    }

    /// The computer's descriptor, where one is connected.
    pub(super) fn computer_fd(&self) -> Option<RawFd> {
        self.computer.as_ref().map(AsRawFd::as_raw_fd)
    }

    pub(super) fn hang_up(&mut self) {
        self.computer = None;
    }

    /// The security of the computer's connection.
    pub(super) fn level(&self) -> Option<u8> {
        let (mut security, mut length) = (Security::default(), size_of::<Security>() as libc::socklen_t);
        let value = (&raw mut security).cast();
        check(unsafe { libc::getsockopt(self.computer_fd()?, SECURITY_LEVEL, SECURITY, value, &mut length) }).ok()?;
        Some(security.level)
    }

    /// Reads what is there; none while nothing is.
    pub fn read(&self, port: Port) -> io::Result<Option<Vec<u8>>> {
        let mut buffer = vec![0u8; READ_BYTES];
        let count = match port {
            Port::Chip => (&self.chip).read(&mut buffer),
            Port::Host => (&self.host).read(&mut buffer),
            Port::Manager => read_socket(&self.manager, &mut buffer),
            Port::Computer => self
                .computer
                .as_ref()
                .map_or(Ok(0), |computer| read_socket(computer, &mut buffer))
                .and_then(|count| if count == 0 { Err(io::ErrorKind::ConnectionReset.into()) } else { Ok(count) }),
        };
        match count {
            Ok(0) => Ok(None),
            Ok(count) => {
                buffer.truncate(count);
                Ok(Some(buffer))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn write(&self, port: Port, bytes: &[u8]) -> io::Result<()> {
        match port {
            Port::Chip => write_chip(&self.chip, bytes),
            Port::Host => (&self.host).write_all(bytes),
            Port::Manager => write_socket(&self.manager, bytes),
            Port::Computer => self.computer.as_ref().map_or(Ok(()), |computer| write_socket(computer, bytes)),
        }
    }
}
