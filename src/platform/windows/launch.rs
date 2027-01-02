//! Oyun başlatma ve klasör açma.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{
    SE_ERR_ACCESSDENIED, SE_ERR_FNF, SE_ERR_NOASSOC, SE_ERR_PNF, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::db::{Game, Source};

/// Oyunu başlatır. Yönetici onayı penceresi açılabildiği için arayüz
/// iş parçacığından çağrılmamalı.
pub fn start(game: &Game) -> Result<(), String> {
    let result = match (&game.launch_uri, &game.exe_path) {
        (Some(uri), _) => shell("open", OsStr::new(uri), "", None),
        (None, Some(exe)) => shell("open", exe.as_os_str(), &game.launch_args, exe.parent()),
        (None, None) => return Err(format!("{}: başlatılacak dosya belirtilmemiş.", game.name)),
    };
    result.map_err(|code| match (code, game.source) {
        (SE_ERR_NOASSOC, source) if source != Source::Manual => format!(
            "{} başlatılamadı. {} istemcisinin kurulu olduğunu kontrol edin.",
            game.name,
            game.source.label()
        ),
        (SE_ERR_FNF | SE_ERR_PNF, source) if source != Source::Manual => format!(
            "{} başlatılamadı. Oyun dosyası yerinde değil; kütüphaneyi yeniden tarayın.",
            game.name
        ),
        (SE_ERR_FNF | SE_ERR_PNF, _) => format!(
            "{} başlatılamadı. Oyun dosyası yerinde değil; oyunu düzenleyip dosyayı yeniden seçin.",
            game.name
        ),
        (SE_ERR_ACCESSDENIED, _) => {
            format!(
                "{} başlatılamadı. Windows çalıştırma izni vermedi.",
                game.name
            )
        }
        _ => format!("{} başlatılamadı (Windows hata kodu {code}).", game.name),
    })
}

/// Bağlantıyı varsayılan tarayıcıda açar.
pub fn open_url(url: &str) -> Result<(), String> {
    // Adresler internetten gelir; web sayfası dışında bir şey çalıştırılmaz.
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("Geçersiz bağlantı: {url}"));
    }
    shell("open", OsStr::new(url), "", None).map_err(|_| format!("Bağlantı açılamadı: {url}"))
}

pub fn open_folder(folder: &Path) -> Result<(), String> {
    shell("explore", folder.as_os_str(), "", None)
        .map_err(|_| format!("Klasör açılamadı: {}", folder.display()))
}

/// `ShellExecuteW` sarmalayıcısı; hata olursa `SE_ERR_*` kodunu döndürür.
fn shell(verb: &str, target: &OsStr, args: &str, dir: Option<&Path>) -> Result<(), u32> {
    let verb = wide(OsStr::new(verb));
    let target = wide(target);
    let args = wide(OsStr::new(args));
    let dir = dir.map(|dir| wide(dir.as_os_str()));

    // SAFETY: Bütün metinler NUL ile biter ve çağrı boyunca yaşar; COM yalnızca
    // bu iş parçacığında açıldıysa kapatılır.
    let code = unsafe {
        let com = CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let instance = ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            args.as_ptr(),
            dir.as_ref().map_or(ptr::null(), |dir| dir.as_ptr()),
            SW_SHOWNORMAL,
        );
        if com >= 0 {
            CoUninitialize();
        }
        instance as usize
    };
    // Belgelere göre 32'den büyük değerler başarı demektir.
    if code > 32 { Ok(()) } else { Err(code as u32) }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}
