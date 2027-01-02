//! GOG oyunları: Windows'ta kurucunun sistem kaydına yazdıkları, Linux'ta
//! Heroic'in kurdukları.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::heroic::{self, read_json};
use super::{FoundGame, SourceScan, read_error};
use crate::db::Source;
use crate::platform::Record;
use crate::platform::stores::{self, store_path};

const REGISTRY_KEYS: [&str; 2] = [
    "SOFTWARE\\WOW6432Node\\GOG.com\\Games",
    "SOFTWARE\\GOG.com\\Games",
];

pub fn scan() -> SourceScan {
    let records: Vec<Record> = REGISTRY_KEYS
        .iter()
        .flat_map(|key| stores::registry(key))
        .collect();
    let mut scan = scan_heroic(&stores::heroic_roots());
    for game in records.iter().filter_map(read_record) {
        scan.add(game);
    }
    scan
}

/// Kayıt kurulu bir oyuna ait değilse `None` döner.
fn read_record(record: &Record) -> Option<FoundGame> {
    let id = record.text("gameID").unwrap_or(&record.name);
    let name = record.text("gameName")?;
    let install_dir = store_path(record.text("path")?);
    let exe = store_path(record.text("exe")?);
    // GOG oyunları istemcisiz çalışır; doğrudan kendi dosyası başlatılır.
    let exe = if exe.is_absolute() {
        exe
    } else {
        install_dir.join(exe)
    };
    if record.text("dependsOn").is_some() || is_addon(&install_dir, id) || !exe.is_file() {
        return None;
    }
    Some(FoundGame {
        source_id: id.to_owned(),
        name: name.to_owned(),
        install_dir,
        exe_path: Some(exe),
        launch_args: record.text("launchParam").unwrap_or_default().to_owned(),
        ..FoundGame::default()
    })
}

/// Ek paketler de oyun gibi kaydedilir; bağlı oldukları oyun bu dosyada yazar.
fn is_addon(install_dir: &Path, id: &str) -> bool {
    let info = read_json(&install_dir.join(format!("goggame-{id}.info"))).unwrap_or_default();
    info["rootGameId"].as_str().is_some_and(|root| root != id)
}

fn scan_heroic(roots: &[PathBuf]) -> SourceScan {
    let mut scan = SourceScan::new(Source::Gog);
    for root in roots {
        let file = root.join("gog_store").join("installed.json");
        if !file.exists() {
            continue;
        }
        let installed = match read_json(&file) {
            Ok(installed) => installed,
            Err(reason) => {
                scan.incomplete(read_error("Heroic", &file, &reason));
                continue;
            }
        };
        let library =
            read_json(&root.join("store_cache").join("gog_library.json")).unwrap_or_default();
        let titles = titles(&library);
        for record in installed["installed"].as_array().into_iter().flatten() {
            if let Some(game) = read_heroic_record(record, &titles) {
                scan.add(game);
            }
        }
    }
    scan
}

fn titles(library: &Value) -> HashMap<&str, &str> {
    let games = library["games"].as_array().into_iter().flatten();
    games
        .filter_map(|game| Some((game["app_name"].as_str()?, game["title"].as_str()?)))
        .collect()
}

fn read_heroic_record(record: &Value, titles: &HashMap<&str, &str>) -> Option<FoundGame> {
    let id = record["appName"].as_str()?;
    let install_dir = store_path(record["install_path"].as_str()?);
    if record["is_dlc"].as_bool().unwrap_or(false) || !install_dir.is_dir() {
        return None;
    }
    let folder = install_dir.file_name()?.to_string_lossy().into_owned();
    Some(FoundGame {
        source_id: id.to_owned(),
        name: titles.get(id).map_or(folder, |title| (*title).to_owned()),
        install_dir,
        launch_uri: Some(heroic::launch_uri(id, "gog")),
        ..FoundGame::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::record;
    use serde_json::json;
    use std::fs;

    #[test]
    fn reads_games_but_not_their_addons() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Witcher 3");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("w3.exe"), "").unwrap();
        let path = dir.to_string_lossy().into_owned();
        let exe = dir.join("w3.exe").to_string_lossy().into_owned();
        let base = [
            ("gameName", "The Witcher 3"),
            ("PATH", path.as_str()),
            ("exe", exe.as_str()),
            ("launchParam", "-dx11"),
        ];
        let game = read_record(&record("100", &base)).unwrap();
        assert_eq!(
            (game.source_id.as_str(), game.name.as_str()),
            ("100", "The Witcher 3")
        );
        assert_eq!(game.exe_path, Some(dir.join("w3.exe")));
        assert!(game.launch_args == "-dx11" && game.launch_uri.is_none());

        let addon = json!({"gameId": "101", "rootGameId": "100"});
        fs::write(dir.join("goggame-101.info"), addon.to_string()).unwrap();
        assert_eq!(read_record(&record("101", &base)), None);
        fs::remove_file(dir.join("w3.exe")).unwrap();
        assert_eq!(read_record(&record("100", &base)), None);
    }

    #[test]
    fn reads_games_installed_by_heroic() {
        let temp = tempfile::tempdir().unwrap();
        let (root, game) = (temp.path().join("heroic"), temp.path().join("Gwent"));
        for dir in [&root.join("gog_store"), &root.join("store_cache"), &game] {
            fs::create_dir_all(dir).unwrap();
        }
        let file = root.join("gog_store/installed.json");
        let installed = json!({"installed": [
            {"appName": "7", "install_path": game, "is_dlc": false},
            {"appName": "8", "install_path": game, "is_dlc": true},
            {"appName": "9", "install_path": temp.path().join("yok")},
        ]});
        fs::write(&file, installed.to_string()).unwrap();
        let roots = [root.clone()];
        assert_eq!(scan_heroic(&roots).games[0].name, "Gwent");
        let library = json!({"games": [{"app_name": "7", "title": "GWENT: Kart Oyunu"}]});
        fs::write(
            root.join("store_cache/gog_library.json"),
            library.to_string(),
        )
        .unwrap();
        let scan = scan_heroic(&roots);
        assert_eq!((scan.games.len(), scan.complete), (1, true));
        assert_eq!(scan.games[0].name, "GWENT: Kart Oyunu");
        let uri = scan.games[0].launch_uri.as_deref();
        assert_eq!(uri, Some("heroic://launch?appName=7&runner=gog"));
        fs::write(&file, "{ yarım").unwrap();
        assert!(!scan_heroic(&roots).complete);
    }
}
