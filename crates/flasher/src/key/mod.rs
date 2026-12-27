//! The keys to the services on this computer: asked for, pasted or typed without being shown, checked with their services before they go anywhere, then given to a flash, handed to a running R1, or shown as the QR code the R1's key window scans.

mod check;
mod terminal;

use crate::link::Choice;
use crate::link::console::{self, Console};
use crate::prompt::{self, Attempt};
use crate::{Result, remote};
use nusb::DeviceInfo;
use r1_funcore::ai::key::Service;
use r1_funcore::domain::console::answer::KEY_STORED;
use r1_funcore::domain::console::command::Command;
use r1_funcore::domain::console::wire::ReplyLine;

const FOR_KEY: &str = "Claude or Gemini key, pasted or typed, not shown: ";

// The question asked before a flash for each service's key.
fn for_service(service: Service) -> String {
    format!("{} key for the R1, pasted or typed, not shown (Enter flashes without one): ", service.to_name())
}

// A key asked for until one that its service takes is given, of `wanted` where that is one, or none is: an empty line, or the input's end. Where the input is no terminal its first line alone is taken, and one that does not work is an error.
fn asked(question: &str, wanted: Option<Service>) -> Result<Option<String>> {
    prompt::ask(question, |given| {
        let Some(given) = given.filter(|given| !given.trim().is_empty()) else {
            return Ok(Attempt::Taken(None));
        };
        if let Some(why) = check::refused(&given, wanted) {
            return Ok(Attempt::Refused(why.into()));
        }
        let key = given.trim().to_string();
        eprintln!("the service takes the key, {} characters", key.chars().count());
        Ok(Attempt::Taken(Some(key)))
    })
}

// True if the R1 runs r1metal and says in time that it keeps a key to each service.
pub(crate) fn kept_on(device: &DeviceInfo) -> bool {
    if !console::is_r1metal(device) {
        return false;
    }
    let mut kept = false;
    let asked = Console::ask_at_once(device, &Command::Key(None), |line| kept |= line == ReplyLine::Data(KEY_STORED));
    asked.is_ok() && kept
}

// The keys a flash gives the R1, each asked for; none where none is given.
pub(crate) fn for_flash() -> Result<Vec<String>> {
    let mut keys = Vec::new();
    for service in Service::ALL {
        keys.extend(asked(&for_service(service), Some(service))?);
    }
    Ok(keys)
}

/// `r1 key`: a key asked for and checked, then handed to the chosen R1, which keeps it in place of any before to the same service; with `qr` shown as a code instead, for the R1's key window to scan.
pub fn set(choice: &Choice, qr: bool) -> Result<()> {
    let key = asked(FOR_KEY, None)?.ok_or("no key given")?;
    if qr {
        let (code, side) = terminal::code(&key).ok_or("the key is too long for a QR code")?;
        terminal::room_for(side)?;
        print!("{code}");
        eprintln!("on the R1: API KEYS, SCAN QR CODE, and its camera to the code");
        return Ok(());
    }
    remote::running_console(choice)?.run(&Command::Key(Some(key)), remote::show)?;
    eprintln!("the R1 keeps the key");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_name_the_service() {
        assert!(for_service(Service::Gemini).starts_with("Gemini key for the R1"));
        let parsed = crate::tests::parsed("r1 key --qr");
        assert!(matches!(parsed, Some((_, crate::Task::Key { qr: true }))));
    }
}
