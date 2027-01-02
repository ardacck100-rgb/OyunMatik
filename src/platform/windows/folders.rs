//! Windows'un bilinen klasörleri.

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

/// Programın veritabanını ve yedeklerini koyduğu klasörün üstü
pub fn data_home() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

pub fn home() -> Option<PathBuf> {
    known_folder(&FOLDERID_Profile)
}

pub fn documents() -> Option<PathBuf> {
    known_folder(&FOLDERID_Documents)
}

pub fn is_drive_root(dir: &Path) -> bool {
    dir.parent().is_none()
}

/// Birçok programın ortak kullandığı klasörler
pub fn shared() -> Vec<PathBuf> {
    [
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
    .collect()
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
