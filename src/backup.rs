//! Kayıt klasörlerini kopyalama ve geri yükleme.
//!
//! Yedekler sıradan klasörlerdir; uygulama olmadan da açılıp kullanılabilir.

use std::collections::HashSet;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

/// Kopyalama sürerken kullanılan uzantı. Yarım kalan yedek bu adla kalır ve
/// bir sonraki yedekte temizlenir.
const PARTIAL: &str = "yarim";
/// İkinci kopyaların, kullanıcının seçtiği klasörde konduğu klasör
pub const COPIES_FOLDER: &str = "Oyun Merkezi yedekleri";
/// Oyun kapanırken dosyalar kısa süre kilitli kalabilir.
const ATTEMPTS: u32 = 3;
const RETRY_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Hash)]
struct FileEntry {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
}

/// Bir klasörün içeriğinin listesi; yollar klasöre görelidir.
#[derive(Debug, Default)]
pub struct Snapshot {
    files: Vec<FileEntry>,
    /// Üst klasörler alt klasörlerden önce gelir.
    dirs: Vec<PathBuf>,
}

impl Snapshot {
    /// Klasör yoksa `Ok(None)` döner.
    pub fn read(root: &Path) -> Result<Option<Self>, String> {
        match fs::metadata(root) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(format!("{} bir klasör değil", root.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(failed("okunamadı", root, &error)),
        }
        let mut snapshot = Self::default();
        snapshot.collect(root, Path::new(""))?;
        Ok(Some(snapshot))
    }

    fn collect(&mut self, root: &Path, dir: &Path) -> Result<(), String> {
        let full = root.join(dir);
        let read_error = |error: std::io::Error| failed("okunamadı", &full, &error);
        let mut entries = fs::read_dir(&full)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(read_error)?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = dir.join(entry.file_name());
            let kind = entry.file_type().map_err(read_error)?;
            if kind.is_symlink() {
                // İzlenirse kayıt klasörünün dışındaki dosyalar değişebilir.
                return Err(format!(
                    "{} başka bir yere bağlantı; bağlantı içeren klasörler yedeklenemez",
                    entry.path().display()
                ));
            }
            if kind.is_dir() {
                self.dirs.push(path.clone());
                self.collect(root, &path)?;
            } else {
                // entry.metadata() açık dosyalarda eski boyutu verebilir.
                let meta = fs::metadata(entry.path())
                    .map_err(|error| failed("okunamadı", &entry.path(), &error))?;
                self.files.push(FileEntry {
                    path,
                    size: meta.len(),
                    modified: meta.modified().ok(),
                });
            }
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn file_count(&self) -> u64 {
        self.files.len() as u64
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// İki listenin aynı olup olmadığını anlamaya yarar. Rust sürümüyle
    /// değişebilir; o zaman yalnızca fazladan bir yedek alınır.
    pub fn fingerprint(&self) -> String {
        let mut hasher = DefaultHasher::new();
        self.files.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    fn sizes(&self) -> Vec<(&Path, u64)> {
        self.files
            .iter()
            .map(|f| (f.path.as_path(), f.size))
            .collect()
    }
}

/// `source` klasörünü `game_dir\stamp` olarak kopyalar.
pub fn create(source: &Path, game_dir: &Path, stamp: &str) -> Result<(PathBuf, Snapshot), String> {
    fs::create_dir_all(game_dir).map_err(|e| failed("oluşturulamadı", game_dir, &e))?;
    remove_partials(game_dir);
    let partial = game_dir.join(format!("{stamp}.{PARTIAL}"));

    let mut attempt = 1;
    let snapshot = loop {
        let result = copy_consistently(source, &partial);
        match result {
            // Kayıt sürekli değişiyorsa (oyun açıksa) son kopya kabul edilir.
            Ok((snapshot, stable)) if stable || attempt == ATTEMPTS => break snapshot,
            Err(error) if attempt == ATTEMPTS => {
                let _ = fs::remove_dir_all(&partial);
                return Err(error);
            }
            _ => {}
        }
        let _ = fs::remove_dir_all(&partial);
        thread::sleep(RETRY_DELAY);
        attempt += 1;
    };

    let target = (1..)
        .map(|n| match n {
            1 => game_dir.join(stamp),
            n => game_dir.join(format!("{stamp} ({n})")),
        })
        .find(|path| !path.exists())
        .expect("sayaç bitmez");
    fs::rename(&partial, &target).map_err(|e| failed("oluşturulamadı", &target, &e))?;
    Ok((target, snapshot))
}

/// Alınmış bir yedeği `target` adıyla başka bir yere kopyalar. Yarım kalan kopya
/// bu adı almaz; `target` varsa kopya tamdır.
pub fn duplicate(backup: &Path, target: &Path) -> Result<(), String> {
    let parent = target.parent().unwrap_or(target);
    fs::create_dir_all(parent).map_err(|e| failed("oluşturulamadı", parent, &e))?;
    remove_partials(parent);
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let partial = parent.join(format!("{name}.{PARTIAL}"));
    let result = copy_consistently(backup, &partial).and_then(|(_, complete)| {
        if !complete {
            return Err(format!("{} tam kopyalanamadı", backup.display()));
        }
        fs::rename(&partial, target).map_err(|e| failed("oluşturulamadı", target, &e))
    });
    if result.is_err() {
        let _ = fs::remove_dir_all(&partial);
    }
    result
}

/// Klasörü kopyalar; kopyalama sırasında kaynak değişmediyse `true` döner.
fn copy_consistently(source: &Path, target: &Path) -> Result<(Snapshot, bool), String> {
    let missing = || format!("{} bulunamadı", source.display());
    let before = Snapshot::read(source)?.ok_or_else(missing)?;
    fs::create_dir_all(target).map_err(|e| failed("oluşturulamadı", target, &e))?;
    copy_files(&before, source, target)?;
    let copied = Snapshot::read(target)?.unwrap_or_default();
    let after = Snapshot::read(source)?.ok_or_else(missing)?;
    let stable = before.fingerprint() == after.fingerprint() && copied.sizes() == before.sizes();
    Ok((if stable { before } else { copied }, stable))
}

fn copy_files(list: &Snapshot, source: &Path, target: &Path) -> Result<(), String> {
    for dir in &list.dirs {
        let dir = target.join(dir);
        fs::create_dir_all(&dir).map_err(|e| failed("oluşturulamadı", &dir, &e))?;
    }
    for file in &list.files {
        let (from, to) = (source.join(&file.path), target.join(&file.path));
        make_writable(&to);
        fs::copy(&from, &to)
            .and_then(|_| keep_time(&to, file.modified))
            .map_err(|e| failed("kopyalanamadı", &from, &e))?;
    }
    Ok(())
}

/// Windows kopyaya asıl dosyanın tarihini verir, diğer sistemler vermez. Oyunlar
/// kayıtları tarihe göre sıralar; yedeğin değişip değişmediği de tarihten anlaşılır.
fn keep_time(copy: &Path, modified: Option<SystemTime>) -> std::io::Result<()> {
    match modified {
        Some(time) if cfg!(unix) => fs::File::open(copy)?.set_modified(time),
        _ => Ok(()),
    }
}

/// Salt okunur dosyanın üzerine yazılamaz; kopya zaten kendi özniteliğini getirir.
fn make_writable(path: &Path) {
    if let Ok(meta) = fs::metadata(path)
        && meta.permissions().readonly()
    {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)] // Windows'ta yalnızca özniteliği siler.
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
}

/// `target` klasörünü yedekle birebir aynı yapar: yedekte olmayanlar silinir.
/// Çağıran, önce `target` klasörünü yedeklemiş olmalıdır.
pub fn restore(backup: &Path, target: &Path) -> Result<(), String> {
    let wanted =
        Snapshot::read(backup)?.ok_or_else(|| format!("{} bulunamadı", backup.display()))?;
    let current = Snapshot::read(target)?.unwrap_or_default();

    let files: HashSet<&Path> = wanted.files.iter().map(|f| f.path.as_path()).collect();
    for file in current
        .files
        .iter()
        .filter(|f| !files.contains(f.path.as_path()))
    {
        let path = target.join(&file.path);
        make_writable(&path);
        fs::remove_file(&path).map_err(|e| failed("silinemedi", &path, &e))?;
    }
    let dirs: HashSet<&Path> = wanted.dirs.iter().map(PathBuf::as_path).collect();
    for dir in current
        .dirs
        .iter()
        .rev()
        .filter(|dir| !dirs.contains(dir.as_path()))
    {
        let path = target.join(dir);
        fs::remove_dir(&path).map_err(|e| failed("silinemedi", &path, &e))?;
    }

    fs::create_dir_all(target).map_err(|e| failed("oluşturulamadı", target, &e))?;
    copy_files(&wanted, backup, target)?;
    if Snapshot::read(target)?.unwrap_or_default().sizes() != wanted.sizes() {
        return Err("kopyalanan dosyalar yedekle aynı değil".to_owned());
    }
    Ok(())
}

fn remove_partials(game_dir: &Path) {
    for entry in fs::read_dir(game_dir).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|ext| ext == PARTIAL) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Oyun adından, her sistemde geçerli bir klasör adı.
pub fn folder_name(game: &str, id: i64) -> String {
    let clean: String = game
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(60)
        .collect();
    format!("{} ({id})", clean.trim())
}

fn failed(what: &str, path: &Path, error: &std::io::Error) -> String {
    format!("{} {what}: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn contents(root: &Path) -> Vec<(String, String)> {
        let list = Snapshot::read(root).unwrap().unwrap();
        list.files
            .iter()
            .map(|f| {
                let text = fs::read_to_string(root.join(&f.path)).unwrap();
                (f.path.to_string_lossy().replace('\\', "/"), text)
            })
            .collect()
    }

    #[test]
    fn restore_brings_back_exact_contents() {
        let temp = tempfile::tempdir().unwrap();
        let (saves, store) = (temp.path().join("Kayıt"), temp.path().join("yedekler"));
        write(&saves, "ilerleme.sav", "bölüm 1");
        write(&saves, "Profil/ayar.ini", "ses=5");
        fs::create_dir(saves.join("boş")).unwrap();
        write(&store, "eski.yarim/x", "yarım kalmış");

        let (path, snapshot) = create(&saves, &store, "2027").unwrap();
        assert_eq!(snapshot.file_count(), 2);
        assert!(!store.join("eski.yarim").exists());
        let original = contents(&saves);
        // Kopya tarihleri korur; yoksa geri yüklenen kayıt "değişmiş" görünürdü.
        let copy = Snapshot::read(&path).unwrap().unwrap();
        assert_eq!(copy.fingerprint(), snapshot.fingerprint());

        // Dosya değişti, biri eklendi, klasör adı ve türü değişti, biri salt okunur.
        write(&saves, "ilerleme.sav", "bozuk");
        write(&saves, "Yeni/iki/ek.sav", "fazla");
        fs::remove_dir_all(saves.join("Profil")).unwrap();
        write(&saves, "profil", "artık dosya");
        for file in ["ilerleme.sav", "Yeni/iki/ek.sav"] {
            let mut permissions = fs::metadata(saves.join(file)).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(saves.join(file), permissions).unwrap();
        }

        restore(&path, &saves).unwrap();
        assert_eq!(contents(&saves), original);
        assert!(saves.join("boş").is_dir() && !saves.join("Yeni").exists());
        // Yedeğin kendisi değişmez.
        assert_eq!(contents(&path), original);
    }

    #[test]
    fn restore_handles_names_differing_only_in_case() {
        let temp = tempfile::tempdir().unwrap();
        let (saves, store) = (temp.path().join("k"), temp.path().join("y"));
        write(&saves, "Slot/Save.dat", "eski");
        let (path, _) = create(&saves, &store, "a").unwrap();
        fs::remove_dir_all(&saves).unwrap();
        write(&saves, "slot/save.dat", "yeni");
        restore(&path, &saves).unwrap();
        assert_eq!(contents(&saves), [("Slot/Save.dat".into(), "eski".into())]);
    }

    #[test]
    fn restore_recreates_missing_folder_and_never_overwrites_backups() {
        let temp = tempfile::tempdir().unwrap();
        let (saves, store) = (temp.path().join("k"), temp.path().join("y"));
        write(&saves, "a", "1");
        let (first, _) = create(&saves, &store, "aynı an").unwrap();
        write(&saves, "a", "2");
        let (second, _) = create(&saves, &store, "aynı an").unwrap();
        assert_ne!(first, second);
        fs::remove_dir_all(&saves).unwrap();
        assert!(Snapshot::read(&saves).unwrap().is_none());
        restore(&first, &saves).unwrap();
        assert_eq!(contents(&saves), [("a".into(), "1".into())]);
        assert!(restore(&store.join("yok"), &saves).is_err());
        assert_eq!(contents(&saves), [("a".into(), "1".into())]);
    }

    #[test]
    fn makes_valid_folder_names() {
        assert_eq!(
            folder_name("Mount & Blade II: Banner/lord?", 7),
            "Mount & Blade II Bannerlord (7)"
        );
    }
}
