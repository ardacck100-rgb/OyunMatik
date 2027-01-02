//! Para tutarları. Kur çevirisi yapılmaz: her fiyat geldiği para biriminde
//! gösterilir ve yalnızca aynı para birimindeki tutarlarla karşılaştırılır.

use std::fmt;

pub const LIRA: &str = "TRY";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Money {
    /// Kuruş (ya da sent) cinsinden tutar.
    pub cents: i64,
    /// Üç harfli ISO 4217 kodu.
    pub currency: String,
}

impl Money {
    pub fn new(cents: i64, currency: &str) -> Self {
        Self {
            cents,
            currency: currency.to_owned(),
        }
    }

    /// Aynı para biriminde ve bu tutardan pahalı değilse `true`.
    pub fn covers(&self, price: &Money) -> bool {
        self.currency == price.currency && price.cents <= self.cents
    }

    /// Düzenleme kutusunda gösterilen, para birimi olmayan tutar.
    pub fn amount(&self) -> String {
        let digits = (self.cents / 100).to_string();
        let mut whole = String::new();
        for (i, digit) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                whole.push('.');
            }
            whole.push(digit);
        }
        format!("{whole},{:02}", self.cents % 100)
    }
}

/// "1.249,99 TL", "9,99 USD"
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount(), currency_label(&self.currency))
    }
}

pub fn currency_label(code: &str) -> &str {
    if code == LIRA { "TL" } else { code }
}

/// Kullanıcının yazdığı tutarı kuruşa çevirir. Hem "1.249,99" hem "1249.99"
/// yazımını kabul eder; tek noktadan sonra üç hane varsa binlik ayırıcıdır.
pub fn parse_cents(text: &str) -> Option<i64> {
    let text = text.trim();
    let (whole, fraction) = match (text.rfind(','), text.rfind('.')) {
        (Some(comma), Some(dot)) => text.split_at(comma.max(dot)),
        (Some(comma), None) => text.split_at(comma),
        (None, Some(dot)) if text.len() - dot - 1 != 3 && text.matches('.').count() == 1 => {
            text.split_at(dot)
        }
        _ => (text, ""),
    };
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    let whole = whole.replace(['.', ','], "");
    let fraction = fraction.get(1..).unwrap_or("");
    if whole.is_empty() || whole.len() > 9 || fraction.len() > 2 {
        return None;
    }
    if !digits(&whole) || !digits(fraction) {
        return None;
    }
    let cents = format!("{fraction:0<2}").parse::<i64>().ok()?;
    Some(whole.parse::<i64>().ok()? * 100 + cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_lira_and_keeps_other_currencies() {
        assert_eq!(Money::new(124_999, LIRA).to_string(), "1.249,99 TL");
        assert_eq!(Money::new(999, "USD").to_string(), "9,99 USD");
        assert_eq!(Money::new(0, "EUR").to_string(), "0,00 EUR");
        assert_eq!(Money::new(123_456_700, LIRA).amount(), "1.234.567,00");
    }

    #[test]
    fn reads_turkish_and_plain_amounts() {
        for (text, cents) in [
            ("199", 19_900),
            (" 199,9 ", 19_990),
            ("199.90", 19_990),
            ("1.249", 124_900),
            ("1.249,99", 124_999),
            ("1,249.99", 124_999),
            ("1.234.567", 123_456_700),
            ("0", 0),
        ] {
            assert_eq!(parse_cents(text), Some(cents), "{text}");
        }
        for bad in ["", "abc", "-5", "5,999", ",50", "12 TL", "9999999999"] {
            assert_eq!(parse_cents(bad), None, "{bad}");
        }
    }

    #[test]
    fn never_compares_different_currencies() {
        let target = Money::new(30_000, LIRA);
        assert!(target.covers(&Money::new(30_000, LIRA)));
        assert!(!target.covers(&Money::new(30_001, LIRA)));
        assert!(!target.covers(&Money::new(999, "USD")));
    }
}
