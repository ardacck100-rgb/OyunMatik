//! SQLite veritabanı: şema ve oyun kayıtları.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, Row, params};

use crate::scan::SourceScan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Steam,
    Epic,
    Manual,
}

impl Source {
    fn key(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Epic => "epic",
            Self::Manual => "manual",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "steam" => Self::Steam,
            "epic" => Self::Epic,
            _ => Self::Manual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::Manual => "Elle eklendi",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Game {
    pub id: i64,
    pub source: Source,
    pub name: String,
    pub install_dir: PathBuf,
    pub exe_path: Option<PathBuf>,
    pub launch_args: String,
    pub launch_uri: Option<String>,
    pub size_bytes: Option<u64>,
    /// Kullanıcının seçtiği kapak, yoksa mağazanın kapağı.
    pub cover: Option<PathBuf>,
    pub custom_cover: Option<PathBuf>,
    pub installed: bool,
    pub hidden: bool,
    /// Yedeklenecek kayıt klasörü; seçilmediyse yedek alınmaz.
    pub save_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupKind {
    Auto,
    Manual,
    PreRestore,
}

impl BackupKind {
    fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Manual => "manual",
            Self::PreRestore => "pre_restore",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "auto" => Self::Auto,
            "pre_restore" => Self::PreRestore,
            _ => Self::Manual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Oyun kapanınca",
            Self::Manual => "Elle alındı",
            Self::PreRestore => "Geri yüklemeden önce",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Backup {
    /// Kaydedilmemişse 0.
    pub id: i64,
    pub game_id: i64,
    pub created_at: i64,
    pub kind: BackupKind,
    pub path: PathBuf,
    /// Yedeğin alındığı kayıt klasörü.
    pub source_dir: PathBuf,
    pub size_bytes: u64,
    pub file_count: u64,
    pub fingerprint: String,
}

/// Elle eklenen oyunun kullanıcı tarafından girilen bilgileri.
#[derive(Debug, Clone, Default)]
pub struct ManualGame {
    pub name: String,
    pub exe_path: PathBuf,
    pub launch_args: String,
}

#[derive(Debug, Default, PartialEq, Clone, Copy)]
pub struct SyncSummary {
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug)]
pub enum DbError {
    /// Aynı dosya kütüphanede zaten var.
    AlreadyAdded,
    /// Veritabanı, uygulamanın daha yeni bir sürümüyle oluşturulmuş.
    TooNew,
    Sql(rusqlite::Error),
}

impl From<rusqlite::Error> for DbError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyAdded => write!(f, "Bu oyun dosyası kütüphanede zaten var."),
            Self::TooNew => write!(
                f,
                "Veritabanı, Oyun Merkezi'nin daha yeni bir sürümüne ait. Uygulamayı güncelleyin."
            ),
            Self::Sql(error) => write!(f, "Veritabanı hatası: {error}"),
        }
    }
}

type Result<T> = std::result::Result<T, DbError>;

/// Her öğe şemayı bir sürüm ilerletir; yayımlanmış bir öğe değiştirilmez,
/// yenisi sona eklenir.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE games (
        id           INTEGER PRIMARY KEY,
        source       TEXT NOT NULL CHECK (source IN ('steam', 'epic', 'manual')),
        -- Steam appid, Epic AppName ya da elle eklenende küçük harfli dosya yolu
        source_id    TEXT NOT NULL,
        name         TEXT NOT NULL,
        install_dir  TEXT NOT NULL,
        exe_path     TEXT,
        launch_args  TEXT NOT NULL DEFAULT '',
        launch_uri   TEXT,
        size_bytes   INTEGER,
        store_cover  TEXT,
        custom_cover TEXT,
        installed    INTEGER NOT NULL DEFAULT 1,
        hidden       INTEGER NOT NULL DEFAULT 0,
        added_at     INTEGER NOT NULL,
        UNIQUE (source, source_id)
    ) STRICT;
",
    "
    ALTER TABLE games ADD COLUMN save_dir TEXT;
    CREATE TABLE backups (
        id          INTEGER PRIMARY KEY,
        game_id     INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
        created_at  INTEGER NOT NULL,
        kind        TEXT NOT NULL CHECK (kind IN ('auto', 'manual', 'pre_restore')),
        path        TEXT NOT NULL,
        source_dir  TEXT NOT NULL,
        size_bytes  INTEGER NOT NULL,
        file_count  INTEGER NOT NULL,
        -- Dosya adı, boyutu ve tarihlerinin özeti; değişiklik olup olmadığını gösterir
        fingerprint TEXT NOT NULL
    ) STRICT;
    CREATE INDEX backups_by_game ON backups (game_id, created_at);
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
",
];

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::with_connection(conn)
    }

    fn with_connection(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let version = version as usize;
        if version > MIGRATIONS.len() {
            return Err(DbError::TooNew);
        }
        for migration in &MIGRATIONS[version..] {
            tx.execute_batch(migration)?;
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
        tx.commit()?;
        Ok(Self { conn })
    }

    pub fn games(&self) -> Result<Vec<Game>> {
        let mut statement = self.conn.prepare(
            "SELECT id, source, name, install_dir, exe_path, launch_args, launch_uri,
                    size_bytes, store_cover, custom_cover, installed, hidden, save_dir
             FROM games",
        )?;
        let games = statement
            .query_map([], read_game)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(games)
    }

    /// Tarama sonucunu kütüphaneye işler. Artık bulunmayan oyunlar silinmez,
    /// "kurulu değil" olarak işaretlenir; böylece bilgileri kaybolmaz.
    pub fn apply_scans(&mut self, scans: &[SourceScan]) -> Result<SyncSummary> {
        let mut summary = SyncSummary::default();
        let tx = self.conn.transaction()?;
        for scan in scans {
            let source = scan.source.key();
            let before = installed_ids(&tx, source)?;
            for game in &scan.games {
                tx.execute(
                    "INSERT INTO games (source, source_id, name, install_dir, exe_path,
                                        launch_uri, size_bytes, store_cover, added_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT (source, source_id) DO UPDATE SET
                        name = excluded.name, install_dir = excluded.install_dir,
                        exe_path = excluded.exe_path, launch_uri = excluded.launch_uri,
                        size_bytes = excluded.size_bytes, store_cover = excluded.store_cover,
                        installed = 1",
                    params![
                        source,
                        game.source_id,
                        game.name,
                        path_text(&game.install_dir),
                        game.exe_path.as_deref().map(path_text),
                        game.launch_uri,
                        game.size_bytes.map(|size| size as i64),
                        game.cover_path.as_deref().map(path_text),
                        now(),
                    ],
                )?;
                if !before.contains(&game.source_id) {
                    summary.added += 1;
                }
            }
            if scan.complete {
                for id in &before {
                    if !scan.games.iter().any(|game| &game.source_id == id) {
                        tx.execute(
                            "UPDATE games SET installed = 0 WHERE source = ?1 AND source_id = ?2",
                            params![source, id],
                        )?;
                        summary.removed += 1;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(summary)
    }

    pub fn add_manual(&self, game: &ManualGame) -> Result<i64> {
        self.conn
            .execute(
                "INSERT INTO games (source, source_id, name, install_dir, exe_path, launch_args, added_at)
                 VALUES ('manual', ?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    manual_id(&game.exe_path),
                    game.name,
                    parent_text(&game.exe_path),
                    path_text(&game.exe_path),
                    game.launch_args,
                    now(),
                ],
            )
            .map_err(duplicate_as_already_added)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_manual(&self, id: i64, game: &ManualGame) -> Result<()> {
        self.conn
            .execute(
                "UPDATE games SET source_id = ?2, name = ?3, install_dir = ?4, exe_path = ?5,
                                  launch_args = ?6
                 WHERE id = ?1 AND source = 'manual'",
                params![
                    id,
                    manual_id(&game.exe_path),
                    game.name,
                    parent_text(&game.exe_path),
                    path_text(&game.exe_path),
                    game.launch_args,
                ],
            )
            .map_err(duplicate_as_already_added)?;
        Ok(())
    }

    pub fn delete_manual(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM games WHERE id = ?1 AND source = 'manual'",
            [id],
        )?;
        Ok(())
    }

    pub fn set_hidden(&self, id: i64, hidden: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET hidden = ?2 WHERE id = ?1",
            params![id, hidden],
        )?;
        Ok(())
    }

    pub fn set_save_dir(&self, id: i64, dir: Option<&Path>) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET save_dir = ?2 WHERE id = ?1",
            params![id, dir.map(path_text)],
        )?;
        Ok(())
    }

    /// Bütün yedekler, yeniden eskiye.
    pub fn backups(&self) -> Result<Vec<Backup>> {
        let mut statement = self.conn.prepare(
            "SELECT id, game_id, created_at, kind, path, source_dir, size_bytes, file_count,
                    fingerprint
             FROM backups ORDER BY created_at DESC, id DESC",
        )?;
        let backups = statement
            .query_map([], |row| {
                Ok(Backup {
                    id: row.get(0)?,
                    game_id: row.get(1)?,
                    created_at: row.get(2)?,
                    kind: BackupKind::from_key(&row.get::<_, String>(3)?),
                    path: row.get::<_, String>(4)?.into(),
                    source_dir: row.get::<_, String>(5)?.into(),
                    size_bytes: row.get::<_, i64>(6)? as u64,
                    file_count: row.get::<_, i64>(7)? as u64,
                    fingerprint: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(backups)
    }

    pub fn insert_backup(&self, backup: &Backup) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO backups (game_id, created_at, kind, path, source_dir, size_bytes,
                                  file_count, fingerprint)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                backup.game_id,
                backup.created_at,
                backup.kind.key(),
                path_text(&backup.path),
                path_text(&backup.source_dir),
                backup.size_bytes as i64,
                backup.file_count as i64,
                backup.fingerprint,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn delete_backup(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM backups WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Ayar daha önce yazılmamışsa yazar ve `true` döner; bir kez gösterilecek
    /// ipuçları için kullanılır.
    pub fn mark_once(&self, key: &str) -> Result<bool> {
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO settings (key, value) VALUES (?1, '1')",
            [key],
        )?;
        Ok(inserted > 0)
    }

    pub fn set_custom_cover(&self, id: i64, cover: Option<&Path>) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET custom_cover = ?2 WHERE id = ?1",
            params![id, cover.map(path_text)],
        )?;
        Ok(())
    }
}

fn read_game(row: &Row<'_>) -> rusqlite::Result<Game> {
    let path = |index: usize| -> rusqlite::Result<Option<PathBuf>> {
        Ok(row.get::<_, Option<String>>(index)?.map(PathBuf::from))
    };
    let source = Source::from_key(&row.get::<_, String>(1)?);
    let exe_path = path(4)?;
    let custom_cover = path(9)?;
    Ok(Game {
        id: row.get(0)?,
        source,
        name: row.get(2)?,
        install_dir: path(3)?.unwrap_or_default(),
        launch_args: row.get(5)?,
        launch_uri: row.get(6)?,
        size_bytes: row.get::<_, Option<i64>>(7)?.map(|size| size as u64),
        cover: custom_cover.clone().or(path(8)?),
        custom_cover,
        // Elle eklenen oyunu tarayıcı izlemez; dosyası duruyor mu diye bakılır.
        installed: match source {
            Source::Manual => exe_path.as_deref().is_some_and(Path::is_file),
            _ => row.get(10)?,
        },
        hidden: row.get(11)?,
        save_dir: path(12)?,
        exe_path,
    })
}

fn installed_ids(conn: &Connection, source: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT source_id FROM games WHERE source = ?1 AND installed = 1")?
        .query_map([source], |row| row.get(0))?
        .collect()
}

fn duplicate_as_already_added(error: rusqlite::Error) -> DbError {
    match error.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => DbError::AlreadyAdded,
        _ => DbError::Sql(error),
    }
}

fn manual_id(exe: &Path) -> String {
    path_text(exe).to_lowercase()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn parent_text(path: &Path) -> String {
    path.parent().map(path_text).unwrap_or_default()
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::FoundGame;

    fn memory() -> Db {
        Db::with_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn scan(ids: &[&str], complete: bool) -> SourceScan {
        SourceScan {
            source: Source::Steam,
            launcher_found: true,
            games: ids
                .iter()
                .map(|id| FoundGame {
                    source_id: (*id).into(),
                    name: format!("Oyun {id}"),
                    install_dir: "D:\\Oyun".into(),
                    exe_path: None,
                    launch_uri: format!("steam://rungameid/{id}"),
                    size_bytes: Some(5),
                    cover_path: None,
                })
                .collect(),
            warnings: vec![],
            complete,
        }
    }

    #[test]
    fn rescan_keeps_user_choices_and_marks_missing_games() {
        let mut db = memory();
        assert_eq!(
            db.apply_scans(&[scan(&["1", "2"], true)]).unwrap(),
            SyncSummary {
                added: 2,
                removed: 0
            }
        );
        let first = db.games().unwrap()[0].id;
        db.set_hidden(first, true).unwrap();
        db.set_custom_cover(first, Some(Path::new("k.png")))
            .unwrap();

        // Eksik taramada hiçbir oyun kaldırılmış sayılmaz.
        assert_eq!(
            db.apply_scans(&[scan(&["2"], false)]).unwrap(),
            SyncSummary::default()
        );
        assert_eq!(
            db.apply_scans(&[scan(&["2"], true)]).unwrap(),
            SyncSummary {
                added: 0,
                removed: 1
            }
        );
        assert!(!db.games().unwrap()[0].installed);

        assert_eq!(
            db.apply_scans(&[scan(&["1", "2"], true)]).unwrap(),
            SyncSummary {
                added: 1,
                removed: 0
            }
        );
        let game = &db.games().unwrap()[0];
        assert!(game.id == first && game.installed && game.hidden);
        assert_eq!(game.cover.as_deref(), Some(Path::new("k.png")));
    }

    #[test]
    fn manual_games_are_unique_by_file() {
        let db = memory();
        let temp = tempfile::tempdir().unwrap();
        let exe = temp.path().join("Oyun.exe");
        std::fs::write(&exe, "").unwrap();
        let mut game = ManualGame {
            name: "Işık".into(),
            exe_path: exe.clone(),
            launch_args: "-w".into(),
        };
        let id = db.add_manual(&game).unwrap();
        game.exe_path = path_text(&exe).to_uppercase().into();
        assert!(matches!(db.add_manual(&game), Err(DbError::AlreadyAdded)));
        assert!(db.games().unwrap()[0].installed);

        game.exe_path = temp.path().join("yok.exe");
        db.update_manual(id, &game).unwrap();
        assert!(!db.games().unwrap()[0].installed);
        db.delete_manual(id).unwrap();
        assert!(db.games().unwrap().is_empty());
    }

    #[test]
    fn upgrades_library_from_first_version() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.execute_batch(
            "INSERT INTO games (source, source_id, name, install_dir, added_at)
             VALUES ('steam', '1', 'Hades', 'D:\\Hades', 0);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        let db = Db::with_connection(conn).unwrap();
        let id = db.games().unwrap()[0].id;
        db.set_save_dir(id, Some(Path::new("D:\\Kayıt"))).unwrap();
        assert_eq!(
            db.games().unwrap()[0].save_dir.as_deref(),
            Some(Path::new("D:\\Kayıt"))
        );
        assert!(db.mark_once("ipucu").unwrap());
        assert!(!db.mark_once("ipucu").unwrap());
    }

    #[test]
    fn refuses_database_from_newer_version() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(Db::with_connection(conn), Err(DbError::TooNew)));
    }
}
