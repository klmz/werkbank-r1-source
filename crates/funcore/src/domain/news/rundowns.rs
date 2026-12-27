//! The rundowns a day's edition lacks.

use super::Edition;
use super::topics::{Topic, Topics};
use crate::ai::fault::Fault;
use crate::base::time::Moment;
use crate::domain::paper::names::{edition_folder, rundown_file};
use crate::storage::Files;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The log line of a rundown that is not written, and why.
pub fn to_unwritten_line(topic: &str, fault: &Fault) -> String {
    format!("news: the day's {topic} is not written: {fault}")
}

/// The rundowns of `topics` that are made and that the edition of `local`'s day lacks; all of them where it is forced.
pub fn to_missing<F: Files>(
    mut files: F,
    local: u64,
    (edition, is_forced): (Edition, bool),
    topics: &Topics,
) -> Result<Vec<Topic>, F::Error> {
    missing(local, (edition, is_forced), topics, |day, topic| {
        files.has(&edition_folder(day), &rundown_file(day, topic))
    })
}

fn missing<E>(
    local: u64,
    (edition, is_forced): (Edition, bool),
    topics: &Topics,
    mut has_file: impl FnMut(&str, &str) -> Result<bool, E>,
) -> Result<Vec<Topic>, E> {
    let moment = Moment::from_seconds(local);
    if !is_forced && !edition.hour.is_some_and(|hour| moment.hour >= hour) {
        return Ok(Vec::new());
    }
    let day = moment.to_compact_date();
    let mut missing = Vec::new();
    for topic in topics.made() {
        if is_forced || !has_file(&day, &topic.name)? {
            missing.push(topic.clone());
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::Disk;
    use alloc::vec;

    #[test]
    fn missing_from_folder() {
        let at = Moment { year: 2026, month: 10, day: 14, weekday: 0, hour: 9, minute: 0, second: 0 }.to_seconds();
        let mut disk = Disk::with_files(&[("news/20261014", "20261014_finance.md")]);
        let missing = to_missing(&mut disk, at, (Edition::default(), false), &Topics::default());
        assert_eq!(missing, Ok(vec![Topic::named("news", true)]));
        let fault = Fault::Temporary("gone".into());
        assert_eq!(to_unwritten_line("news", &fault), "news: the day's news is not written: gone");
    }

    #[test]
    fn missing_rundowns() {
        let at = |hour: u8, minute: u8| {
            Moment { year: 2026, month: 10, day: 14, weekday: 0, hour, minute, second: 0 }.to_seconds()
        };
        let topics = Topics::default();
        let (news, finance) = (Topic::named("news", true), Topic::named("finance", true));
        let mut reads = Vec::new();
        let mut has_file = |day: &str, topic: &str| {
            reads.push((String::from(day), String::from(topic)));
            Ok::<bool, ()>(topic == "finance")
        };
        let (unasked, forced) = ((Edition::default(), false), (Edition::default(), true));
        assert_eq!(missing(at(7, 59), unasked, &topics, &mut has_file), Ok(Vec::new()));
        assert_eq!(missing(at(8, 0), unasked, &topics, &mut has_file), Ok(vec![news.clone()]));
        assert_eq!(missing(at(7, 59), forced, &topics, &mut has_file), Ok(vec![news, finance.clone()]));
        let read = |topic: &str| (String::from("20261014"), String::from(topic));
        assert_eq!(reads, [read("news"), read("finance")]);
        assert_eq!(missing(at(23, 59), unasked, &topics, |_, _| Err("unreadable")), Err("unreadable"));
        let (evening, kept) = (Edition { hour: Some(20) }, Topics::parse("rundown news off\nrundown finance on\n"));
        let none_kept = |_: &str, _: &str| Ok::<bool, ()>(false);
        assert_eq!(
            [
                missing(at(19, 59), (evening, false), &kept, none_kept),
                missing(at(20, 0), (evening, false), &kept, none_kept),
                missing(at(7, 0), (evening, true), &kept, none_kept),
                missing(at(23, 0), (Edition { hour: None }, false), &kept, none_kept),
            ],
            [Ok(Vec::new()), Ok(vec![finance.clone()]), Ok(vec![finance]), Ok(Vec::new())],
            "at the hour set, the rundowns switched on; forced, those whatever the hour; none with no daily edition"
        );
        let own = Topics::parse("rundown tech on\nfeed tech https://a.example/rss\n");
        assert_eq!(
            missing(at(8, 0), unasked, &own, none_kept).map(|missing| missing[0].feeds.len()),
            Ok(1),
            "a rundown the owner keeps, with its feeds"
        );
    }
}
