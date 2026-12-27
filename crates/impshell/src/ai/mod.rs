pub mod aloud;
pub mod chat;
pub mod image;
pub mod keys;
pub mod live;
mod request;
mod session;
pub mod transcript;
pub mod write;

pub use session::Session;

use crate::net::pool::Pool;
use crate::storage::Data;
use crate::sync::wait_for;
use crate::sys::lock;
use crate::wifi::radio::{Hold, NetworkDown, Online};
use crate::{clock, log};
use r1_funcore::ai::account::{State, Terms};
use r1_funcore::ai::fault::Fault;
use r1_funcore::ai::key::{self, Kept, Service};
use r1_funcore::ai::ledger::{self, Ledger};
use r1_funcore::ai::models::{Task, Thinking};
use r1_funcore::ai::refusal::Refusal;
use r1_funcore::base::time::Moment;
use r1_funcore::storage::AI;
use request::Key;
use std::io;
use std::sync::{Arc, Condvar, Mutex};

struct Shared {
    data: Data,
    online: Online,
    pool: Pool,
    state: Mutex<State>,
    ledger_return: Condvar,
}

/// The handle of the keys, the ledger and the connections, for every thread that asks a service.
#[derive(Clone)]
pub struct Account(Arc<Shared>);

impl Account {
    /// The account whose keys and ledger are on `data`, which reaches the services through `online`.
    pub fn new(data: Data, online: Online) -> Account {
        let state = Mutex::new(State::default());
        Account(Arc::new(Shared { data, online, pool: Pool::default(), state, ledger_return: Condvar::new() }))
    }

    fn read_key(&self, service: Service) -> io::Result<Option<String>> {
        let text = self.0.data.text(AI, service.to_file())?;
        Ok(text.as_deref().and_then(key::parse_file).map(String::from))
    }

    // The key to a service for work paid for anew, which waits while the month's cost is at the owner's limit.
    fn paying(&self, service: Service) -> Result<Key, Fault> {
        let secret = self.read_key(service)?.ok_or(Fault::NoKey(service))?;
        let key = Key { secret, account: self.clone() };
        self.check_limit()?;
        Ok(key)
    }

    fn check_limit(&self) -> Result<(), Fault> {
        let terms = lock(&self.0.state).terms;
        if !terms.is_limited() {
            return Ok(());
        }
        let now = Moment::from_seconds(clock::local());
        self.with_ledger(|ledger| Ok(terms.check_limit(ledger, now.year, now.month)))
            .map_err(|e| Fault::Temporary(format!("the book of what the services were paid: {e}")))?
    }

    /// Takes the owner's terms: each use's model and the month's limit.
    pub fn set_terms(&self, terms: Terms) {
        lock(&self.0.state).terms = terms;
    }

    fn thinking(&self, task: Task) -> Thinking {
        lock(&self.0.state).terms.thinking(task)
    }

    // The services whose key is stored.
    fn kept(&self) -> io::Result<Kept> {
        Service::ALL.into_iter().try_fold(Kept::default(), |kept, service| {
            Ok(if self.read_key(service)?.is_some() { kept.with(service) } else { kept })
        })
    }

    /// Fails where no key to that service is stored, or where the partition cannot tell.
    pub fn check_key(&self, service: Service) -> Result<(), Fault> {
        match self.read_key(service) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(Fault::NoKey(service)),
            Err(e) => Err(Fault::Temporary(format!("the key: {e}"))),
        }
    }

    /// Holds the network for a service, once a key to it is known to be stored.
    pub fn hold(&self, service: Service) -> Result<Hold, Fault> {
        self.check_key(service)?;
        self.0.online.hold()
    }

    /// `hold` as `Online::hold_quietly` does, for a holder that had the time asked in an earlier stay.
    pub fn hold_quietly(&self, service: Service) -> Result<Hold, Fault> {
        self.check_key(service)?;
        self.0.online.hold_quietly()
    }

    /// `hold` into `slot` as `Online::keep` does; returns the stay's end.
    pub fn keep_hold(&self, service: Service, slot: &mut Option<Hold>) -> Result<NetworkDown, Fault> {
        self.check_key(service)?;
        self.0.online.keep(slot)
    }

    // Stores a key, in place of any before it to the same service, which it returns.
    fn write_key(&self, key: &str) -> io::Result<Service> {
        let service = Service::of_key(key).ok_or_else(|| io::Error::other("a key of no service"))?;
        self.0.data.put(AI, service.to_file(), key::to_file_text(key).as_bytes())?;
        Ok(service)
    }

    fn remove_key(&self, service: Service) -> io::Result<()> {
        self.0.data.remove(AI, service.to_file())
    }

    fn note_refusal(&self, status: Option<u16>, refusal: &Refusal) {
        lock(&self.0.state).note_refused(refusal.is_of_unknown_key(status));
    }

    /// True once after a service refused its stored key.
    pub fn take_refused(&self) -> bool {
        lock(&self.0.state).take_refused()
    }

    fn read_ledger(&self) -> io::Result<Ledger> {
        let text = self.0.data.text(AI, ledger::FILE)?;
        Ok(text.map_or_else(Ledger::default, |text| Ledger::parse(&text)))
    }

    fn with_ledger<T>(&self, change: impl FnOnce(&mut Ledger) -> io::Result<T>) -> io::Result<T> {
        let loan = wait_for(&self.0.ledger_return, &self.0.state, |state| state.ledger.take());
        let (ledger, result) = match loan.map_or_else(|| self.read_ledger(), Ok) {
            Ok(mut ledger) => {
                let result = change(&mut ledger);
                (Some(ledger), result)
            }
            Err(e) => (None, Err(e)),
        };
        lock(&self.0.state).ledger.give(ledger);
        self.0.ledger_return.notify_all();
        result
    }

    fn change_ledger(&self, change: impl FnOnce(&mut Ledger) -> bool) -> io::Result<()> {
        self.with_ledger(|ledger| {
            if !change(ledger) {
                return Ok(());
            }
            self.0.data.put(AI, ledger::FILE, ledger.to_text().as_bytes())
        })
    }

    // Books what `add` enters in the month the clock tells; the ledger is written where `add` says it entered anything.
    fn add(&self, add: impl FnOnce(&mut Ledger, u32, u8) -> bool) {
        let now = Moment::from_seconds(clock::local());
        if let Err(e) = self.change_ledger(|ledger| add(ledger, now.year, now.month)) {
            log!("ai: the book of what the services were paid: {e}");
        }
    }

    pub fn ledger(&self) -> io::Result<Ledger> {
        self.with_ledger(|ledger| Ok(ledger.clone()))
    }

    /// Removes `kinds` from the ledger, which is stored where it held any of them.
    pub fn forget(&self, kinds: &[ledger::Kind]) -> io::Result<()> {
        self.change_ledger(|ledger| ledger.forget(kinds))
    }

    pub fn drop_ended_connections(&self) {
        self.0.pool.drop_ended();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use r1_funcore::ai::ledger::{Entry, Kind};

    pub(super) const CLAUDE_KEY: &str = "sk-ant-Fake0Key_-9";
    pub(super) const GEMINI_KEY: &str = "AIzaFake0Key_-9";

    pub(crate) fn unusable() -> Account {
        Account::new(Data::unusable(), crate::wifi::radio::tests::without_networks().online())
    }

    #[test]
    fn no_partition_no_key() {
        let radio = crate::wifi::radio::tests::without_networks();
        let account = Account::new(Data::unusable(), radio.online());
        assert!(
            account.kept().is_err() && account.ledger().is_err(),
            "without a partition there is no key and no book"
        );
        assert!(matches!(account.paying(Service::Claude), Err(Fault::Temporary(_))), "nor one to ask with");
        assert!(account.write_key(CLAUDE_KEY).is_err(), "and none is kept");
        assert!(account.remove_key(Service::Claude).is_err(), "nor taken away");
        let refusal = |code: &str| Refusal { code: code.into(), message: "x".into() };
        account.note_refusal(Some(401), &refusal("permission_error"));
        assert!(!account.take_refused(), "only a service that does not know the key refuses it");
        account.clone().note_refusal(Some(401), &refusal("authentication_error"));
        assert!(account.take_refused() && !account.take_refused(), "told once, to every clone of the account");
        assert!(
            matches!(account.check_key(Service::Gemini), Err(Fault::Temporary(text)) if text.starts_with("the key: "))
        );
        assert!(
            matches!(account.hold(Service::Gemini), Err(Fault::Temporary(_)))
                && matches!(account.hold_quietly(Service::Gemini), Err(Fault::Temporary(_)))
                && matches!(account.keep_hold(Service::Gemini, &mut None), Err(Fault::Temporary(_)))
                && radio.is_off(),
            "where no key can be read the network is not held for nothing"
        );
    }

    #[test]
    fn limit_holds_back_paid_work() {
        let root = crate::storage::scratch("limit");
        let account = Account::new(Data::with_root(&root), crate::wifi::radio::tests::without_networks().online());
        assert!(matches!(account.paying(Service::Claude), Err(Fault::NoKey(Service::Claude))));
        assert_eq!(account.write_key(CLAUDE_KEY).unwrap(), Service::Claude);
        assert_eq!(account.kept().unwrap().missing(), Some(Service::Gemini), "each service has a key of its own");
        let now = Moment::from_seconds(clock::local());
        let mut ledger = Ledger::default();
        ledger.add(now.year, now.month, Entry::one(Kind::Rundown), 2_000_000);
        account.0.data.put(AI, ledger::FILE, ledger.to_text().as_bytes()).unwrap();
        assert!(account.paying(Service::Claude).is_ok(), "no limit, no hold");
        account.set_terms(Terms { limit: Some(2), ..Terms::default() });
        assert!(matches!(account.paying(Service::Claude), Err(Fault::Limit)), "two dollars spent of two");
        account.set_terms(Terms { limit: Some(5), ..Terms::default() });
        assert!(account.paying(Service::Claude).is_ok(), "a higher limit lets work through");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn forget_keeps_month_cost() {
        let root = crate::storage::scratch("forget");
        let account = Account::new(Data::with_root(&root), crate::wifi::radio::tests::without_networks().online());
        let mut ledger = Ledger::default();
        ledger.add(2026, 10, Entry::one(Kind::Auto), 2_000);
        ledger.add(2026, 10, Entry::one(Kind::Rundown), 15_583);
        account.0.data.put(AI, ledger::FILE, ledger.to_text().as_bytes()).unwrap();
        account.forget(&ledger::SIGNAL).unwrap();
        ledger.forget(&ledger::SIGNAL);
        let text = std::fs::read_to_string(root.join(AI).join(ledger::FILE)).unwrap();
        assert_eq!((Ledger::parse(&text), account.ledger().unwrap()), (ledger.clone(), ledger), "kept and held");
        account.forget(&ledger::SIGNAL).unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(unusable().forget(&ledger::SIGNAL).is_err(), "no book without a partition");
    }
}
