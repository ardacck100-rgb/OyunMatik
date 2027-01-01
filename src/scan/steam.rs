//! Steam kitaplıklarındaki kurulu oyunlar.
//!
//! `libraryfolders.vdf` kitaplık klasörlerini, her klasördeki
//! `appmanifest_<id>.acf` dosyaları da o klasörde kurulu oyunları tutar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use super::{FoundGame, SourceScan, files_matching, vdf, windows_path};
use crate::db::Source;

/// Oyunların ortak kullandığı çalışma dosyaları; oyun değildir.
const STEAMWORKS_REDISTRIBUTABLES: u32 = 228_980;
/// `StateFlags` içindeki "tamamen kurulu" biti.
const STATE_FULLY_INSTALLED: u32 = 4;

pub fn scan() -> SourceScan {
    match find_steam() {
        Some(root) => scan_root(&root),
        None => SourceScan::launcher_missing(Source::Steam),
    }
}

pub fn find_steam() -> Option<PathBuf> {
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
        (!path.trim().is_empty()).then(|| windows_path(&path))
    });
    let default = std::env::var_os("ProgramFiles(x86)").map(|dir| PathBuf::from(dir).join("Steam"));

    from_registry
        .chain(default)
        .find(|root| root.join("steamapps").is_dir())
}

fn scan_root(root: &Path) -> SourceScan {
    let mut scan = SourceScan::new(Source::Steam);
    let mut seen = HashSet::new();

    for library in library_folders(root, &mut scan) {
        let steamapps = library.join("steamapps");
        let manifests = match files_matching(&steamapps, |name| {
            name.starts_with("appmanifest_") && name.ends_with(".acf")
        }) {
            Ok(manifests) => manifests,
            Err(_) => {
                scan.warnings.push(format!(
                    "Steam kitaplığına ulaşılamadı: {}. Sürücü takılı değilse oradaki oyunlar kurulu görünmez.",
                    library.display()
                ));
                continue;
            }
        };
        for manifest in manifests {
            match read_manifest(root, &steamapps, &manifest) {
                Ok(Some(game)) => {
                    if seen.insert(game.source_id.clone()) {
                        scan.games.push(game);
                    }
                }
                Ok(None) => {}
                Err(reason) => scan.incomplete(format!(
                    "Steam oyun kaydı okunamadı: {} ({reason})",
                    manifest.display()
                )),
            }
        }
    }
    scan
}

/// Steam'in kendi klasörü ile kullanıcının eklediği diğer kitaplıklar.
fn library_folders(root: &Path, scan: &mut SourceScan) -> Vec<PathBuf> {
    let mut folders = vec![root.to_path_buf()];
    let list = root.join("steamapps").join("libraryfolders.vdf");
    if !list.exists() {
        return folders;
    }

    let parsed = std::fs::read(&list)
        .map_err(|e| e.to_string())
        .and_then(|bytes| vdf::parse(&String::from_utf8_lossy(&bytes)));
    let root_block = match parsed {
        Ok(block) => block,
        Err(reason) => {
            scan.incomplete(format!("Steam kitaplık listesi okunamadı ({reason})"));
            return folders;
        }
    };
    let Some(entries) = root_block.block("libraryfolders") else {
        return folders;
    };

    for (key, value) in &entries.0 {
        // Sayısal olmayan anahtarlar (ör. "contentstatsid") kitaplık değildir.
        if key.parse::<u32>().is_err() {
            continue;
        }
        let path = match value {
            vdf::Value::Block(block) => block.text("path"),
            vdf::Value::Text(path) => Some(path.as_str()), // 2021 öncesi biçim
        };
        if let Some(path) = path {
            let path = windows_path(path);
            if !folders.iter().any(|known| same_path(known, &path)) {
                folders.push(path);
            }
        }
    }
    folders
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Kayıt geçerli ama kurulu bir oyuna ait değilse `Ok(None)` döner.
fn read_manifest(root: &Path, steamapps: &Path, file: &Path) -> Result<Option<FoundGame>, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let parsed = vdf::parse(&String::from_utf8_lossy(&bytes))?;
    let app = parsed.block("AppState").ok_or("AppState bölümü yok")?;
    let app_id: u32 = app
        .text("appid")
        .and_then(|id| id.parse().ok())
        .ok_or("appid geçersiz")?;
    let name = app.text("name").ok_or("oyun adı yok")?;
    let folder = app.text("installdir").ok_or("kurulum klasörü yok")?;
    let flags: u32 = app
        .text("StateFlags")
        .and_then(|flags| flags.parse().ok())
        .unwrap_or(0);

    let install_dir = steamapps.join("common").join(folder);
    if app_id == STEAMWORKS_REDISTRIBUTABLES
        || flags & STATE_FULLY_INSTALLED == 0
        || !install_dir.is_dir()
    {
        return Ok(None);
    }

    Ok(Some(FoundGame {
        source_id: app_id.to_string(),
        name: name.trim().to_owned(),
        install_dir,
        exe_path: None,
        launch_uri: format!("steam://rungameid/{app_id}"),
        size_bytes: app
            .text("SizeOnDisk")
            .and_then(|size| size.parse().ok())
            .filter(|size| *size > 0),
        cover_path: find_cover(root, app_id),
        cover_url: None,
    }))
}

/// Steam'in önbelleğindeki dikey kapak. Dosyanın yeri sürüme göre değişir:
/// `<id>_library_600x900.jpg`, `<id>/library_600x900.jpg` ya da
/// `<id>/<özet>/library_600x900.jpg` (yeni adıyla `library_capsule.jpg`).
fn find_cover(root: &Path, app_id: u32) -> Option<PathBuf> {
    let cache = root.join("appcache").join("librarycache");
    let flat = cache.join(format!("{app_id}_library_600x900.jpg"));
    if flat.is_file() {
        return Some(flat);
    }

    let is_cover = |name: &str| {
        (name.starts_with("library_600x900") || name.starts_with("library_capsule"))
            && [".jpg", ".png", ".webp"]
                .iter()
                .any(|ext| name.ends_with(ext))
    };
    let app_dir = cache.join(app_id.to_string());
    let mut dirs = vec![app_dir.clone()];
    dirs.extend(
        std::fs::read_dir(&app_dir)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir()),
    );
    dirs.iter()
        .filter_map(|dir| files_matching(dir, is_cover).ok())
        .flatten()
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn add_game(library: &Path, id: u32, name: &str, flags: u32) {
        let steamapps = library.join("steamapps");
        fs::create_dir_all(steamapps.join("common").join(name)).unwrap();
        write(
            &steamapps.join(format!("appmanifest_{id}.acf")),
            &format!(
                "\"AppState\"\n{{\n\"appid\" \"{id}\"\n\"name\" \"{name}\"\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"{name}\"\n\"SizeOnDisk\" \"2048\"\n}}"
            ),
        );
    }

    fn escaped(path: &Path) -> String {
        path.to_string_lossy().replace('\\', "\\\\")
    }

    #[test]
    fn finds_games_in_every_library() {
        let temp = tempfile::tempdir().unwrap();
        let (root, second) = (temp.path().join("Steam"), temp.path().join("Diğer Disk"));
        write(
            &root.join("steamapps").join("libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\" {{ \"contentstatsid\" \"1\" \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                escaped(&root).to_uppercase(),
                escaped(&second)
            ),
        );
        add_game(&root, 1145360, "Hades", 4);
        add_game(&root, 228_980, "Steamworks Shared", 4);
        add_game(&root, 999, "Yarım İnen", 1026);
        add_game(&second, 620, "Portal 2", 6);
        // Klasörü silinmiş oyunun kaydı geride kalmış.
        add_game(&second, 400, "Portal", 4);
        fs::remove_dir(second.join("steamapps").join("common").join("Portal")).unwrap();
        let cover = root.join("appcache\\librarycache\\620\\ab12\\library_600x900.jpg");
        write(&cover, "");

        let scan = scan_root(&root);
        assert!(
            scan.complete && scan.warnings.is_empty(),
            "{:?}",
            scan.warnings
        );
        let names: Vec<_> = scan.games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Hades", "Portal 2"]);
        assert_eq!(scan.games[1].launch_uri, "steam://rungameid/620");
        assert_eq!(scan.games[1].size_bytes, Some(2048));
        assert_eq!(scan.games[1].cover_path.as_deref(), Some(cover.as_path()));
        assert_eq!(scan.games[0].cover_path, None);
    }

    #[test]
    fn broken_manifest_makes_scan_incomplete() {
        let temp = tempfile::tempdir().unwrap();
        add_game(temp.path(), 620, "Portal 2", 4);
        write(
            &temp.path().join("steamapps\\appmanifest_10.acf"),
            "\"AppState\" {",
        );
        let scan = scan_root(temp.path());
        assert_eq!(scan.games.len(), 1);
        assert!(!scan.complete);
        assert_eq!(scan.warnings.len(), 1);
    }

    #[test]
    fn unplugged_library_only_warns() {
        let temp = tempfile::tempdir().unwrap();
        add_game(temp.path(), 620, "Portal 2", 4);
        write(
            &temp.path().join("steamapps\\libraryfolders.vdf"),
            "\"libraryfolders\" { \"1\" \"Q:\\\\Yok\" }",
        );
        let scan = scan_root(temp.path());
        assert!(scan.complete);
        assert_eq!((scan.games.len(), scan.warnings.len()), (1, 1));
    }
}
