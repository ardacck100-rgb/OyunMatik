//! Oyun ekleme/düzenleme ve onay pencereleri.

use std::path::{Path, PathBuf};

use eframe::egui::{Context, Frame, Id, Key, Label, Margin, Modal, RichText, TextEdit, Ui};

use super::theme;
use crate::db::{Game, ManualGame};
use crate::folders;
use crate::platform;

const GAME_DIR_HINT: &str = "Süre yalnızca bu klasördeki programlar açıkken işler; açık kalan \
                             launcher sayılmaz.";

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
    Quit,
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
    PickGameDir,
    Save { id: Option<i64>, game: ManualGame },
    Confirmed(Confirmed),
}

#[derive(Default)]
pub struct GameForm {
    /// Düzenlemede oyunun kimliği, eklemede boş.
    id: Option<i64>,
    name: String,
    exe: Option<PathBuf>,
    /// Launcher'dan ayrıysa oyunun klasörü
    game_dir: Option<PathBuf>,
    args: String,
    pub error: Option<String>,
}

impl GameForm {
    pub fn edit(game: &Game) -> Self {
        Self {
            id: Some(game.id),
            name: game.name.clone(),
            exe: game.exe_path.clone(),
            game_dir: game.separate_dir().map(Path::to_path_buf),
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

    pub fn game_dir(&self) -> Option<&Path> {
        self.game_dir.as_deref().or(self.exe_dir())
    }

    pub fn set_game_dir(&mut self, dir: PathBuf) {
        self.error = None;
        if folders::is_shared(&dir) {
            self.error = Some(
                "Bu klasörü başka programlar da kullanıyor. Yalnızca oyunun klasörünü seçin."
                    .to_owned(),
            );
        } else {
            self.game_dir = Some(dir);
        }
    }

    /// Launcher'ın kendi klasörü seçildiyse ayrı sayılmaz.
    fn separate_dir(&self) -> Option<PathBuf> {
        let dir = self.game_dir.clone()?;
        (self.exe_dir() != Some(&dir)).then_some(dir)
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
            let label = if self.exe.is_some() {
                "Değiştir"
            } else {
                "Dosya seç"
            };
            if ui.button(label).clicked() {
                outcome = Outcome::PickExe;
            }
            path_label(ui, self.exe.as_deref(), platform::GAME_FILE_HINT);
        });
        ui.add_space(4.0);

        field(ui, "Ad", "", &mut self.name);
        field(
            ui,
            "Başlatma seçenekleri (isteğe bağlı)",
            "Örneğin: -windowed -nointro",
            &mut self.args,
        );
        ui.label("Oyunun klasörü (isteğe bağlı)");
        ui.horizontal(|ui| {
            let label = if self.game_dir.is_some() {
                "Değiştir"
            } else {
                "Klasör seç"
            };
            if ui.button(label).on_hover_text(GAME_DIR_HINT).clicked() {
                outcome = Outcome::PickGameDir;
            }
            if self.game_dir.is_some() && ui.button("Kaldır").clicked() {
                self.game_dir = None;
            }
            let hint = "Yalnızca launcher başka bir klasördeyse gerekir";
            path_label(ui, self.game_dir.as_deref(), hint);
        });
        if self.game_dir.is_some() {
            let note = RichText::new(GAME_DIR_HINT).small().color(theme::MUTED);
            ui.label(note);
        }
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
                        game_dir: self.separate_dir(),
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

/// Seçilen yol; seçilmemişse ne seçileceği.
fn path_label(ui: &mut Ui, path: Option<&Path>, hint: &str) {
    let text = path.map_or(hint.to_owned(), |path| path.to_string_lossy().into_owned());
    let label = RichText::new(&text).small().color(theme::MUTED);
    ui.add(Label::new(label).truncate()).on_hover_text(text);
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
