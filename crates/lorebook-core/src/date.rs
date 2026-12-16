//! Dates of records: YYYY-MM-DD, from Unix time without a time library.

/// The civil date of a Unix time (UTC).
pub fn date_of_unix(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's days_from_civil, inverted.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The UTC date and time of a Unix time, `YYYY-MM-DDTHH:MM:SSZ` (a host such as cm keeps
/// the time of a record, not only its day).
pub fn at_of_unix(secs: i64) -> String {
    let t = secs.rem_euclid(86_400);
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        date_of_unix(secs),
        t / 3600,
        t % 3600 / 60,
        t % 60
    )
}

/// The Unix time of a date (its midnight, UTC) or of a UTC date and time.
pub fn unix_of_at(s: &str) -> Option<i64> {
    if !is_at(s) {
        return None;
    }
    let n = |a: usize, b: usize| s[a..b].parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = if s.len() == 10 {
        0
    } else {
        n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?
    };
    Some(days * 86_400 + secs)
}

/// Whether a text is a date or a UTC date and time, as a record's `at` may be.
pub fn is_at(s: &str) -> bool {
    if is_date(s) {
        return true;
    }
    let b = s.as_bytes();
    b.len() == 20
        && is_date(&s[..10])
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'Z'
        && [11, 12, 14, 15, 17, 18].iter().all(|&i| b[i].is_ascii_digit())
}

/// Whether a text is a YYYY-MM-DD date.
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_times_become_dates() {
        assert_eq!(date_of_unix(0), "1970-01-01");
        assert_eq!(date_of_unix(1_795_783_312), "2026-11-27");
        assert_eq!(date_of_unix(951_782_400), "2000-02-29");
        assert!(is_date("2026-12-15"));
        assert!(!is_date("2026-12-1"));
    }

    #[test]
    fn times_go_both_ways() {
        assert_eq!(at_of_unix(1_795_783_312), "2026-11-27T12:41:52Z");
        assert_eq!(unix_of_at("2026-11-27T12:41:52Z"), Some(1_795_783_312));
        assert_eq!(unix_of_at("2000-02-29"), Some(951_782_400));
        assert!(is_at("2026-12-16") && is_at("2026-12-16T05:00:00Z"));
        assert!(!is_at("2026-12-16T05:00:00") && !is_at("2026-12-16 05:00:00Z"));
    }
}
