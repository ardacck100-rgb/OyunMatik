//! SQLite veritabanı: şema ve oyun kayıtları.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};

use crate::journal::{Journal, Note, Screenshot, Session, StorePlaytime};
use crate::money::Money;
use crate::scan::SourceScan;
use crate::shops::{Catalog, Deal, GamePrices};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Steam,
    Epic,
    Gog,
    Ubisoft,
    Ea,
    Riot,
    Manual,
}

impl Source {
    pub const ALL: [Self; 7] = [
        Self::Steam,
        Self::Epic,
        Self::Gog,
        Self::Ubisoft,
        Self::Ea,
        Self::Riot,
        Self::Manual,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Epic => "epic",
            Self::Gog => "gog",
            Self::Ubisoft => "ubisoft",
            Self::Ea => "ea",
            Self::Riot => "riot",
            Self::Manual => "manual",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "steam" => Self::Steam,
            "epic" => Self::Epic,
            "gog" => Self::Gog,
            "ubisoft" => Self::Ubisoft,
            "ea" => Self::Ea,
            "riot" => Self::Riot,
            _ => Self::Manual,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::Gog => "GOG",
            Self::Ubisoft => "Ubisoft Connect",
            Self::Ea => "EA app",
            Self::Riot => "Riot Games",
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
    /// Kullanıcının seçtiği, yoksa mağazanın, o da yoksa indirilen kapak.
    pub cover: Option<PathBuf>,
    pub custom_cover: Option<PathBuf>,
    pub fetched_cover: Option<PathBuf>,
    pub installed: bool,
    pub hidden: bool,
    /// Yedeklenecek kayıt klasörü; seçilmediyse yedek alınmaz.
    pub save_dir: Option<PathBuf>,
}

impl Game {
    /// Elle eklenen oyunun, başlatılan dosyadan ayrı seçilmiş klasörü.
    pub fn separate_dir(&self) -> Option<&Path> {
        let launcher_dir = self.exe_path.as_deref().and_then(Path::parent);
        let separate = self.source == Source::Manual
            && !self.install_dir.as_os_str().is_empty()
            && launcher_dir != Some(&self.install_dir);
        separate.then_some(&self.install_dir)
    }

    /// Başlatılan dosya oyunun değil, mağazanın bütün oyunları için ortak mı?
    pub fn starts_in_client(&self) -> bool {
        self.source == Source::Riot
    }

    /// Steam oyununun numarası
    pub fn steam_app(&self) -> Option<&str> {
        let uri = self.launch_uri.as_deref()?;
        uri.strip_prefix("steam://rungameid/")
    }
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

/// Hiç kapağı olmayan, kapağı indirilecek oyun.
#[derive(Debug)]
pub struct MissingCover {
    pub id: i64,
    pub source: Source,
    pub source_id: String,
    pub name: String,
    pub cover_url: Option<String>,
}

/// Kapağı bulunamayan oyun için yeniden aramadan önceki bekleme.
const COVER_RETRY_SECONDS: i64 = 7 * 24 * 3600;

/// İstek listesindeki oyun ve son bilinen fiyatları.
#[derive(Debug, Clone)]
pub struct Wish {
    pub id: i64,
    pub catalog: Catalog,
    /// Oyunun fiyat kaynağındaki kimliği
    pub catalog_id: String,
    pub title: String,
    pub target: Option<Money>,
    /// Bildirimi en son gönderilen fiyat (kuruş).
    pub notified: Option<i64>,
    pub history_low: Option<Money>,
    /// Fiyatlar hiç alınmadıysa boş.
    pub checked_at: Option<i64>,
    /// Sırası `GamePrices::deals` ile aynıdır.
    pub deals: Vec<Deal>,
}

/// Elle eklenen oyunun kullanıcı tarafından girilen bilgileri.
#[derive(Debug, Clone, Default)]
pub struct ManualGame {
    pub name: String,
    pub exe_path: PathBuf,
    pub launch_args: String,
    /// Oyun, başlatılan dosyadan ayrı bir klasördeyse o klasör.
    pub game_dir: Option<PathBuf>,
}

impl ManualGame {
    fn install_dir(&self) -> &Path {
        let launcher_dir = self.exe_path.parent().unwrap_or(Path::new(""));
        self.game_dir.as_deref().unwrap_or(launcher_dir)
    }

    /// Aynı oyunun iki kez eklenmesini önler. Ortak launcher kullanan oyunlar
    /// klasörleriyle ayırt edilir.
    fn source_id(&self) -> String {
        let exe = path_text(&self.exe_path).to_lowercase();
        match &self.game_dir {
            Some(dir) => format!("{exe}|{}", path_text(dir).to_lowercase()),
            None => exe,
        }
    }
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
    "
    CREATE TABLE wishlist (
        id              INTEGER PRIMARY KEY,
        itad_id         TEXT NOT NULL UNIQUE,
        title           TEXT NOT NULL,
        -- Tutarlar kuruş/sent cinsindendir
        target_cents    INTEGER,
        target_currency TEXT,
        -- Bildirimi en son gönderilen fiyat
        notified_cents  INTEGER,
        low_cents       INTEGER,
        low_currency    TEXT,
        checked_at      INTEGER,
        added_at        INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE deals (
        id            INTEGER PRIMARY KEY,
        wish_id       INTEGER NOT NULL REFERENCES wishlist (id) ON DELETE CASCADE,
        shop          TEXT NOT NULL,
        cents         INTEGER NOT NULL,
        regular_cents INTEGER NOT NULL,
        currency      TEXT NOT NULL,
        cut           INTEGER NOT NULL,
        voucher       TEXT,
        url           TEXT NOT NULL
    ) STRICT;
    CREATE INDEX deals_by_wish ON deals (wish_id);
",
    "
    -- Mağazanın verdiği kapak adresi ve internetten indirilen kapak
    ALTER TABLE games ADD COLUMN cover_url TEXT;
    ALTER TABLE games ADD COLUMN fetched_cover TEXT;
    ALTER TABLE games ADD COLUMN cover_tried_at INTEGER;
",
    "
    CREATE TABLE play_sessions (
        id         INTEGER PRIMARY KEY,
        game_id    INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
        started_at INTEGER NOT NULL,
        ended_at   INTEGER NOT NULL,
        seconds    INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX play_sessions_by_game ON play_sessions (game_id);
    CREATE TABLE notes (
        id         INTEGER PRIMARY KEY,
        game_id    INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
        written_at INTEGER NOT NULL,
        text       TEXT NOT NULL
    ) STRICT;
    CREATE INDEX notes_by_game ON notes (game_id);
    CREATE TABLE screenshots (
        id       INTEGER PRIMARY KEY,
        game_id  INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
        taken_at INTEGER NOT NULL,
        path     TEXT NOT NULL
    ) STRICT;
    CREATE INDEX screenshots_by_game ON screenshots (game_id);
",
    "
    -- Yeni mağazalar eklenebilsin diye source sütunundaki kısıt kalkar. SQLite
    -- kısıtı değiştiremez; tablo yeniden oluşturulur.
    CREATE TABLE games_new (
        id              INTEGER PRIMARY KEY,
        source          TEXT NOT NULL,
        -- Mağazadaki kimlik ya da elle eklenende küçük harfli dosya yolu
        source_id       TEXT NOT NULL,
        name            TEXT NOT NULL,
        install_dir     TEXT NOT NULL,
        exe_path        TEXT,
        launch_args     TEXT NOT NULL DEFAULT '',
        launch_uri      TEXT,
        size_bytes      INTEGER,
        store_cover     TEXT,
        custom_cover    TEXT,
        installed       INTEGER NOT NULL DEFAULT 1,
        hidden          INTEGER NOT NULL DEFAULT 0,
        added_at        INTEGER NOT NULL,
        save_dir        TEXT,
        -- Mağazanın verdiği kapak adresi ve internetten indirilen kapak
        cover_url       TEXT,
        fetched_cover   TEXT,
        cover_tried_at  INTEGER,
        -- Mağazanın saydığı toplam süre ve son oynama zamanı
        store_seconds   INTEGER,
        store_played_at INTEGER,
        UNIQUE (source, source_id)
    ) STRICT;
    INSERT INTO games_new (
        id, source, source_id, name, install_dir, exe_path, launch_args, launch_uri,
        size_bytes, store_cover, custom_cover, installed, hidden, added_at, save_dir,
        cover_url, fetched_cover, cover_tried_at
    ) SELECT
        id, source, source_id, name, install_dir, exe_path, launch_args, launch_uri,
        size_bytes, store_cover, custom_cover, installed, hidden, added_at, save_dir,
        cover_url, fetched_cover, cover_tried_at
    FROM games;
    DROP TABLE games;
    ALTER TABLE games_new RENAME TO games;

    -- Fiyatın sorulduğu yer ve oyunun oradaki kimliği
    ALTER TABLE wishlist RENAME COLUMN itad_id TO catalog_id;
    ALTER TABLE wishlist ADD COLUMN catalog TEXT NOT NULL DEFAULT 'itad';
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
        // Şema değişirken kapalı olmalı: yeniden oluşturulan tablonun eskisi
        // silinince ona bağlı yedek ve günlük kayıtları da silinirdi.
        conn.pragma_update(None, "foreign_keys", false)?;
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
        conn.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn memory() -> Self {
        Self::with_connection(Connection::open_in_memory().unwrap()).unwrap()
    }

    pub fn games(&self) -> Result<Vec<Game>> {
        let mut statement = self.conn.prepare(
            "SELECT id, source, name, install_dir, exe_path, launch_args, launch_uri,
                    size_bytes, store_cover, custom_cover, installed, hidden, save_dir,
                    fetched_cover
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
                if !matches!(scan.source, Source::Steam | Source::Epic)
                    && !before.contains(&game.source_id)
                    && already_added_by_hand(&tx, &game.install_dir)?
                {
                    continue;
                }
                tx.execute(
                    "INSERT INTO games (source, source_id, name, install_dir, exe_path,
                                        launch_uri, size_bytes, store_cover, added_at,
                                        cover_url, launch_args)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT (source, source_id) DO UPDATE SET
                        name = excluded.name, install_dir = excluded.install_dir,
                        exe_path = excluded.exe_path, launch_uri = excluded.launch_uri,
                        size_bytes = excluded.size_bytes, store_cover = excluded.store_cover,
                        cover_url = excluded.cover_url, launch_args = excluded.launch_args,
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
                        game.cover_url,
                        game.launch_args,
                    ],
                )?;
                if !before.contains(&game.source_id) {
                    summary.added += 1;
                }
            }
            for time in &scan.times {
                tx.execute(
                    "UPDATE games SET store_seconds = ?3, store_played_at = ?4
                     WHERE source = ?1 AND source_id = ?2",
                    params![source, time.source_id, time.seconds, time.last_played],
                )?;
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
                    game.source_id(),
                    game.name,
                    path_text(game.install_dir()),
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
                                  launch_args = ?6,
                                  -- Adı değişen oyunun kapağı yeniden aranır
                                  fetched_cover = iif(name = ?3, fetched_cover, NULL),
                                  cover_tried_at = iif(name = ?3, cover_tried_at, NULL)
                 WHERE id = ?1 AND source = 'manual'",
                params![
                    id,
                    game.source_id(),
                    game.name,
                    path_text(game.install_dir()),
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

    pub fn sessions(&self) -> Result<Vec<Session>> {
        let sessions = self
            .conn
            .prepare(
                "SELECT id, game_id, started_at, ended_at, seconds FROM play_sessions
                 ORDER BY started_at DESC, id DESC",
            )?
            .query_map([], |row| {
                Ok(Session {
                    id: row.get(0)?,
                    game_id: row.get(1)?,
                    started_at: row.get(2)?,
                    ended_at: row.get(3)?,
                    seconds: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(sessions)
    }

    pub fn journal(&self) -> Result<Journal> {
        let notes = self
            .conn
            .prepare(
                "SELECT id, game_id, written_at, text FROM notes
                 ORDER BY written_at DESC, id DESC",
            )?
            .query_map([], |row| {
                Ok(Note {
                    id: row.get(0)?,
                    game_id: row.get(1)?,
                    written_at: row.get(2)?,
                    text: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let screenshots = self
            .conn
            .prepare(
                "SELECT id, game_id, taken_at, path FROM screenshots
                 ORDER BY taken_at DESC, id DESC",
            )?
            .query_map([], |row| {
                Ok(Screenshot {
                    id: row.get(0)?,
                    game_id: row.get(1)?,
                    taken_at: row.get(2)?,
                    path: row.get::<_, String>(3)?.into(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let store_times = self
            .conn
            .prepare(
                "SELECT id, store_seconds, store_played_at FROM games
                 WHERE store_seconds IS NOT NULL",
            )?
            .query_map([], |row| {
                let time = StorePlaytime {
                    seconds: row.get(1)?,
                    last_played: row.get(2)?,
                };
                Ok((row.get(0)?, time))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Journal::new(self.sessions()?, notes, screenshots).with_store_times(store_times))
    }

    pub fn add_session(
        &self,
        game_id: i64,
        started_at: i64,
        ended_at: i64,
        seconds: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO play_sessions (game_id, started_at, ended_at, seconds)
             VALUES (?1, ?2, ?3, ?4)",
            [game_id, started_at, ended_at, seconds],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn extend_session(&self, id: i64, ended_at: i64, seconds: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE play_sessions SET ended_at = ?2, seconds = ?3 WHERE id = ?1",
            [id, ended_at, seconds],
        )?;
        Ok(())
    }

    pub fn delete_session(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM play_sessions WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn add_note(&self, game_id: i64, text: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO notes (game_id, written_at, text) VALUES (?1, ?2, ?3)",
            params![game_id, now(), text],
        )?;
        Ok(())
    }

    /// Notun yazıldığı tarih değişmez.
    pub fn edit_note(&self, id: i64, text: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE notes SET text = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        Ok(())
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn add_screenshot(&self, game_id: i64, taken_at: i64, path: &Path) -> Result<()> {
        self.conn.execute(
            "INSERT INTO screenshots (game_id, taken_at, path) VALUES (?1, ?2, ?3)",
            params![game_id, taken_at, path_text(path)],
        )?;
        Ok(())
    }

    pub fn delete_screenshot(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM screenshots WHERE id = ?1", [id])?;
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

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        let value = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn wishes(&self) -> Result<Vec<Wish>> {
        let money = |cents: Option<i64>, currency: Option<String>| {
            Some(Money {
                cents: cents?,
                currency: currency?,
            })
        };
        let mut wishes = self
            .conn
            .prepare(
                "SELECT id, catalog_id, title, target_cents, target_currency, notified_cents,
                        low_cents, low_currency, checked_at, catalog
                 FROM wishlist ORDER BY id",
            )?
            .query_map([], |row| {
                Ok(Wish {
                    id: row.get(0)?,
                    catalog: Catalog::from_key(&row.get::<_, String>(9)?),
                    catalog_id: row.get(1)?,
                    title: row.get(2)?,
                    target: money(row.get(3)?, row.get(4)?),
                    notified: row.get(5)?,
                    history_low: money(row.get(6)?, row.get(7)?),
                    checked_at: row.get(8)?,
                    deals: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut deals = self.conn.prepare(
            "SELECT shop, cents, regular_cents, currency, cut, voucher, url
             FROM deals WHERE wish_id = ?1 ORDER BY id",
        )?;
        for wish in &mut wishes {
            wish.deals = deals
                .query_map([wish.id], |row| {
                    let currency: String = row.get(3)?;
                    Ok(Deal {
                        shop: row.get(0)?,
                        price: Money::new(row.get(1)?, &currency),
                        regular: Money::new(row.get(2)?, &currency),
                        cut: row.get(4)?,
                        voucher: row.get(5)?,
                        url: row.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(wishes)
    }

    /// Oyun zaten listedeyse var olan kaydın kimliğini döndürür.
    pub fn add_wish(&self, catalog: Catalog, id: &str, title: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO wishlist (catalog, catalog_id, title, added_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (catalog_id) DO NOTHING",
            params![catalog.key(), id, title, now()],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM wishlist WHERE catalog_id = ?1",
            [id],
            |row| row.get(0),
        )?)
    }

    pub fn delete_wish(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM wishlist WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Hedefi değiştirir; yeni hedef için bildirim yeniden gönderilebilir.
    pub fn set_target(&self, id: i64, target: Option<&Money>) -> Result<()> {
        self.conn.execute(
            "UPDATE wishlist SET target_cents = ?2, target_currency = ?3, notified_cents = NULL
             WHERE id = ?1",
            params![id, target.map(|t| t.cents), target.map(|t| &t.currency)],
        )?;
        Ok(())
    }

    pub fn store_prices(&self, id: i64, prices: &GamePrices, notified: Option<i64>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let low = prices.history_low.as_ref();
        let updated = tx.execute(
            "UPDATE wishlist SET low_cents = ?2, low_currency = ?3, notified_cents = ?4,
                                 checked_at = ?5
             WHERE id = ?1",
            params![
                id,
                low.map(|l| l.cents),
                low.map(|l| &l.currency),
                notified,
                now()
            ],
        )?;
        if updated == 0 {
            return Ok(()); // Bu sırada listeden çıkarılmış.
        }
        tx.execute("DELETE FROM deals WHERE wish_id = ?1", [id])?;
        for deal in &prices.deals {
            tx.execute(
                "INSERT INTO deals (wish_id, shop, cents, regular_cents, currency, cut, voucher, url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    deal.shop,
                    deal.price.cents,
                    deal.regular.cents,
                    deal.price.currency,
                    deal.cut,
                    deal.voucher,
                    deal.url,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn missing_covers(&self) -> Result<Vec<MissingCover>> {
        let games = self
            .conn
            .prepare(
                "SELECT id, source, source_id, name, cover_url FROM games
                 WHERE custom_cover IS NULL AND store_cover IS NULL AND fetched_cover IS NULL
                   AND hidden = 0
                   AND (cover_tried_at IS NULL OR abs(?1 - cover_tried_at) >= ?2)
                 ORDER BY id",
            )?
            .query_map([now(), COVER_RETRY_SECONDS], |row| {
                Ok(MissingCover {
                    id: row.get(0)?,
                    source: Source::from_key(&row.get::<_, String>(1)?),
                    source_id: row.get(2)?,
                    name: row.get(3)?,
                    cover_url: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(games)
    }

    /// `None`: arandı ama bulunamadı.
    pub fn set_fetched_cover(&self, id: i64, cover: Option<&Path>) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET fetched_cover = ?2, cover_tried_at = ?3 WHERE id = ?1",
            params![id, cover.map(path_text), now()],
        )?;
        Ok(())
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
    let fetched_cover = path(13)?;
    Ok(Game {
        id: row.get(0)?,
        source,
        name: row.get(2)?,
        install_dir: path(3)?.unwrap_or_default(),
        launch_args: row.get(5)?,
        launch_uri: row.get(6)?,
        size_bytes: row.get::<_, Option<i64>>(7)?.map(|size| size as u64),
        cover: custom_cover.clone().or(path(8)?).or(fetched_cover.clone()),
        custom_cover,
        fetched_cover,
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

/// Oyunu kullanıcı, mağazası desteklenmeden önce elle eklemiş olabilir; yedekleri
/// ve günlüğü o kayıttadır. Aynı oyun rafta ikinci kez görünmez.
fn already_added_by_hand(conn: &Connection, install_dir: &Path) -> rusqlite::Result<bool> {
    let mut exes = conn.prepare("SELECT exe_path FROM games WHERE source = 'manual'")?;
    let exes = exes
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let lower = |path: &Path| PathBuf::from(path_text(path).to_lowercase());
    let dir = lower(install_dir);
    Ok(exes
        .iter()
        .any(|exe| lower(Path::new(exe)).starts_with(&dir)))
}

fn duplicate_as_already_added(error: rusqlite::Error) -> DbError {
    match error.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => DbError::AlreadyAdded,
        _ => DbError::Sql(error),
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{FoundGame, StoreTime};

    fn memory() -> Db {
        Db::memory()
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
                    launch_uri: Some(format!("steam://rungameid/{id}")),
                    size_bytes: Some(5),
                    ..FoundGame::default()
                })
                .collect(),
            times: vec![],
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
            game_dir: None,
        };
        let id = db.add_manual(&game).unwrap();
        game.exe_path = path_text(&exe).to_uppercase().into();
        assert!(matches!(db.add_manual(&game), Err(DbError::AlreadyAdded)));
        assert!(db.games().unwrap()[0].installed);
        assert_eq!(db.games().unwrap()[0].separate_dir(), None);

        // Aynı launcher'ı kullanan başka oyun eklenebilir.
        game.game_dir = Some("D:\\Oyun".into());
        let other = db.add_manual(&game).unwrap();
        assert!(matches!(db.add_manual(&game), Err(DbError::AlreadyAdded)));
        let games = db.games().unwrap();
        let added = games.iter().find(|game| game.id == other).unwrap();
        assert_eq!(added.separate_dir(), Some(Path::new("D:\\Oyun")));
        db.delete_manual(other).unwrap();

        game.game_dir = None;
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
    fn rebuilding_the_games_table_keeps_everything_linked_to_it() {
        let conn = Connection::open_in_memory().unwrap();
        for migration in &MIGRATIONS[..5] {
            conn.execute_batch(migration).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO games (id, source, source_id, name, install_dir, save_dir, hidden,
                                fetched_cover, added_at)
             VALUES (7, 'epic', 'abc', 'Hades', 'D:\\Hades', 'D:\\Kayıt', 1, 'k.png', 0);
             INSERT INTO backups (game_id, created_at, kind, path, source_dir, size_bytes,
                                  file_count, fingerprint)
             VALUES (7, 1, 'manual', 'y', 'D:\\Kayıt', 1, 1, 'x');
             INSERT INTO play_sessions (game_id, started_at, ended_at, seconds)
             VALUES (7, 100, 200, 100);
             INSERT INTO notes (game_id, written_at, text) VALUES (7, 150, 'not');
             INSERT INTO wishlist (itad_id, title, added_at) VALUES ('uuid', 'Portal', 0);
             PRAGMA user_version = 5;",
        )
        .unwrap();
        let db = Db::with_connection(conn).unwrap();
        let game = &db.games().unwrap()[0];
        assert_eq!((game.id, game.source, game.hidden), (7, Source::Epic, true));
        assert_eq!(game.save_dir.as_deref(), Some(Path::new("D:\\Kayıt")));
        assert_eq!(game.cover.as_deref(), Some(Path::new("k.png")));
        assert_eq!(db.backups().unwrap()[0].game_id, 7);
        assert_eq!(db.journal().unwrap().notes.len(), 1);
        assert_eq!(db.wishes().unwrap()[0].catalog, Catalog::Itad);

        // Bağlar hâlâ geçerli: olmayan oyuna kayıt eklenemez, silinen oyununki silinir.
        assert!(db.add_session(8, 0, 1, 1).is_err());
        db.conn.execute("DELETE FROM games", []).unwrap();
        assert!(db.backups().unwrap().is_empty() && db.sessions().unwrap().is_empty());
    }

    #[test]
    fn store_times_count_when_longer_than_recorded_ones() {
        let mut db = memory();
        let mut found = scan(&["1", "2"], true);
        let time = |id: &str, seconds| StoreTime {
            source_id: id.into(),
            seconds,
            last_played: Some(50),
        };
        found.times = vec![time("1", 7200), time("2", 60), time("yok", 60)];
        db.apply_scans(&[found]).unwrap();
        let games = db.games().unwrap();
        for game in &games {
            db.add_session(game.id, 100, 1000, 900).unwrap();
        }
        let journal = db.journal().unwrap();
        let total = |index: usize| journal.total(games[index].id).unwrap();
        assert_eq!((total(0).seconds, total(0).last_played), (7200, Some(1000)));
        assert!(total(0).from_store && !total(1).from_store);
        assert_eq!(total(1).seconds, 900);
        assert_eq!(journal.most_played(None)[0], (games[0].id, 7200));
    }

    #[test]
    fn games_added_by_hand_are_not_listed_twice() {
        let mut db = memory();
        let dir = PathBuf::from(if cfg!(windows) {
            "D:\\Witcher"
        } else {
            "/o/Witcher"
        });
        let manual = ManualGame {
            name: "Witcher".into(),
            exe_path: dir.join("bin").join("w.exe"),
            ..ManualGame::default()
        };
        let id = db.add_manual(&manual).unwrap();
        let mut found = scan(&["1"], true);
        found.source = Source::Gog;
        found.games[0].install_dir = path_text(&dir).to_uppercase().into();
        let found = [found];
        assert_eq!(db.apply_scans(&found).unwrap(), SyncSummary::default());
        db.delete_manual(id).unwrap();
        assert_eq!(db.apply_scans(&found).unwrap().added, 1);
        assert_eq!(db.games().unwrap()[0].source, Source::Gog);
    }

    #[test]
    fn journal_belongs_to_its_game() {
        let mut db = memory();
        db.apply_scans(&[scan(&["1"], true)]).unwrap();
        let steam = db.games().unwrap()[0].id;
        let manual = ManualGame {
            name: "Işık".into(),
            exe_path: "C:\\i.exe".into(),
            ..ManualGame::default()
        };
        let removed = db.add_manual(&manual).unwrap();
        for id in [steam, removed] {
            db.add_session(id, 100, 200, 100).unwrap();
            db.add_note(id, "ilk").unwrap();
            db.add_screenshot(id, 150, Path::new("g.png")).unwrap();
        }
        db.delete_manual(removed).unwrap();
        let journal = db.journal().unwrap();
        assert_eq!(journal.sessions.len(), 1);
        assert_eq!(journal.screenshots[0].path, Path::new("g.png"));
        let note = journal.notes[0].clone();
        db.edit_note(note.id, "son").unwrap();
        let edited = db.journal().unwrap().notes[0].clone();
        assert_eq!(
            (edited.written_at, edited.text.as_str()),
            (note.written_at, "son")
        );
        assert!(db.add_note(removed, "yok").is_err());

        db.delete_note(note.id).unwrap();
        db.delete_session(journal.sessions[0].id).unwrap();
        db.delete_screenshot(journal.screenshots[0].id).unwrap();
        assert!(db.journal().unwrap().days.is_empty());
    }

    #[test]
    fn fetches_covers_only_where_missing() {
        let mut db = memory();
        db.apply_scans(&[scan(&["1", "2"], true)]).unwrap();
        let missing = db.missing_covers().unwrap();
        assert_eq!(missing.len(), 2);
        db.set_fetched_cover(missing[0].id, Some(Path::new("i.png")))
            .unwrap();
        db.set_fetched_cover(missing[1].id, None).unwrap();
        assert!(db.missing_covers().unwrap().is_empty());

        let cover = |db: &Db| {
            let games = db.games().unwrap();
            let game = games.iter().find(|game| game.id == missing[0].id).unwrap();
            game.cover.clone().unwrap()
        };
        assert_eq!(cover(&db), Path::new("i.png"));
        db.set_custom_cover(missing[0].id, Some(Path::new("k.png")))
            .unwrap();
        assert_eq!(cover(&db), Path::new("k.png"));
    }

    #[test]
    fn wishlist_keeps_prices_and_targets() {
        let db = memory();
        let id = db.add_wish(Catalog::Steam, "1145360", "Hades").unwrap();
        assert_eq!(db.add_wish(Catalog::Steam, "1145360", "Hades").unwrap(), id);
        let price = Money::new(25_000, "TRY");
        let deal = Deal {
            shop: "Epic".into(),
            regular: Money::new(50_000, "TRY"),
            price: price.clone(),
            cut: 50,
            voucher: None,
            url: "https://x".into(),
        };
        let prices = GamePrices {
            history_low: Some(Money::new(499, "USD")),
            deals: vec![deal.clone()],
        };
        db.set_target(id, Some(&price)).unwrap();
        db.store_prices(id, &prices, Some(25_000)).unwrap();
        db.store_prices(id, &prices, Some(25_000)).unwrap();
        let wish = &db.wishes().unwrap()[0];
        assert_eq!(wish.catalog, Catalog::Steam);
        assert_eq!(wish.deals, [deal]);
        assert_eq!(wish.history_low, prices.history_low);
        assert_eq!(
            (wish.target.as_ref(), wish.notified),
            (Some(&price), Some(25_000))
        );

        db.set_target(id, None).unwrap();
        assert_eq!(db.wishes().unwrap()[0].notified, None);
        db.delete_wish(id).unwrap();
        db.store_prices(id, &prices, None).unwrap();
        assert!(db.wishes().unwrap().is_empty());
    }

    #[test]
    fn refuses_database_from_newer_version() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(Db::with_connection(conn), Err(DbError::TooNew)));
    }
}
