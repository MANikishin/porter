//! The local calendar date, for the dates the registry keeps (`opened`,
//! `released`): the user's day, not UTC's.

/// Today in the local time zone, `YYYY-MM-DD`.
pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_is_year_month_day() {
        let t = today();
        let parts: Vec<&str> = t.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [4, 2, 2],
            "{t}"
        );
        assert!(t.parse::<jiff::civil::Date>().is_ok(), "{t}");
    }
}
