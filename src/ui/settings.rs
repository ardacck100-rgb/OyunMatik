//! Ayarlar ekranı.

use eframe::egui::{CentralPanel, Checkbox, Frame, Margin, RichText, ScrollArea, TextEdit, Ui};

use super::theme;
use crate::prices::CHECK_HOURS;

pub enum Action {
    SetAutostart(bool),
    /// Boş metin kayıtlı anahtarı siler.
    SaveKey(String),
    OpenKeyPage,
}

pub struct SettingsView {
    key: String,
    saved_key: String,
    pub autostart: bool,
}

impl SettingsView {
    pub fn new(saved_key: Option<String>, autostart: bool) -> Self {
        let saved_key = saved_key.unwrap_or_default();
        Self {
            key: saved_key.clone(),
            saved_key,
            autostart,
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
                    .add(Checkbox::new(&mut autostart, "Windows açılınca başlat"))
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
                let label =
                    ui.label(RichText::new("IsThereAnyDeal API anahtarı").font(theme::bold(16.0)));
                hint(
                    ui,
                    &format!(
                        "İstek listenizdeki fiyatlar bu anahtarla {CHECK_HOURS} saatte bir alınır. \
                         Anahtar yalnızca bu bilgisayarda saklanır."
                    ),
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
                hint(ui, concat!("Oyun Merkezi ", env!("CARGO_PKG_VERSION")));
            });
        });
        action
    }
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::MUTED));
}
