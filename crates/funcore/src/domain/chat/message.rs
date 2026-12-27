//! A message as the model gets it.

use super::InputKind;
use super::transcript::EntryKind;
use crate::ai::chat::request::user_message;
use crate::base::time::Moment;
use crate::domain::camera::Shot;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt::Write;

/// A message whose words are known, with the heard part of the reply cut short for it and the photo that goes with it.
pub struct Said {
    pub(super) kind: InputKind,
    pub(super) words: String,
    pub(super) heard: Option<String>,
    pub(super) photo: Option<Shot>,
}

/// The stamp a message begins with: `[Friday 16 October 2026, 14:02, Vienna, spoken]`.
pub fn to_stamp(local: u64, city: Option<&str>, kind: Option<InputKind>) -> String {
    let now = Moment::from_seconds(local);
    let mut stamp = format!("[{}, {}", now.to_date_words(true, true), now.to_time_text());
    if let Some(city) = city.map(str::trim).filter(|city| !city.is_empty()) {
        let _ = write!(stamp, ", {city}");
    }
    stamp.push_str(match kind {
        Some(InputKind::Voice) => ", spoken]",
        Some(InputKind::Text) => ", typed]",
        None => "]",
    });
    stamp
}

pub(super) fn to_heard_part(passages: &[String], heard_count: usize) -> Option<String> {
    (heard_count < passages.len()).then(|| passages[..heard_count].join(" "))
}

fn last_sentence(text: &str) -> &str {
    let parts = text.rsplit(['.', '!', '?']).map(str::trim);
    parts.into_iter().find(|part| !part.is_empty()).unwrap_or(text)
}

// A message for the model: its stamp, the heard part of the last reply, and its words.
fn to_message(stamp: &str, heard: Option<&str>, words: &str) -> String {
    let words = words.trim();
    match heard.map(str::trim) {
        None => format!("{stamp} {words}"),
        Some("") => format!("{stamp} [The user cut your last reply short before a word of it was heard.] {words}"),
        Some(heard) => format!(
            "{stamp} [The user cut your last reply short: the last they heard of it was \"{}\".] {words}",
            last_sentence(heard)
        ),
    }
}

/// The message of the robot's first wake.
pub fn to_wake_message(stamp: &str) -> String {
    format!("{stamp} [You have just been switched on for the first time. Nobody has said anything yet: speak first.]")
}

// A message with the photo that goes with it: as the request sends it, and as the thread keeps it, the photo no longer with it.
fn to_shown_messages(message: &str) -> (String, String) {
    let sent = format!("{message} [With this message, a photo the user took with the device's camera.]");
    let kept = format!("{sent} [You saw it in that turn and no longer see it.]");
    (sent, kept)
}

// A message's item as the thread keeps it and, where a photo goes with it, as the turn's requests send it in its place.
type Item = (String, Option<String>);

/// What a message comes to in a turn, stamped at `local` in `city`: the entries its day keeps, in order, and its item.
pub fn compose(said: Said, local: u64, city: Option<&str>) -> (Vec<(EntryKind, String)>, Item) {
    let Said { kind, words, heard, photo } = said;
    let message = to_message(&to_stamp(local, city, Some(kind)), heard.as_deref(), &words);
    let mut entries = vec![(EntryKind::User(kind), words)];
    let Some(photo) = photo else {
        return (entries, (user_message(&message, &[]), None));
    };
    entries.push((EntryKind::Shown, String::new()));
    let (sent, kept) = to_shown_messages(&message);
    (entries, (user_message(&kept, &[]), Some(user_message(&sent, &[photo.jpeg.as_slice()]))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_792_159_320;

    #[test]
    fn stamp_and_message() {
        let spoken = to_stamp(NOW, Some(" Vienna "), Some(InputKind::Voice));
        assert_eq!(spoken, "[Friday 16 October 2026, 14:02, Vienna, spoken]");
        assert_eq!(to_stamp(NOW + 59, None, Some(InputKind::Text)), "[Friday 16 October 2026, 14:02, typed]");
        assert_eq!(
            to_message(&spoken, None, " Und morgen? "),
            "[Friday 16 October 2026, 14:02, Vienna, spoken] Und morgen?"
        );
        assert_eq!(
            to_message(&spoken, Some("Regen ab Mittag. Nimm den Schirm, sonst"), "Stopp."),
            "[Friday 16 October 2026, 14:02, Vienna, spoken] [The user cut your last reply short: the last they heard of it was \"Nimm den Schirm, sonst\".] Stopp."
        );
        assert!(to_message(&spoken, Some(""), "Stopp.").contains("before a word of it was heard.] Stopp."));
        assert!(
            to_wake_message(&to_stamp(NOW, None, None))
                .starts_with("[Friday 16 October 2026, 14:02] [You have just been switched on")
        );
    }

    #[test]
    fn heard_part_ends_at_passage() {
        let passages = [String::from("Ja."), String::from("Regen ab Mittag.")];
        assert_eq!(to_heard_part(&[], 0), None);
        assert_eq!(to_heard_part(&passages, 0).as_deref(), Some(""));
        assert_eq!(to_heard_part(&passages, 1).as_deref(), Some("Ja."));
        assert_eq!((to_heard_part(&passages, 2), to_heard_part(&passages, 5)), (None, None));
    }

    #[test]
    fn message_composed() {
        let said = |heard: Option<&str>, photo: Option<Shot>| Said {
            kind: InputKind::Voice,
            words: "Was ist das?".into(),
            heard: heard.map(String::from),
            photo,
        };
        let voiced = EntryKind::User(InputKind::Voice);
        assert_eq!(
            compose(said(None, None), NOW, Some("Vienna")),
            (
                vec![(voiced, "Was ist das?".into())],
                (user_message("[Friday 16 October 2026, 14:02, Vienna, spoken] Was ist das?", &[]), None)
            ),
            "words alone: one entry of the day and one item of the thread, sent as it is kept"
        );
        let (entries, (kept, sent)) = compose(said(Some("Ja."), Some(Shot { jpeg: vec![1] })), NOW, None);
        assert_eq!(
            entries,
            [(voiced, "Was ist das?".into()), (EntryKind::Shown, String::new())],
            "a photo's entry, a label without text, follows the words'"
        );
        let message = to_message("[Friday 16 October 2026, 14:02, spoken]", Some("Ja."), "Was ist das?");
        let (with_photo, without) = to_shown_messages(&message);
        assert_eq!(
            (kept, sent),
            (user_message(&without, &[]), Some(user_message(&with_photo, &[&[1]]))),
            "the thread keeps the message without its photo, the turn's requests send it with, the heard part in both"
        );
    }

    #[test]
    fn shown_photo_told() {
        let (sent, kept) = to_shown_messages("[Friday] Was ist das?");
        assert_eq!(sent, "[Friday] Was ist das? [With this message, a photo the user took with the device's camera.]");
        assert_eq!(kept, format!("{sent} [You saw it in that turn and no longer see it.]"));
    }
}
