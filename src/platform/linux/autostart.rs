//! Oturum açılınca uygulamayı tepside başlatma (`~/.config/autostart`).

use std::io;
use std::path::{Path, PathBuf};

use super::{folders, program_file};
use crate::platform::BACKGROUND_FLAG;

const FILE: &str = "oyunmerkezi.desktop";

fn entry_file() -> Option<PathBuf> {
    Some(folders::config_home()?.join("autostart").join(FILE))
}

fn read_entry() -> Option<String> {
    std::fs::read_to_string(entry_file()?).ok()
}

/// Masaüstünün başlangıç ayarlarından kapatılan kayıt silinmez, işaretlenir.
fn is_active(entry: &str) -> bool {
    !entry.lines().any(|line| {
        let line = line.replace(' ', "").to_lowercase();
        line == "hidden=true" || line == "x-gnome-autostart-enabled=false"
    })
}

pub fn is_enabled() -> bool {
    read_entry().is_some_and(|entry| is_active(&entry))
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let file = entry_file().ok_or(io::ErrorKind::NotFound)?;
    if enabled {
        std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
        std::fs::write(file, entry(&program_file()?))
    } else {
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Program dosyası taşındıysa kaydı yeni yerine günceller.
pub fn repair() {
    if let Some(entry) = read_entry()
        && is_active(&entry)
        && !program(&entry).is_some_and(|program| program.is_file())
    {
        let _ = set_enabled(true);
    }
}

fn entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Oyun Merkezi\nExec={} {BACKGROUND_FLAG}\nTerminal=false\n",
        quote(&exe.to_string_lossy())
    )
}

/// Önce komuttaki, sonra masaüstü dosyasındaki özel karakterler kaçırılır.
fn quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted + "\""
}

fn program(entry: &str) -> Option<PathBuf> {
    let command = entry.lines().find_map(|line| line.strip_prefix("Exec="))?;
    let quoted = command.strip_suffix(BACKGROUND_FLAG)?.trim_end();
    let quoted = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let text = quoted.replace("\\\\\\\\", "\0").replace("\\\\", "");
    Some(text.replace('\0', "\\").replace("%%", "%").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_survives_special_characters_in_path() {
        for path in [
            "/home/a/Oyun Merkezi.AppImage",
            "/home/a/%50 \"in\\dir\" $x`/a",
        ] {
            let entry = entry(Path::new(path));
            assert!(is_active(&entry));
            assert_eq!(program(&entry), Some(path.into()));
        }
        assert!(entry(Path::new("/a b")).contains("Exec=\"/a b\" --tepside\n"));
        assert!(!is_active("Exec=x\nHidden=true\n"));
        assert!(!is_active("X-GNOME-Autostart-enabled=false"));
    }
}
