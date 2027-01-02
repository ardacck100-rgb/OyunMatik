//! Oyun mağazalarının bu sistemdeki klasörleri.

use std::path::PathBuf;

use super::folders;
use crate::platform::Record;

/// Steam'in kurulu olabileceği klasörler, en olasıdan başlayarak.
pub fn steam_dirs() -> Vec<PathBuf> {
    let in_home = [
        ".steam/debian-installation",
        ".steam/steam",
        // Flatpak ve Snap paketleri kendi ev klasörlerini kullanır.
        ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        "snap/steam/common/.local/share/Steam",
    ];
    let home = folders::home();
    let others = in_home
        .iter()
        .filter_map(|dir| Some(home.as_ref()?.join(dir)));
    let default = folders::data_home().map(|dir| dir.join("Steam"));
    default.into_iter().chain(others).collect()
}

/// Epic'in Linux istemcisi yoktur; oyunları Heroic kurar.
pub fn epic_data_dirs() -> Vec<PathBuf> {
    Vec::new()
}

/// Heroic'in Epic kayıtlarını tuttuğu klasörler
pub fn heroic_dirs() -> Vec<PathBuf> {
    let roots = heroic_roots().into_iter();
    // Eski sürümler Legendary'nin kendi klasörünü kullanırdı.
    let old = folders::config_home().map(|dir| dir.join("legendary"));
    roots
        .map(|root| root.join("legendaryConfig/legendary"))
        .chain(old)
        .collect()
}

/// Heroic'in ayar klasörleri
pub fn heroic_roots() -> Vec<PathBuf> {
    let flatpak = ".var/app/com.heroicgameslauncher.hgl/config/heroic";
    let native = folders::config_home().map(|dir| dir.join("heroic"));
    let flatpak = folders::home().map(|home| home.join(flatpak));
    native.into_iter().chain(flatpak).collect()
}

/// Riot'un Linux istemcisi yoktur.
pub fn riot_data_dir() -> Option<PathBuf> {
    None
}

/// Windows'un sistem kaydı; Linux'ta karşılığı yoktur.
pub fn registry(_path: &str) -> Vec<Record> {
    Vec::new()
}

pub fn store_path(raw: &str) -> PathBuf {
    match raw.trim_end_matches('/') {
        "" => PathBuf::from(raw),
        path => PathBuf::from(path),
    }
}
