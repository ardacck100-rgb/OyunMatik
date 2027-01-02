//! Heroic Games Launcher ile kurulmuş Epic oyunları.
//!
//! Kurulu oyunlar `installed.json`, kapak adresleri `metadata/<oyun>.json`
//! dosyasındadır.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{FoundGame, SourceScan, epic};
use crate::db::Source;
use crate::platform::stores::store_path;

const INSTALLED: &str = "installed.json";
const LAUNCH: &str = "heroic://launch?appName=";

pub fn scan(dirs: &[PathBuf]) -> SourceScan {
    let mut scan = SourceScan::new(Source::Epic);
    scan.launcher_found = false;
    for dir in dirs.iter().filter(|dir| dir.is_dir()) {
        scan.launcher_found = true;
        let file = dir.join(INSTALLED);
        if !file.exists() {
            continue; // Henüz oyun kurulmamış.
        }
        match read_json(&file) {
            Ok(Value::Object(records)) => {
                for (app, record) in &records {
                    if let Some(game) = read_record(dir, app, record)
                        && !scan.games.iter().any(|g| g.source_id == game.source_id)
                    {
                        scan.games.push(game);
                    }
                }
            }
            Ok(_) => scan.incomplete(format!("Heroic kaydı anlaşılamadı: {}", file.display())),
            Err(reason) => scan.incomplete(format!(
                "Heroic kaydı okunamadı: {} ({reason})",
                file.display()
            )),
        }
    }
    scan
}

pub fn launch_uri(app: &str, runner: &str) -> String {
    format!("{LAUNCH}{}&runner={runner}", epic::percent_encode(app))
}

/// `launch_uri`'nin yazdığı adresteki oyun adı
pub fn app_name(launch_uri: Option<&str>) -> Option<&str> {
    let rest = launch_uri?.strip_prefix(LAUNCH)?;
    rest.split('&').next()
}

/// Oyunun Wine klasörü. Heroic'in oyun ayarlarında yazar.
pub fn wine_prefix(roots: &[PathBuf], app: &str) -> Option<PathBuf> {
    roots.iter().find_map(|root| {
        let config = root.join("GamesConfig");
        let settings = read_json(&config.join(format!("{app}.json"))).ok()?;
        let prefix = settings[app]["winePrefix"].as_str()?;
        Some(store_path(prefix)).filter(|prefix| prefix.is_dir())
    })
}

pub fn read_json(file: &Path) -> Result<Value, String> {
    let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

/// Kayıt kurulu bir oyuna ait değilse `None` döner.
fn read_record(dir: &Path, app: &str, record: &Value) -> Option<FoundGame> {
    let text = |key: &str| {
        record[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let install_dir = store_path(text("install_path")?);
    if record["is_dlc"].as_bool().unwrap_or(false) || !install_dir.is_dir() {
        return None;
    }
    let metadata = read_json(&dir.join("metadata").join(format!("{app}.json")));
    let cover_url = metadata
        .ok()
        .and_then(|metadata| epic::tall_image(&metadata["metadata"]));
    Some(FoundGame {
        source_id: app.to_owned(),
        name: text("title").unwrap_or(app).to_owned(),
        exe_path: text("executable").map(|exe| install_dir.join(exe.replace('\\', "/"))),
        install_dir,
        launch_uri: Some(launch_uri(app, "legendary")),
        size_bytes: record["install_size"].as_u64().filter(|size| *size > 0),
        cover_url,
        ..FoundGame::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn lists_installed_games_with_covers() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("heroic/legendaryConfig/legendary");
        let game = temp.path().join("Alan Wake 2");
        let prefix = temp.path().join("önek");
        for folder in [&dir.join("metadata"), &game, &prefix] {
            fs::create_dir_all(folder).unwrap();
        }
        let dirs = [temp.path().join("yok"), dir.clone()];
        assert!(!scan(&dirs[..1]).launcher_found);
        let empty = scan(&dirs);
        assert!(empty.launcher_found && empty.complete && empty.games.is_empty());

        let record = |path: &Path, dlc: bool| json!({"title": "Alan Wake 2", "install_path": path, "executable": "bin\\AW2.exe", "install_size": 7, "is_dlc": dlc});
        let installed = json!({
            "abc": record(&game, false),
            "ek": record(&game, true),
            "silinmiş": record(&temp.path().join("yok"), false),
        });
        fs::write(dir.join(INSTALLED), installed.to_string()).unwrap();
        let metadata = json!({"metadata": {"keyImages": [
            {"type": "DieselGameBoxTall", "url": "https://x/a.jpg"}]}});
        fs::write(dir.join("metadata/abc.json"), metadata.to_string()).unwrap();

        let found = scan(&dirs);
        assert!(found.complete);
        assert_eq!(found.games.len(), 1, "{:?}", found.games);
        let found = &found.games[0];
        assert_eq!(found.exe_path, Some(game.join("bin/AW2.exe")));
        assert_eq!(
            found.launch_uri.as_deref(),
            Some("heroic://launch?appName=abc&runner=legendary")
        );
        assert_eq!(app_name(found.launch_uri.as_deref()), Some("abc"));
        assert_eq!(app_name(Some("steam://rungameid/620")), None);
        assert_eq!(found.cover_url.as_deref(), Some("https://x/a.jpg"));

        let config = temp.path().join("heroic/GamesConfig");
        fs::create_dir_all(&config).unwrap();
        let settings = json!({"abc": {"winePrefix": prefix}});
        fs::write(config.join("abc.json"), settings.to_string()).unwrap();
        let roots = [temp.path().join("heroic")];
        assert_eq!(wine_prefix(&roots, "abc"), Some(prefix));
        assert_eq!(wine_prefix(&roots, "ek"), None);

        fs::write(dir.join(INSTALLED), "{ yarım").unwrap();
        assert!(!scan(&dirs).complete);
    }
}
