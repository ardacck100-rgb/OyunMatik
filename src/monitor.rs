//! Çalışan süreçlere bakarak oyunların açılıp kapandığını izler.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

use crate::db::{self, Db, Game, Source};
use crate::folders;
use crate::playtime::Recorder;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// Oyun bu kadar yoklamada görünmezse kapanmış sayılır. Açılış ekranından
/// asıl oyuna geçerken kısa süre hiçbir süreç görünmeyebilir.
const MISSES_UNTIL_CLOSED: u32 = 3;

/// Bir oyuna ait süreçleri tanıyan kural; bütün yollar küçük harflidir.
#[derive(Clone, Debug)]
pub struct Matcher {
    id: i64,
    exe: Option<String>,
    /// Sonu `\` ile biter. Bağlantı klasörleri için gerçek yol da eklenir.
    dirs: Vec<String>,
}

impl Matcher {
    pub fn new(game: &Game) -> Self {
        // Elle eklenen oyun Masaüstü gibi ortak bir klasördeyse oradaki diğer
        // programlar oyun sayılmasın; yalnızca seçilen dosyaya bakılır.
        let whole_dir = !game.install_dir.as_os_str().is_empty()
            && (game.source != Source::Manual || !folders::is_shared(&game.install_dir));
        let mut dirs = Vec::new();
        if whole_dir {
            dirs.push(dir_prefix(&game.install_dir));
            if let Ok(real) = game.install_dir.canonicalize() {
                let real = dir_prefix(&real);
                if !dirs.contains(&real) {
                    dirs.push(real);
                }
            }
        }
        Self {
            id: game.id,
            // Klasörü ayrıca seçilen oyunda açık kalan launcher oyun sayılmaz.
            exe: match game.separate_dir() {
                Some(_) => None,
                None => game.exe_path.as_deref().map(lower),
            },
            dirs,
        }
    }
}

fn lower(path: &Path) -> String {
    let text = path.to_string_lossy().to_lowercase();
    match text.strip_prefix("\\\\?\\unc\\") {
        Some(share) => format!("\\\\{share}"),
        None => text.trim_start_matches("\\\\?\\").to_owned(),
    }
}

fn dir_prefix(dir: &Path) -> String {
    format!("{}\\", lower(dir).trim_end_matches('\\'))
}

/// Süreçlerden çalışan oyunları çıkarır. Bir süreç birden çok oyuna uyuyorsa
/// en özel kural kazanır.
fn match_games(matchers: &[Matcher], processes: &[PathBuf]) -> HashSet<i64> {
    processes
        .iter()
        .filter_map(|process| {
            let process = lower(process);
            matchers
                .iter()
                .filter_map(|matcher| {
                    let exact = matcher.exe.as_deref() == Some(process.as_str());
                    let dir = matcher.dirs.iter().filter(|dir| process.starts_with(*dir));
                    let score = if exact {
                        Some(usize::MAX)
                    } else {
                        dir.map(String::len).max()
                    };
                    score.map(|score| (score, matcher.id))
                })
                .max()
                .map(|(_, id)| id)
        })
        .collect()
}

/// Şu anda çalışan oyunlar; bekleme payı olmadan, o anki durum.
pub fn running_now(matchers: &[Matcher]) -> HashSet<i64> {
    match_games(matchers, &process_paths())
}

fn process_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // SAFETY: Yapının boyutu belgelendiği gibi doldurulur, arabellek uzunluğu
    // doğru verilir ve açılan her tanıtıcı kapatılır.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return paths;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
            if !process.is_null() {
                let mut buffer = [0u16; 1024];
                let mut length = buffer.len() as u32;
                if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) != 0 {
                    paths.push(String::from_utf16_lossy(&buffer[..length as usize]).into());
                }
                CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    paths
}

/// Yoklamalar arasında hangi oyunların açık olduğunu tutar.
#[derive(Default)]
struct Tracker {
    /// Açık oyunlar ve kaç yoklamadır görünmedikleri.
    running: HashMap<i64, u32>,
}

impl Tracker {
    /// Bu yoklamada kapandığı anlaşılan oyunları döndürür.
    fn update(&mut self, seen: &HashSet<i64>) -> Vec<i64> {
        for id in seen {
            self.running.insert(*id, 0);
        }
        let mut closed = Vec::new();
        self.running.retain(|id, misses| {
            if !seen.contains(id) {
                *misses += 1;
            }
            let open = *misses < MISSES_UNTIL_CLOSED;
            if !open {
                closed.push(*id);
            }
            open
        });
        closed
    }

    fn ids(&self) -> HashSet<i64> {
        self.running.keys().copied().collect()
    }
}

/// Süreç izleyicisi. Arayüzden bağımsız çalışır; süreler pencere gizliyken de
/// kaydedilir.
pub struct Monitor {
    lists: Option<Sender<Vec<Matcher>>>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(db: Db, report: impl Fn(Change) + Send + 'static) -> Self {
        let (lists, incoming) = channel();
        let thread = thread::spawn(move || run(&incoming, Recorder::new(db), &report));
        Self {
            lists: Some(lists),
            thread: Some(thread),
        }
    }

    /// İzlenecek oyunları değiştirir.
    pub fn watch(&self, games: Vec<Matcher>) {
        if let Some(lists) = &self.lists {
            let _ = lists.send(games);
        }
    }

    /// Açık oyunların süresini yazıp izlemeyi bitirir.
    pub fn finish(&mut self) {
        self.lists = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub enum Change {
    /// Açık oyunların yeni listesi
    Running(HashSet<i64>),
    Closed(i64),
    /// Günlüğe oynama süresi yazıldı.
    TimeRecorded,
}

fn run(lists: &Receiver<Vec<Matcher>>, mut recorder: Recorder, report: &impl Fn(Change)) {
    let mut matchers = Vec::new();
    let mut tracker = Tracker::default();
    loop {
        match lists.recv_timeout(POLL_INTERVAL) {
            Ok(list) => {
                matchers = list;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let before = tracker.ids();
        let seen = running_now(&matchers);
        let closed = tracker.update(&seen);
        let after = tracker.ids();
        if recorder.update(&seen, &after, db::now()) {
            report(Change::TimeRecorded);
        }
        if before != after {
            report(Change::Running(after));
        }
        for id in closed {
            report(Change::Closed(id));
        }
    }
    recorder.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(id: i64, exe: Option<&str>, dir: &str) -> Matcher {
        Matcher {
            id,
            exe: exe.map(|exe| lower(Path::new(exe))),
            dirs: if dir.is_empty() {
                vec![]
            } else {
                vec![dir_prefix(Path::new(dir))]
            },
        }
    }

    #[test]
    fn matches_processes_to_the_most_specific_game() {
        let games = [
            matcher(1, None, "D:\\Oyunlar"),
            matcher(2, None, "D:\\Oyunlar\\Portal"),
            matcher(3, Some("C:\\Masaüstü\\IŞIK.exe"), ""),
        ];
        let running = |path: &str| match_games(&games, &[path.into()]);
        assert_eq!(
            running("d:\\oyunlar\\PORTAL\\bin\\portal.exe"),
            HashSet::from([2])
        );
        assert_eq!(
            running("D:\\Oyunlar\\Portal 2\\portal2.exe"),
            HashSet::from([1])
        );
        assert_eq!(running("C:\\Masaüstü\\IŞIK.exe"), HashSet::from([3]));
        assert!(running("C:\\Masaüstü\\başka.exe").is_empty());
    }

    #[test]
    fn finds_this_test_process() {
        let exe = std::env::current_exe().unwrap();
        let game = matcher(5, None, &exe.parent().unwrap().to_string_lossy());
        assert_eq!(running_now(&[game]), HashSet::from([5]));
    }

    #[test]
    fn short_gaps_do_not_count_as_closing() {
        let mut tracker = Tracker::default();
        let (on, off) = (HashSet::from([1]), HashSet::new());
        assert!(tracker.update(&on).is_empty());
        assert!(tracker.update(&off).is_empty());
        assert!(tracker.update(&off).is_empty());
        assert!(tracker.update(&on).is_empty());
        for _ in 1..MISSES_UNTIL_CLOSED {
            assert!(tracker.update(&off).is_empty());
        }
        assert_eq!(tracker.update(&off), [1]);
        assert!(tracker.update(&off).is_empty());
    }
}
