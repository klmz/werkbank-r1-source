use super::act::{Act, Choice, Slider};
use super::home::CHOSEN_ICON;
use super::key_of;
use super::page::{GAP, Page, Row, Size, Stack, Tail, Tone};
use crate::base::time::offset;
use crate::cell::modem::Status;
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Start};
use crate::gfx::Rect;
use crate::hw::backlight::{BRIGHTEST, DIMMEST};
use crate::hw::sound::volume::LOUDEST;
use crate::ui::Ui;
use crate::ui::corner::{CELL_ICON, WIFI_ICON};
use crate::ui::item::Item;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;

const HOUSE_ICON: &str = icon!("home_iot_device");
const DESK_ICON: &str = icon!("workspaces");
const BOARD_ICON: &str = icon!("dashboard");
const KEY_ICON: &str = icon!("key");
const FORGET_ICON: &str = icon!("delete");
const SIM_ICON: &str = icon!("sim_card");
const UPDATE_ICON: &str = icon!("system_update_alt");
const OLD_ICON: &str = icon!("history");
const LOCK_ICON: &str = icon!("lock");
const RESTART_ICON: &str = icon!("restart_alt");
const POWER_ICON: &str = icon!("power_settings_new");
const LISTEN_ICON: &str = icon!("refresh");
pub(super) const ICONS: [&str; 12] = [
    HOUSE_ICON,
    DESK_ICON,
    BOARD_ICON,
    KEY_ICON,
    FORGET_ICON,
    SIM_ICON,
    UPDATE_ICON,
    OLD_ICON,
    LOCK_ICON,
    RESTART_ICON,
    POWER_ICON,
    LISTEN_ICON,
];

impl Ui {
    fn setting_word(&self, setting: Setting) -> String {
        let mut word = String::new();
        self.write_setting(setting, &mut word);
        to_phrase(&word)
    }

    fn add_row(&self, stack: &mut Stack<'_>, icon: &'static str, (name, word): (&str, &str), act: Act) {
        stack.row(Row { icon: Some(icon), name, word, tail: Tail::Leads, colour: self.roles.glow, act: Some(act) });
    }

    fn add_switch(&self, stack: &mut Stack<'_>, icon: &'static str, name: &str, (setting, is_on): (Setting, bool)) {
        let (word, tail, act) = (self.setting_word(setting), Tail::Switch(is_on), Some(Act::Setting(setting)));
        stack.row(Row { icon: Some(icon), name, word: &word, tail, colour: self.roles.glow, act });
    }

    // What is done at a second tap alone.
    fn add_final(&self, stack: &mut Stack<'_>, icon: &'static str, (name, word): (&str, &str), act: Act) {
        let is_armed = self.front.is_armed(&act);
        let word = if is_armed { "Tap again to do it" } else { word };
        let colour = if is_armed { self.roles.alert } else { self.roles.text_dim };
        stack.row(Row { icon: Some(icon), name, word, tail: Tail::Nothing, colour, act: Some(act) });
    }

    fn add_connections(&self, stack: &mut Stack<'_>) {
        let settings = self.settings;
        stack.heading("Connections");
        let known = self.networks.first_known();
        self.add_row(stack, WIFI_ICON, ("WiFi", if known.is_empty() { "No network known" } else { known }), Act::Networks);
        self.add_switch(stack, CELL_ICON, "Mobile data", (Setting::Cellular, settings.is_cellular));
        if let Some(Status::Pin(tries)) = self.modem.filter(|_| settings.is_cellular) {
            self.add_row(stack, SIM_ICON, ("SIM PIN", &format!("Needed, {tries} tries left")), Act::SimPin);
        }
        let address = self.house.standing.address.as_deref();
        if self.is_house_ready() {
            let title = self.remote.panel.title().unwrap_or("Shows once it is connected");
            self.add_row(stack, BOARD_ICON, ("Dashboard", title), Act::Choose(Choice::Boards));
            let forget = ("Forget Home Assistant", address.unwrap_or_default());
            self.add_final(stack, HOUSE_ICON, forget, Act::Forget(Scan::House));
        } else {
            let need = to_phrase(self.house_need());
            self.add_row(stack, HOUSE_ICON, ("Home Assistant", &need), Act::Scan(Scan::House));
            self.add_row(stack, HOUSE_ICON, ("Its address", address.unwrap_or("Tap to type it")), Act::Address);
        }
        if self.is_desk_paired() {
            self.add_final(stack, DESK_ICON, ("Forget werkbank", "Paired"), Act::Forget(Scan::Desk));
        } else {
            self.add_row(stack, DESK_ICON, ("Werkbank", "Scan the code to pair"), Act::Scan(Scan::Desk));
        }
        let kept = self.kept_keys.unwrap_or_default();
        let word = if kept.has(crate::ai::key::Service::Gemini) { "The key is kept" } else { "Scan a Gemini key to talk" };
        self.add_row(stack, KEY_ICON, ("Speech", word), Act::Scan(Scan::Key));
    }

    fn add_screen_and_sound(&self, stack: &mut Stack<'_>) {
        let settings = self.settings;
        stack.heading("Screen and sound");
        let bright = f32::from(settings.brightness - DIMMEST) / f32::from(BRIGHTEST - DIMMEST);
        let loud = |level: u8| f32::from(level) / f32::from(LOUDEST);
        for (name, level, share, slider) in [
            ("Brightness", settings.brightness, bright, Slider::Brightness),
            ("Volume", settings.volume, loud(settings.volume), Slider::Volume),
            ("Interface sounds", settings.sounds, loud(settings.sounds), Slider::Sounds),
        ] {
            stack.slider((name, &format!("{level}%")), share, Act::Slide(slider));
        }
        stack.heading("Starts on");
        let half = (stack.width - GAP) / 2;
        let is_desk = settings.start == Start::Desk;
        for (at, (name, start, is_on)) in
            [("Home", Start::Remote, !is_desk), ("Werkbank", Start::Desk, is_desk)].into_iter().enumerate()
        {
            let area = Rect::new(stack.left + at as i32 * (half + GAP), stack.y, half, 64);
            let icon = is_on.then_some(CHOSEN_ICON);
            stack.button_at(area, (icon, name), Tone::Plain, Some(Act::Start(start)));
        }
        stack.y += 64 + GAP;
        stack.heading("Time zone");
        let zone = Rect::new(stack.left, stack.y, stack.width, 64);
        stack.centred(zone, Size::Strong, &offset::to_text(settings.offset), self.roles.text);
        for (x, word, steps) in [(zone.x, "\u{2212}", -1), (zone.x + zone.w - 90, "+", 1)] {
            stack.button_at(Rect::new(x, zone.y, 90, 64), (None, word), Tone::Plain, Some(Act::Zone(steps)));
        }
        stack.y += 64 + GAP;
    }

    pub(super) fn setup_page(&self) -> Page {
        let settings = self.settings;
        let mut stack = self.to_stack(0);
        self.add_connections(&mut stack);
        self.add_screen_and_sound(&mut stack);
        stack.heading("This device");
        self.add_switch(&mut stack, UPDATE_ICON, "Update by itself", (Setting::AutoUpdate, settings.is_auto_update));
        self.add_row(&mut stack, LOCK_ICON, ("Passphrase", "Change it"), Act::Passphrase);
        self.add_final(&mut stack, RESTART_ICON, ("Restart", "Runs an update that waits"), Act::Restart);
        self.add_final(&mut stack, POWER_ICON, ("Power off", ""), Act::PowerOff);
        let act = Act::Setting(Setting::OldInterface);
        self.add_final(&mut stack, OLD_ICON, ("The old interface", "With calls, Signal, notes and the robot"), act);
        self.to_page(key_of("setup", &[]), ("Settings", false), stack, None)
    }

    pub(super) fn networks_page(&self) -> Page {
        let mut stack = self.to_stack(4);
        if let Some(word) = self.networks_status() {
            stack.text(Size::Strong, &to_phrase(word), self.roles.glow);
            stack.y += GAP;
        }
        let count = self.networks.list.items.unwrap_or(0);
        for index in 1..count {
            let Some(Item { name, word, .. }) = self.network_item(index) else { continue };
            let act = Some(Act::Network(index, name.clone().into()));
            let word = to_phrase(&word);
            stack.row(Row { icon: Some(WIFI_ICON), name: &name, word: &word, tail: Tail::Leads, colour: self.roles.text_dim, act });
        }
        if !self.networks.is_listening {
            stack.button((Some(LISTEN_ICON), "Look again"), Tone::Plain, Some(Act::Listen));
        }
        self.to_page(key_of("networks", &[]), ("WiFi", true), stack, None)
    }

    pub(super) fn known_page(&self) -> Page {
        let mut stack = self.to_stack(12);
        let name = self.known_name();
        stack.button((Some(CHOSEN_ICON), "Connect to it here"), Tone::Strong, Some(Act::Prefer));
        let is_armed = self.front.is_armed(&Act::ForgetNetwork);
        let word = if is_armed { "Tap again to forget it" } else { "Forget it" };
        stack.button((Some(FORGET_ICON), word), Tone::Warning, Some(Act::ForgetNetwork));
        self.to_page(key_of("known", &[]), (name, true), stack, None)
    }
}
