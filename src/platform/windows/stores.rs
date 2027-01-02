//! Oyun mağazalarının bu sistemdeki klasörleri.

use std::path::PathBuf;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::types::FromRegValue;

use crate::platform::Record;

/// Steam'in kurulu olabileceği klasörler, en olasıdan başlayarak.
pub fn steam_dirs() -> Vec<PathBuf> {
    let from_registry = [
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\WOW6432Node\\Valve\\Steam",
            "InstallPath",
        ),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Valve\\Steam", "InstallPath"),
        (HKEY_CURRENT_USER, "SOFTWARE\\Valve\\Steam", "SteamPath"),
    ]
    .into_iter()
    .filter_map(|(hive, key, value)| {
        let key = RegKey::predef(hive).open_subkey(key).ok()?;
        let path: String = key.get_value(value).ok()?;
        (!path.trim().is_empty()).then(|| store_path(&path))
    });
    let default = std::env::var_os("ProgramFiles(x86)").map(|dir| PathBuf::from(dir).join("Steam"));
    from_registry.chain(default).collect()
}

/// Epic Games Launcher'ın `Data` klasörünün olabileceği yerler.
pub fn epic_data_dirs() -> Vec<PathBuf> {
    let from_registry = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\WOW6432Node\\Epic Games\\EpicGamesLauncher")
        .and_then(|key| key.get_value::<String, _>("AppDataPath"))
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(|path| store_path(&path));
    let default = std::env::var_os("ProgramData")
        .map(|dir| PathBuf::from(dir).join("Epic\\EpicGamesLauncher\\Data"));
    from_registry.into_iter().chain(default).collect()
}

/// Heroic'in Epic kayıtları; Windows'ta Epic'in kendi istemcisine bakılır.
pub fn heroic_dirs() -> Vec<PathBuf> {
    Vec::new()
}

/// Heroic'in ayar klasörleri; Windows'ta mağazaların kendi kayıtlarına bakılır.
pub fn heroic_roots() -> Vec<PathBuf> {
    Vec::new()
}

/// Riot Client'ın oyun kayıtlarını tuttuğu klasör
pub fn riot_data_dir() -> Option<PathBuf> {
    std::env::var_os("ProgramData").map(|dir| PathBuf::from(dir).join("Riot Games"))
}

/// `HKEY_LOCAL_MACHINE` altındaki anahtarın alt anahtarları ve metin değerleri.
/// Anahtar yoksa boş döner.
pub fn registry(path: &str) -> Vec<Record> {
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path) else {
        return Vec::new();
    };
    key.enum_keys()
        .flatten()
        .filter_map(|name| {
            let entry = key.open_subkey(&name).ok()?;
            let values = entry
                .enum_values()
                .flatten()
                .filter_map(|(name, value)| Some((name, String::from_reg_value(&value).ok()?)))
                .collect();
            Some(Record { name, values })
        })
        .collect()
}

/// Mağazalar yolları karışık eğik çizgilerle yazar; Windows biçimine çevirir.
pub fn store_path(raw: &str) -> PathBuf {
    let path = raw.replace('/', "\\");
    // "D:" tek başına sürücünün kökü değildir, "D:\" olmalı.
    if path.ends_with(':') {
        return PathBuf::from(path + "\\");
    }
    let trimmed = path.trim_end_matches('\\');
    if trimmed.ends_with(':') {
        PathBuf::from(format!("{trimmed}\\"))
    } else {
        PathBuf::from(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_store_paths() {
        for (raw, expected) in [
            (
                "c:/program files (x86)/steam",
                "c:\\program files (x86)\\steam",
            ),
            ("D:\\Oyunlar/Hades\\", "D:\\Oyunlar\\Hades"),
            ("E:", "E:\\"),
            ("E:/", "E:\\"),
        ] {
            assert_eq!(store_path(raw), PathBuf::from(expected));
        }
    }
}
