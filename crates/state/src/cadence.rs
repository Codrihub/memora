//! When something runs by itself: every day, on some weekdays, or on a day of the month, at a
//! time of day in the owner's time zone. The clock on the wall is what counts, so a job at
//! 07:00 stays at 07:00 when the zone changes to or from summer time, and never runs twice
//! on the night an hour repeats.

use crate::{Error, Result};
use jiff::civil::{Date, Time};
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cadence {
    pub every: Every,
    /// `week`: weekdays, 1 (Monday) to 7. `month`: one day, 1 to 31 (the last day of a
    /// shorter month). `day`: empty.
    #[serde(default)]
    pub days: Vec<i8>,
    /// Minutes after midnight.
    pub at: i16,
    /// An IANA zone name (`Asia/Jakarta`), or a fixed offset (`UTC+07:00`).
    pub tz: String,
}

/// A month is at most this far away, so the search for the next run always ends.
const HORIZON_DAYS: i32 = 62;

impl Cadence {
    /// The same cadence, checked and tidied.
    pub fn checked(mut self) -> Result<Self> {
        self.days.sort_unstable();
        self.days.dedup();
        let days_ok = match self.every {
            Every::Day => {
                self.days.clear();
                true
            }
            Every::Week => !self.days.is_empty() && self.days.iter().all(|d| (1..=7).contains(d)),
            Every::Month => self.days.len() == 1 && (1..=31).contains(&self.days[0]),
        };
        if !days_ok {
            return Err(Error::invalid(
                "days",
                "weekdays 1 (Monday) to 7 for a week, one day 1 to 31 for a month",
            ));
        }
        if !(0..24 * 60).contains(&self.at) {
            return Err(Error::invalid("at", "a time of day in minutes, 0 to 1439"));
        }
        if let Some(m) = fixed(&self.tz) {
            self.tz = offset_name(m);
        }
        self.zone()?;
        Ok(self)
    }

    fn zone(&self) -> Result<TimeZone> {
        zone(&self.tz)
            .ok_or_else(|| Error::invalid("tz", "a time zone such as Asia/Jakarta or UTC+7"))
    }

    fn runs_on(&self, d: Date) -> bool {
        match self.every {
            Every::Day => true,
            Every::Week => self.days.contains(&d.weekday().to_monday_one_offset()),
            Every::Month => self
                .days
                .first()
                .is_some_and(|n| d.day() == (*n).min(d.days_in_month())),
        }
    }

    /// The first run after `now` (unix seconds).
    pub fn next_after(&self, now: i64) -> Result<i64> {
        let zone = self.zone()?;
        let bad = |_| Error::invalid("at", "a time the calendar has");
        let from = Timestamp::from_second(now).map_err(bad)?;
        let time = Time::new((self.at / 60) as i8, (self.at % 60) as i8, 0, 0).map_err(bad)?;
        let mut day = from.to_zoned(zone.clone()).date();
        for _ in 0..HORIZON_DAYS {
            if self.runs_on(day) {
                let at = day.to_datetime(time).to_zoned(zone.clone()).map_err(bad)?;
                let at = at.timestamp().as_second();
                if at > now {
                    return Ok(at);
                }
            }
            day = day.checked_add(1.day()).map_err(bad)?;
        }
        Err(Error::invalid("days", "a day the calendar has"))
    }
}

/// Minutes east of UTC in `UTC+7`, `UTC-03:30`, `GMT+0530` or `+7`; `None` when `tz` is no
/// offset, or one no place has.
fn fixed(tz: &str) -> Option<i32> {
    let t = tz.trim();
    let named = t
        .get(..3)
        .is_some_and(|p| p.eq_ignore_ascii_case("utc") || p.eq_ignore_ascii_case("gmt"));
    let t = if named { t[3..].trim_start() } else { t };
    let (sign, t) = match t.split_at_checked(1)? {
        ("+", t) => (1, t),
        ("-", t) => (-1, t),
        _ => return None,
    };
    let (h, m) = match t.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        None if t.len() == 4 => t.split_at_checked(2)?,
        None => (t, "0"),
        _ => return None,
    };
    let digits = |s: &str| matches!(s.len(), 1 | 2) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) {
        return None;
    }
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    let all = sign * (h * 60 + m);
    (m < 60 && (-12 * 60..=14 * 60).contains(&all)).then_some(all)
}

fn offset_name(minutes: i32) -> String {
    match minutes {
        0 => "UTC".into(),
        m => format!(
            "UTC{}{:02}:{:02}",
            if m < 0 { '-' } else { '+' },
            m.abs() / 60,
            m.abs() % 60
        ),
    }
}

/// A zone by its IANA name or its offset from UTC.
pub fn zone(tz: &str) -> Option<TimeZone> {
    match fixed(tz) {
        Some(m) => Offset::from_seconds(m * 60).ok().map(TimeZone::fixed),
        None => TimeZone::get(tz).ok(),
    }
}

/// How far `tz` is ahead of UTC at `secs`, in minutes.
pub fn offset(secs: i64, tz: &str) -> Option<i64> {
    let at = Timestamp::from_second(secs).ok()?;
    Some(i64::from(zone(tz)?.to_offset(at).seconds()) / 60)
}

/// The date `back` days before the one on this server's clock (`2026-12-25`).
pub fn day(back: i64) -> String {
    let zone = TimeZone::try_system().unwrap_or(TimeZone::UTC);
    let today = Timestamp::now().to_zoned(zone).date();
    today.saturating_sub(back.days()).to_string()
}

/// The date and time `secs` is in `tz` (`2026-12-25 07:00`), UTC when the zone is not known.
pub fn local(secs: i64, tz: &str) -> String {
    let zone = zone(tz).unwrap_or(TimeZone::UTC);
    Timestamp::from_second(secs)
        .map(|t| t.to_zoned(zone).strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> i64 {
        s.parse::<Timestamp>().unwrap().as_second()
    }

    fn cadence(every: Every, days: &[i8], at: i16, tz: &str) -> Cadence {
        Cadence {
            every,
            days: days.to_vec(),
            at,
            tz: tz.into(),
        }
        .checked()
        .unwrap()
    }

    #[test]
    fn daily_weekly_and_monthly_runs_are_in_the_owners_zone() {
        let daily = cadence(Every::Day, &[], 7 * 60, "Asia/Jakarta");
        // 07:00 in Jakarta is 00:00 UTC.
        assert_eq!(
            daily.next_after(at("2026-12-25T00:00:00Z")).unwrap(),
            at("2026-12-26T00:00:00Z")
        );
        assert_eq!(
            daily.next_after(at("2026-12-24T23:59:59Z")).unwrap(),
            at("2026-12-25T00:00:00Z")
        );
        // 2026-12-25 is a Friday.
        let weekly = cadence(Every::Week, &[1, 5], 9 * 60, "UTC");
        assert_eq!(
            weekly.next_after(at("2026-12-25T10:00:00Z")).unwrap(),
            at("2026-12-28T09:00:00Z")
        );
        let monthly = cadence(Every::Month, &[31], 0, "UTC");
        assert_eq!(
            monthly.next_after(at("2027-01-31T00:00:00Z")).unwrap(),
            at("2027-02-28T00:00:00Z")
        );
    }

    #[test]
    fn a_zone_can_be_an_offset() {
        for (typed, kept) in [
            ("UTC+7", "UTC+07:00"),
            ("utc-3:30", "UTC-03:30"),
            ("GMT+0545", "UTC+05:45"),
            ("+9", "UTC+09:00"),
            ("UTC+0", "UTC"),
            ("UTC", "UTC"),
        ] {
            assert_eq!(cadence(Every::Day, &[], 0, typed).tz, kept);
        }
        let c = cadence(Every::Day, &[], 7 * 60, "UTC+7");
        assert_eq!(
            c.next_after(at("2026-12-25T00:00:00Z")).unwrap(),
            at("2026-12-26T00:00:00Z")
        );
        for bad in [
            "UTC+15", "UTC-13", "UTC+7:5", "UTC+7:60", "UTC+", "+", "7", "UTC++7", "é+7",
        ] {
            assert!(zone(bad).is_none(), "{bad}");
        }
        assert_eq!(offset(0, "UTC-3:30"), Some(-210));
        assert_eq!(
            offset(at("2026-07-01T00:00:00Z"), "Europe/London"),
            Some(60)
        );
    }

    #[test]
    fn summer_time_moves_the_hour_not_the_clock_on_the_wall() {
        let c = cadence(Every::Day, &[], 7 * 60, "Europe/London");
        // The clocks go forward on 2027-03-28.
        assert_eq!(
            c.next_after(at("2027-03-27T07:00:00Z")).unwrap(),
            at("2027-03-28T06:00:00Z")
        );
        // 01:30 happens twice on 2026-10-25: one run, then the next day's.
        let night = cadence(Every::Day, &[], 90, "Europe/London");
        let first = night.next_after(at("2026-10-24T12:00:00Z")).unwrap();
        assert_eq!(first, at("2026-10-25T00:30:00Z"));
        assert_eq!(night.next_after(first).unwrap(), at("2026-10-26T01:30:00Z"));
        // 01:30 does not exist on 2027-03-28: it runs right after the gap.
        let gap = night.next_after(at("2027-03-27T12:00:00Z")).unwrap();
        assert_eq!(gap, at("2027-03-28T01:30:00Z"));
    }

    #[test]
    fn refuses_what_the_calendar_does_not_have() {
        let bad = |every, days: &[i8], at, tz: &str| {
            Cadence {
                every,
                days: days.to_vec(),
                at,
                tz: tz.into(),
            }
            .checked()
            .is_err()
        };
        assert!(bad(Every::Week, &[], 0, "UTC"));
        assert!(bad(Every::Week, &[8], 0, "UTC"));
        assert!(bad(Every::Month, &[1, 2], 0, "UTC"));
        assert!(bad(Every::Day, &[], 1440, "UTC"));
        assert!(bad(Every::Day, &[], 0, "Mars/Olympus"));
        assert_eq!(
            local(at("2026-12-25T00:00:00Z"), "Asia/Jakarta"),
            "2026-12-25 07:00"
        );
    }
}
