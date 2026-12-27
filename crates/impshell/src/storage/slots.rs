use crate::sys::devnodes;
use r1_funcore::fs::kedump;
use r1_funcore::hw::slots::{self, ControlError, Mark};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;

const LOG_STORE: &str = "/proc/pl_lk";
const BOOTED: &[u8] = b"0";

fn running_slot(cmdline: &str) -> io::Result<usize> {
    let suffix = slots::suffix(cmdline).ok_or_else(|| io::Error::other(slots::NO_SUFFIX))?;
    slots::index(suffix).ok_or_else(|| io::Error::other(slots::to_unknown_text(suffix)))
}

fn open_partition(name: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).open(devnodes::partition_node(name)?)
}

fn change_control(
    file: &File,
    change: impl FnOnce(&mut [u8; slots::CONTROL_SIZE]) -> Result<(), ControlError>,
) -> io::Result<()> {
    let mut block = [0u8; slots::CONTROL_SIZE];
    file.read_exact_at(&mut block, slots::CONTROL_OFFSET)?;
    change(&mut block).map_err(|e| io::Error::other(e.message()))?;
    file.write_all_at(&block, slots::CONTROL_OFFSET)?;
    file.sync_all()
}

/// Writes `images`, each to its partition of the slot not running, and has the bootloader choose that slot at the next start; a write cut short leaves it a slot the bootloader never chooses.
pub fn write_spare(cmdline: &str, images: &[(&str, &[u8])]) -> io::Result<()> {
    let (spare, suffix) =
        slots::spare(running_slot(cmdline)?).ok_or_else(|| io::Error::other(ControlError::NoSuchSlot.message()))?;
    let control = open_partition(slots::MISC_PARTITION)?;
    change_control(&control, |block| slots::close(block, spare))?;
    for (partition, bytes) in images {
        let file = open_partition(&format!("{partition}{suffix}"))?;
        file.write_all_at(bytes, 0)?;
        file.sync_all()?;
    }
    change_control(&control, |block| slots::activate(block, spare))
}

/// Marks the slot on the kernel command line as booted.
pub fn mark_booted(cmdline: &str) -> io::Result<Mark> {
    let slot = running_slot(cmdline)?;
    let file = open_partition(slots::MISC_PARTITION)?;
    let mut block = [0u8; slots::CONTROL_SIZE];
    file.read_exact_at(&mut block, slots::CONTROL_OFFSET)?;
    let mark = slots::mark_successful(&mut block, slot).map_err(|e| io::Error::other(e.message()))?;
    if mark == Mark::Dirty {
        file.write_all_at(&block, slots::CONTROL_OFFSET)?;
        file.sync_all()?;
    }
    Ok(mark)
}

/// Tells the log store the boot came up; it records that in expdb, whose node is made first.
pub fn tell_booted() -> io::Result<()> {
    devnodes::partition_node(kedump::PARTITION)?;
    fs::write(LOG_STORE, BOOTED)
}
