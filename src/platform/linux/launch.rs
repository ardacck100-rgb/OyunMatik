//! Oyun başlatma ve klasör açma.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use super::command;
use crate::db::{Game, Source};

/// Bağlantıyı açan program kendisi açık kalabilir; hata vermesi bu kadar beklenir.
const OPENER_WAIT: Duration = Duration::from_secs(4);

/// Oyunu başlatır. Birkaç saniye sürebildiği için arayüz iş parçacığından
/// çağrılmamalı.
pub fn start(game: &Game) -> Result<(), String> {
    match (&game.launch_uri, &game.exe_path) {
        (Some(uri), _) => start_in_store(game, uri),
        (None, Some(exe)) => start_file(game, exe),
        (None, None) => Err(format!("{}: başlatılacak dosya belirtilmemiş.", game.name)),
    }
}

fn start_in_store(game: &Game, uri: &str) -> Result<(), String> {
    let client = match game.source {
        Source::Epic | Source::Gog => "Heroic",
        _ => game.source.label(),
    };
    let missing = || {
        format!(
            "{} başlatılamadı. {client} istemcisinin kurulu olduğunu kontrol edin.",
            game.name
        )
    };
    // Açacak program yoksa xdg-open adresi tarayıcıya gönderirdi.
    let scheme = uri.split(':').next().unwrap_or_default();
    let handler = command("xdg-mime")
        .args(["query", "default"])
        .arg(format!("x-scheme-handler/{scheme}"))
        .stdin(Stdio::null())
        .output();
    if handler.is_ok_and(|output| output.status.success() && output.stdout.trim_ascii().is_empty())
    {
        return Err(missing());
    }
    open(OsStr::new(uri)).map_err(|()| missing())
}

fn start_file(game: &Game, exe: &Path) -> Result<(), String> {
    if !exe.is_file() {
        return Err(format!(
            "{} başlatılamadı. Oyun dosyası yerinde değil; oyunu düzenleyip dosyayı yeniden seçin.",
            game.name
        ));
    }
    let extension = exe.extension().unwrap_or_default().to_string_lossy();
    let windows = ["exe", "bat", "cmd"]
        .iter()
        .any(|windows| extension.eq_ignore_ascii_case(windows));
    let mut process = if windows {
        let mut wine = command("wine");
        wine.arg(exe);
        wine
    } else {
        command(exe)
    };
    process.args(split_args(&game.launch_args));
    if let Some(dir) = exe.parent() {
        process.current_dir(dir);
    }
    let result = spawn(&mut process).map(|child| {
        thread::spawn(move || wait(child));
    });
    result.map_err(|error| match error.kind() {
        ErrorKind::NotFound if windows => format!(
            "{} bir Windows oyunu. Başlatmak için Wine'ı kurun.",
            game.name
        ),
        ErrorKind::PermissionDenied => format!(
            "{} başlatılamadı. Dosyanın özelliklerinden program olarak çalıştırılmasına izin verin.",
            game.name
        ),
        _ => format!("{} başlatılamadı ({error}).", game.name),
    })
}

/// Bağlantıyı varsayılan tarayıcıda açar.
pub fn open_url(url: &str) -> Result<(), String> {
    // Adresler internetten gelir; web sayfası dışında bir şey çalıştırılmaz.
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(format!("Geçersiz bağlantı: {url}"));
    }
    open(OsStr::new(url)).map_err(|()| format!("Bağlantı açılamadı: {url}"))
}

pub fn open_folder(folder: &Path) -> Result<(), String> {
    let failed = || format!("Klasör açılamadı: {}", folder.display());
    if !folder.is_dir() {
        return Err(failed());
    }
    open(folder.as_os_str()).map_err(|()| failed())
}

fn open(target: &OsStr) -> Result<(), ()> {
    let mut child = spawn(command("xdg-open").arg(target)).map_err(|_| ())?;
    let step = Duration::from_millis(100);
    let mut waited = Duration::ZERO;
    while waited < OPENER_WAIT {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() { Ok(()) } else { Err(()) },
            Ok(None) => thread::sleep(step),
            Err(_) => return Err(()),
        }
        waited += step;
    }
    thread::spawn(move || wait(child));
    Ok(())
}

/// Açılan program, Oyun Merkezi kapanınca ya da terminalden durdurulunca
/// etkilenmesin diye ayrı bir süreç grubunda çalışır.
fn spawn(command: &mut Command) -> std::io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

/// Biten süreç beklenmezse listede "zombi" olarak kalır.
fn wait(mut child: Child) {
    let _ = child.wait();
}

/// Başlatma seçeneklerini ayırır; tırnak içindeki boşluklar bölmez.
fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    for c in text.chars() {
        match quote {
            Some(mark) if c == mark => quote = None,
            Some(_) => current.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                current.get_or_insert_default();
            }
            None if c.is_whitespace() => args.extend(current.take()),
            None => current.get_or_insert_default().push(c),
        }
    }
    args.extend(current);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_launch_options_like_a_shell() {
        assert_eq!(
            split_args("  -windowed --ad=\"İki Kelime\" '' -x "),
            ["-windowed", "--ad=İki Kelime", "", "-x"]
        );
        assert!(split_args("  ").is_empty());
    }
}
