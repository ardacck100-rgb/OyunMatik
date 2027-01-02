//! Ubisoft Connect ile kurulmuş oyunlar.
//!
//! İstemci kurulum klasörlerini, Windows'un program kaldırma listesi de oyun
//! adlarını tutar.

use super::{FoundGame, SourceScan, UNINSTALL_KEYS};
use crate::db::Source;
use crate::platform::Record;
use crate::platform::stores::{self, store_path};

const INSTALLS: &str = "SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs";

pub fn scan() -> SourceScan {
    let mut scan = SourceScan::new(Source::Ubisoft);
    let installs = stores::registry(INSTALLS);
    if installs.is_empty() {
        return scan;
    }
    let programs: Vec<Record> = UNINSTALL_KEYS
        .iter()
        .flat_map(|key| stores::registry(key))
        .collect();
    for game in read_installs(&installs, &programs) {
        scan.add(game);
    }
    scan
}

fn read_installs(installs: &[Record], programs: &[Record]) -> Vec<FoundGame> {
    let games = installs.iter().filter_map(|install| {
        let install_dir = store_path(install.text("InstallDir")?);
        if !install_dir.is_dir() {
            return None;
        }
        let id = install.name.as_str();
        let program = format!("Uplay Install {id}");
        let program = programs.iter().find(|entry| entry.name == program);
        let folder = install_dir.file_name()?.to_string_lossy();
        let name = program.and_then(|program| program.text("DisplayName"));
        Some(FoundGame {
            source_id: id.to_owned(),
            name: name.unwrap_or(&folder).to_owned(),
            launch_uri: Some(format!("uplay://launch/{id}/0")),
            install_dir: install_dir.clone(),
            ..FoundGame::default()
        })
    });
    games.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::record;

    #[test]
    fn joins_folders_with_names() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Far Cry 5");
        std::fs::create_dir(&dir).unwrap();
        let path = format!("{}/", dir.to_string_lossy());
        let installs = [
            record("1803", &[("InstallDir", &path)]),
            record("46", &[("InstallDir", "/yok")]),
        ];
        let games = read_installs(&installs, &[]);
        assert_eq!((games.len(), games[0].name.as_str()), (1, "Far Cry 5"));
        assert_eq!(games[0].install_dir, dir);
        assert_eq!(
            games[0].launch_uri.as_deref(),
            Some("uplay://launch/1803/0")
        );
        let programs = [record(
            "Uplay Install 1803",
            &[("DisplayName", "Far Cry® 5")],
        )];
        assert_eq!(read_installs(&installs, &programs)[0].name, "Far Cry® 5");
    }
}
