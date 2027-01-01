//! Epic Games Launcher ile kurulmuş oyunlar.
//!
//! Her kurulum için `Data\Manifests` klasöründe JSON içerikli bir `.item`
//! dosyası bulunur.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::Value;
use winreg::RegKey;
use winreg::enums::HKEY_LOCAL_MACHINE;

use super::{FoundGame, SourceScan, files_matching, windows_path};
use crate::db::Source;

pub fn scan() -> SourceScan {
    match find_data_dir() {
        Some(data) => {
            let mut scan = scan_manifests(&data.join("Manifests"));
            let covers = catalog_covers(&data.join("Catalog\\catcache.bin"));
            for game in &mut scan.games {
                game.cover_url = covers.get(&game.source_id).cloned();
            }
            scan
        }
        None => SourceScan::launcher_missing(Source::Epic),
    }
}

fn find_data_dir() -> Option<PathBuf> {
    let from_registry = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\WOW6432Node\\Epic Games\\EpicGamesLauncher")
        .and_then(|key| key.get_value::<String, _>("AppDataPath"))
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(|path| windows_path(&path));
    let default = std::env::var_os("ProgramData")
        .map(|dir| PathBuf::from(dir).join("Epic\\EpicGamesLauncher\\Data"));

    from_registry
        .into_iter()
        .chain(default)
        .find(|dir| dir.is_dir())
}

fn scan_manifests(dir: &Path) -> SourceScan {
    let mut scan = SourceScan::new(Source::Epic);
    if !dir.exists() {
        return scan; // Epic kurulu ama henüz oyun indirilmemiş.
    }
    let manifests = match files_matching(dir, |name| name.ends_with(".item")) {
        Ok(manifests) => manifests,
        Err(error) => {
            scan.incomplete(format!("Epic Games oyun kayıtları okunamadı ({error})"));
            return scan;
        }
    };
    for manifest in manifests {
        match read_manifest(&manifest) {
            Ok(Some(game)) => {
                if !scan.games.iter().any(|g| g.source_id == game.source_id) {
                    scan.games.push(game);
                }
            }
            Ok(None) => {}
            Err(reason) => scan.incomplete(format!(
                "Epic Games oyun kaydı okunamadı: {} ({reason})",
                manifest.display()
            )),
        }
    }
    scan
}

/// Kayıt geçerli ama kurulu bir oyuna ait değilse `Ok(None)` döner.
fn read_manifest(file: &Path) -> Result<Option<FoundGame>, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let text = |key: &str| json[key].as_str().map(str::trim).filter(|s| !s.is_empty());

    let app_name = text("AppName").ok_or("AppName yok")?;
    let name = text("DisplayName").ok_or("oyun adı yok")?;
    let install_dir = windows_path(text("InstallLocation").ok_or("kurulum klasörü yok")?);

    // Unreal Engine sürümleri "engines", ek paketler "addons" kategorisindedir.
    let is_game = match json["AppCategories"].as_array() {
        Some(categories) if !categories.is_empty() => categories.iter().any(|c| c == "games"),
        _ => true,
    };
    let is_addon = text("MainGameAppName").is_some_and(|main| main != app_name);
    let incomplete = json["bIsIncompleteInstall"].as_bool().unwrap_or(false);
    if !is_game || is_addon || incomplete || !install_dir.is_dir() {
        return Ok(None);
    }

    let app = match (text("CatalogNamespace"), text("CatalogItemId")) {
        (Some(namespace), Some(item)) => format!(
            "{}%3A{}%3A{}",
            percent_encode(namespace),
            percent_encode(item),
            percent_encode(app_name)
        ),
        _ => percent_encode(app_name),
    };
    Ok(Some(FoundGame {
        source_id: app_name.to_owned(),
        name: name.to_owned(),
        exe_path: text("LaunchExecutable").map(|exe| install_dir.join(windows_path(exe))),
        install_dir,
        launch_uri: format!("com.epicgames.launcher://apps/{app}?action=launch&silent=true"),
        size_bytes: json["InstallSize"].as_u64().filter(|size| *size > 0),
        cover_path: None,
        cover_url: None,
    }))
}

/// Epic'in katalog önbelleğindeki dikey kapak adresleri, `AppName`'e göre.
/// Dosya, base64 ile yazılmış bir JSON listesidir. Kapak olmadan da oyun
/// listelenebildiği için okunamaması sorun sayılmaz.
fn catalog_covers(file: &Path) -> HashMap<String, String> {
    let items = std::fs::read(file)
        .ok()
        .and_then(|bytes| BASE64_STANDARD.decode(bytes.trim_ascii()).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let mut covers = HashMap::new();
    for item in items.iter().filter_map(Value::as_array).flatten() {
        let image = |kind: &str| {
            let mut images = item["keyImages"].as_array()?.iter();
            let url = images.find(|image| image["type"] == kind)?["url"].as_str()?;
            url.starts_with("https://").then(|| url.replace(' ', "%20"))
        };
        let Some(url) = image("DieselGameBoxTall").or_else(|| image("OfferImageTall")) else {
            continue;
        };
        for release in item["releaseInfo"].as_array().into_iter().flatten() {
            if let Some(app) = release["appId"].as_str() {
                covers.insert(app.to_owned(), url.clone());
            }
        }
    }
    covers
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn reads_cover_addresses_from_catalog() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("catcache.bin");
        assert!(catalog_covers(&file).is_empty());
        let items = json!([
            {"id": "1", "releaseInfo": [{"appId": "abc123"}], "keyImages": [
                {"type": "DieselGameBox", "url": "https://x/yatay.jpg"},
                {"type": "DieselGameBoxTall", "url": "https://x/dikey kapak.jpg"}]},
            {"id": "2", "releaseInfo": [{"appId": "yok"}], "keyImages": []}
        ]);
        fs::write(&file, BASE64_STANDARD.encode(items.to_string())).unwrap();
        let covers = catalog_covers(&file);
        assert_eq!(covers.len(), 1);
        assert_eq!(covers["abc123"], "https://x/dikey%20kapak.jpg");
    }

    #[test]
    fn lists_games_but_not_addons_engines_or_partial_installs() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("AlanWake2");
        fs::create_dir(&install).unwrap();
        let add = |file: &str, changes: Value| {
            let mut item = json!({
                "AppName": "abc123", "MainGameAppName": "abc123", "DisplayName": "Alan Wake 2",
                "InstallLocation": install.to_string_lossy().replace('\\', "/"),
                "LaunchExecutable": "bin/AlanWake2.exe", "InstallSize": 1024,
                "CatalogNamespace": "ns", "CatalogItemId": "item",
                "AppCategories": ["public", "games", "applications"],
                "bIsIncompleteInstall": false
            });
            for (key, value) in changes.as_object().unwrap() {
                item[key] = value.clone();
            }
            fs::write(temp.path().join(file), item.to_string()).unwrap();
        };
        add("1.item", json!({}));
        add(
            "2.item",
            json!({"AppName": "dlc", "AppCategories": ["addons", "games"]}),
        );
        add(
            "3.item",
            json!({"AppName": "UE_5", "MainGameAppName": "", "AppCategories": ["public", "engines"]}),
        );
        add(
            "4.item",
            json!({"AppName": "x", "MainGameAppName": "x", "bIsIncompleteInstall": true}),
        );
        add(
            "5.item",
            json!({"AppName": "y", "MainGameAppName": "y", "InstallLocation": "Q:/Yok"}),
        );

        let scan = scan_manifests(temp.path());
        assert!(scan.complete);
        assert_eq!(scan.games.len(), 1, "{:?}", scan.games);
        let game = &scan.games[0];
        assert_eq!(
            game.exe_path.as_deref(),
            Some(install.join("bin\\AlanWake2.exe").as_path())
        );
        assert_eq!(
            game.launch_uri,
            "com.epicgames.launcher://apps/ns%3Aitem%3Aabc123?action=launch&silent=true"
        );

        fs::write(temp.path().join("6.item"), "{ yarım").unwrap();
        let scan = scan_manifests(temp.path());
        assert_eq!((scan.games.len(), scan.complete), (1, false));
    }
}
