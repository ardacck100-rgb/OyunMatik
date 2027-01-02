//! Çalışan süreçler (`/proc`).

use std::collections::HashSet;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use super::folders;
use crate::platform::Running;

/// Bunlar bir dosyayı çalıştırıyorsa oyun, çalıştırdıkları dosyadır.
const INTERPRETERS: [&str; 8] = [
    "sh", "bash", "dash", "zsh", "python", "perl", "mono", "java",
];

pub fn running() -> Running {
    let mut running = Running::default();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let name = entry.file_name();
        if !name.as_encoded_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }
        let process = entry.path();
        // Çekirdeğin ve başka kullanıcıların süreçlerinde okunamaz.
        let Ok(exe) = fs::read_link(process.join("exe")) else {
            continue;
        };
        let args = fields(&process.join("cmdline"));
        let variable = |name: &str| {
            let prefix = format!("{name}=");
            let all = fields(&process.join("environ"));
            all.iter()
                .find_map(|field| field.strip_prefix(&prefix).map(PathBuf::from))
        };
        if let Some(app) = steam_app(&args) {
            running.steam_apps.insert(app.to_owned());
        }
        let current_dir = || fs::read_link(process.join("cwd")).ok();
        running
            .programs
            .extend(programs(&exe, &args, variable, current_dir));
    }
    running
}

/// NUL ile ayrılmış alanlar
fn fields(file: &Path) -> Vec<String> {
    let bytes = fs::read(file).unwrap_or_default();
    bytes
        .split(|byte| *byte == 0)
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect()
}

/// Steam her oyunu, oyun kapanana kadar açık kalan bir süreçle başlatır:
/// `reaper SteamLaunch AppId=620 -- ...`
fn steam_app(args: &[String]) -> Option<&str> {
    let launch = args.iter().position(|arg| arg == "SteamLaunch")?;
    let app = args.get(launch + 1)?.strip_prefix("AppId=")?;
    (!app.is_empty() && app.bytes().all(|byte| byte.is_ascii_digit())).then_some(app)
}

/// Sürecin çalıştırdığı dosyalar. Wine'da süreç Wine'ın kendisi, betiklerde
/// ise yorumlayıcı göründüğü için asıl dosya da eklenir.
fn programs(
    exe: &Path,
    args: &[String],
    variable: impl Fn(&str) -> Option<PathBuf>,
    current_dir: impl Fn() -> Option<PathBuf>,
) -> HashSet<PathBuf> {
    let mut found = HashSet::new();
    let first = args.first().map(String::as_str).unwrap_or_default();
    if let Some((drive, rest)) = windows_path(first) {
        let prefix = variable("WINEPREFIX");
        let prefix = prefix.or_else(|| folders::home().map(|home| home.join(".wine")));
        found.extend(prefix.map(|prefix| drive_dir(&prefix, drive).join(rest)));
        return found;
    }

    // Çalışırken silinen ya da güncellenen dosya " (deleted)" ile biter.
    let bytes = exe.as_os_str().as_encoded_bytes();
    let bytes = bytes.strip_suffix(b" (deleted)").unwrap_or(bytes);
    let exe = PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec()));

    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if name.starts_with("wine") {
        // Linux yoluyla başlatılan oyunda ilk değer de Linux yoludur.
        let is_game = |arg: &&String| arg.starts_with('/') && arg.to_lowercase().ends_with(".exe");
        found.extend(args.iter().take(2).find(is_game).map(PathBuf::from));
    }
    if INTERPRETERS.contains(&name) {
        let script = args.iter().skip(1).find(|arg| !arg.starts_with('-'));
        found.extend(script.and_then(|script| {
            let script = Path::new(script);
            if script.is_absolute() {
                Some(script.to_path_buf())
            } else {
                current_dir()?.join(script).canonicalize().ok()
            }
        }));
    }
    if exe.starts_with("/tmp") && exe.to_string_lossy().contains("/.mount_") {
        found.extend(variable("APPIMAGE"));
    }
    found.insert(exe);
    found
}

/// "Z:\home\a\oyun.exe" → ('z', "home/a/oyun.exe")
fn windows_path(text: &str) -> Option<(char, String)> {
    let mut chars = text.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = chars.as_str().strip_prefix(':')?;
    let rest = rest.strip_prefix(['\\', '/'])?;
    Some((drive.to_ascii_lowercase(), rest.replace('\\', "/")))
}

/// Wine'ın sahte sürücüsünün gerçek klasörü
fn drive_dir(prefix: &Path, drive: char) -> PathBuf {
    let link = prefix.join("dosdevices").join(format!("{drive}:"));
    link.canonicalize().unwrap_or_else(|_| match drive {
        'z' => PathBuf::from("/"),
        _ => prefix.join(format!("drive_{drive}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn recognizes_games_started_by_steam() {
        let reaper = args(&["/x/reaper", "SteamLaunch", "AppId=620", "--", "/x/portal2"]);
        assert_eq!(steam_app(&reaper), Some("620"));
        assert_eq!(steam_app(&args(&["/x/reaper", "SteamLaunch"])), None);
        assert_eq!(steam_app(&args(&["/x/a", "SteamLaunch", "AppId="])), None);
    }

    #[test]
    fn finds_the_real_program_behind_wine_scripts_and_appimages() {
        let prefix = tempfile::tempdir().unwrap();
        let none = |_: &str| None;
        let run = |exe: &str, list: &[&str], variable: &dyn Fn(&str) -> Option<PathBuf>| {
            let mut found: Vec<_> = programs(Path::new(exe), &args(list), variable, || None)
                .into_iter()
                .collect();
            found.sort();
            found
        };
        let wine = |_: &str| Some(prefix.path().to_path_buf());
        assert_eq!(
            run("/usr/lib/wine/wine64", &["Z:\\oyun\\a b.exe"], &wine),
            [PathBuf::from("/oyun/a b.exe")]
        );
        assert_eq!(
            run("/usr/lib/wine/wine64", &["C:\\oyun\\a.exe", "-x"], &wine),
            [prefix.path().join("drive_c/oyun/a.exe")]
        );
        assert_eq!(
            run("/usr/lib/wine/wine64", &["/oyun/b.EXE", "-x"], &wine),
            [PathBuf::from("/oyun/b.EXE"), "/usr/lib/wine/wine64".into()]
        );
        assert_eq!(
            run("/usr/bin/bash", &["/bin/sh", "/oyun/baslat.sh"], &none),
            [PathBuf::from("/oyun/baslat.sh"), "/usr/bin/bash".into()]
        );
        assert_eq!(
            run("/usr/bin/python3.12", &["python3", "-u", "/o/a.py"], &none),
            [PathBuf::from("/o/a.py"), "/usr/bin/python3.12".into()]
        );
        assert_eq!(
            run("/tmp/.mount_ab/a", &["a"], &|_| Some(
                "/o/a.AppImage".into()
            )),
            [PathBuf::from("/o/a.AppImage"), "/tmp/.mount_ab/a".into()]
        );
        assert_eq!(
            run("/oyun/a (deleted)", &["a"], &none),
            [PathBuf::from("/oyun/a")]
        );
    }
}
