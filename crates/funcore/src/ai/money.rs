// What the services are paid in and by: millionths of a dollar and their text in dollars and cents.

use crate::base::time::SECONDS_PER_MINUTE;
use alloc::format;
use alloc::string::String;

pub(super) const MICROS_PER_DOLLAR: u64 = 1_000_000;
const CENTS_PER_DOLLAR: u64 = 100;
const MICROS_PER_CENT: u64 = MICROS_PER_DOLLAR / CENTS_PER_DOLLAR;
const UNDER_A_CENT: &str = "<$0.01";

pub(crate) fn dollars(micros: u64) -> String {
    let cents = micros.saturating_add(MICROS_PER_CENT / 2) / MICROS_PER_CENT;
    if cents == 0 && micros > 0 {
        return UNDER_A_CENT.into();
    }
    format!("${}.{:02}", cents / CENTS_PER_DOLLAR, cents % CENTS_PER_DOLLAR)
}

pub(super) const fn cost_by_minute(seconds: u64, micros_per_minute: u64) -> u64 {
    seconds.saturating_mul(micros_per_minute) / SECONDS_PER_MINUTE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dollars_text() {
        assert_eq!(
            [0, 1, 1_200, 4_999, 5_000, 14_999, 15_000, 1_234_567, 100_000_000].map(dollars),
            ["$0.00", "<$0.01", "<$0.01", "<$0.01", "$0.01", "$0.01", "$0.02", "$1.23", "$100.00"],
            "what is booked and is less than half a cent is not nothing"
        );
    }
}
