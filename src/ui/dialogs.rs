//! Oyun ekleme/düzenleme ve onay pencereleri.

use std::path::{Path, PathBuf};

use eframe::egui::{Context, Frame, Id, Key, Margin, Modal, RichText, TextEdit, Ui};

use super::theme;
use crate::db::{Game, ManualGame};

pub enum Dialog {
    Game(GameForm),
    Confirm(Confirm),
}

/// Onay isteyen işlem.
pub struct Confirm {
    pub title: &'static str,
    pub text: String,
    /// Varsa vurgulanarak gösterilen uyarılar.
    pub warnings: Vec<String>,
    pub button: &'static str,
    pub action: Confirmed,
}

#[derive(Debug, Clone, Copy)]
pub enum Confirmed {
    RemoveGame(i64),
    Restore { game_id: i64, backup_id: i64 },
    DeleteBackup { game_id: i64, backup_id: i64 },
    DeleteNote(i64),
    DeleteSession(i64),
    DeleteScreenshot(i64),
}

/// Pencerenin o karedeki sonucu.
pub enum Outcome {
    Open,
    Cancelled,
    PickExe,
    Save { id: Option<i64>, game: ManualGame },
    Confirmed(Confirmed),
}

#[derive(Default)]
pub struct GameForm {
    /// Düzenlemede oyunun kimliği, eklemede boş.
    id: Option<i64>,
    name: String,
    exe: Option<PathBuf>,
    args: String,
    pub error: Option<String>,
}

impl GameForm {
    pub fn edit(game: &Game) -> Self {
        Self {
            id: Some(game.id),
            name: game.name.clone(),
            exe: game.exe_path.clone(),
            args: game.launch_args.clone(),
            error: None,
        }
    }

    pub fn set_exe(&mut self, exe: PathBuf) {
        // Ad boşsa ya da hâlâ önceki dosyanın adıysa yeni dosyadan doldurulur.
        let untouched = self.exe.as_deref().map(file_title).unwrap_or_default();
        if self.name.trim().is_empty() || (self.id.is_none() && self.name == untouched) {
            self.name = file_title(&exe);
        }
        self.exe = Some(exe);
        self.error = None;
    }

    pub fn exe_dir(&self) -> Option<&Path> {
        self.exe.as_deref()?.parent()
    }

    fn show(&mut self, ui: &mut Ui) -> Outcome {
        let editing = self.id.is_some();
        ui.label(
            RichText::new(if editing {
                "Oyunu düzenle"
            } else {
                "Oyun ekle"
            })
            .font(theme::display(26.0)),
        );
        ui.add_space(4.0);
        let mut outcome = Outcome::Open;

        ui.label("Oyun dosyası");
        ui.horizontal(|ui| {
            if ui
                .button(if self.exe.is_some() {
                    "Değiştir"
                } else {
                    "Dosya seç"
                })
                .clicked()
            {
                outcome = Outcome::PickExe;
            }
            let path = match &self.exe {
                Some(exe) => exe.to_string_lossy().into_owned(),
                None => "Oyunu başlatan .exe dosyası".to_owned(),
            };
            ui.add(
                eframe::egui::Label::new(RichText::new(&path).small().color(theme::MUTED))
                    .truncate(),
            )
            .on_hover_text(path);
        });
        ui.add_space(4.0);

        field(ui, "Ad", "", &mut self.name);
        field(
            ui,
            "Başlatma seçenekleri (isteğe bağlı)",
            "Örneğin: -windowed -nointro",
            &mut self.args,
        );
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme::DANGER));
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = !self.name.trim().is_empty() && self.exe.is_some();
            let save = if editing {
                "Değişiklikleri kaydet"
            } else {
                "Oyunu ekle"
            };
            if theme::primary_button(ui, save, ready, 120.0).clicked()
                && let Some(exe_path) = self.exe.clone()
            {
                outcome = Outcome::Save {
                    id: self.id,
                    game: ManualGame {
                        name: self.name.trim().to_owned(),
                        exe_path,
                        launch_args: self.args.trim().to_owned(),
                    },
                };
            }
            if ui.button("Vazgeç").clicked() {
                outcome = Outcome::Cancelled;
            }
        });
        outcome
    }
}

fn field(ui: &mut Ui, label: &str, hint: &str, value: &mut String) {
    let label = ui.label(label);
    ui.add(
        TextEdit::singleline(value)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7)),
    )
    .labelled_by(label.id);
    ui.add_space(4.0);
}

fn file_title(exe: &Path) -> String {
    exe.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Dialog {
    pub fn show(&mut self, ctx: &Context) -> Outcome {
        let frame = Frame::popup(&ctx.global_style()).inner_margin(Margin::same(20));
        // Yanlışlıkla dışarı tıklayınca yazılanlar kaybolmasın diye
        // pencere yalnızca Esc ya da "Vazgeç" ile kapanır.
        let response = Modal::new(Id::unique("pencere"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(440.0);
                match self {
                    Self::Game(form) => form.show(ui),
                    Self::Confirm(confirm) => confirm.show(ui),
                }
            });
        if matches!(response.inner, Outcome::Open) && ctx.input(|i| i.key_pressed(Key::Escape)) {
            return Outcome::Cancelled;
        }
        response.inner
    }
}

impl Confirm {
    fn show(&self, ui: &mut Ui) -> Outcome {
        ui.label(RichText::new(self.title).font(theme::display(26.0)));
        ui.label(&self.text);
        for warning in &self.warnings {
            ui.label(RichText::new(warning).color(theme::AMBER));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if theme::primary_button(ui, self.button, true, 100.0).clicked() {
                Outcome::Confirmed(self.action)
            } else if ui.button("Vazgeç").clicked() {
                Outcome::Cancelled
            } else {
                Outcome::Open
            }
        })
        .inner
    }
}
