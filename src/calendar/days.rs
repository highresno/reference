//! Days as whole numbers, counted from 1 January 1970, so a day later is + 1. Weeks start on Monday.

use chrono::{Datelike, NaiveDate};

pub type Day = i32;

/// 1 January 1970, as chrono counts days.
const FIRST: i32 = 719_163;
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn date(d: Day) -> NaiveDate {
    d.checked_add(FIRST).and_then(NaiveDate::from_num_days_from_ce_opt).unwrap_or_default()
}
fn day(d: NaiveDate) -> Day {
    d.num_days_from_ce() - FIRST
}
/// Where the owner is.
pub fn today() -> Day {
    day(chrono::Local::now().date_naive())
}
pub fn number(d: Day) -> u32 {
    date(d).day()
}
/// 0 is Monday.
pub fn weekday(d: Day) -> usize {
    date(d).weekday().num_days_from_monday() as usize
}
pub fn monday(d: Day) -> Day {
    d - weekday(d) as Day
}
/// The first day of the month `more` months after the one `d` is in.
pub fn month(d: Day, more: i32) -> Day {
    let d = date(d);
    let n = d.year() * 12 + d.month0() as i32 + more;
    NaiveDate::from_ymd_opt(n.div_euclid(12), n.rem_euclid(12) as u32 + 1, 1).map_or(0, day)
}
/// As they are counted in Norway: the first week of a year is the one with its first Thursday.
pub fn week(d: Day) -> u32 {
    date(d).iso_week().week()
}
pub fn month_name(d: Day) -> String {
    let d = date(d);
    format!("{} {}", MONTHS[d.month0() as usize], d.year())
}
fn short(d: Day) -> String {
    let d = date(d);
    format!("{} {}", d.day(), &MONTHS[d.month0() as usize][..3])
}
/// "Fri 15 Jan".
pub fn with_weekday(d: Day) -> String {
    format!("{} {}", WEEKDAYS[weekday(d)], short(d))
}
/// "28 Dec", "8–9 Jan" or "30 Dec – 2 Jan".
pub fn span(from: Day, to: Day) -> String {
    if from == to {
        short(from)
    } else if month(from, 0) == month(to, 0) {
        format!("{}–{}", number(from), short(to))
    } else {
        format!("{} – {}", short(from), short(to))
    }
}

#[cfg(test)]
pub fn on(y: i32, m: u32, d: u32) -> Day {
    day(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_weeks_and_years() {
        assert_eq!(on(1970, 1, 1), 0);
        let d = on(2026, 12, 28);
        assert_eq!((weekday(d), monday(d + 6), week(d), week(d + 7)), (0, d, 53, 1));
        assert_eq!(month(d, 0), on(2026, 12, 1));
        assert_eq!(month(d, 1), on(2027, 1, 1));
        assert_eq!(month(d, -12), on(2025, 12, 1));
        assert_eq!(month(on(2028, 1, 31), 1), on(2028, 2, 1));
        assert_eq!(month_name(d), "December 2026");
        assert_eq!([span(d, d), span(d, d + 2), span(d, d + 5)], ["28 Dec", "28–30 Dec", "28 Dec – 2 Jan"]);
        assert_eq!(with_weekday(d), "Mon 28 Dec");
        let _ = month(i32::MAX, 1);
        assert_eq!(number(i32::MAX), 1, "a number that is no day is not the end of the app");
    }
}
