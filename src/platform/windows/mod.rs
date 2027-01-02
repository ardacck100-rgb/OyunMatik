//! Windows

pub mod autostart;
pub mod folders;
pub mod instance;
pub mod launch;
pub mod processes;
pub mod stores;
pub mod tray;

use std::path::PathBuf;

/// Yayımlanan program dosyasının adı
pub const ASSET: &str = "OyunMerkezi.exe";
pub const AUTOSTART_LABEL: &str = "Windows açılınca başlat";
/// "Oyun ekle" penceresindeki açıklama
pub const GAME_FILE_HINT: &str = "Oyunu başlatan .exe dosyası";
/// Seçilebilecek oyun dosyalarının uzantıları; boşsa hepsi seçilebilir.
pub const GAME_FILE_TYPES: &[&str] = &["exe", "bat", "cmd"];
pub const SAVE_PLACES: &str =
    "Çoğu oyun kayıtlarını Belgeler\\My Games, Kayıtlı Oyunlar ya da AppData içinde tutar.";
pub const SCREENSHOT_KEYS: &str = "Win+Shift+S";

/// Çalışan program dosyası; güncelleme bunun yerine geçer.
pub fn program_file() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}
