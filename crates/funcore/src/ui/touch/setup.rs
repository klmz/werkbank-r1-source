use super::act::{Act, Choice, Column, Leaf, Slider};
use super::key_of;
use super::page::{BUTTON, GAP, MARGIN, Page, Row, Size, Stack, Tone};
use crate::ai::key::Service;
use crate::base::time::offset;
use crate::cell::modem::Status;
use crate::domain::keyboard::Order;
use crate::domain::remote::capitalized;
use crate::domain::scene::Scan;
use crate::domain::settings::{Setting, Settings, Start};
use crate::gfx::Rect;
use crate::hw::backlight::{BRIGHTEST, DIMMEST};
use crate::hw::bluetooth::keys::Layout;
use crate::hw::sound::volume::LOUDEST;
use crate::ui::Ui;
use crate::ui::item::Item;
use crate::ui::speech::to_phrase;
use alloc::format;
use alloc::string::String;

const CLOCK: i32 = 120;

impl Ui {
    fn setting_word(&self, setting: Setting) -> String {
        let mut word = String::new();
        self.write_setting(setting, &mut word);
        to_phrase(&word)
    }

    fn add_row(&self, stack: &mut Stack<'_>, (name, word): (&str, &str), act: Act) {
        stack.row(Row::of(&self.roles, name, word, Some(act)));
    }

    fn add_switch(&self, stack: &mut Stack<'_>, name: &str, (setting, is_on): (Setting, bool)) {
        let word = self.setting_word(setting);
        stack.row(Row { star: Some(is_on), ..Row::of(&self.roles, name, &word, Some(Act::Setting(setting))) });
    }

    // What is done at a second tap alone.
    fn add_final(&self, stack: &mut Stack<'_>, (name, word): (&str, &str), act: Act) {
        let hint = self.front.hint_of(&act);
        let word_ink = if hint.is_some() { self.roles.alert } else { self.roles.text_dim };
        stack.row(Row { word_ink, ..Row::of(&self.roles, name, hint.unwrap_or(word), Some(act)) });
    }

    /// How the key to a service stands.
    pub(super) fn key_word(&self, service: Service) -> &'static str {
        match self.kept_keys {
            None => "Looking\u{2026}",
            Some(_) if self.has_key(service) => "Set",
            Some(_) if self.is_key_refused(service) => "Refused and removed",
            Some(_) => "Missing",
        }
    }

    /// True once it is known that nothing said can be written down.
    pub(super) fn is_speech_keyless(&self) -> bool {
        self.kept_keys.is_some() && !self.has_key(Service::Gemini)
    }

    fn add_keys(&self, stack: &mut Stack<'_>) {
        for (service, name, use_of_it) in [
            (Service::Gemini, "Gemini key", "Writes down what you say. Talking needs it."),
            (Service::Claude, "Claude key", "Only for the robot of the old interface."),
        ] {
            let is_set = self.has_key(service);
            let word_ink = if self.is_key_refused(service) || (service == Service::Gemini && self.is_speech_keyless()) {
                self.roles.alert
            } else {
                self.roles.text_dim
            };
            let row = Row::of(&self.roles, name, self.key_word(service), Some(Act::Scan(Scan::Key)));
            stack.row(Row { star: Some(is_set), word_ink, ..row });
            stack.y -= 8;
            stack.text(Size::Small, use_of_it, self.roles.text_dim);
            stack.y += 14;
        }
        stack.rule(stack.y);
        stack.y += 14;
        stack.text(
            Size::Small,
            "Scan either one: the R1 tells them apart. A new key takes the place of the old.",
            self.roles.text_dim,
        );
        stack.y += GAP;
        stack.button("Scan a key", Tone::Plain, Some(Act::Scan(Scan::Key)));
    }

    // What is pulled down from the top.
    pub(super) fn shade_page(&self) -> Page {
        let (settings, roles, width) = (self.settings, self.roles, self.ruler.width);
        let mut stack = self.to_stack(CLOCK);
        if let Some((time, date)) = &self.clock {
            stack.line((MARGIN, 24), width, Size::Figure, time, roles.text);
            let date = capitalized(date);
            let left = width - MARGIN - self.ruler.prose.text_width(&date);
            stack.line((left, 34), width, Size::Small, &date, roles.text_dim);
        }
        if let Some((level, supply)) = self.charge.reading {
            let text = if supply.is_plugged() { format!("{level}%, charging") } else { format!("{level}%") };
            let colour = if self.charge.is_low { roles.alert } else { roles.text_dim };
            let left = width - MARGIN - self.ruler.prose.text_width(&text);
            stack.line((left, 64), width, Size::Small, &text, colour);
        }
        let bright = level_of(&Slider::Brightness, &settings);
        self.add_slide(&mut stack, ("Brightness", &format!("{}%", settings.brightness)), bright, Slider::Brightness);
        let away = self.put_away_count();
        if away > 0 {
            self.add_row(&mut stack, ("Cards for later", &format!("{away}")), Act::Cards);
        }
        let known = self.networks.first_known();
        self.add_row(&mut stack, ("WiFi", if known.is_empty() { "No network known" } else { known }), Act::Networks);
        if let Some(Status::Pin(tries)) = self.modem.filter(|_| settings.is_cellular) {
            let row = Row::of(&roles, "Mobile data", "On", Some(Act::Setting(Setting::Cellular)));
            stack.row(Row { star: Some(true), ..row });
            self.add_row(&mut stack, ("SIM PIN", &format!("Needed, {tries} tries left")), Act::SimPin);
        } else {
            self.add_switch(&mut stack, "Mobile data", (Setting::Cellular, settings.is_cellular));
        }
        self.add_switch(&mut stack, "Update by itself", (Setting::AutoUpdate, settings.is_auto_update));
        let need = match () {
            () if self.is_key_refused(Service::Gemini) => "Gemini key refused",
            () if self.is_speech_keyless() => "Gemini key missing",
            () if !self.is_house_ready() => "Home Assistant missing",
            () if settings.has_desk_pages && !self.is_desk_paired() => "Werkbank missing",
            () => "",
        };
        let row = Row::of(&roles, "Pairing and keys", need, Some(Act::Leaf(Leaf::Pairing)));
        stack.row(Row { word_ink: roles.alert, ..row });
        self.add_row(&mut stack, ("Sound, clock and power", ""), Act::Leaf(Leaf::Device));
        stack.rule(stack.y);
        self.to_page(key_of("shade", &[]), stack, None)
    }

    pub(super) fn leaf_page(&self, leaf: Leaf) -> Page {
        match leaf {
            Leaf::Pairing => self.pairing_page(),
            Leaf::Device => self.device_page(),
        }
    }

    fn pairing_page(&self) -> Page {
        let mut stack = self.to_stack(0);
        stack.heading("Keys");
        self.add_keys(&mut stack);
        stack.heading("Home Assistant");
        let address = self.house.standing.address.as_deref();
        if self.is_house_ready() {
            let title = self.remote.panel.title().unwrap_or("Shows once connected");
            self.add_row(&mut stack, ("Dashboard", title), Act::Choose(Choice::Boards));
            self.add_row(&mut stack, ("Address", address.unwrap_or_default()), Act::Address);
            self.add_final(&mut stack, ("Forget Home Assistant", ""), Act::Forget(Scan::House));
        } else {
            self.add_row(&mut stack, ("Scan the code", &to_phrase(self.house_need())), Act::Scan(Scan::House));
            self.add_row(&mut stack, ("Address", address.unwrap_or("Tap to type it")), Act::Address);
        }
        stack.rule(stack.y);
        stack.heading("Werkbank");
        if self.is_desk_paired() {
            self.add_final(&mut stack, ("Forget werkbank", "Paired"), Act::Forget(Scan::Desk));
        } else {
            self.add_row(&mut stack, ("Scan the code to pair", ""), Act::Scan(Scan::Desk));
        }
        stack.rule(stack.y);
        stack.heading("Computer");
        if let Some(standing) = self.computer.standing.as_ref().filter(|standing| standing.is_paired) {
            let (word, next) = match standing.layout {
                Layout::Us => ("US", Layout::UsInternational),
                Layout::UsInternational => ("US International", Layout::Us),
            };
            self.add_row(&mut stack, ("Keyboard layout", word), Act::Keyboard(Order::Layout(next)));
            self.add_final(&mut stack, ("Forget the computer", "Paired"), Act::Keyboard(Order::Forget));
        } else {
            self.add_row(&mut stack, ("Pair a computer", ""), Act::Column(Column::Computer));
        }
        stack.rule(stack.y);
        self.to_page(key_of("pairing", &[]), stack, None)
    }

    fn device_page(&self) -> Page {
        let settings = self.settings;
        let mut stack = self.to_stack(0);
        stack.heading("Sound");
        for (name, level, slider) in
            [("Volume", settings.volume, Slider::Volume), ("Interface sounds", settings.sounds, Slider::Sounds)]
        {
            self.add_slide(&mut stack, (name, &format!("{level}%")), level_of(&slider, &settings), slider);
        }
        stack.rule(stack.y);
        stack.heading("Pages and clock");
        let has_desk = settings.has_desk_pages;
        let word = if has_desk { "Shown" } else { "Hidden" };
        let row = Row::of(&self.roles, "Werkbank pages", word, Some(Act::DeskPages));
        stack.row(Row { star: Some(has_desk), ..row });
        let (start, next) = match settings.start {
            Start::Desk => ("Proposals", Start::Remote),
            Start::Home | Start::Remote => ("Home", Start::Desk),
        };
        // Without werkbank's pages it can only start on Home.
        if has_desk {
            self.add_row(&mut stack, ("Starts on", start), Act::Start(next));
        }
        let zone = Rect::new(0, stack.y, stack.ruler.width, BUTTON);
        stack.rule(zone.y);
        stack.line((MARGIN, zone.y + 22), 200, Size::Strong, "Time zone", self.roles.text);
        let right = zone.w - MARGIN;
        let word = offset::to_text(settings.offset);
        stack.centred(Rect::new(right - 264, zone.y, 130, BUTTON), Size::Small, &word, self.roles.text_dim);
        for (x, word, steps) in [(right - 124, "\u{2212}", -1), (right - 58, "+", 1)] {
            stack.button_at(Rect::new(x, zone.y + 10, 58, BUTTON - 20), word, Tone::Plain, Some(Act::Zone(steps)));
        }
        stack.y += BUTTON;
        stack.rule(stack.y);
        stack.heading("This device");
        self.add_row(&mut stack, ("Passphrase", "Change it"), Act::Passphrase);
        self.add_final(&mut stack, ("Restart", "Runs a waiting update"), Act::Restart);
        self.add_final(&mut stack, ("Power off", ""), Act::PowerOff);
        self.add_final(&mut stack, ("The old interface", "Robot, calls, Signal"), Act::Setting(Setting::OldInterface));
        stack.rule(stack.y);
        self.to_page(key_of("device", &[]), stack, None)
    }

    pub(super) fn networks_page(&self) -> Page {
        let mut stack = self.to_stack(0);
        let status = self.networks_status().map(to_phrase);
        stack.heading(status.as_deref().unwrap_or("WiFi"));
        let count = self.networks.list.items.unwrap_or(0);
        for index in 1..count {
            let Some(Item { name, word, .. }) = self.network_item(index) else { continue };
            let word = to_phrase(&word);
            self.add_row(&mut stack, (&name, &word), Act::Network(index, name.clone()));
        }
        stack.rule(stack.y);
        if !self.networks.is_listening {
            stack.y += GAP;
            stack.button("Look again", Tone::Plain, Some(Act::Listen));
        }
        self.to_page(key_of("networks", &[]), stack, None)
    }

    pub(super) fn known_page(&self) -> Page {
        let mut stack = self.to_stack(24);
        stack.text(Size::Title, self.known_name(), self.roles.text);
        stack.y += 20;
        stack.button("Connect to it here", Tone::Strong, Some(Act::Prefer));
        let word = self.front.hint_of(&Act::ForgetNetwork).unwrap_or("Forget it");
        stack.button(word, Tone::Warning, Some(Act::ForgetNetwork));
        self.to_page(key_of("known", &[]), stack, None)
    }
}

/// How far a setting's slider stands.
pub(super) fn level_of(slider: &Slider, settings: &Settings) -> f32 {
    match slider {
        Slider::Brightness => f32::from(settings.brightness - DIMMEST) / f32::from(BRIGHTEST - DIMMEST),
        Slider::Volume => f32::from(settings.volume) / f32::from(LOUDEST),
        Slider::Sounds => f32::from(settings.sounds) / f32::from(LOUDEST),
        Slider::Card(_) => 0.0,
    }
}
