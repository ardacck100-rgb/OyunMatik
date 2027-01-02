//! Sistem tepsisi simgesi (StatusNotifierItem) ve masaüstü bildirimleri.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{StructureBuilder, Value};

use crate::platform::TrayEvent;

type OnEvent = Arc<dyn Fn(TrayEvent) + Send + Sync>;

const ICON_SIZES: [u32; 3] = [24, 32, 64];

pub struct Tray {
    icon: Option<Handle<Icon>>,
    notifications: Sender<(String, String)>,
}

impl Tray {
    /// `at_login` ise masaüstü henüz hazır olmayabilir; simge, tepsi açılınca
    /// eklenir.
    pub fn start(
        at_login: bool,
        on_event: impl Fn(TrayEvent) + Send + Sync + 'static,
    ) -> Option<Self> {
        let on_event: OnEvent = Arc::new(on_event);
        let icon = Icon {
            images: images(),
            on_event: on_event.clone(),
        };
        let icon = icon.assume_sni_available(at_login).spawn().ok();
        let (notifications, incoming) = channel();
        thread::spawn(move || show_notifications(&incoming, &on_event));
        Some(Self {
            icon,
            notifications,
        })
    }

    /// Simge yoksa pencere gizlenmemelidir, yoksa kullanıcı uygulamaya bir
    /// daha ulaşamaz. Bazı masaüstlerinde (ör. eklentisiz GNOME) tepsi yoktur.
    pub fn has_icon(&self) -> bool {
        self.icon.is_some()
    }

    pub fn notify(&self, title: &str, text: &str) {
        let _ = self.notifications.send((title.to_owned(), text.to_owned()));
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(icon) = &self.icon {
            icon.shutdown().wait();
        }
    }
}

struct Icon {
    images: Vec<ksni::Icon>,
    on_event: OnEvent,
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        "oyunmerkezi".into()
    }

    fn title(&self) -> String {
        "Oyun Merkezi".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.images.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Oyun Merkezi".into(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        (self.on_event)(TrayEvent::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, event: TrayEvent| {
            MenuItem::Standard(StandardItem {
                label: label.into(),
                activate: Box::new(move |icon: &mut Self, _token| (icon.on_event)(event)),
                ..Default::default()
            })
        };
        vec![
            item("Oyun Merkezi'ni aç", TrayEvent::Show),
            item("Çıkış", TrayEvent::Quit),
        ]
    }
}

fn load_icon() -> Option<image::DynamicImage> {
    image::load_from_memory(include_bytes!("../../../assets/icon.png")).ok()
}

/// Simgenin, tepsinin beklediği ARGB biçimindeki boyutları
fn images() -> Vec<ksni::Icon> {
    let Some(icon) = load_icon() else {
        return Vec::new();
    };
    ICON_SIZES
        .into_iter()
        .map(|size| {
            let filter = image::imageops::FilterType::Lanczos3;
            let mut data = icon
                .resize_exact(size, size, filter)
                .into_rgba8()
                .into_raw();
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.rotate_right(1);
            }
            ksni::Icon {
                width: size as i32,
                height: size as i32,
                data,
            }
        })
        .collect()
}

/// Bildirimleri masaüstüne gönderir, tıklananları bildirir.
fn show_notifications(incoming: &Receiver<(String, String)>, on_event: &OnEvent) {
    let Some(server) = connect() else {
        return;
    };
    let ours: Arc<Mutex<Vec<u32>>> = Arc::default();
    {
        let (server, ours, on_event) = (server.clone(), ours.clone(), on_event.clone());
        thread::spawn(move || {
            let Ok(clicks) = server.receive_signal("ActionInvoked") else {
                return;
            };
            for click in clicks {
                // Sinyal bütün programların bildirimleri için gelir.
                if let Ok((id, _action)) = click.body().deserialize::<(u32, String)>()
                    && ours.lock().is_ok_and(|ours| ours.contains(&id))
                {
                    on_event(TrayEvent::NotificationClicked);
                }
            }
        });
    }
    for (title, text) in incoming {
        let mut hints = HashMap::from([("desktop-entry", Value::from("oyunmerkezi"))]);
        hints.extend(notification_image().map(|image| ("image-data", image)));
        let shown = server.call::<_, _, u32>(
            "Notify",
            &(
                "Oyun Merkezi",
                0u32,
                "",
                title.as_str(),
                escape(&text).as_str(),
                ["default", "Aç"].as_slice(),
                hints,
                -1i32,
            ),
        );
        if let (Ok(id), Ok(mut ours)) = (shown, ours.lock()) {
            ours.push(id);
        }
    }
}

/// Genişlik, yükseklik, satır uzunluğu, saydamlık, kanal başına bit, kanal
/// sayısı ve RGBA noktalar
fn notification_image() -> Option<Value<'static>> {
    const SIZE: u32 = 64;
    let image = load_icon()?.thumbnail_exact(SIZE, SIZE).into_rgba8();
    let size = SIZE as i32;
    let fields = StructureBuilder::new()
        .add_field(size)
        .add_field(size)
        .add_field(size * 4)
        .add_field(true)
        .add_field(8i32)
        .add_field(4i32)
        .add_field(image.into_raw());
    fields.build().ok().map(Value::from)
}

fn connect() -> Option<Proxy<'static>> {
    let bus = Connection::session().ok()?;
    let name = "org.freedesktop.Notifications";
    Proxy::new(&bus, name, "/org/freedesktop/Notifications", name).ok()
}

/// Bildirim metninde HTML benzeri işaretler kullanılabildiği için kaçırılır.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
