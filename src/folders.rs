//! Oyun ve kayıt klasörü seçimi için güvenlik denetimi.

use std::path::{Component, Path, PathBuf};

use crate::platform::folders as system;

pub use system::{home, save_roots};

/// Veritabanının, yedeklerin ve kapakların tutulduğu klasör
pub fn data_dir() -> Option<PathBuf> {
    system::data_home().map(|dir| dir.join("OyunMerkezi"))
}

/// Birçok programın ortak kullandığı klasörler. Hiçbiri tek bir oyuna ait
/// sayılamaz; yedekten dönülürse başka dosyalar silinirdi.
fn shared_folders() -> Vec<PathBuf> {
    let mut folders = system::shared();
    folders.extend(system::documents().map(|dir| dir.join("My Games")));
    folders
}

/// Kayıt klasörü seçilirken pencerenin açılacağı yer.
pub fn usual_save_location() -> Option<PathBuf> {
    system::documents()
        .map(|dir| dir.join("My Games"))
        .filter(|dir| dir.is_dir())
        .or_else(system::home)
}

/// Klasör bir sürücünün kökü mü, ortak bir klasör mü ya da böyle bir klasörü
/// içinde mi barındırıyor?
pub fn is_shared(dir: &Path) -> bool {
    system::is_drive_root(dir)
        || is_shared_in_steam(dir)
        || is_shared_in_wine(dir)
        || shared_folders().iter().any(|shared| contains(dir, shared))
}

/// `steamapps` ile altındaki, bütün oyunların kullandığı klasörler
fn is_shared_in_steam(dir: &Path) -> bool {
    let names = lower_names(dir);
    match names.iter().rposition(|name| name == "steamapps") {
        Some(at) => match &names[at + 1..] {
            [] => true,
            [only] => ["common", "compatdata"].contains(&only.as_str()),
            _ => false,
        },
        None => false,
    }
}

/// Wine ve Proton'un kurduğu sahte Windows diskindeki ortak klasörler
fn is_shared_in_wine(dir: &Path) -> bool {
    let names = lower_names(dir);
    let Some(at) = names.iter().rposition(|name| name == "drive_c") else {
        return ["drive_c", "pfx/drive_c"]
            .iter()
            .any(|inner| dir.join(inner).is_dir());
    };
    let inner: Vec<&str> = names[at + 1..].iter().map(String::as_str).collect();
    matches!(
        inner[..],
        [] | ["windows", ..]
            | ["users" | "program files" | "program files (x86)" | "programdata"]
            | ["users", _]
            | ["users", _, _]
            | ["users", _, "appdata", _]
            | ["users", _, "documents" | "my documents", "my games"]
    )
}

fn lower_names(dir: &Path) -> Vec<String> {
    dir.components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect()
}

/// `outer`, `inner` ile aynı mı ya da onu içeriyor mu? Harf büyüklüğüne
/// bakmaz; büyüklüğü ayıran sistemlerde bu yalnızca fazladan temkinlidir.
fn contains(outer: &Path, inner: &Path) -> bool {
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    lower(inner).starts_with(lower(outer))
}

/// Seçilen kayıt klasörü güvenle yedeklenip geri yüklenebilir mi?
pub fn check_save_dir(dir: &Path, install_dir: &Path, data_dir: &Path) -> Result<(), String> {
    let problem = if is_shared(dir) {
        "Bu klasörü başka programlar da kullanıyor."
    } else if contains(dir, install_dir) {
        "Bu, oyunun kurulu olduğu klasör."
    } else if contains(dir, data_dir) || contains(data_dir, dir) {
        "Bu klasör Oyun Merkezi'nin kendi verilerini içeriyor."
    } else {
        return Ok(());
    };
    Err(format!(
        "{problem} Yalnızca oyunun kayıtlarını içeren klasörü seçin."
    ))
}

/// Yedeklerin ikinci kopyası bu klasöre konabilir mi?
pub fn check_copy_dir(dir: &Path, data_dir: &Path, save_dirs: &[&Path]) -> Result<(), String> {
    if contains(data_dir, dir) {
        return Err(
            "Yedekler zaten bu klasörde. Başka bir diskte ya da eşitlenen bir klasör seçin."
                .to_owned(),
        );
    }
    if save_dirs.iter().any(|save_dir| contains(save_dir, dir)) {
        return Err(
            "Bu klasör bir oyunun kayıt klasörü. Kopyalar için başka bir klasör seçin.".to_owned(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "/veri/x" → Windows'ta "D:\veri\x"
    fn path(text: &str) -> PathBuf {
        if cfg!(windows) {
            format!("D:{}", text.replace('/', "\\")).into()
        } else {
            text.into()
        }
    }

    #[test]
    fn only_folders_of_a_single_game_are_accepted() {
        let documents = system::documents().unwrap();
        let (install, data) = (path("/veri/Oyun/Hades"), path("/baska/OyunMerkezi"));
        let check = |dir: &Path| check_save_dir(dir, &install, &data).is_ok();

        assert!(check(&documents.join("My Games").join("Hades")));
        assert!(check(&path("/veri/Oyun/Hades/Saves")));
        for bad in [
            documents.clone(),
            documents.join("My Games"),
            documents.parent().unwrap().to_path_buf(),
            save_roots()[0].clone(),
            path("/"),
            path("/veri/oyun/HADES"),
            path("/veri/Oyun"),
            path("/baska"),
            path("/baska/OyunMerkezi/yedekler"),
        ] {
            assert!(!check(&bad), "{}", bad.display());
        }
    }

    #[test]
    fn copies_stay_out_of_backups_and_saves() {
        let (data, save) = (path("/veri/OyunMerkezi"), path("/veri/Kayıt"));
        let check = |dir: &str| check_copy_dir(&path(dir), &data, &[&save]).is_ok();
        assert!(check("/harici") && check("/veri"));
        assert!(!check("/veri/oyunmerkezi/yedekler") && !check("/veri/Kayıt/alt"));
    }

    #[test]
    fn proton_and_steam_folders_used_by_many_games_are_shared() {
        let steamapps = path("/veri/Steam/steamapps");
        let user = steamapps.join("compatdata/620/pfx/drive_c/users/steamuser");
        for shared in [
            "",
            "common",
            "compatdata",
            "compatdata/620/pfx/drive_c",
            "compatdata/620/pfx/drive_c/users",
        ] {
            assert!(is_shared(&steamapps.join(shared)), "{shared}");
        }
        for shared in ["", "AppData", "AppData/Local", "Documents/My Games"] {
            assert!(is_shared(&user.join(shared)), "{shared}");
        }
        assert!(!is_shared(&steamapps.join("common/Portal 2")));
        assert!(!is_shared(&user.join("AppData/Local/Hades")));
        assert!(!is_shared(&user.join("Documents/My Games/Hades")));
    }
}
