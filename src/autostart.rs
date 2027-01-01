//! Windows oturumu açılınca uygulamayı tepside başlatma.

use std::io;
use std::path::{Path, PathBuf};

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

/// Bu seçenekle başlatılınca pencere açılmaz.
pub const BACKGROUND_FLAG: &str = "--tepside";

const NAME: &str = "OyunMerkezi";
const RUN: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Görev Yöneticisi'nin Başlangıç sekmesindeki aç/kapat durumu.
const APPROVED: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

fn registered_command() -> Option<String> {
    let run = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).ok()?;
    run.get_value(NAME).ok()
}

pub fn is_enabled() -> bool {
    let disabled_by_user = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(APPROVED)
        .and_then(|key| key.get_raw_value(NAME))
        // İlk baytın tek olması "devre dışı" demektir.
        .is_ok_and(|value| value.bytes.first().is_some_and(|byte| byte & 1 == 1));
    registered_command().is_some() && !disabled_by_user
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = user.create_subkey(RUN)?;
    if enabled {
        run.set_value(NAME, &command(&std::env::current_exe()?))?;
        // Görev Yöneticisi'nden kapatılmışsa o engel de kalkar.
        if let Ok(approved) = user.open_subkey_with_flags(APPROVED, KEY_SET_VALUE) {
            let _ = approved.delete_value(NAME);
        }
        Ok(())
    } else {
        match run.delete_value(NAME) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Program dosyası taşındıysa kaydı yeni yerine günceller.
pub fn repair() {
    let Some(registered) = registered_command() else {
        return;
    };
    if !program(&registered).is_file()
        && let Ok(exe) = std::env::current_exe()
        && let Ok((run, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)
    {
        let _ = run.set_value(NAME, &command(&exe));
    }
}

fn command(exe: &Path) -> String {
    format!("\"{}\" {BACKGROUND_FLAG}", exe.display())
}

fn program(command: &str) -> PathBuf {
    command.split('"').nth(1).unwrap_or(command).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_survives_spaces_in_path() {
        let exe = Path::new("C:\\Program Files\\Oyun Merkezi\\OyunMerkezi.exe");
        let command = command(exe);
        assert!(command.ends_with("\" --tepside"));
        assert_eq!(program(&command), exe);
    }
}
