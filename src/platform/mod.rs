//! İşletim sistemine özgü parçalar. Her sistemin klasörü aynı modülleri aynı
//! adlarla sunar; programın geri kalanı hangi sistemde çalıştığını bilmez.

use std::collections::HashSet;
use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(unix)]
mod unix;

/// Bu seçenekle başlatılınca pencere açılmaz.
pub const BACKGROUND_FLAG: &str = "--tepside";

#[derive(Clone, Copy)]
pub enum TrayEvent {
    Show,
    NotificationClicked,
    Quit,
}

/// Windows sistem kaydındaki bir anahtar ve metin değerleri
#[derive(Debug, Default)]
pub struct Record {
    pub name: String,
    pub values: Vec<(String, String)>,
}

impl Record {
    /// Boş değerler yok sayılır; adlarda büyük/küçük harf ayrılmaz.
    pub fn text(&self, key: &str) -> Option<&str> {
        let mut values = self.values.iter();
        let (_, value) = values.find(|(name, _)| name.eq_ignore_ascii_case(key))?;
        Some(value.trim()).filter(|value| !value.is_empty())
    }
}

/// O anda çalışan programlar
#[derive(Debug, Default)]
pub struct Running {
    pub programs: Vec<PathBuf>,
    /// Steam'in başlattığı oyunların numaraları; bilinemiyorsa boş kalır.
    pub steam_apps: HashSet<String>,
}
