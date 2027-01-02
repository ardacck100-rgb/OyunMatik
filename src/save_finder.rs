//! Oynarken değişen dosyalara bakarak oyunun kayıt klasörünü tahmin eder.
//!
//! Sonuç yalnızca öneridir; klasörü kullanıcı onaylar. Yanlış klasör geri
//! yüklemede başka programların dosyalarını silebileceğinden emin olunamayan
//! yerler hiç önerilmez.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::ops::RangeInclusive;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::backup::COPIES_FOLDER;
use crate::db::{Game, Source};
use crate::folders;
use crate::platform::stores;
use crate::scan::{heroic, steam};
use crate::text::fold;

const MAX_SUGGESTIONS: usize = 3;
const MAX_DEPTH: usize = 9;
/// Çok dolu bir disk aramayı sonsuza kadar sürdürmesin.
const TIME_LIMIT: Duration = Duration::from_secs(40);

/// Kayıt dosyası olduğu uzantısından belli olanlar
const SAVE_EXTENSIONS: [&str; 12] = [
    "sav", "save", "savegame", "sgd", "sgm", "ess", "es3", "sl2", "srm", "rpgsave", "rmmzsave",
    "rvdata2",
];
/// Ayar, günlük ve geçici dosyalar; bunların değişmesi bir şey göstermez.
const IGNORED_EXTENSIONS: [&str; 17] = [
    "ini",
    "cfg",
    "conf",
    "log",
    "tmp",
    "temp",
    "dmp",
    "mdmp",
    "etl",
    "lock",
    "lnk",
    "vdf",
    "pma",
    "ldb",
    "exe",
    "dll",
    "upipelinecache",
];
/// Adında bunlar geçen klasörlere girilmez.
const SKIPPED_WORDS: [&str; 8] = [
    "cache",
    "crash",
    "shader",
    "temp",
    "telemetry",
    "webview",
    "screenshot",
    "logs",
];
/// Oyunlarla ilgisi olmayan, çok dosyalı ya da başkasına ait klasörler
const SKIPPED_NAMES: [&str; 16] = [
    "microsoft",
    "packages",
    "google",
    "mozilla",
    "bravesoftware",
    "opera software",
    "nvidia",
    "nvidia corporation",
    "amd",
    "discord",
    "spotify",
    "epicgameslauncher",
    "node_modules",
    ".git",
    "oyunmerkezi",
    "steam",
];

/// Windows oyunlarının kullanıcı klasöründe kayıt koyduğu yerler
pub const WINDOWS_SAVE_PLACES: [&str; 5] = [
    "Documents",
    "Saved Games",
    "AppData/Roaming",
    "AppData/Local",
    "AppData/LocalLow",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub dir: PathBuf,
    /// Oynarken değişen dosya sayısı
    pub files: usize,
}

/// Bir oyun için yapılan aramanın durumu
pub enum Search {
    Running,
    /// En olasıdan başlayarak; boşsa bir şey bulunamadı.
    Done(Vec<Suggestion>),
}

/// Aramanın başladığı yer
struct Root {
    dir: PathBuf,
    kind: RootKind,
}

#[derive(Clone, Copy, PartialEq)]
enum RootKind {
    /// Birçok programın kullandığı klasör: Belgeler, AppData...
    Shared,
    /// Oyunun kurulu olduğu klasör; oyun burada başka dosyalar da değiştirir.
    Install,
    /// Steam'in bu oyunun bulut kayıtları için ayırdığı klasör
    Cloud,
    /// Yalnızca bu oyunun kullandığı sahte Windows diskindeki klasör (Proton)
    Prefix,
    /// Ev klasörü; yalnızca adı oyunun adı olan gizli klasörlere bakılır.
    Home,
}

/// `played` (Unix saniyesi) aralığında değişen dosyalardan kayıt klasörünü
/// bulur. Binlerce klasöre baktığı için arka planda çağrılmalıdır.
pub fn find(game: &Game, played: &RangeInclusive<i64>, data_dir: &Path) -> Vec<Suggestion> {
    let mut roots: Vec<Root> = cloud_dirs(game)
        .into_iter()
        .map(|dir| Root {
            dir,
            kind: RootKind::Cloud,
        })
        .collect();
    if !folders::is_shared(&game.install_dir) {
        roots.push(Root {
            dir: game.install_dir.clone(),
            kind: RootKind::Install,
        });
    }
    roots.extend(prefix_dirs(game).into_iter().map(|dir| Root {
        dir,
        kind: RootKind::Prefix,
    }));
    roots.extend(folders::save_roots().into_iter().map(|dir| Root {
        dir,
        kind: RootKind::Shared,
    }));
    roots.extend(folders::home().map(|dir| Root {
        dir,
        kind: RootKind::Home,
    }));
    // Wine, Belgeler'i çoğu zaman asıl Belgeler'e bağlar; iki kez aranmasın.
    let mut seen = HashSet::new();
    roots.retain(|root| {
        root.dir
            .canonicalize()
            .is_ok_and(|real| seen.insert((real, root.kind == RootKind::Home)))
    });
    let allowed = |dir: &Path| folders::check_save_dir(dir, &game.install_dir, data_dir).is_ok();
    search(&roots, &names(game), played, &allowed)
}

/// `Steam\userdata\<kullanıcı>\<oyun>` klasörleri
fn cloud_dirs(game: &Game) -> Vec<PathBuf> {
    let (Some(app_id), Some(steam)) = (game.steam_app(), steam::find_steam()) else {
        return Vec::new();
    };
    let users = fs::read_dir(steam.join("userdata"));
    users
        .into_iter()
        .flatten()
        .flatten()
        .map(|user| user.path().join(app_id))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// Oyun Proton ya da Heroic ile çalışıyorsa, ona ait sahte Windows diskinde
/// oyunların kayıt koyduğu klasörler.
fn prefix_dirs(game: &Game) -> Vec<PathBuf> {
    let prefix = match game.source {
        // `steamapps/common/<oyun>` → `steamapps/compatdata/<numara>/pfx`
        Source::Steam => game.steam_app().and_then(|app| {
            let steamapps = game.install_dir.parent()?.parent()?;
            Some(steamapps.join("compatdata").join(app))
        }),
        Source::Epic | Source::Gog => heroic::app_name(game.launch_uri.as_deref())
            .and_then(|app| heroic::wine_prefix(&stores::heroic_roots(), app)),
        Source::Ubisoft | Source::Ea | Source::Riot | Source::Manual => None,
    };
    let Some(prefix) = prefix else {
        return Vec::new();
    };
    ["pfx/drive_c/users", "drive_c/users"]
        .iter()
        .filter_map(|users| fs::read_dir(prefix.join(users)).ok())
        .flatten()
        .flatten()
        .flat_map(|user| WINDOWS_SAVE_PLACES.map(|dir| user.path().join(dir)))
        .filter(|dir| dir.is_dir())
        .collect()
}

/// Kayıt klasöründe geçebilecek adlar: oyunun, klasörünün ve dosyasının adı.
fn names(game: &Game) -> Vec<String> {
    let folder = game.install_dir.file_name();
    let exe = game
        .exe_path
        .as_deref()
        .filter(|_| !game.starts_in_client());
    let exe = exe.and_then(Path::file_stem);
    let others = [folder, exe].into_iter().flatten();
    let mut names = vec![compact(&game.name)];
    names.extend(others.map(|name| compact(&name.to_string_lossy())));
    // "Game", "bin" gibi kısa adlar her yerde geçer.
    names.retain(|name| name.chars().count() >= 4 && name != "game" && name != "launcher");
    names
}

/// "Baldur's Gate 3" → "baldursgate3"
fn compact(text: &str) -> String {
    fold(text).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Klasör adı oyunun adı mı ya da onun başı mı? "The Witcher 3", "The Witcher 3:
/// Wild Hunt" için geçerlidir.
fn is_game_name(folder: &str, names: &[String]) -> bool {
    let folder = compact(folder);
    folder.chars().count() >= 4
        && names
            .iter()
            .any(|name| name.starts_with(&folder) || folder.starts_with(name.as_str()))
}

fn has_save_word(name: &str) -> bool {
    let name = fold(name);
    ["save", "kayit", "slot"]
        .iter()
        .any(|word| name.contains(word))
}

fn search(
    roots: &[Root],
    names: &[String],
    played: &RangeInclusive<i64>,
    allowed: &dyn Fn(&Path) -> bool,
) -> Vec<Suggestion> {
    let deadline = Instant::now() + TIME_LIMIT;
    // Klasör → (puan, değişen dosya sayısı)
    let mut found: BTreeMap<PathBuf, (u32, usize)> = BTreeMap::new();
    for root in roots {
        let enter = |name: &str| {
            root.kind != RootKind::Home || (name.starts_with('.') && is_game_name(name, names))
        };
        for file in changed_files(&root.dir, &enter, played, deadline) {
            let Some((dir, score)) = judge(root, &file, names, allowed) else {
                continue;
            };
            let entry = found.entry(dir).or_default();
            entry.0 = entry.0.max(score);
            entry.1 += 1;
        }
    }
    let mut ranked: Vec<_> = merge(found, roots, names, allowed).into_iter().collect();
    ranked.sort_by_key(|(_, (score, files))| std::cmp::Reverse((*score, *files)));
    ranked
        .into_iter()
        .take(MAX_SUGGESTIONS)
        .map(|(dir, (_, files))| Suggestion { dir, files })
        .collect()
}

/// Aralıkta değişmiş dosyaların köke göre yolları.
/// Kökteki klasörlerden yalnızca `enter` koşuluna uyanlara girilir.
fn changed_files(
    root: &Path,
    enter: &dyn Fn(&str) -> bool,
    played: &RangeInclusive<i64>,
    deadline: Instant,
) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    let mut pending = vec![(PathBuf::new(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        if Instant::now() > deadline {
            break;
        }
        // Okunamayan klasörler (izin yok, yeni silinmiş) atlanır.
        for entry in fs::read_dir(root.join(&dir))
            .into_iter()
            .flatten()
            .flatten()
        {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = dir.join(entry.file_name());
            if kind.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if depth < MAX_DEPTH && !is_skipped(&name) && (depth > 0 || enter(&name)) {
                    pending.push((path, depth + 1));
                }
            } else if kind.is_file() {
                let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
                let modified = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
                if modified.is_some_and(|time| played.contains(&(time.as_secs() as i64))) {
                    changed.push(path);
                }
            }
        }
    }
    changed
}

fn is_skipped(folder: &str) -> bool {
    if folder == COPIES_FOLDER {
        return true;
    }
    let folder = fold(folder);
    SKIPPED_NAMES.contains(&folder.as_str())
        || SKIPPED_WORDS.iter().any(|word| folder.contains(word))
}

/// Değişen dosya bir kayıt dosyasına benziyorsa önerilecek klasörü ve puanını
/// döndürür.
fn judge(
    root: &Root,
    file: &Path,
    names: &[String],
    allowed: &dyn Fn(&Path) -> bool,
) -> Option<(PathBuf, u32)> {
    let extension = file.extension().map(|e| fold(&e.to_string_lossy()));
    let extension = extension.unwrap_or_default();
    if IGNORED_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let mut dir = file.parent()?;
    let named = folder_names(dir).any(|name| is_game_name(&name, names));
    let save_word = folder_names(dir).any(|name| has_save_word(&name));
    let save_file = SAVE_EXTENSIONS.contains(&extension.as_str());
    let likely = match root.kind {
        RootKind::Cloud => true,
        RootKind::Install => save_word || save_file,
        RootKind::Shared | RootKind::Home => named || (save_word && save_file),
        RootKind::Prefix => named || save_word || save_file,
    };
    if !likely {
        return None;
    }
    // "slot1" ya da kullanıcı numarası gibi klasörlerin hepsi birlikte yedeklenmeli.
    while let (Some(name), Some(parent)) = (dir.file_name(), dir.parent()) {
        let single = is_numbered(&name.to_string_lossy());
        if !single || parent.as_os_str().is_empty() || !allowed(&root.dir.join(parent)) {
            break;
        }
        dir = parent;
    }
    let dir = root.dir.join(dir);
    let shared = matches!(root.kind, RootKind::Shared | RootKind::Home);
    let own = !shared || named;
    let score = 4 * u32::from(own) + 2 * u32::from(save_word) + u32::from(save_file);
    allowed(&dir).then_some((dir, score))
}

fn folder_names(dir: &Path) -> impl Iterator<Item = String> + '_ {
    dir.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
        _ => None,
    })
}

/// "3", "slot2", "76561198000000000" ya da "4D6963686165" gibi adlar
fn is_numbered(name: &str) -> bool {
    let name = fold(name);
    let rest = ["slot", "save", "user", "profile"]
        .iter()
        .find_map(|word| name.strip_prefix(word))
        .unwrap_or(&name)
        .trim_start_matches([' ', '_', '-']);
    let has_digit = rest.chars().any(|c| c.is_ascii_digit());
    let digits = rest.chars().all(|c| c.is_ascii_digit());
    let id = rest.len() >= 8 && rest.chars().all(|c| c.is_ascii_hexdigit());
    has_digit && (digits || id)
}

/// Aynı oyuna ait yan yana klasörleri üst klasörde, iç içe olanları dıştakinde
/// birleştirir.
fn merge(
    mut found: BTreeMap<PathBuf, (u32, usize)>,
    roots: &[Root],
    names: &[String],
    allowed: &dyn Fn(&Path) -> bool,
) -> BTreeMap<PathBuf, (u32, usize)> {
    let mut siblings: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for parent in found.keys().filter_map(|dir| dir.parent()) {
        *siblings.entry(parent.to_path_buf()).or_default() += 1;
    }
    for (parent, count) in siblings {
        let belongs_to_game = roots.iter().any(|root| {
            parent.strip_prefix(&root.dir).is_ok_and(|inner| {
                !inner.as_os_str().is_empty()
                    && (root.kind == RootKind::Cloud
                        || folder_names(inner)
                            .any(|name| is_game_name(&name, names) || has_save_word(&name)))
            })
        });
        if count > 1 && belongs_to_game && allowed(&parent) {
            found.entry(parent).or_default();
        }
    }
    let mut merged: BTreeMap<PathBuf, (u32, usize)> = BTreeMap::new();
    // Sıralı olduğundan üst klasör, altındakilerden önce gelir.
    for (dir, (score, files)) in found {
        let outer = merged.keys().find(|outer| dir.starts_with(outer)).cloned();
        let entry = merged.entry(outer.unwrap_or(dir)).or_default();
        entry.0 = entry.0.max(score);
        entry.1 += files;
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::time::SystemTime;

    const PLAYED: RangeInclusive<i64> = 1_000_000..=1_000_500;

    struct Disk {
        temp: tempfile::TempDir,
    }

    impl Disk {
        fn new() -> Self {
            Self {
                temp: tempfile::tempdir().unwrap(),
            }
        }

        fn write(&self, path: &str, modified: u64) {
            let path = self.temp.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let time: SystemTime = UNIX_EPOCH + Duration::from_secs(modified);
            File::create(path).unwrap().set_modified(time).unwrap();
        }

        /// Oynarken değişen dosyalar
        fn played(files: &[&str]) -> Self {
            let disk = Self::new();
            for file in files {
                disk.write(file, 1_000_100);
            }
            disk
        }

        fn search(&self, name: &str) -> Vec<(String, usize)> {
            let root = |dir: &str, kind| Root {
                dir: self.temp.path().join(dir),
                kind,
            };
            let roots = [
                root("bulut", RootKind::Cloud),
                root("oyun", RootKind::Install),
                root("belgeler", RootKind::Shared),
                root("proton", RootKind::Prefix),
                root("ev", RootKind::Home),
            ];
            let forbidden = [
                "bulut",
                "oyun",
                "belgeler",
                "belgeler/My Games",
                "proton",
                "ev",
            ];
            let forbidden = forbidden.map(|dir| self.temp.path().join(dir));
            let allowed = |dir: &Path| !forbidden.iter().any(|f| f == dir);
            search(&roots, &[compact(name)], &PLAYED, &allowed)
                .into_iter()
                .map(|found| {
                    let dir = found.dir.strip_prefix(self.temp.path()).unwrap();
                    (dir.to_string_lossy().replace('\\', "/"), found.files)
                })
                .collect()
        }
    }

    #[test]
    fn finds_folder_named_after_the_game() {
        let disk = Disk::played(&[
            "belgeler/My Games/The Witcher 3/gamesaves/a.sav",
            "belgeler/My Games/The Witcher 3/gamesaves/a.png",
            "belgeler/My Games/The Witcher 3/user.ini",
            "belgeler/Ödev/rapor.docx",
        ]);
        disk.write("belgeler/My Games/The Witcher 3/eski/b.sav", 5);
        assert_eq!(
            disk.search("The Witcher 3: Wild Hunt"),
            [("belgeler/My Games/The Witcher 3/gamesaves".to_owned(), 2)]
        );
    }

    #[test]
    fn numbered_folders_are_backed_up_together() {
        let disk = Disk::played(&[
            "belgeler/Euro Truck Simulator 2/profiles/4D69636861656C/profile.sii",
            "belgeler/Euro Truck Simulator 2/profiles/4D69636861656C/save/1/game.sii",
        ]);
        assert_eq!(
            disk.search("Euro Truck Simulator 2"),
            [("belgeler/Euro Truck Simulator 2/profiles".to_owned(), 2)]
        );
        let disk = Disk::played(&["belgeler/Hades/a/x.bin", "belgeler/Hades/b/y.bin"]);
        assert_eq!(disk.search("Hades"), [("belgeler/Hades".to_owned(), 2)]);
    }

    #[test]
    fn unrelated_changes_are_not_suggested() {
        let disk = Disk::played(&[
            "belgeler/BaskaProgram/veri.dat",
            "belgeler/Hades/log.log",
            "belgeler/Hades/Cache/x.bin",
            "oyun/shaders.bin",
            "oyun/kok.sav",
        ]);
        assert_eq!(disk.search("Hades"), []);
    }

    #[test]
    fn uses_cloud_and_install_folders_and_ranks_the_likeliest_first() {
        let disk = Disk::played(&[
            "bulut/remotecache.vdf",
            "bulut/remote/0000.bin",
            "oyun/Saves/slot1/a.dat",
            "belgeler/ProjeX/Saved/SaveGames/Slot.sav",
        ]);
        assert_eq!(
            disk.search("Digimon"),
            [
                ("oyun/Saves".to_owned(), 1),
                ("bulut/remote".to_owned(), 1),
                ("belgeler/ProjeX/Saved/SaveGames".to_owned(), 1),
            ]
        );
    }

    #[test]
    fn looks_into_proton_folders_and_hidden_folders_in_home() {
        let disk = Disk::played(&[
            "proton/ProjeX/Saved/SaveGames/1.dat",
            "proton/Microsoft/Saves/x.dat",
            "ev/.factorio/saves/a.zip",
            "ev/factorio/saves/a.zip",
            "ev/.baska/saves/a.sav",
        ]);
        assert_eq!(
            disk.search("Factorio"),
            [
                ("ev/.factorio/saves".to_owned(), 1),
                ("proton/ProjeX/Saved/SaveGames".to_owned(), 1),
            ]
        );
    }

    #[test]
    fn names_ignore_generic_words() {
        let names = [compact("Baldur's Gate 3")];
        assert!(is_game_name("Baldur's Gate 3", &names));
        assert!(!is_game_name("Bal", &names));
        assert!(!is_game_name("Gate", &names));
        assert!(!is_game_name("", &names));
    }
}
