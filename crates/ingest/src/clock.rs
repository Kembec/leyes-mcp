//! Calendar arithmetic in Lima time (UTC-5, no daylight saving).
use std::time::{SystemTime, UNIX_EPOCH};

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn unix_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Current instant as `yyyy-mm-ddThh:mm:ssZ`.
pub fn now_utc() -> String {
    let s = unix_seconds();
    let (y, m, d) = civil(s.div_euclid(86_400));
    let t = s.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month {
    pub year: i64,
    pub month: u32,
}

impl Month {
    /// The month of the Lima date `days_ago` days before today.
    pub fn of_days_ago(days_ago: i64) -> Month {
        let (year, month, _) = civil((unix_seconds() - 5 * 3600).div_euclid(86_400) - days_ago);
        Month { year, month }
    }

    /// Parses `yyyymm`.
    pub fn parse(text: &str) -> Option<Month> {
        if text.len() != 6 || !text.is_ascii() {
            return None;
        }
        let year = text[..4].parse().ok()?;
        let month = text[4..].parse().ok().filter(|m| (1..=12).contains(m))?;
        Some(Month { year, month })
    }

    pub fn previous(self) -> Month {
        match self.month {
            1 => Month { year: self.year - 1, month: 12 },
            m => Month { year: self.year, month: m - 1 },
        }
    }

    pub fn key(self) -> String {
        format!("{:04}{:02}", self.year, self.month)
    }

    pub fn last_day(self) -> u32 {
        let leap = self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0);
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 => 28 + u32::from(leap),
            _ => 31,
        }
    }
}
