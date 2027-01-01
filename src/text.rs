//! Türkçeye uygun arama, sıralama ve biçimlendirme yardımcıları.

use chrono::{Datelike, Local, TimeZone};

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
    const MONTHS: [&str; 12] = [
        "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
        "Kasım", "Aralık",
    ];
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
    fn formats_sizes_with_decimal_comma() {
        assert_eq!(format_size(45_500_000_000), "42,4 GB");
        assert_eq!(format_size(3 * 1024 * 1024), "3 MB");
        assert_eq!(format_size(1500), "2 KB");
    }
}
