//! Ayarlar ekranı.

use std::path::PathBuf;

use eframe::egui::{
    Button, CentralPanel, Checkbox, Color32, Frame, Label, Margin, ProgressBar, RichText,
    ScrollArea, TextEdit, Ui,
};

use super::theme;
use crate::platform;
use crate::update::{self, Release};
use crate::worker::{Copies, CopyProblem};

pub enum Action {
    SetAutostart(bool),
    /// Boş metin kayıtlı anahtarı siler.
    SaveKey(String),
    OpenKeyPage,
    CheckUpdate,
    DownloadUpdate(Release),
    /// İndirilen sürümü kurup yeniden başlatır.
    InstallUpdate(PathBuf),
    OpenReleases,
    /// Yedeklerin ikinci kez kopyalanacağı klasörü seçtirir.
    PickCopyDir,
    StopCopies,
    OpenFolder(PathBuf),
}

/// Program güncellemesinin durumu.
pub enum UpdateState {
    Checking,
    Current,
    Available(Release),
    Downloading(Release, u8),
    Downloaded(Release, PathBuf),
    /// Yeni sürüme bakılamadı.
    CheckFailed(String),
    /// Bulunan sürüm indirilemedi ya da kurulamadı.
    Failed(Release, String),
}

impl UpdateState {
    /// Bulunan yeni sürüm
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Available(release)
            | Self::Downloading(release, _)
            | Self::Downloaded(release, _)
            | Self::Failed(release, _) => Some(release),
            Self::Checking | Self::Current | Self::CheckFailed(_) => None,
        }
    }
}

pub struct SettingsView {
    key: String,
    saved_key: String,
    pub autostart: bool,
    pub update: UpdateState,
    /// Yedeklerin ikinci kez kopyalandığı klasör
    pub copy_dir: Option<PathBuf>,
    pub copies: Option<Copies>,
}

impl SettingsView {
    pub fn new(saved_key: Option<String>, autostart: bool, copy_dir: Option<PathBuf>) -> Self {
        let saved_key = saved_key.unwrap_or_default();
        Self {
            key: saved_key.clone(),
            saved_key,
            autostart,
            update: UpdateState::Checking,
            copy_dir,
            copies: None,
        }
    }

    pub fn has_key(&self) -> bool {
        !self.saved_key.is_empty()
    }

    pub fn key_saved(&mut self, key: String) {
        self.key.clone_from(&key);
        self.saved_key = key;
    }

    pub fn show(&mut self, ui: &mut Ui, testing: bool) -> Option<Action> {
        let mut action = None;
        let frame = Frame::new()
            .fill(theme::SHELF)
            .inner_margin(Margin::symmetric(24, 16));
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.label(RichText::new("Ayarlar").font(theme::display(28.0)));
                ui.add_space(12.0);

                let mut autostart = self.autostart;
                if ui
                    .add(Checkbox::new(&mut autostart, platform::AUTOSTART_LABEL))
                    .changed()
                {
                    action = Some(Action::SetAutostart(autostart));
                }
                hint(
                    ui,
                    "Pencere açılmaz; Oyun Merkezi tepside başlar. Böylece kayıtlar yedeklenir ve \
                     fiyatlar izlenir.",
                );

                ui.add_space(24.0);
                self.show_copies(ui, &mut action);

                ui.add_space(24.0);
                let label =
                    ui.label(RichText::new("IsThereAnyDeal API anahtarı").font(theme::bold(16.0)));
                hint(
                    ui,
                    "İsteğe bağlı. Anahtar olmadan yalnızca Steam fiyatları izlenir. Anahtar \
                     girerseniz bundan sonra eklediğiniz oyunların fiyatına bütün mağazalarda \
                     bakılır. Anahtar yalnızca bu bilgisayarda saklanır.",
                );
                ui.add(
                    TextEdit::singleline(&mut self.key)
                        .password(true)
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 7)),
                )
                .labelled_by(label.id);
                ui.horizontal(|ui| {
                    let key = self.key.trim();
                    let changed = key != self.saved_key;
                    let removing = key.is_empty() && self.has_key();
                    let text = match (testing, removing) {
                        (true, _) => "Deneniyor…",
                        (false, true) => "Anahtarı sil",
                        (false, false) => "Anahtarı kaydet",
                    };
                    if theme::primary_button(ui, text, changed && !testing, 150.0).clicked() {
                        action = Some(Action::SaveKey(key.to_owned()));
                    }
                    if ui.button("Anahtar sayfasını aç").clicked() {
                        action = Some(Action::OpenKeyPage);
                    }
                });

                ui.add_space(24.0);
                self.show_update(ui, &mut action);
            });
        });
        action
    }

    fn show_copies(&self, ui: &mut Ui, action: &mut Option<Action>) {
        ui.label(RichText::new("Yedeklerin ikinci kopyası").font(theme::bold(16.0)));
        hint(
            ui,
            "Kayıt yedekleri oyunla aynı bilgisayarda durur; disk bozulursa onlar da gider. \
             Harici diskte ya da OneDrive gibi eşitlenen bir yerde klasör seçerseniz her yedek \
             oraya da kopyalanır.",
        );
        let Some(dir) = &self.copy_dir else {
            if ui.button("Klasör seç").clicked() {
                *action = Some(Action::PickCopyDir);
            }
            return;
        };
        ui.add(Label::new(dir.to_string_lossy()).wrap());
        let (text, color) = match &self.copies {
            None => ("Bakılıyor…".to_owned(), theme::MUTED),
            Some(copies) => copies_text(copies),
        };
        ui.label(RichText::new(text).color(color));
        ui.horizontal(|ui| {
            if ui.button("Değiştir").clicked() {
                *action = Some(Action::PickCopyDir);
            }
            if ui.button("Klasörü aç").clicked() {
                *action = Some(Action::OpenFolder(dir.clone()));
            }
            let stop = ui
                .button("Kopyalamayı durdur")
                .on_hover_text("Alınmış kopyalar silinmez");
            if stop.clicked() {
                *action = Some(Action::StopCopies);
            }
        });
    }

    fn show_update(&self, ui: &mut Ui, action: &mut Option<Action>) {
        ui.label(RichText::new("Program güncellemesi").font(theme::bold(16.0)));
        hint(ui, &format!("Kullandığınız sürüm: {}", update::CURRENT));
        if let Some(release) = self.update.release() {
            ui.label(format!("{} sürümü yayımlandı.", release.version));
            if !release.notes.is_empty() {
                ui.add(Label::new(RichText::new(&release.notes).color(theme::MUTED)).wrap());
            }
        }
        match &self.update {
            UpdateState::Checking => {
                ui.add_enabled(false, Button::new("Bakılıyor…"));
            }
            UpdateState::Current => {
                ui.label("En yeni sürümü kullanıyorsunuz.");
                check_button(ui, action);
            }
            UpdateState::CheckFailed(problem) => {
                ui.label(RichText::new(problem).color(theme::DANGER));
                check_button(ui, action);
            }
            UpdateState::Available(release) => {
                if theme::primary_button(ui, "Güncelle ve yeniden başlat", true, 230.0).clicked()
                {
                    *action = Some(Action::DownloadUpdate(release.clone()));
                }
                hint(ui, "Oyunlarınız, yedekleriniz ve günlüğünüz korunur.");
            }
            UpdateState::Downloading(_, percent) => {
                let fraction = f32::from(*percent) / 100.0;
                let bar = ProgressBar::new(fraction).fill(theme::MUTED);
                ui.add(bar.desired_height(8.0));
                hint(ui, &format!("İndiriliyor: %{percent}"));
            }
            UpdateState::Downloaded(_, file) => {
                if theme::primary_button(ui, "Yeniden başlat ve kur", true, 230.0).clicked() {
                    *action = Some(Action::InstallUpdate(file.clone()));
                }
            }
            UpdateState::Failed(release, problem) => {
                ui.label(RichText::new(problem).color(theme::DANGER));
                ui.horizontal(|ui| {
                    if ui.button("Yeniden dene").clicked() {
                        *action = Some(Action::DownloadUpdate(release.clone()));
                    }
                    if ui.button("Sürüm sayfasını aç").clicked() {
                        *action = Some(Action::OpenReleases);
                    }
                });
            }
        }
    }
}

fn copies_text(copies: &Copies) -> (String, Color32) {
    let Copies { total, copied, .. } = copies;
    match &copies.problem {
        Some(CopyProblem::Missing) => (
            "Klasöre şu anda ulaşılamıyor. Disk takılınca kopyalama kendiliğinden sürer."
                .to_owned(),
            theme::AMBER,
        ),
        Some(CopyProblem::Failed(error)) => (
            format!("{copied}/{total} yedek kopyalandı. Kalanlar kopyalanamadı: {error}."),
            theme::DANGER,
        ),
        None if *total == 0 => (
            "Henüz yedek yok. İlk yedek alınınca buraya da kopyalanır.".to_owned(),
            theme::MUTED,
        ),
        None if copied < total => (format!("Kopyalanıyor: {copied}/{total}"), theme::MUTED),
        None => (format!("{total} yedeğin hepsi kopyalandı."), theme::MUTED),
    }
}

fn check_button(ui: &mut Ui, action: &mut Option<Action>) {
    if ui.button("Yeni sürüm var mı bak").clicked() {
        *action = Some(Action::CheckUpdate);
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::MUTED));
}
