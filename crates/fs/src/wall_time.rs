//! Times as the clock on the wall has them.

use std::fmt;

/// A time where the user is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl WallTime {
    /// `seconds` since 1970, where the user is: the environment's `TZ`, or the system's setting. None
    /// for a time that no calendar has.
    #[must_use]
    pub fn at(seconds: i64) -> Option<Self> {
        let zone = match std::env::var("TZ") {
            Ok(name) if !name.is_empty() => tz::TimeZone::from_posix_tz(&name),
            _ => tz::TimeZone::local(),
        };
        let zone = zone.unwrap_or_else(|_unknown| tz::TimeZone::utc());
        let time = tz::DateTime::from_timespec(seconds, 0, zone.as_ref()).ok()?;
        Some(Self {
            year: time.year(),
            month: time.month(),
            day: time.month_day(),
            hour: time.hour(),
            minute: time.minute(),
            second: time.second(),
        })
    }

    /// The time of day, such as "14:05:09".
    #[must_use]
    pub fn time(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}

/// Such as "2026-12-22 14:05:09".
impl fmt::Display for WallTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02} {}", self.year, self.month, self.day, self.time())
    }
}

#[cfg(test)]
mod tests {
    use super::WallTime;

    #[test]
    fn every_number_has_all_its_digits() {
        let time = WallTime { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5 };
        assert_eq!(time.time(), "03:04:05");
        assert_eq!(time.to_string(), "2026-01-02 03:04:05");
    }
}
