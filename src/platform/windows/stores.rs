//! Oyun mağazalarının bu sistemdeki klasörleri.

use std::path::PathBuf;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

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
