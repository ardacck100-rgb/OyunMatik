//! Bilgisayarda kurulu oyunları bulan tarayıcılar.

mod ea;
mod epic;
mod gog;
pub mod heroic;
mod riot;
pub mod steam;
mod ubisoft;
mod vdf;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::db::Source;

/// Windows'un program kaldırma listesi
const UNINSTALL_KEYS: [&str; 2] = [
    "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
];

/// Tarayıcının bulduğu kurulu bir oyun.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundGame {
    pub source_id: String,
    pub name: String,
    pub install_dir: PathBuf,
    /// Başlatılacak dosya; `launch_uri` varsa yalnızca bilgi içindir.
    pub exe_path: Option<PathBuf>,
    pub launch_args: String,
    pub launch_uri: Option<String>,
    pub size_bytes: Option<u64>,
    pub cover_path: Option<PathBuf>,
    /// Kapak bilgisayarda değilse indirileceği adres.
    pub cover_url: Option<String>,
}

/// Mağazanın bir oyun için saydığı toplam süre.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreTime {
    pub source_id: String,
    pub seconds: i64,
    /// Son oynama zamanı (Unix saniyesi)
    pub last_played: Option<i64>,
}

#[derive(Debug)]
pub struct SourceScan {
    pub source: Source,
    /// Mağaza istemcisi bu bilgisayarda bulundu mu?
    pub launcher_found: bool,
    pub games: Vec<FoundGame>,
    /// Kurulu olmayan oyunlarınki de bulunabilir.
    pub times: Vec<StoreTime>,
    /// Kullanıcıya gösterilecek sorunlar.
    pub warnings: Vec<String>,
    /// Bütün kayıtlar okunabildi mi? Değilse listede olmayan oyunlar
    /// "kaldırılmış" sayılmaz.
    pub complete: bool,
}

impl SourceScan {
    fn new(source: Source) -> Self {
        Self {
            source,
            launcher_found: true,
            games: Vec::new(),
            times: Vec::new(),
            warnings: Vec::new(),
            complete: true,
        }
    }

    fn launcher_missing(source: Source) -> Self {
        Self {
            launcher_found: false,
            ..Self::new(source)
        }
    }

    /// Aynı oyunun ya da klasörün ikinci kaydı atlanır.
    fn add(&mut self, game: FoundGame) {
        let known = |other: &FoundGame| {
            other.source_id == game.source_id
                || lower(&other.install_dir) == lower(&game.install_dir)
        };
        if !self.games.iter().any(known) {
            self.games.push(game);
        }
    }

    fn incomplete(&mut self, warning: String) {
        self.complete = false;
        self.warnings.push(warning);
    }
}

pub fn scan_all() -> Vec<SourceScan> {
    let mut scans = vec![
        steam::scan(),
        epic::scan(),
        gog::scan(),
        ubisoft::scan(),
        ea::scan(),
        riot::scan(),
    ];
    drop_resold(&mut scans);
    scans
}

/// Steam'den ya da Epic'ten alınan Ubisoft ve EA oyunları kendi istemcilerinde
/// de kayıtlıdır; satın alındıkları mağazanın altında bir kez görünürler.
fn drop_resold(scans: &mut [SourceScan]) {
    let mut known = HashSet::new();
    for scan in scans {
        scan.games.retain(|game| {
            let dir = lower(&game.install_dir);
            // Steam'in kaydı okunamadıysa bile oyunun klasörü onun olduğunu gösterir.
            let in_steam = Path::new(&dir).iter().any(|part| part == "steamapps");
            (scan.source == Source::Steam || !in_steam) && known.insert(dir)
        });
    }
}

fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn read_error(store: &str, file: &Path, reason: &str) -> String {
    format!(
        "{store} oyun kaydı okunamadı: {} ({reason})",
        file.display()
    )
}

/// Klasördeki, adı koşula uyan dosyalar; ada göre sıralı.
fn files_matching(dir: &Path, matches: impl Fn(&str) -> bool) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if matches(&entry.file_name().to_string_lossy().to_lowercase()) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Record;

    pub fn record(name: &str, values: &[(&str, &str)]) -> Record {
        let owned = |(key, value): &(&str, &str)| ((*key).to_owned(), (*value).to_owned());
        Record {
            name: name.to_owned(),
            values: values.iter().map(owned).collect(),
        }
    }

    #[test]
    fn resold_games_stay_under_the_store_they_were_bought_from() {
        let scan = |source, dirs: &[&str]| {
            let mut scan = SourceScan::new(source);
            for dir in dirs {
                scan.add(FoundGame {
                    source_id: (*dir).into(),
                    install_dir: PathBuf::from(dir),
                    ..FoundGame::default()
                });
            }
            scan
        };
        let mut scans = [
            scan(Source::Steam, &["/s/steamapps/common/Apex"]),
            scan(Source::Epic, &["/e/Anno"]),
            scan(Source::Ubisoft, &["/E/anno", "/u/Far Cry"]),
            scan(
                Source::Ea,
                &[
                    "/s/steamapps/common/Apex",
                    "/x/SteamApps/common/Sims",
                    "/ea/FC",
                ],
            ),
        ];
        drop_resold(&mut scans);
        let left = scans.map(|scan| scan.games.len());
        assert_eq!(left, [1, 1, 1, 1]);
    }
}
