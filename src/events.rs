//! Arka plandaki iş parçacıklarından arayüze gelen haberler.

use std::collections::HashSet;
use std::sync::mpsc::Sender;

use eframe::egui::Context;

use crate::prices::Update;
use crate::screenshots::Stored;
use crate::update;
use crate::worker::Progress;

pub enum Event {
    /// Çalışan oyunların listesi değişti.
    Running(HashSet<i64>),
    Backup(Progress),
    Prices(Update),
    Update(update::Progress),
    /// Günlüğe oynama süresi yazıldı.
    TimeRecorded,
    /// Görüntüler kopyalandı, günlüğe eklenebilir.
    ScreenshotsStored {
        game_id: i64,
        stored: Vec<Stored>,
        problems: Vec<String>,
    },
    /// Eksik bir kapak indirildi.
    CoverFetched,
    /// Kurulu oyunları sessizce yeniden tarama zamanı geldi.
    AutoScan,
    Info(String),
    Error(String),
    /// Kullanıcı pencereyi istedi (tepsi simgesi ya da ikinci kez açma).
    ShowWindow,
    /// Son gönderilen bildirime tıklandı.
    NotificationClicked,
    Quit,
}

/// Haberi iletir ve pencere gizli olsa da uygulamayı uyandırır.
#[derive(Clone)]
pub struct Events {
    sender: Sender<Event>,
    ctx: Context,
}

impl Events {
    pub fn new(sender: Sender<Event>, ctx: Context) -> Self {
        Self { sender, ctx }
    }

    pub fn send(&self, event: Event) {
        // Alıcı yalnızca uygulama kapanırken yok olur.
        let _ = self.sender.send(event);
        self.ctx.request_repaint();
    }
}
