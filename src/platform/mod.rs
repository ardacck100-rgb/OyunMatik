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

/// O anda çalışan programlar
#[derive(Debug, Default)]
pub struct Running {
    pub programs: Vec<PathBuf>,
    /// Steam'in başlattığı oyunların numaraları; bilinemiyorsa boş kalır.
    pub steam_apps: HashSet<String>,
}
