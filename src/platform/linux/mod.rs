//! Linux

pub mod autostart;
pub mod folders;
pub mod launch;
pub mod processes;
pub mod stores;
pub mod tray;

pub use super::unix::instance;

use std::path::PathBuf;
use std::process::Command;

/// Yayımlanan program dosyasının adı
pub const ASSET: &str = "OyunMerkezi-x86_64.AppImage";
pub const AUTOSTART_LABEL: &str = "Oturum açılınca başlat";
/// "Oyun ekle" penceresindeki açıklama
pub const GAME_FILE_HINT: &str = "Oyunu başlatan dosya";
/// Seçilebilecek oyun dosyalarının uzantıları; boşsa hepsi seçilebilir.
/// Linux programlarının çoğunun uzantısı yoktur.
pub const GAME_FILE_TYPES: &[&str] = &[];
pub const SAVE_PLACES: &str = "Çoğu oyun kayıtlarını ev klasörünüzdeki gizli .local/share ya da .config içinde, Windows oyunları Proton'un compatdata klasöründe tutar.";
pub const SCREENSHOT_KEYS: &str = "Print Screen";

/// AppImage açılırken eklenen ve yalnızca bu programı ilgilendiren değişkenler
const APPIMAGE_VARIABLES: [&str; 4] = ["APPIMAGE", "APPDIR", "ARGV0", "OWD"];

/// Çalışan program dosyası; güncelleme bunun yerine geçer. AppImage kendi
/// içeriğini geçici bir klasöre bağlar, asıl dosyanın yolunu değişkende verir.
pub fn program_file() -> std::io::Result<PathBuf> {
    match std::env::var_os("APPIMAGE") {
        Some(file) => Ok(file.into()),
        None => std::env::current_exe(),
    }
}

/// Başka bir programı, AppImage'ın değişkenleri olmadan çalıştıracak komut.
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    for name in APPIMAGE_VARIABLES {
        command.env_remove(name);
    }
    command
}
