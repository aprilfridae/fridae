//! Dates and times of day in UTC, worked out without a library (Howard Hinnant's algorithms).

/// Days from 1970-01-01 to a date.
pub(crate) fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The year, month and day that many days after 1970-01-01.
pub(crate) fn date(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

/// The hour, minute and second of a moment (seconds since 1970).
pub(crate) fn time(secs: i64) -> (i64, i64, i64) {
    let rem = secs.rem_euclid(86_400);
    (rem / 3600, rem % 3600 / 60, rem % 60)
}

/// "2026-12-22T09:30:00Z"
pub(crate) fn iso(secs: i64) -> String {
    let ((y, mo, d), (h, mi, s)) = (date(secs.div_euclid(86_400)), time(secs));
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_days_are_each_others_inverse() {
        assert_eq!((days(1970, 1, 1), days(2000, 2, 29), days(2026, 12, 22)), (0, 11_016, 20_809));
        for d in (-800_000..800_000).step_by(37) {
            let (y, m, day) = date(d);
            assert_eq!(days(y, m, day), d);
        }
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_827_696), "2000-02-29T12:34:56Z");
        assert_eq!(iso(-1), "1969-12-31T23:59:59Z");
    }
}
