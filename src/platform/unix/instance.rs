//! Uygulamanın tek kopya çalışmasını sağlar. İkinci kez açılırsa, tepside
//! çalışan ilk kopyanın penceresi öne gelir.
//!
//! Çalışan kopya bir dosyayı kilitli tutar; kilit, program çökse bile sistem
//! tarafından bırakılır. Pencereyi açma isteği yerel bir soketten gelir.

use std::fs::{self, File, TryLockError};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::folders;

const LOCK: &str = "oyunmerkezi.kilit";
const SOCKET: &str = "oyunmerkezi.sock";

pub struct Instance {
    requests: Option<UnixListener>,
    lock: Option<File>,
}

/// Başka bir kopya çalışıyorsa `None` döner; `show_running` ise o kopyanın
/// penceresi açtırılır. Çalışan kopyanın kapanması en çok `wait` kadar beklenir.
pub fn acquire(show_running: bool, wait: Duration) -> Option<Instance> {
    // Kilit konulacak yer yoksa program yine de açılmalı.
    let without_lock = Some(Instance {
        requests: None,
        lock: None,
    });
    match runtime_dir() {
        Some(dir) => acquire_in(&dir, show_running, wait),
        None => without_lock,
    }
}

fn runtime_dir() -> Option<PathBuf> {
    let session = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    session.filter(|dir| dir.is_dir()).or_else(|| {
        let dir = folders::data_dir()?;
        fs::create_dir_all(&dir).ok()?;
        Some(dir)
    })
}

fn acquire_in(dir: &Path, show_running: bool, wait: Duration) -> Option<Instance> {
    let socket = dir.join(SOCKET);
    let Ok(lock) = File::create(dir.join(LOCK)) else {
        return Some(Instance {
            requests: None,
            lock: None,
        });
    };
    let deadline = Instant::now() + wait;
    while let Err(TryLockError::WouldBlock) = lock.try_lock() {
        if Instant::now() >= deadline {
            if show_running {
                let _ = UnixStream::connect(&socket);
            }
            return None;
        }
        thread::sleep(Duration::from_millis(100));
    }
    // Çöken bir kopyadan kalmış olabilir.
    let _ = fs::remove_file(&socket);
    Some(Instance {
        requests: UnixListener::bind(&socket).ok(),
        lock: Some(lock),
    })
}

impl Instance {
    pub fn on_show_request(self, show: impl Fn() + Send + 'static) {
        let Self { requests, lock } = self;
        thread::spawn(move || {
            // Kilit, program kapanana kadar bu iş parçacığında durur.
            let _lock = lock;
            for _ in requests.iter().flat_map(UnixListener::incoming).flatten() {
                show();
            }
            loop {
                thread::park();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn second_copy_wakes_the_first() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(SOCKET), "eski").unwrap();
        let first = acquire_in(dir.path(), true, Duration::ZERO).unwrap();
        let (sender, shown) = channel();
        first.on_show_request(move || sender.send(()).unwrap());

        assert!(acquire_in(dir.path(), false, Duration::ZERO).is_none());
        assert!(shown.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(acquire_in(dir.path(), true, Duration::ZERO).is_none());
        shown.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn waits_for_the_old_copy_to_close() {
        let dir = tempfile::tempdir().unwrap();
        let old = acquire_in(dir.path(), true, Duration::ZERO).unwrap();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(old);
        });
        assert!(acquire_in(dir.path(), false, Duration::from_secs(10)).is_some());
    }
}
