//! Oynama sürelerinin haftalara ve aylara bölünmesi.

use chrono::{Datelike, Days, Months, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Unit {
    Week,
    Month,
}

/// İlk ve son günü dahil bir hafta ya da ay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl Unit {
    /// Günün içinde bulunduğu hafta (pazartesiden başlar) ya da ay, `back` dönem
    /// geriye gidilmiş olarak.
    pub fn span(self, day: NaiveDate, back: u32) -> Option<Span> {
        let (first, next) = match self {
            Self::Week => {
                let since_monday = u64::from(day.weekday().num_days_from_monday());
                let back = Days::new(since_monday + 7 * u64::from(back));
                let first = day.checked_sub_days(back)?;
                (first, first.checked_add_days(Days::new(7))?)
            }
            Self::Month => {
                let first = day.with_day(1)?.checked_sub_months(Months::new(back))?;
                (first, first.checked_add_months(Months::new(1))?)
            }
        };
        let last = next.pred_opt()?;
        Some(Span { first, last })
    }

    /// Eskiden yeniye `count` dönem; sonuncusu bugünden `back` dönem öncedir.
    pub fn spans(self, today: NaiveDate, back: u32, count: u32) -> Vec<Span> {
        (back..back + count)
            .rev()
            .filter_map(|back| self.span(today, back))
            .collect()
    }
}

/// Grafiğin yatay çizgileri arasındaki süre (saniye); en çok dört çizgi olur.
pub fn grid_step(longest: i64) -> i64 {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    let steps = [5 * MINUTE, 15 * MINUTE, 30 * MINUTE];
    let hours = [1, 2, 5, 10, 20, 50, 100, 200].map(|hours| hours * HOUR);
    let mut steps = steps.into_iter().chain(hours);
    let fits = |step: &i64| longest <= step * 4;
    steps.find(fits).unwrap_or((longest + 3) / 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn weeks_start_on_monday_and_months_on_the_first() {
        let today = day(2027, 1, 2); // Cumartesi
        let weeks = Unit::Week.spans(today, 0, 2);
        assert_eq!(
            (weeks[1].first, weeks[1].last),
            (day(2026, 12, 28), day(2027, 1, 3))
        );
        assert_eq!(weeks[0].last, day(2026, 12, 27));
        let months = Unit::Month.spans(day(2027, 3, 31), 1, 2);
        assert_eq!(
            (months[1].first, months[1].last),
            (day(2027, 2, 1), day(2027, 2, 28))
        );
        assert_eq!(months[0].first, day(2027, 1, 1));
    }

    #[test]
    fn grid_has_at_most_four_lines() {
        for (longest, step) in [(0, 300), (3600, 900), (3601, 1800), (40 * 3600, 36_000)] {
            assert_eq!(grid_step(longest), step);
        }
        assert!(grid_step(5_000 * 3600) * 4 >= 5_000 * 3600);
    }
}
