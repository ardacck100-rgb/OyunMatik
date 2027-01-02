//! Programın kendini güncellemesi: GitHub'daki son sürüme bakar, onay
//! verilince indirip çalışan dosyanın yerine koyar.
//!
//! Windows çalışan bir programın dosyasını silmeye izin vermez ama adını
//! değiştirmeye verir. Bu yüzden eski dosya `.eski` adıyla kenara alınır ve
//! yeni sürüm açılınca silinir.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use ureq::Agent;

use crate::http;
use crate::platform::{ASSET, BACKGROUND_FLAG, program_file};

/// Yeni sürüm bu seçenekle açılır ve eskisinin kapanmasını bekler.
pub const UPDATED_FLAG: &str = "--guncellendi";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Sürümlerin elle indirilebildiği sayfa
pub const RELEASES_PAGE: &str = "https://github.com/ardacck100-rgb/OyunMatik/releases/latest";

const LATEST_URL: &str = "https://api.github.com/repos/ardacck100-rgb/OyunMatik/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/ardacck100-rgb/OyunMatik/releases/download/";
const MAX_BYTES: u64 = 200 * 1024 * 1024;
const MAX_NOTES: usize = 1500;
const CHECK_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// "v1.2.3" ya da "1.2.3"
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut next = || parts.next()?.parse().ok();
        let version = Self([next()?, next()?, next()?]);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// Sürüm notları; boş olabilir.
    pub notes: String,
    url: String,
    size: u64,
    sha256: String,
}

pub enum Command {
    Check,
    Download(Release),
}

pub enum Progress {
    Checking,
    /// Daha yeni sürüm yoksa içi boştur.
    Checked(Result<Option<Release>, String>),
    /// İnen yüzde
    Downloading(u8),
    /// Doğrulanmış yeni program dosyası
    Downloaded(Result<PathBuf, String>),
}

/// Açılışta ve sonra 12 saatte bir yeni sürüme bakar.
pub fn start(report: impl Fn(Progress) + Send + 'static) -> Sender<Command> {
    let (sender, commands) = channel();
    thread::spawn(move || {
        let server = Server::new();
        let mut command = Command::Check;
        loop {
            match command {
                Command::Check => {
                    report(Progress::Checking);
                    report(Progress::Checked(server.newer_release()));
                }
                Command::Download(release) => {
                    let result =
                        program_file()
                            .map_err(|error| error.to_string())
                            .and_then(|exe| {
                                server.download(&release, &beside(&exe, "yeni"), |percent| {
                                    report(Progress::Downloading(percent));
                                })
                            });
                    report(Progress::Downloaded(result));
                }
            }
            command = match commands.recv_timeout(CHECK_INTERVAL) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => Command::Check,
                Err(RecvTimeoutError::Disconnected) => break,
            };
        }
    });
    sender
}

struct Server {
    agent: Agent,
    latest: String,
    /// İndirme adresi bununla başlamalıdır.
    downloads: String,
}

impl Server {
    fn new() -> Self {
        // Denemede yerel bir sunucu kullanabilmek için; yayın sürümünde yoktur.
        #[cfg(debug_assertions)]
        if let Ok(url) = std::env::var("OYUN_MERKEZI_GUNCELLEME") {
            return Self::with_urls(&format!("{url}/latest"), &url);
        }
        Self::with_urls(LATEST_URL, DOWNLOAD_PREFIX)
    }

    fn with_urls(latest: &str, downloads: &str) -> Self {
        Self {
            agent: http::agent(),
            latest: latest.to_owned(),
            downloads: downloads.to_owned(),
        }
    }

    fn newer_release(&self) -> Result<Option<Release>, String> {
        let request = self.agent.get(&self.latest);
        let response = request.header("Accept", "application/vnd.github+json");
        let mut response = response.call().map_err(|error| describe(&error))?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None), // Henüz yayımlanmış sürüm yok.
            403 | 429 => {
                return Err("GitHub çok fazla istek aldı. Bir saat sonra yeniden deneyin.".into());
            }
            status => return Err(format!("GitHub beklenmeyen bir yanıt verdi ({status}).")),
        }
        let text = response.body_mut().read_to_string();
        let text = text.map_err(|error| describe(&error))?;
        let json =
            serde_json::from_str(&text).map_err(|_| "GitHub'ın yanıtı anlaşılamadı.".to_owned())?;
        newer(&json, CURRENT, &self.downloads)
    }

    /// Dosyayı `target` yoluna indirir; boyutu ve SHA-256 özeti tutmazsa siler.
    fn download(
        &self,
        release: &Release,
        target: &Path,
        progress: impl FnMut(u8),
    ) -> Result<PathBuf, String> {
        let request = self.agent.get(&release.url).config();
        let request = request.timeout_global(Some(DOWNLOAD_TIMEOUT)).build();
        let response = request.call().map_err(|error| describe(&error))?;
        if response.status().as_u16() != 200 {
            let status = response.status().as_u16();
            return Err(format!(
                "Yeni sürüm indirilemedi (GitHub yanıtı: {status})."
            ));
        }
        let body = response.into_body().into_with_config().limit(MAX_BYTES);
        let result = save(body.reader(), release, target, progress);
        if result.is_err() {
            let _ = fs::remove_file(target);
        }
        result.map(|()| target.to_path_buf())
    }
}

/// GitHub'ın yanıtındaki sürüm `current`tan yeniyse onu döndürür.
fn newer(json: &Value, current: &str, downloads: &str) -> Result<Option<Release>, String> {
    let version = json["tag_name"].as_str().and_then(Version::parse);
    let version = version.ok_or("GitHub'daki sürümün numarası anlaşılamadı.")?;
    if Some(version) <= Version::parse(current) {
        return Ok(None);
    }
    let assets = json["assets"].as_array();
    let asset = assets.and_then(|all| all.iter().find(|asset| asset["name"] == ASSET));
    let asset = asset.ok_or_else(|| format!("{version} sürümünde program dosyası yok."))?;
    let url = asset["browser_download_url"].as_str();
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"));
    let (Some(url), Some(sha256), Some(size)) = (url, sha256, asset["size"].as_u64()) else {
        return Err(format!("{version} sürümünün dosya bilgileri eksik."));
    };
    if !url.starts_with(downloads) || size > MAX_BYTES {
        return Err(format!("{version} sürümünün dosyası beklenen yerde değil."));
    }
    let notes = json["body"].as_str().unwrap_or_default().trim();
    Ok(Some(Release {
        version,
        notes: notes.chars().take(MAX_NOTES).collect(),
        url: url.to_owned(),
        size,
        sha256: sha256.to_lowercase(),
    }))
}

fn save(
    mut source: impl Read,
    release: &Release,
    target: &Path,
    mut progress: impl FnMut(u8),
) -> Result<(), String> {
    let mut file = File::create(target).map_err(|error| not_writable(target, &error))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let (mut received, mut shown) = (0, None);
    loop {
        let count = source
            .read(&mut buffer)
            .map_err(|_| "İndirme yarıda kesildi. Bağlantınızı kontrol edip yeniden deneyin.")?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count])
            .map_err(|error| not_writable(target, &error))?;
        received += count as u64;
        let percent = (received * 100 / release.size.max(1)).min(100) as u8;
        if shown != Some(percent) {
            shown = Some(percent);
            progress(percent);
        }
    }
    file.sync_all()
        .map_err(|error| not_writable(target, &error))?;
    let digest: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if received != release.size || digest != release.sha256 {
        return Err("İnen dosya yayımlanan sürümle aynı değil, bu yüzden kurulmadı.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(target, fs::Permissions::from_mode(0o755))
            .map_err(|error| not_writable(target, &error))?;
    }
    Ok(())
}

/// Dosyaları değiştirilmiş, yeniden başlatılmayı bekleyen güncelleme.
pub struct Installed {
    exe: PathBuf,
    old: PathBuf,
}

/// İndirilen dosyayı çalışan programın yerine koyar.
pub fn install(new: &Path) -> Result<Installed, String> {
    let exe = program_file().map_err(|error| error.to_string())?;
    swap(&exe, new)
}

fn swap(exe: &Path, new: &Path) -> Result<Installed, String> {
    let old = beside(exe, "eski");
    fs::rename(exe, &old).map_err(|error| not_writable(exe, &error))?;
    if let Err(error) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(not_writable(exe, &error));
    }
    Ok(Installed {
        exe: exe.to_path_buf(),
        old,
    })
}

impl Installed {
    /// Yeni sürümü başlatır; olmazsa eski dosyayı yerine koyar.
    pub fn launch(&self, background: bool) -> Result<(), String> {
        let mut process = Process::new(&self.exe);
        process.arg(UPDATED_FLAG);
        if background {
            process.arg(BACKGROUND_FLAG);
        }
        match process.spawn() {
            Ok(_) => Ok(()),
            Err(error) => {
                let restored =
                    fs::remove_file(&self.exe).and_then(|()| fs::rename(&self.old, &self.exe));
                Err(match restored {
                    Ok(()) => format!(
                        "Yeni sürüm başlatılamadı, eski sürüm geri konuldu. Oyun Merkezi'ni \
                         yeniden açabilirsiniz. ({error})"
                    ),
                    Err(_) => format!(
                        "Yeni sürüm başlatılamadı ({error}). Oyun Merkezi'ni şuradan yeniden \
                         açmayı deneyin: {}",
                        self.exe.display()
                    ),
                })
            }
        }
    }
}

/// Önceki güncellemeden kalan dosyaları siler. Eski sürüm kapanırken dosyası
/// kısa süre kilitli kalabildiği için birkaç kez dener.
pub fn clean_up() {
    let Ok(exe) = program_file() else {
        return;
    };
    thread::spawn(move || {
        for suffix in ["eski", "yeni"] {
            let path = beside(&exe, suffix);
            for _ in 0..10 {
                match fs::remove_file(&path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        thread::sleep(Duration::from_millis(500));
                    }
                    _ => break,
                }
            }
        }
    });
}

/// "OyunMerkezi.exe" → "OyunMerkezi.exe.yeni"
fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(exe);
    name.push(".");
    name.push(suffix);
    name.into()
}

fn not_writable(path: &Path, error: &io::Error) -> String {
    let folder = path.parent().unwrap_or(path).display();
    match error.kind() {
        io::ErrorKind::PermissionDenied => format!(
            "Oyun Merkezi kendi klasörüne yazamıyor: {folder}. Yeni sürümü sürüm sayfasından \
             indirip dosyayı elle değiştirin."
        ),
        io::ErrorKind::StorageFull => "Diskte yeni sürüm için yeterli yer yok.".to_owned(),
        _ => format!("Yeni sürüm şu klasöre yazılamadı: {folder} ({error})"),
    }
}

fn describe(error: &ureq::Error) -> String {
    match error {
        error if http::is_tls_problem(error) => format!(
            "GitHub ile güvenli bağlantı kurulamadı. Bilgisayarınızın tarih ve saatini kontrol \
             edin. ({error})"
        ),
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => {
            "GitHub'a ulaşılamadı. İnternet bağlantınızı kontrol edin.".to_owned()
        }
        other => format!("Yeni sürüme bakılamadı: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn answer(tag: &str) -> Value {
        json!({
            "tag_name": tag,
            "body": "- Yenilik\r\n",
            "assets": [
                {"name": "baska.txt"},
                {
                    "name": ASSET,
                    "size": 3,
                    "digest": format!("sha256:{ABC}"),
                    "browser_download_url": format!("{DOWNLOAD_PREFIX}{tag}/{ASSET}"),
                },
            ],
        })
    }

    fn release() -> Release {
        newer(&answer("v0.10.0"), "0.9.9", DOWNLOAD_PREFIX)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn offers_only_newer_versions() {
        assert_eq!(release().version.to_string(), "0.10.0");
        assert_eq!(release().notes, "- Yenilik");
        for current in ["0.10.0", "0.10.1", "1.0.0"] {
            assert_eq!(
                newer(&answer("v0.10.0"), current, DOWNLOAD_PREFIX),
                Ok(None)
            );
        }
        assert!(newer(&answer("deneme"), "0.1.0", DOWNLOAD_PREFIX).is_err());
    }

    #[test]
    fn rejects_untrusted_or_unverifiable_files() {
        let mut elsewhere = answer("v2.0.0");
        elsewhere["assets"][1]["browser_download_url"] = "https://example.com/a.exe".into();
        assert!(newer(&elsewhere, "1.0.0", DOWNLOAD_PREFIX).is_err());
        let mut no_digest = answer("v2.0.0");
        no_digest["assets"][1]["digest"] = Value::Null;
        assert!(newer(&no_digest, "1.0.0", DOWNLOAD_PREFIX).is_err());
        let mut no_file = answer("v2.0.0");
        no_file["assets"] = json!([]);
        assert!(newer(&no_file, "1.0.0", DOWNLOAD_PREFIX).is_err());
    }

    #[test]
    fn saves_only_the_published_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.exe.yeni");
        let mut seen = Vec::new();
        save(&b"abc"[..], &release(), &target, |p| seen.push(p)).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        assert_eq!(seen, [100]);
        assert!(save(&b"abd"[..], &release(), &target, |_| {}).is_err());
        assert!(save(&b"ab"[..], &release(), &target, |_| {}).is_err());
    }

    #[test]
    fn swap_keeps_the_old_program_until_restart() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("a.exe");
        let new = beside(&exe, "yeni");
        fs::write(&exe, "eski").unwrap();
        // Yeni dosya yoksa program yerinde kalmalı.
        assert!(swap(&exe, &new).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "eski");

        fs::write(&new, "yeni").unwrap();
        let installed = swap(&exe, &new).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "yeni");
        assert_eq!(fs::read_to_string(&installed.old).unwrap(), "eski");
        assert!(!new.exists());
    }

    /// Gerçek GitHub'a bağlanır; yayın derlemesinde `--ignored` ile çalışır.
    #[test]
    #[ignore = "internet gerektirir"]
    fn reaches_github() {
        Server::new().newer_release().unwrap();
    }
}
