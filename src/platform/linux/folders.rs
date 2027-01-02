//! Linux'un bilinen klasörleri (XDG).

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::stores;

pub fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|dir| dir.is_absolute())
}

fn xdg(variable: &str, default: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| home().map(|home| home.join(default)))
}

/// Programın veritabanını ve yedeklerini koyduğu klasörün üstü
pub fn data_home() -> Option<PathBuf> {
    xdg("XDG_DATA_HOME", ".local/share")
}

pub fn config_home() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// `user-dirs.dirs` dosyasındaki klasörler; adları sistemin diline göre değişir.
fn user_dir(name: &str, default: &str) -> Option<PathBuf> {
    let home = home()?;
    let list = config_home()
        .and_then(|dir| std::fs::read_to_string(dir.join("user-dirs.dirs")).ok())
        .unwrap_or_default();
    Some(parse_user_dir(&list, name, &home).unwrap_or_else(|| home.join(default)))
}

/// `XDG_DOCUMENTS_DIR="$HOME/Belgeler"`
fn parse_user_dir(list: &str, name: &str, home: &Path) -> Option<PathBuf> {
    let value = list.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        (key == name).then(|| value.trim().trim_matches('"'))
    })?;
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(value)).filter(|dir| dir.is_absolute()),
    }
}

pub fn documents() -> Option<PathBuf> {
    user_dir("XDG_DOCUMENTS_DIR", "Documents")
}

/// Takılı bir diskin en üst klasörü mü?
pub fn is_drive_root(dir: &Path) -> bool {
    let device = |path: &Path| std::fs::metadata(path).map(|meta| meta.dev()).ok();
    match dir.parent() {
        None => true,
        Some(parent) => matches!(
            (device(dir), device(parent)),
            (Some(inner), Some(outer)) if inner != outer
        ),
    }
}

/// Birçok programın ortak kullandığı klasörler
pub fn shared() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = [
        "/usr/bin",
        "/usr/sbin",
        "/usr/games",
        "/usr/local/bin",
        "/usr/local/games",
        "/usr/lib",
        "/usr/share",
        "/bin",
        "/opt",
        "/snap/bin",
        "/var/lib",
        "/var/games",
        "/etc",
        "/tmp",
        "/mnt",
        "/media",
        "/run/media",
    ]
    .map(PathBuf::from)
    .into();
    if let Some(home) = home() {
        let inside = [
            ".local/bin",
            ".local/state",
            ".cache",
            ".steam",
            ".var/app",
            "bin",
            "Applications",
            "Games",
        ];
        dirs.extend(inside.map(|dir| home.join(dir)));
        dirs.push(home);
    }
    dirs.extend(data_home());
    dirs.extend(config_home());
    dirs.extend(documents());
    dirs.extend(user_dir("XDG_DESKTOP_DIR", "Desktop"));
    dirs.extend(user_dir("XDG_DOWNLOAD_DIR", "Downloads"));
    dirs.extend(user_dir("XDG_PICTURES_DIR", "Pictures"));
    for steam in stores::steam_dirs() {
        dirs.push(steam.join("userdata"));
    }
    dirs
}

/// Oyunların kayıtlarını genellikle koyduğu ortak klasörler.
pub fn save_roots() -> Vec<PathBuf> {
    let wine = home().map(|home| home.join(".wine/drive_c/users"));
    let users = wine.and_then(|dir| std::fs::read_dir(dir).ok());
    let in_wine = users.into_iter().flatten().flatten().flat_map(|user| {
        let user = user.path();
        crate::save_finder::WINDOWS_SAVE_PLACES.map(|dir| user.join(dir))
    });
    [data_home(), config_home(), documents()]
        .into_iter()
        .flatten()
        .chain(in_wine)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_localized_folder_names() {
        let list = "# açıklama\nXDG_DESKTOP_DIR=\"$HOME/Masaüstü\"\nXDG_DOCUMENTS_DIR=\"/veri/Belgeler\"\nXDG_MUSIC_DIR=\"$HOME/\"\n";
        let dir = |name| parse_user_dir(list, name, Path::new("/home/a"));
        assert_eq!(dir("XDG_DESKTOP_DIR"), Some("/home/a/Masaüstü".into()));
        assert_eq!(dir("XDG_DOCUMENTS_DIR"), Some("/veri/Belgeler".into()));
        assert_eq!(dir("XDG_MUSIC_DIR"), Some("/home/a/".into()));
        assert_eq!(dir("XDG_PICTURES_DIR"), None);
    }
}
