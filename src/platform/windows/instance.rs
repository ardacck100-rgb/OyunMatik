//! Uygulamanın tek kopya çalışmasını sağlar. İkinci kez açılırsa, tepside
//! çalışan ilk kopyanın penceresi öne gelir.

use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows_sys::core::w;

/// İlk kopyanın tuttuğu tanıtıcılar; süreç bitince Windows tarafından kapatılır.
pub struct Instance {
    show_request: HANDLE,
}

/// Başka bir kopya çalışıyorsa `None` döner; `show_running` ise o kopyanın
/// penceresi açtırılır. Çalışan kopyanın kapanması en çok `wait` kadar beklenir.
pub fn acquire(show_running: bool, wait: Duration) -> Option<Instance> {
    // SAFETY: Adlar sabit ve NUL ile biter; tanıtıcılar süreç boyunca açık kalır.
    unsafe {
        let show_request = CreateEventW(ptr::null(), 0, 0, w!("Local\\OyunMerkezi.Goster"));
        let deadline = Instant::now() + wait;
        loop {
            let mutex = CreateMutexW(ptr::null(), 0, w!("Local\\OyunMerkezi.TekKopya"));
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(Instance { show_request });
            }
            // Açık kalan tanıtıcı, öbür kopya kapansa da adı dolu tutardı.
            CloseHandle(mutex);
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if show_running {
            AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(show_request);
        }
        None
    }
}

impl Instance {
    pub fn on_show_request(self, show: impl Fn() + Send + 'static) {
        let event = self.show_request as usize;
        if event == 0 {
            return;
        }
        thread::spawn(move || {
            // SAFETY: Olay tanıtıcısı süreç boyunca geçerlidir.
            while unsafe { WaitForSingleObject(event as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
                show();
            }
        });
    }
}
