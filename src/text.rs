//! Türkçeye uygun arama, sıralama ve biçimlendirme yardımcıları.

use chrono::{Datelike, Local, NaiveDate, TimeZone, Weekday};

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// Arama ve sıralama anahtarı: büyük/küçük harf ve Türkçe harf farkını kaldırır.
/// Böylece "isik" yazınca "IŞIK" da bulunur.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            match c {
                'I' | 'ı' | 'İ' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ç' | 'ç' => 'c',
                'Ö' | 'ö' => 'o',
                'Ü' | 'ü' => 'u',
                other => other,
            }
            .to_lowercase()
        })
        .collect()
}

/// "1 Ocak 2027, 14:30"
pub fn format_date(unix_seconds: i64) -> String {
    match Local.timestamp_opt(unix_seconds, 0).single() {
        Some(date) => format!(
            "{} {} {}, {}",
            date.day(),
            MONTHS[date.month0() as usize],
            date.year(),
            date.format("%H:%M")
        ),
        None => "Tarih bilinmiyor".to_owned(),
    }
}

pub fn local_date(unix_seconds: i64) -> Option<NaiveDate> {
    let date = Local.timestamp_opt(unix_seconds, 0).single()?;
    Some(date.date_naive())
}

/// "14:30"
pub fn format_time(unix_seconds: i64) -> String {
    match Local.timestamp_opt(unix_seconds, 0).single() {
        Some(date) => date.format("%H:%M").to_string(),
        None => String::new(),
    }
}

/// "Bugün", "Dün" ya da "3 Şubat 2027, Çarşamba"
pub fn format_day(date: NaiveDate, today: NaiveDate) -> String {
    if date == today {
        return "Bugün".to_owned();
    }
    if Some(date) == today.pred_opt() {
        return "Dün".to_owned();
    }
    let weekday = match date.weekday() {
        Weekday::Mon => "Pazartesi",
        Weekday::Tue => "Salı",
        Weekday::Wed => "Çarşamba",
        Weekday::Thu => "Perşembe",
        Weekday::Fri => "Cuma",
        Weekday::Sat => "Cumartesi",
        Weekday::Sun => "Pazar",
    };
    let month = MONTHS[date.month0() as usize];
    format!("{} {month} {}, {weekday}", date.day(), date.year())
}

/// "28 Ara"
pub fn format_short_date(date: NaiveDate) -> String {
    format!("{} {}", date.day(), short_month(date))
}

/// "Ara"
pub fn short_month(date: NaiveDate) -> &'static str {
    let month = MONTHS[date.month0() as usize];
    month
        .char_indices()
        .nth(3)
        .map_or(month, |(at, _)| &month[..at])
}

/// "Aralık 2026"
pub fn format_month(date: NaiveDate) -> String {
    format!("{} {}", MONTHS[date.month0() as usize], date.year())
}

/// "28 Aralık 2026 – 3 Ocak 2027"; ortak ay ve yıl bir kez yazılır.
pub fn format_range(first: NaiveDate, last: NaiveDate) -> String {
    let start = if first.year() != last.year() {
        format!("{} {}", first.day(), format_month(first))
    } else if first.month() != last.month() {
        format!("{} {}", first.day(), MONTHS[first.month0() as usize])
    } else {
        first.day().to_string()
    };
    format!("{start} – {} {}", last.day(), format_month(last))
}

/// "2 sa 5 dk"
pub fn format_duration(seconds: i64) -> String {
    match (seconds / 3600, seconds % 3600 / 60) {
        (0, 0) => "1 dakikadan az".to_owned(),
        (0, minutes) => format!("{minutes} dk"),
        (hours, 0) => format!("{hours} sa"),
        (hours, minutes) => format!("{hours} sa {minutes} dk"),
    }
}

/// Klasör adında kullanılabilen, ada göre sıralanınca tarihe göre de sıralanan damga.
pub fn folder_stamp(unix_seconds: i64) -> String {
    match Local.timestamp_opt(unix_seconds, 0).single() {
        Some(date) => date.format("%Y-%m-%d %H.%M.%S").to_string(),
        None => unix_seconds.to_string(),
    }
}

pub fn format_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1} GB", bytes / GB).replace('.', ",")
    } else if bytes < MB {
        format!("{} KB", (bytes / 1024.0).ceil())
    } else {
        format!("{} MB", (bytes / MB).round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_turkish_letters() {
        assert_eq!(fold("IŞIK İğne ÇÖZÜM"), "isik igne cozum");
    }

    #[test]
    fn formats_dates_in_turkish() {
        let date = Local
            .with_ymd_and_hms(2027, 2, 3, 4, 5, 6)
            .unwrap()
            .timestamp();
        assert_eq!(format_date(date), "3 Şubat 2027, 04:05");
        assert_eq!(folder_stamp(date), "2027-02-03 04.05.06");
    }

    #[test]
    fn formats_days_and_durations() {
        let day = |d| NaiveDate::from_ymd_opt(2027, 2, d).unwrap();
        assert_eq!(format_day(day(3), day(3)), "Bugün");
        assert_eq!(format_day(day(2), day(3)), "Dün");
        assert_eq!(format_day(day(3), day(9)), "3 Şubat 2027, Çarşamba");
        for (seconds, text) in [
            (59, "1 dakikadan az"),
            (2700, "45 dk"),
            (7200, "2 sa"),
            (7530, "2 sa 5 dk"),
        ] {
            assert_eq!(format_duration(seconds), text);
        }
    }

    #[test]
    fn formats_ranges_without_repeating() {
        let day = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        for (first, last, text) in [
            (
                day(2026, 12, 28),
                day(2027, 1, 3),
                "28 Aralık 2026 – 3 Ocak 2027",
            ),
            (day(2027, 1, 25), day(2027, 2, 7), "25 Ocak – 7 Şubat 2027"),
            (day(2027, 1, 4), day(2027, 1, 10), "4 – 10 Ocak 2027"),
        ] {
            assert_eq!(format_range(first, last), text);
        }
        assert_eq!(format_short_date(day(2027, 2, 3)), "3 Şub");
        assert_eq!(format_short_date(day(2027, 5, 3)), "3 May");
    }

    #[test]
    fn formats_sizes_with_decimal_comma() {
        assert_eq!(format_size(45_500_000_000), "42,4 GB");
        assert_eq!(format_size(3 * 1024 * 1024), "3 MB");
        assert_eq!(format_size(1500), "2 KB");
    }
}
