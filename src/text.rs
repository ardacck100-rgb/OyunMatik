//! Türkçeye uygun arama, sıralama ve biçimlendirme yardımcıları.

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

pub fn format_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = MB * 1024.0;
    let bytes = bytes as f64;
    if bytes >= GB {
        format!("{:.1} GB", bytes / GB).replace('.', ",")
    } else {
        format!("{} MB", (bytes / MB).ceil())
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
    fn formats_sizes_with_decimal_comma() {
        assert_eq!(format_size(45_500_000_000), "42,4 GB");
        assert_eq!(format_size(3 * 1024 * 1024), "3 MB");
    }
}
