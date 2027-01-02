//! Yedekleme işlerini sırayla yapan iş parçacığı.
//!
//! Arayüzden bağımsızdır: pencere gizliyken de çalışır ve uygulama
//! kapanırken başladığı işi bitirir.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};

use crate::backup::{self, COPIES_FOLDER, Snapshot};
use crate::db::{self, Backup, BackupKind, Db, Game};
use crate::monitor::{self, Matcher};
use crate::text::{folder_stamp, format_date};

/// Oyun başına tutulan otomatik yedek sayısı. Elle alınanlar ve geri yükleme
/// öncesi yedekler kendiliğinden silinmez.
pub const KEPT_AUTO_BACKUPS: usize = 10;
/// Yedeklerin ikinci kez kopyalandığı klasörü tutan ayarın adı
pub const COPY_DIR: &str = "backup_copy_dir";

pub enum Job {
    Backup {
        game_id: i64,
        kind: BackupKind,
    },
    Restore {
        game_id: i64,
        backup_id: i64,
    },
    Delete {
        game_id: i64,
        backup_id: i64,
    },
    /// İkinci klasörde eksik olan yedekleri kopyalar.
    Copy,
    Stop,
}

pub enum Progress {
    Started {
        game_id: i64,
    },
    Finished {
        game_id: i64,
        outcome: Outcome,
    },
    /// `None`: ikinci klasör seçilmemiş.
    Copies(Option<Copies>),
}

/// İkinci klasördeki kopyaların durumu.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Copies {
    pub total: usize,
    pub copied: usize,
    pub problem: Option<CopyProblem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CopyProblem {
    /// Klasöre şu anda ulaşılamıyor; disk takılı olmayabilir.
    Missing,
    Failed(String),
}

pub enum Outcome {
    /// Kullanıcıya söylenecek bir şey yok (ör. kayıt değişmemiş).
    Quiet,
    Done(String),
    Failed(String),
}

pub struct Worker {
    jobs: Sender<Job>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start(db: Db, backups_dir: PathBuf, report: impl Fn(Progress) + Send + 'static) -> Self {
        let (jobs, queue) = channel();
        let thread = thread::spawn(move || run(&Store { db, backups_dir }, &queue, &report));
        Self {
            jobs,
            thread: Some(thread),
        }
    }

    pub fn queue(&self) -> Sender<Job> {
        self.jobs.clone()
    }

    /// Sıradaki işler bitene kadar bekler.
    pub fn finish(&mut self) {
        let _ = self.jobs.send(Job::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(store: &Store, queue: &Receiver<Job>, report: &impl Fn(Progress)) {
    // Kopyalar tek tek alınır; araya giren yedek, geri yükleme ya da çıkış beklemez.
    let mut copying = false;
    loop {
        let job = if copying {
            match queue.try_recv() {
                Ok(job) => job,
                Err(TryRecvError::Empty) => {
                    let state = store.copy_next();
                    copying = state
                        .as_ref()
                        .is_some_and(|s| s.problem.is_none() && s.copied < s.total);
                    report(Progress::Copies(state));
                    continue;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        } else {
            match queue.recv() {
                Ok(job) => job,
                Err(_) => break,
            }
        };
        let (game_id, work): (i64, Box<dyn Fn() -> Result<Outcome, String>>) = match job {
            Job::Stop => break,
            Job::Copy => {
                copying = true;
                continue;
            }
            Job::Backup { game_id, kind } => {
                (game_id, Box::new(move || store.backup(game_id, kind)))
            }
            Job::Restore { game_id, backup_id } => {
                (game_id, Box::new(move || store.restore(game_id, backup_id)))
            }
            Job::Delete { game_id, backup_id } => {
                (game_id, Box::new(move || store.delete(backup_id)))
            }
        };
        report(Progress::Started { game_id });
        let outcome = work().unwrap_or_else(Outcome::Failed);
        report(Progress::Finished { game_id, outcome });
        copying = true;
    }
}

struct Store {
    db: Db,
    backups_dir: PathBuf,
}

impl Store {
    fn game(&self, id: i64) -> Result<Game, String> {
        let games = self.db.games().map_err(|e| e.to_string())?;
        games
            .into_iter()
            .find(|game| game.id == id)
            .ok_or_else(|| "Oyun kütüphanede bulunamadı.".to_owned())
    }

    fn backups_of(&self, game_id: i64) -> Result<Vec<Backup>, String> {
        let mut backups = self.db.backups().map_err(|e| e.to_string())?;
        backups.retain(|backup| backup.game_id == game_id);
        Ok(backups)
    }

    fn backup(&self, game_id: i64, kind: BackupKind) -> Result<Outcome, String> {
        let game = self.game(game_id)?;
        let Some(save_dir) = &game.save_dir else {
            return Ok(Outcome::Quiet);
        };
        let explain = |error: String| format!("{} yedeklenemedi. {error}.", game.name);
        let snapshot = Snapshot::read(save_dir)
            .map_err(explain)?
            .ok_or_else(|| explain(format!("Kayıt klasörü bulunamadı: {}", save_dir.display())))?;
        let automatic = kind == BackupKind::Auto;
        if snapshot.is_empty() {
            return match automatic {
                true => Ok(Outcome::Quiet),
                false => Err(explain("Kayıt klasörü boş".to_owned())),
            };
        }
        let unchanged = self.backups_of(game_id)?.first().is_some_and(|last| {
            last.fingerprint == snapshot.fingerprint()
                && last.source_dir == *save_dir
                && last.path.is_dir()
        });
        if automatic && unchanged {
            return Ok(Outcome::Quiet);
        }

        self.take(&game, save_dir, kind).map_err(explain)?;
        if automatic {
            self.prune(game_id)?;
        }
        Ok(Outcome::Done(format!("{} kayıtları yedeklendi", game.name)))
    }

    fn take(&self, game: &Game, save_dir: &Path, kind: BackupKind) -> Result<Backup, String> {
        let created_at = db::now();
        let game_dir = self
            .backups_dir
            .join(backup::folder_name(&game.name, game.id));
        let (path, snapshot) = backup::create(save_dir, &game_dir, &folder_stamp(created_at))?;
        let mut backup = Backup {
            id: 0,
            game_id: game.id,
            created_at,
            kind,
            path,
            source_dir: save_dir.to_path_buf(),
            size_bytes: snapshot.size(),
            file_count: snapshot.file_count(),
            fingerprint: snapshot.fingerprint(),
        };
        backup.id = self.db.insert_backup(&backup).map_err(|e| e.to_string())?;
        Ok(backup)
    }

    fn prune(&self, game_id: i64) -> Result<(), String> {
        let backups = self.backups_of(game_id)?;
        let automatic = backups.iter().filter(|b| b.kind == BackupKind::Auto);
        for old in automatic.skip(KEPT_AUTO_BACKUPS) {
            self.remove(old)?;
        }
        Ok(())
    }

    fn restore(&self, game_id: i64, backup_id: i64) -> Result<Outcome, String> {
        let game = self.game(game_id)?;
        let backup = self.find(backup_id)?;
        let name = &game.name;
        let save_dir = game
            .save_dir
            .as_deref()
            .ok_or("Önce oyunun kayıt klasörünü seçin.")?;
        if !monitor::running_now(&[Matcher::new(&game)]).is_empty() {
            return Err(format!(
                "{name} çalışıyor. Geri yüklemek için önce oyunu kapatın."
            ));
        }

        // Eksik bir yedek, sağlam kaydın yerine geçmemeli.
        let is_intact = |path: &PathBuf| {
            Snapshot::read(path).ok().flatten().is_some_and(|snapshot| {
                snapshot.file_count() == backup.file_count && snapshot.size() == backup.size_bytes
            })
        };
        let places = [Some(backup.path.clone()), self.copy_path(&backup)];
        let Some(source) = places.into_iter().flatten().find(is_intact) else {
            return Err(format!(
                "Geri yüklenmedi: {} klasöründeki yedek eksik ya da değiştirilmiş.",
                backup.path.display()
            ));
        };

        let current = Snapshot::read(save_dir)
            .map_err(|e| format!("Geri yüklenmedi, kayıtlara dokunulmadı. {e}."))?;
        let safety = match current {
            Some(snapshot) if !snapshot.is_empty() => Some(
                self.take(&game, save_dir, BackupKind::PreRestore)
                    .map_err(|e| {
                        format!("Geri yüklenmedi, çünkü mevcut kayıtlar yedeklenemedi. {e}.")
                    })?,
            ),
            _ => None,
        };

        match (backup::restore(&source, save_dir), safety) {
            (Ok(()), _) => Ok(Outcome::Done(format!(
                "{name} kayıtları {} tarihine döndürüldü",
                format_date(backup.created_at)
            ))),
            (Err(error), None) => Err(format!("Geri yüklenemedi. {error}.")),
            (Err(error), Some(safety)) => match backup::restore(&safety.path, save_dir) {
                Ok(()) => Err(format!(
                    "Geri yüklenemedi, kayıtlar önceki hâlinde bırakıldı. {error}."
                )),
                Err(_) => Err(format!(
                    "Geri yükleme yarıda kaldı. Önceki kayıtlarınız şu klasörde duruyor: {}. {error}.",
                    safety.path.display()
                )),
            },
        }
    }

    /// Kullanıcının kopyalar için seçtiği klasör
    fn copy_dir(&self) -> Option<PathBuf> {
        let dir = self.db.setting(COPY_DIR).ok()??;
        Some(PathBuf::from(dir))
    }

    /// Yedeğin ikinci klasördeki yeri; orada henüz olmayabilir.
    fn copy_path(&self, backup: &Backup) -> Option<PathBuf> {
        let inner = backup.path.strip_prefix(&self.backups_dir).ok()?;
        Some(self.copy_dir()?.join(COPIES_FOLDER).join(inner))
    }

    /// Eksik olan en yeni yedeği kopyalar. İkinci klasör seçilmemişse `None` döner.
    fn copy_next(&self) -> Option<Copies> {
        let dir = self.copy_dir()?;
        let backups = self.db.backups().unwrap_or_default();
        let present = backups.iter().filter(|backup| backup.path.is_dir());
        let pairs: Vec<_> = present
            .filter_map(|backup| Some((&backup.path, self.copy_path(backup)?)))
            .collect();
        let mut state = Copies {
            total: pairs.len(),
            ..Copies::default()
        };
        // Seçilen klasör oluşturulmaz: disk takılı değilse yerine boş klasör açılırdı.
        if !dir.is_dir() {
            state.problem = Some(CopyProblem::Missing);
            return Some(state);
        }
        let missing: Vec<_> = pairs.iter().filter(|(_, copy)| !copy.is_dir()).collect();
        state.copied = pairs.len() - missing.len();
        if let Some((backup, copy)) = missing.first() {
            match backup::duplicate(backup, copy) {
                Ok(()) => state.copied += 1,
                Err(_) if !dir.is_dir() => state.problem = Some(CopyProblem::Missing),
                Err(error) => state.problem = Some(CopyProblem::Failed(error)),
            }
        }
        Some(state)
    }

    fn find(&self, backup_id: i64) -> Result<Backup, String> {
        let backups = self.db.backups().map_err(|e| e.to_string())?;
        backups
            .into_iter()
            .find(|backup| backup.id == backup_id)
            .ok_or_else(|| "Yedek bulunamadı.".to_owned())
    }

    fn delete(&self, backup_id: i64) -> Result<Outcome, String> {
        self.remove(&self.find(backup_id)?)?;
        Ok(Outcome::Done("Yedek silindi".to_owned()))
    }

    fn remove(&self, backup: &Backup) -> Result<(), String> {
        // Ulaşılamayan ya da silinemeyen ikinci kopya, silmeyi engellemez.
        if let Some(copy) = self.copy_path(backup).filter(|copy| copy.is_dir()) {
            let _ = std::fs::remove_dir_all(copy);
        }
        // Veritabanı bozulsa bile yedek klasörünün dışında bir şey silinmez.
        if backup.path.starts_with(&self.backups_dir) && backup.path.exists() {
            std::fs::remove_dir_all(&backup.path)
                .map_err(|e| format!("Yedek silinemedi: {} ({e})", backup.path.display()))?;
        }
        self.db.delete_backup(backup.id).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ManualGame;
    use std::fs;

    struct Setup {
        _temp: tempfile::TempDir,
        saves: PathBuf,
        store: Store,
        game: i64,
    }

    fn setup() -> Setup {
        let temp = tempfile::tempdir().unwrap();
        let db = Db::open(&temp.path().join("test.db")).unwrap();
        let game = db
            .add_manual(&ManualGame {
                name: "Hades".into(),
                exe_path: temp.path().join("oyun/hades.exe"),
                ..ManualGame::default()
            })
            .unwrap();
        let saves = temp.path().join("kayit");
        fs::create_dir(&saves).unwrap();
        db.set_save_dir(game, Some(&saves)).unwrap();
        let store = Store {
            db,
            backups_dir: temp.path().join("yedekler"),
        };
        Setup {
            _temp: temp,
            saves,
            store,
            game,
        }
    }

    impl Setup {
        fn save(&self, text: &str) {
            fs::write(self.saves.join("a.sav"), text).unwrap();
        }
        fn saved(&self) -> String {
            fs::read_to_string(self.saves.join("a.sav")).unwrap()
        }
        fn auto(&self) -> Outcome {
            self.store.backup(self.game, BackupKind::Auto).unwrap()
        }
        fn backups(&self) -> Vec<Backup> {
            self.store.backups_of(self.game).unwrap()
        }
    }

    #[test]
    fn automatic_backups_skip_unchanged_saves_and_are_limited() {
        let s = setup();
        assert!(matches!(s.auto(), Outcome::Quiet)); // boş klasör
        assert!(s.store.backup(s.game, BackupKind::Manual).is_err());
        s.save("elle");
        s.store.backup(s.game, BackupKind::Manual).unwrap();
        assert!(matches!(s.auto(), Outcome::Quiet));
        for n in 0..KEPT_AUTO_BACKUPS + 2 {
            s.save(&"x".repeat(n + 10));
            assert!(matches!(s.auto(), Outcome::Done(_)));
        }
        let backups = s.backups();
        assert_eq!(backups.len(), KEPT_AUTO_BACKUPS + 1);
        assert_eq!(backups.last().unwrap().kind, BackupKind::Manual);
        assert!(backups.iter().all(|b| b.path.is_dir()));
        let folders = fs::read_dir(backups[0].path.parent().unwrap())
            .unwrap()
            .count();
        assert_eq!(folders, backups.len());
    }

    #[test]
    fn restore_first_backs_up_the_current_save() {
        let s = setup();
        s.save("eski");
        s.auto();
        let old = s.backups()[0].clone();
        s.save("yeni ilerleme");
        s.store.restore(s.game, old.id).unwrap();
        assert_eq!(s.saved(), "eski");

        let safety = s.backups()[0].clone();
        assert_eq!(safety.kind, BackupKind::PreRestore);
        s.store.restore(s.game, safety.id).unwrap();
        assert_eq!(s.saved(), "yeni ilerleme");
    }

    #[test]
    fn damaged_backup_never_replaces_the_save() {
        let s = setup();
        s.save("sağlam");
        s.auto();
        let backup = s.backups()[0].clone();
        fs::remove_file(backup.path.join("a.sav")).unwrap();
        assert!(s.store.restore(s.game, backup.id).is_err());
        assert_eq!(s.saved(), "sağlam");
        assert_eq!(s.backups().len(), 1);

        s.store.delete(backup.id).unwrap();
        assert!(s.backups().is_empty() && !backup.path.exists());
    }

    #[test]
    fn second_copies_catch_up_and_rescue_a_lost_backup() {
        let s = setup();
        assert_eq!(s.store.copy_next(), None);
        s.save("bir");
        s.auto();
        s.save("iki, daha uzun");
        s.auto();
        let usb = s.saves.with_file_name("usb");
        let dir = usb.to_string_lossy();
        s.store.db.set_setting(COPY_DIR, &dir).unwrap();
        let state = s.store.copy_next().unwrap();
        assert_eq!((state.copied, state.total), (0, 2));
        assert_eq!(state.problem, Some(CopyProblem::Missing));
        assert!(!usb.exists());

        fs::create_dir(&usb).unwrap();
        for copied in [1, 2, 2] {
            let state = s.store.copy_next().unwrap();
            assert_eq!((state.copied, state.problem), (copied, None));
        }
        let old = s.backups()[1].clone();
        let copy = s.store.copy_path(&old).unwrap();
        assert!(copy.starts_with(usb.join(COPIES_FOLDER)));
        assert_eq!(fs::read_to_string(copy.join("a.sav")).unwrap(), "bir");

        // Asıl yedek kaybolursa kopyadan dönülür.
        fs::remove_dir_all(&old.path).unwrap();
        s.store.restore(s.game, old.id).unwrap();
        assert_eq!(s.saved(), "bir");

        s.store.delete(old.id).unwrap();
        assert!(!copy.exists());
        // Oyunun klasörü ve diğer kopyalar durur.
        assert_eq!(fs::read_dir(copy.parent().unwrap()).unwrap().count(), 1);
    }

    /// Dosya okunabilir ama yazılamaz biçimde başka program tarafından açık.
    #[cfg(windows)]
    fn make_unwritable(file: &Path) -> impl Drop + use<> {
        use std::os::windows::fs::OpenOptionsExt;
        struct Lock(#[allow(dead_code)] fs::File);
        impl Drop for Lock {
            fn drop(&mut self) {}
        }
        fs::write(file, "yeni b, daha uzun").unwrap();
        let mut options = fs::OpenOptions::new();
        Lock(options.read(true).share_mode(1).open(file).unwrap())
    }

    /// Linux çalışmakta olan bir programın dosyasına yazdırmaz.
    #[cfg(target_os = "linux")]
    fn make_unwritable(file: &Path) -> impl Drop + use<> {
        struct Running(std::process::Child);
        impl Drop for Running {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        fs::copy("/bin/sleep", file).unwrap();
        let mut program = std::process::Command::new(file);
        Running(program.arg("60").spawn().unwrap())
    }

    #[test]
    fn failed_restore_puts_the_current_save_back() {
        let s = setup();
        s.save("eski");
        fs::write(s.saves.join("b.sav"), "eski b").unwrap();
        s.auto();
        let old = s.backups()[0].clone();
        s.save("yeni ilerleme");
        let lock = make_unwritable(&s.saves.join("b.sav"));
        assert!(s.store.restore(s.game, old.id).is_err());
        drop(lock);
        assert_eq!(s.saved(), "yeni ilerleme");
        assert_eq!(s.backups()[0].kind, BackupKind::PreRestore);
    }
}
