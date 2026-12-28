use super::Screen;
use crate::storage::safe::MAX_LENGTH;
use crate::ui::Ui;
use crate::ui::edit::secret_cells;
use crate::ui::keys::Keyboard;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KeyboardId {
    Password,
    Pin,
    Passphrase,
    Chat,
    Pokedex,
    Signal,
    Web,
    Spelling,
    CallSearch,
    House,
    // The keys a message to a thread of werkbank's is typed on.
    Desk,
    // The keys of the PIN that approves there and of the voice key.
    DeskKeys,
    // The keys a card's value is typed on, over any page.
    Card,
}

impl KeyboardId {
    pub(super) const ALL: [KeyboardId; 13] = [
        KeyboardId::Password,
        KeyboardId::Pin,
        KeyboardId::Passphrase,
        KeyboardId::Chat,
        KeyboardId::Pokedex,
        KeyboardId::Signal,
        KeyboardId::Web,
        KeyboardId::Spelling,
        KeyboardId::CallSearch,
        KeyboardId::House,
        KeyboardId::Desk,
        KeyboardId::DeskKeys,
        KeyboardId::Card,
    ];
}

impl Ui {
    pub(in crate::ui) fn keyboard(&self, id: KeyboardId) -> &Keyboard {
        match id {
            KeyboardId::Password => &self.networks.keyboard,
            KeyboardId::Pin => &self.pin.keys,
            KeyboardId::Passphrase => &self.safe.keys,
            KeyboardId::Chat => &self.chat.keys,
            KeyboardId::Pokedex => &self.pokedex.keys,
            KeyboardId::Signal => &self.signal.keys,
            KeyboardId::Web => &self.web.keys,
            KeyboardId::Spelling => &self.spellings.keys,
            KeyboardId::CallSearch => &self.calls.keys,
            KeyboardId::House => &self.house.keys,
            KeyboardId::Desk => &self.desk.page.keys,
            KeyboardId::DeskKeys => &self.desk.keys,
            KeyboardId::Card => &self.front.keys,
        }
    }

    pub(in crate::ui) fn keyboard_mut(&mut self, id: KeyboardId) -> &mut Keyboard {
        match id {
            KeyboardId::Password => &mut self.networks.keyboard,
            KeyboardId::Pin => &mut self.pin.keys,
            KeyboardId::Passphrase => &mut self.safe.keys,
            KeyboardId::Chat => &mut self.chat.keys,
            KeyboardId::Pokedex => &mut self.pokedex.keys,
            KeyboardId::Signal => &mut self.signal.keys,
            KeyboardId::Web => &mut self.web.keys,
            KeyboardId::Spelling => &mut self.spellings.keys,
            KeyboardId::CallSearch => &mut self.calls.keys,
            KeyboardId::House => &mut self.house.keys,
            KeyboardId::Desk => &mut self.desk.page.keys,
            KeyboardId::DeskKeys => &mut self.desk.keys,
            KeyboardId::Card => &mut self.front.keys,
        }
    }

    // The cells of a keyboard's line: a secret's beside the eye, the passphrase's as many as it may have, so that it stands on one, a typed text's across its room, a spelling's, a call search's and a card's in the large writing across the room under the bar.
    fn line_length(&self, id: KeyboardId) -> usize {
        match id {
            KeyboardId::Password | KeyboardId::Pin | KeyboardId::DeskKeys => {
                secret_cells(&self.ruler, self.ruler.under_bar().x)
            }
            KeyboardId::Passphrase => MAX_LENGTH,
            KeyboardId::Chat | KeyboardId::Pokedex | KeyboardId::Signal | KeyboardId::Web | KeyboardId::Desk => {
                self.ruler.typed_cells().0
            }
            KeyboardId::Spelling | KeyboardId::CallSearch | KeyboardId::House | KeyboardId::Card => {
                self.ruler.typed_cells().1
            }
        }
    }

    pub(in crate::ui) fn set_line_lengths(&mut self) {
        for id in KeyboardId::ALL {
            let length = self.line_length(id);
            self.keyboard_mut(id).set_line_length(length);
        }
    }

    pub(in crate::ui) fn keys_up(&self) -> Option<KeyboardId> {
        if self.is_card_typing() {
            return Some(KeyboardId::Card);
        }
        match self.entered_screen() {
            Some(screen) if let Some(id) = screen.keys() => Some(id),
            Some(Screen::Safe) => Some(KeyboardId::Passphrase),
            Some(Screen::Chat) if self.chat.is_muted => Some(KeyboardId::Chat),
            Some(Screen::Pokedex) if self.pokedex.is_typing => Some(KeyboardId::Pokedex),
            Some(Screen::Conversation) if self.signal.is_typing => Some(KeyboardId::Signal),
            Some(Screen::Web) if self.web.is_typing => Some(KeyboardId::Web),
            Some(Screen::DeskPage) if self.desk.page.is_typing => Some(KeyboardId::Desk),
            _ => None,
        }
    }

    pub(in crate::ui) fn is_typing(&self) -> bool {
        self.keys_up().is_some_and(|id| id != KeyboardId::Passphrase || self.is_safe_typing())
    }

    pub(in crate::ui) fn is_typing_text(&self) -> bool {
        matches!(
            self.keys_up(),
            Some(KeyboardId::Chat | KeyboardId::Pokedex | KeyboardId::Signal | KeyboardId::Web | KeyboardId::Desk)
        )
    }

    pub(in crate::ui) fn on_keys(&self, y: i32) -> Option<KeyboardId> {
        self.keys_up().filter(|id| y >= self.keyboard(*id).top())
    }

    pub(in crate::ui) fn end_typing(&mut self, id: KeyboardId, now_ns: u64) {
        match id {
            KeyboardId::Password => self.enter_password(),
            KeyboardId::Pin => self.enter_pin(now_ns),
            KeyboardId::Passphrase => self.enter_passphrase(),
            KeyboardId::Chat => self.send_chat(),
            KeyboardId::Pokedex => self.send_pokedex(now_ns),
            KeyboardId::Signal => self.send_conversation(),
            KeyboardId::Web => self.send_web(now_ns),
            KeyboardId::Spelling => self.enter_spelling(now_ns),
            KeyboardId::CallSearch => self.enter_call_search(),
            KeyboardId::House => self.enter_house(now_ns),
            KeyboardId::Desk => self.send_desk(now_ns),
            KeyboardId::DeskKeys => self.enter_desk(now_ns),
            KeyboardId::Card => self.enter_card(now_ns),
        }
    }
}
