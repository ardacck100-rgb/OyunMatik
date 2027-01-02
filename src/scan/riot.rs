//! Riot Client ile kurulmuş oyunlar.
//!
//! Her oyunun `Metadata\<oyun>.live` klasöründe kurulum yerini yazan bir ayar
//! dosyası vardır. Oyunlar yalnızca Riot Client üzerinden açılabilir.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::heroic::read_json;
use super::{FoundGame, SourceScan, read_error};
use crate::db::Source;
use crate::platform::stores::{self, store_path};

const GAMES: [(&str, &str); 3] = [
    ("league_of_legends", "League of Legends"),
    ("valorant", "VALORANT"),
    ("bacon", "Legends of Runeterra"),
];

pub fn scan() -> SourceScan {
    let dir = stores::riot_data_dir().filter(|dir| dir.is_dir());
    dir.map_or_else(|| SourceScan::new(Source::Riot), |dir| scan_dir(&dir))
}

fn scan_dir(dir: &Path) -> SourceScan {
    let mut scan = SourceScan::new(Source::Riot);
    let Some(client) = find_client(&dir.join("RiotClientInstalls.json")) else {
        return scan;
    };
    for (product, name) in GAMES {
        let folder = format!("{product}.live");
        let file = format!("{folder}.product_settings.yaml");
        let file = dir.join("Metadata").join(folder).join(file);
        if !file.exists() {
            continue;
        }
        let settings = match std::fs::read(&file) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(error) => {
                scan.incomplete(read_error("Riot Games", &file, &error.to_string()));
                continue;
            }
        };
        let install_dir = install_path(&settings).map(store_path);
        let Some(install_dir) = install_dir.filter(|dir| dir.is_dir()) else {
            continue;
        };
        scan.add(FoundGame {
            source_id: product.to_owned(),
            name: name.to_owned(),
            install_dir,
            exe_path: Some(client.clone()),
            launch_args: format!("--launch-product={product} --launch-patchline=live"),
            ..FoundGame::default()
        });
    }
    scan
}

fn find_client(installs: &Path) -> Option<PathBuf> {
    let installs: Value = read_json(installs).ok()?;
    let main = ["rc_live", "rc_default"].map(|key| &installs[key]);
    let others = installs["associated_client"].as_object();
    let others = others.into_iter().flat_map(|clients| clients.values());
    main.into_iter()
        .chain(others)
        .filter_map(Value::as_str)
        .map(store_path)
        .find(|client| client.is_file())
}

/// Dosya YAML biçimindedir ama gereken değer hep tek satırdadır.
fn install_path(settings: &str) -> Option<&str> {
    let mut lines = settings.lines();
    let path = lines.find_map(|line| line.trim().strip_prefix("product_install_full_path:"))?;
    let path = path.trim().trim_matches(['"', '\'']);
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn games_start_through_the_client() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("Riot Games");
        let (game, client) = (temp.path().join("live"), temp.path().join("Client.exe"));
        fs::create_dir(&game).unwrap();
        let add = |product: &str, dir: &Path| {
            let folder = data.join("Metadata").join(format!("{product}.live"));
            fs::create_dir_all(&folder).unwrap();
            let dir = dir.to_string_lossy().replace('\\', "/");
            fs::write(
                folder.join(format!("{product}.live.product_settings.yaml")),
                format!("locale: tr\nproduct_install_full_path: \"{dir}\"\n"),
            )
            .unwrap();
        };
        add("valorant", &game);
        add("league_of_legends", &temp.path().join("yok"));
        add("vanguard", &game);
        assert!(scan_dir(&data).games.is_empty());

        fs::write(&client, "").unwrap();
        let installs = json!({"rc_live": "C:/yok.exe", "associated_client": {"x": client}});
        fs::write(data.join("RiotClientInstalls.json"), installs.to_string()).unwrap();
        let scan = scan_dir(&data);
        assert_eq!(scan.games.len(), 1, "{:?}", scan.games);
        let found = &scan.games[0];
        assert_eq!(
            (found.name.as_str(), &found.install_dir),
            ("VALORANT", &game)
        );
        assert_eq!(found.exe_path.as_ref(), Some(&client));
        assert_eq!(
            found.launch_args,
            "--launch-product=valorant --launch-patchline=live"
        );
    }
}
