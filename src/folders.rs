//! Windows'un bilinen klasörleri ve kayıt klasörü seçimi için güvenlik denetimi.

use std::path::{Path, PathBuf};
use std::{ptr, slice};

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData,
    FOLDERID_LocalAppDataLow, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData,
    FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_PublicDocuments,
    FOLDERID_RoamingAppData, FOLDERID_SavedGames, FOLDERID_Windows, SHGetKnownFolderPath,
};
use windows_sys::core::GUID;

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut raw = ptr::null_mut();
    // SAFETY: Başarılı çağrı NUL ile biten bir metin verir; metin kopyalanır ve
    // bellek her durumda belgede istendiği gibi CoTaskMemFree ile bırakılır.
    unsafe {
        let result = SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut raw);
        let path = (result >= 0 && !raw.is_null()).then(|| {
            let length = (0..).take_while(|i| *raw.add(*i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(slice::from_raw_parts(raw, length)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}

/// Birçok programın ortak kullandığı klasörler. Hiçbiri tek bir oyuna ait
/// sayılamaz; yedekten dönülürse başka dosyalar silinirdi.
fn shared_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        &FOLDERID_Profile,
        &FOLDERID_Documents,
        &FOLDERID_PublicDocuments,
        &FOLDERID_Desktop,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_SavedGames,
        &FOLDERID_LocalAppData,
        &FOLDERID_LocalAppDataLow,
        &FOLDERID_RoamingAppData,
        &FOLDERID_ProgramData,
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
        &FOLDERID_Windows,
    ]
    .into_iter()
    .filter_map(known_folder)
    .collect();
    folders.extend(known_folder(&FOLDERID_Documents).map(|dir| dir.join("My Games")));
    folders
}

/// Oyunların kayıtlarını genellikle koyduğu ortak klasörler.
pub fn save_roots() -> Vec<PathBuf> {
    [
        &FOLDERID_Documents,
        &FOLDERID_SavedGames,
        &FOLDERID_RoamingAppData,
        &FOLDERID_LocalAppData,
        &FOLDERID_LocalAppDataLow,
        &FOLDERID_PublicDocuments,
        &FOLDERID_ProgramData,
    ]
    .into_iter()
    .filter_map(known_folder)
    .collect()
}

/// Kayıt klasörü seçilirken pencerenin açılacağı yer.
pub fn usual_save_location() -> Option<PathBuf> {
    known_folder(&FOLDERID_Documents)
        .map(|dir| dir.join("My Games"))
        .filter(|dir| dir.is_dir())
        .or_else(|| known_folder(&FOLDERID_Profile))
}

/// Klasör bir sürücünün kökü mü, ortak bir klasör mü ya da böyle bir klasörü
/// içinde mi barındırıyor?
pub fn is_shared(dir: &Path) -> bool {
    dir.parent().is_none() || shared_folders().iter().any(|shared| contains(dir, shared))
}

/// `outer`, `inner` ile aynı mı ya da onu içeriyor mu? Windows gibi harf
/// büyüklüğüne bakmaz.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_of_a_single_game_are_accepted() {
        let documents = known_folder(&FOLDERID_Documents).unwrap();
        let (install, data) = (
            Path::new("D:\\Oyun\\Hades"),
            Path::new("C:\\Veri\\OyunMerkezi"),
        );
        let check = |dir: &Path| check_save_dir(dir, install, data).is_ok();

        assert!(check(&documents.join("My Games").join("Hades")));
        assert!(check(Path::new("D:\\Oyun\\Hades\\Saves")));
        for bad in [
            documents.clone(),
            documents.join("My Games"),
            documents.parent().unwrap().to_path_buf(),
            known_folder(&FOLDERID_RoamingAppData).unwrap(),
            "E:\\".into(),
            "d:\\oyun\\HADES".into(),
            "D:\\Oyun".into(),
            "C:\\Veri".into(),
            "C:\\Veri\\OyunMerkezi\\yedekler".into(),
        ] {
            assert!(!check(&bad), "{}", bad.display());
        }
    }
}
