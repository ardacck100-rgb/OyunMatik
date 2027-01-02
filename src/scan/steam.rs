//! Steam kitaplıklarındaki kurulu oyunlar.
//!
//! `libraryfolders.vdf` kitaplık klasörlerini, her klasördeki
//! `appmanifest_<id>.acf` dosyaları da o klasörde kurulu oyunları tutar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{FoundGame, SourceScan, StoreTime, files_matching, vdf};
use crate::db::Source;
use crate::platform::stores::{self, store_path};

/// Oyunların ortak kullandığı çalışma dosyaları; oyun değildir.
const STEAMWORKS_REDISTRIBUTABLES: u32 = 228_980;
/// `StateFlags` içindeki "tamamen kurulu" biti.
const STATE_FULLY_INSTALLED: u32 = 4;
/// Yalnızca Proton gibi, oyunları çalıştıran araçlarda bulunan dosya
const TOOL_MANIFEST: &str = "toolmanifest.vdf";
/// Steam'in 64 bitlik hesap numaralarının başladığı sayı; `userdata` klasörleri
/// bu çıkarılmış hâliyle adlandırılır.
const ACCOUNT_BASE: u64 = 76_561_197_960_265_728;
/// Steam, hiç açılmamış oyunlara 1970'ten kalma tarihler yazabiliyor.
const STEAM_RELEASED: i64 = 1_063_000_000;

pub fn scan() -> SourceScan {
    match find_steam() {
        Some(root) => scan_root(&root),
        None => SourceScan::launcher_missing(Source::Steam),
    }
}

pub fn find_steam() -> Option<PathBuf> {
    let mut dirs = stores::steam_dirs().into_iter();
    dirs.find(|root| root.join("steamapps").is_dir())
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
    scan.times = play_times(root);
    scan
}

/// Bu bilgisayarda en son kullanılan hesabın oyun süreleri. Dosya Steam'in kendi
/// kullanımı içindir; okunamazsa oyunlar yine listelenir.
fn play_times(root: &Path) -> Vec<StoreTime> {
    let Some(config) = last_account_config(root) else {
        return Vec::new();
    };
    let path = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
    let apps = path.iter().try_fold(&config, |block, key| block.block(key));
    let apps = apps.map(|apps| apps.0.as_slice()).unwrap_or_default();
    apps.iter()
        .filter_map(|(id, app)| {
            let vdf::Value::Block(app) = app else {
                return None;
            };
            let number = |key: &str| app.text(key)?.parse::<i64>().ok();
            let minutes = number("Playtime").filter(|minutes| *minutes > 0)?;
            Some(StoreTime {
                source_id: id.clone(),
                seconds: minutes.checked_mul(60)?,
                last_played: number("LastPlayed").filter(|time| *time > STEAM_RELEASED),
            })
        })
        .collect()
}

fn last_account_config(root: &Path) -> Option<vdf::Block> {
    let read = |file: &Path| {
        let bytes = std::fs::read(file).ok()?;
        vdf::parse(&String::from_utf8_lossy(&bytes)).ok()
    };
    let config = |account: &str| {
        let userdata = root.join("userdata").join(account);
        userdata.join("config").join("localconfig.vdf")
    };
    let users = read(&root.join("config").join("loginusers.vdf"));
    let recent = users.as_ref().and_then(|users| {
        let mut users = users.block("users")?.0.iter();
        users.find_map(|(id, user)| match user {
            vdf::Value::Block(user) if user.text("MostRecent") == Some("1") => {
                Some(id.parse::<u64>().ok()?.checked_sub(ACCOUNT_BASE)?)
            }
            _ => None,
        })
    });
    if let Some(account) = recent {
        return read(&config(&account.to_string()));
    }
    // Hesap listesi yoksa en son yazılan ayar dosyası kullanılır.
    let accounts = std::fs::read_dir(root.join("userdata")).ok()?.flatten();
    let files = accounts.map(|entry| config(&entry.file_name().to_string_lossy()));
    let newest = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file)))
        .max()?;
    read(&newest.1)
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
            let path = store_path(path);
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
        || install_dir.join(TOOL_MANIFEST).exists()
    {
        return Ok(None);
    }

    Ok(Some(FoundGame {
        source_id: app_id.to_string(),
        name: name.trim().to_owned(),
        install_dir,
        launch_uri: Some(format!("steam://rungameid/{app_id}")),
        size_bytes: app
            .text("SizeOnDisk")
            .and_then(|size| size.parse().ok())
            .filter(|size| *size > 0),
        cover_path: find_cover(root, app_id),
        ..FoundGame::default()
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
        add_game(&root, 2_805_730, "Proton 9.0", 4);
        let proton = root.join("steamapps/common/Proton 9.0");
        write(&proton.join(TOOL_MANIFEST), "");
        add_game(&second, 620, "Portal 2", 6);
        // Klasörü silinmiş oyunun kaydı geride kalmış.
        add_game(&second, 400, "Portal", 4);
        fs::remove_dir(second.join("steamapps").join("common").join("Portal")).unwrap();
        let cover = root.join("appcache/librarycache/620/ab12/library_600x900.jpg");
        write(&cover, "");

        let scan = scan_root(&root);
        assert!(
            scan.complete && scan.warnings.is_empty(),
            "{:?}",
            scan.warnings
        );
        let names: Vec<_> = scan.games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Hades", "Portal 2"]);
        assert_eq!(
            scan.games[1].launch_uri.as_deref(),
            Some("steam://rungameid/620")
        );
        assert_eq!(scan.games[1].size_bytes, Some(2048));
        assert_eq!(scan.games[1].cover_path.as_deref(), Some(cover.as_path()));
        assert_eq!(scan.games[0].cover_path, None);
    }

    #[test]
    fn reads_play_times_of_the_last_account() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        add_game(root, 620, "Portal 2", 4);
        let config = |account: &str, apps: &str| {
            write(
                &root
                    .join("userdata")
                    .join(account)
                    .join("config/localconfig.vdf"),
                &format!(
                    "\"UserLocalConfigStore\" {{ \"Software\" {{ \"Valve\" {{ \"steam\" {{ \"Apps\" {{ {apps} }} }} }} }} }}"
                ),
            );
        };
        config("5", "\"620\" { \"Playtime\" \"999\" }");
        config(
            "7",
            "\"620\" { \"LastPlayed\" \"1700000000\" \"Playtime\" \"90\" }
             \"400\" { \"LastPlayed\" \"86400\" \"Playtime\" \"5\" }
             \"10\" { \"LastPlayed\" \"0\" }",
        );
        write(
            &root.join("config/loginusers.vdf"),
            "\"users\" { \"76561197960265733\" { \"MostRecent\" \"0\" }
                         \"76561197960265735\" { \"mostrecent\" \"1\" } }",
        );
        let time = |id: &str, seconds, last_played| StoreTime {
            source_id: id.into(),
            seconds,
            last_played,
        };
        let expected = [
            time("620", 5400, Some(1_700_000_000)),
            time("400", 300, None),
        ];
        assert_eq!(scan_root(root).times, expected);

        fs::remove_file(root.join("config/loginusers.vdf")).unwrap();
        assert!(!scan_root(root).times.is_empty());
        write(&root.join("userdata/7/config/localconfig.vdf"), "\"yarım");
        write(&root.join("userdata/5/config/localconfig.vdf"), "\"yarım");
        let scan = scan_root(root);
        assert!(scan.times.is_empty() && scan.complete && scan.games.len() == 1);
    }

    #[test]
    fn broken_manifest_makes_scan_incomplete() {
        let temp = tempfile::tempdir().unwrap();
        add_game(temp.path(), 620, "Portal 2", 4);
        write(
            &temp.path().join("steamapps/appmanifest_10.acf"),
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
            &temp.path().join("steamapps/libraryfolders.vdf"),
            "\"libraryfolders\" { \"1\" \"Q:\\\\Yok\" }",
        );
        let scan = scan_root(temp.path());
        assert!(scan.complete);
        assert_eq!((scan.games.len(), scan.warnings.len()), (1, 1));
    }
}
