//! Sistem tepsisi simgesi ve Windows bildirimleri.
//!
//! Simge, kendi iş parçacığında çalışan görünmez bir pencereye bağlıdır.

use std::cell::RefCell;
use std::ptr;
use std::sync::mpsc::channel;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MF_STRING, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow,
    SetMenuDefaultItem, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};
use windows_sys::core::w;

use crate::platform::TrayEvent;

const ICON_ID: u32 = 1;
/// winresource'un uygulama ikonuna verdiği kaynak numarası.
const ICON_RESOURCE: usize = 1;
const WM_ICON: u32 = WM_APP + 1;
const WM_NOTIFY_USER: u32 = WM_APP + 2;
const ADD_ATTEMPTS: u32 = 10;
const ADD_RETRY_DELAY: Duration = Duration::from_millis(500);
const MENU_SHOW: usize = 1;
const MENU_QUIT: usize = 2;

struct State {
    on_event: Box<dyn Fn(TrayEvent)>,
    icon: NOTIFYICONDATAW,
    taskbar_created: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub struct Tray {
    window: usize,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// Simge eklenemezse `None` döner.
    pub fn start(
        _at_login: bool,
        on_event: impl Fn(TrayEvent) + Send + Sync + 'static,
    ) -> Option<Self> {
        let (ready, window) = channel();
        let thread = thread::spawn(move || {
            let window = create(Box::new(on_event));
            let _ = ready.send(window.map(|window| window as usize));
            if window.is_some() {
                run_messages();
            }
        });
        Some(Self {
            window: window.recv().ok()??,
            thread: Some(thread),
        })
    }

    /// Simge yoksa pencere gizlenmemelidir, yoksa kullanıcı uygulamaya bir
    /// daha ulaşamaz.
    pub fn has_icon(&self) -> bool {
        true
    }

    pub fn notify(&self, title: &str, text: &str) {
        let message = Box::into_raw(Box::new((title.to_owned(), text.to_owned())));
        // SAFETY: Kutunun sahipliği mesajla pencereye geçer; gönderilemezse
        // burada geri alınır.
        unsafe {
            let sent = PostMessageW(self.window as HWND, WM_NOTIFY_USER, 0, message as LPARAM);
            if sent == 0 {
                drop(Box::from_raw(message));
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: Pencere, iş parçacığı bitene kadar yaşar.
        unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn create(on_event: Box<dyn Fn(TrayEvent)>) -> Option<HWND> {
    // SAFETY: Bütün yapılar belgelendiği gibi doldurulur; metinler sabittir.
    unsafe {
        let module = GetModuleHandleW(ptr::null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            lpszClassName: w!("OyunMerkeziTepsi"),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        // HWND_MESSAGE kullanılmaz: öyle pencerelere TaskbarCreated gelmez.
        let window = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("Oyun Merkezi tepsi"),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            module,
            ptr::null(),
        );
        if window.is_null() {
            return None;
        }

        let mut icon: NOTIFYICONDATAW = std::mem::zeroed();
        icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        icon.hWnd = window;
        icon.uID = ICON_ID;
        icon.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        icon.uCallbackMessage = WM_ICON;
        icon.hIcon = LoadImageW(
            module,
            ICON_RESOURCE as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        if icon.hIcon.is_null() {
            icon.hIcon = LoadIconW(ptr::null_mut(), IDI_APPLICATION);
        }
        copy_text(&mut icon.szTip, "Oyun Merkezi");
        // Oturum açılırken görev çubuğu henüz hazır olmayabilir.
        let added = (0..ADD_ATTEMPTS).any(|attempt| {
            if attempt > 0 {
                thread::sleep(ADD_RETRY_DELAY);
            }
            Shell_NotifyIconW(NIM_ADD, &icon) != 0
        });
        if !added {
            DestroyWindow(window);
            return None;
        }

        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.set(Some(State {
            on_event,
            icon,
            taskbar_created,
        }));
        Some(window)
    }
}

fn run_messages() {
    // SAFETY: Standart mesaj döngüsü; yapı GetMessageW tarafından doldurulur.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn with_state(action: impl FnOnce(&State)) {
    STATE.with_borrow(|state| {
        if let Some(state) = state {
            action(state);
        }
    });
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ICON => match lparam as u32 {
            WM_LBUTTONUP => emit(TrayEvent::Show),
            NIN_BALLOONUSERCLICK => emit(TrayEvent::NotificationClicked),
            WM_RBUTTONUP => match show_menu(window) {
                MENU_SHOW => emit(TrayEvent::Show),
                MENU_QUIT => emit(TrayEvent::Quit),
                _ => {}
            },
            _ => {}
        },
        WM_NOTIFY_USER => {
            // SAFETY: İşaretçi yalnızca `Tray::notify` içinde, Box'tan üretilir.
            let (title, text) = *unsafe { Box::from_raw(lparam as *mut (String, String)) };
            with_state(|state| {
                let mut icon = state.icon;
                icon.uFlags = NIF_INFO;
                icon.dwInfoFlags = NIIF_USER;
                copy_text(&mut icon.szInfoTitle, &title);
                copy_text(&mut icon.szInfo, &text);
                // SAFETY: Yapı geçerli bir simgeyi tanımlar.
                unsafe { Shell_NotifyIconW(NIM_MODIFY, &icon) };
            });
        }
        WM_DESTROY => {
            // SAFETY: Bu iş parçacığının simgesi silinir ve döngüsü biter.
            with_state(|state| unsafe {
                Shell_NotifyIconW(NIM_DELETE, &state.icon);
                PostQuitMessage(0);
            });
        }
        _ => {
            // Gezgin yeniden başlarsa simgeler kaybolur; yeniden eklenir.
            with_state(|state| {
                if message == state.taskbar_created {
                    // SAFETY: Yapı geçerli bir simgeyi tanımlar.
                    unsafe { Shell_NotifyIconW(NIM_ADD, &state.icon) };
                }
            });
            // SAFETY: İşlenmeyen mesajlar olduğu gibi varsayılan işleyiciye gider.
            return unsafe { DefWindowProcW(window, message, wparam, lparam) };
        }
    }
    0
}

fn emit(event: TrayEvent) {
    with_state(|state| (state.on_event)(event));
}

/// Menüyü gösterir ve seçilen komutu döndürür; seçilmediyse 0.
fn show_menu(window: HWND) -> usize {
    // SAFETY: Menü bu işlevde oluşturulup yok edilir. SetForegroundWindow ve
    // WM_NULL, menünün dışına tıklanınca kapanması için belgelenmiş gerekliliktir.
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("Oyun Merkezi'ni aç"));
        AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Çıkış"));
        SetMenuDefaultItem(menu, MENU_SHOW as u32, 0);
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            window,
            ptr::null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as usize
    }
}

/// Metni sabit boyutlu alana sığdırır; taşarsa üç noktayla keser.
fn copy_text(target: &mut [u16], text: &str) {
    let room = target.len() - 1;
    let mut encoded: Vec<u16> = text.encode_utf16().collect();
    if encoded.len() > room {
        // Kesim bir vekil çiftini bölmesin.
        let mut end = room - 1;
        if (0xD800..0xDC00).contains(&encoded[end - 1]) {
            end -= 1;
        }
        encoded.truncate(end);
        encoded.push('…' as u16);
    }
    target.fill(0);
    target[..encoded.len()].copy_from_slice(&encoded);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_are_cut_to_fit() {
        let read = |target: &[u16]| {
            let end = target.iter().position(|c| *c == 0).unwrap();
            String::from_utf16(&target[..end]).unwrap()
        };
        let mut target = [1u16; 6];
        copy_text(&mut target, "kısa");
        assert_eq!(read(&target), "kısa");
        copy_text(&mut target, "uzun metin");
        assert_eq!(read(&target), "uzun…");
        copy_text(&mut target, "abc🎮def");
        assert_eq!(read(&target), "abc…");
    }
}
