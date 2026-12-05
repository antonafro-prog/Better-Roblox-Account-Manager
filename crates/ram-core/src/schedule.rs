//! Cron expressions for the scheduler, evaluated in local time.

use crate::{Error, Result};
use chrono::{DateTime, Local, Utc};
use croner::Cron;

pub fn parse(expr: &str) -> Result<Cron> {
    let fields = expr.split_whitespace().count();
    if fields != 5 {
        return Err(Error::invalid("use a 5-field cron expression: minute hour day month weekday"));
    }
    Cron::new(expr).parse().map_err(|e| Error::invalid(format!("invalid cron expression: {e}")))
}

/// Next run strictly after `after`.
pub fn next_after(expr: &str, after: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let cron = parse(expr)?;
    let local = after.with_timezone(&Local);
    cron.find_next_occurrence(&local, false)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| Error::invalid(format!("cron has no next run: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Timelike};

    #[test]
    fn parses_and_steps() {
        let start = Local.with_ymd_and_hms(2026, 12, 4, 22, 30, 0).unwrap().with_timezone(&Utc);
        let next = next_after("0 23 * * *", start).unwrap().with_timezone(&Local);
        assert_eq!((next.hour(), next.minute()), (23, 0));
        let after = next_after("0 23 * * *", next.with_timezone(&Utc)).unwrap();
        assert!(after > next.with_timezone(&Utc));
    }

    #[test]
    fn rejects_bad() {
        assert!(parse("* * *").is_err());
        assert!(parse("61 * * * *").is_err());
        assert!(parse("0 0 * * * *").is_err());
    }
}
