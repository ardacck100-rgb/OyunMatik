//! Oyun mağazalarının bu sistemdeki klasörleri.

use std::path::PathBuf;

use super::folders;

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
    let records = "heroic/legendaryConfig/legendary";
    let flatpak = ".var/app/com.heroicgameslauncher.hgl/config";
    let config = folders::config_home();
    [
        config.as_ref().map(|dir| dir.join(records)),
        folders::home().map(|home| home.join(flatpak).join(records)),
        // Eski sürümler Legendary'nin kendi klasörünü kullanırdı.
        config.as_ref().map(|dir| dir.join("legendary")),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn store_path(raw: &str) -> PathBuf {
    match raw.trim_end_matches('/') {
        "" => PathBuf::from(raw),
        path => PathBuf::from(path),
    }
}
