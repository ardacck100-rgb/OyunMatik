//! Seçili oyunun panelindeki "Günlük" bölümü: notlar, ekran görüntüleri ve
//! oynama geçmişi.

use std::collections::HashMap;

use eframe::egui::{
    Align, Button, CornerRadius, CursorIcon, Frame, Id, Label, Layout, Margin, RichText, Role,
    Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use super::library::{Action, Input};
use super::theme;
use crate::db::Game;
use crate::images::{Images, Picture, Scale};
use crate::journal::{Note, Screenshot, Session};
use crate::platform;
use crate::text::{format_date, format_duration};

/// "Tümünü göster" denmeden listelenen oturum sayısı.
const RECENT_SESSIONS: usize = 5;

/// Henüz kaydedilmemiş not.
#[derive(Default)]
struct Draft {
    /// Düzenlenen notun kimliği; yeni notta boş.
    note: Option<i64>,
    text: String,
}

#[derive(Default)]
pub struct GameJournal {
    /// Başka oyuna geçilince yazılanlar kaybolmasın diye oyun başına tutulur.
    drafts: HashMap<i64, Draft>,
    /// Bütün oturumları açılmış oyun
    expanded: Option<i64>,
}

impl GameJournal {
    pub fn note_saved(&mut self, game_id: i64) {
        self.drafts.remove(&game_id);
    }

    /// Kaydedilmemiş notu olan oyunlar.
    pub fn unsaved(&self) -> impl Iterator<Item = i64> {
        self.drafts
            .iter()
            .filter(|(_, draft)| !draft.text.trim().is_empty())
            .map(|(game_id, _)| *game_id)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        game: &Game,
        input: &Input<'_>,
        images: &mut Images,
        action: &mut Option<Action>,
    ) {
        let journal = input.journal;
        self.editor(ui, game.id, action);
        for note in journal.notes.iter().filter(|n| n.game_id == game.id) {
            self.note(ui, note, action);
        }

        ui.add_space(12.0);
        let shots: Vec<_> = journal
            .screenshots
            .iter()
            .filter(|shot| shot.game_id == game.id)
            .collect();
        screenshots(ui, game.id, &shots, images, action);

        ui.add_space(12.0);
        let sessions: Vec<_> = journal
            .sessions
            .iter()
            .filter(|session| session.game_id == game.id)
            .collect();
        self.sessions(ui, game.id, &sessions, input, action);
    }

    fn editor(&mut self, ui: &mut Ui, game_id: i64, action: &mut Option<Action>) {
        let draft = self.drafts.entry(game_id).or_default();
        let title = if draft.note.is_some() {
            "Notu düzenle"
        } else {
            "Notlar"
        };
        let label = heading(ui, title);
        ui.add(
            TextEdit::multiline(&mut draft.text)
                .id(Id::unique(("not", game_id)))
                .hint_text("Nerede kaldınız, sırada ne var?")
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 8)),
        )
        .labelled_by(label.id);
        let mut cancel = false;
        ui.horizontal(|ui| {
            let text = draft.text.trim();
            if ui
                .add_enabled(!text.is_empty(), Button::new("Notu kaydet"))
                .clicked()
            {
                *action = Some(Action::SaveNote {
                    game_id,
                    note: draft.note,
                    text: text.to_owned(),
                });
            }
            cancel = draft.note.is_some() && ui.button("Vazgeç").clicked();
        });
        if cancel {
            self.drafts.remove(&game_id);
        }
    }

    fn note(&mut self, ui: &mut Ui, note: &Note, action: &mut Option<Action>) {
        let draft = self.drafts.entry(note.game_id).or_default();
        if draft.note == Some(note.id) {
            return; // Yukarıdaki kutuda düzenleniyor.
        }
        card(ui, |ui| {
            let date = RichText::new(format_date(note.written_at)).small();
            ui.label(date.color(theme::MUTED));
            ui.add(Label::new(&note.text).wrap());
            ui.horizontal(|ui| {
                let busy = !draft.text.trim().is_empty();
                let edit = ui
                    .add_enabled(!busy, Button::new("Düzenle"))
                    .on_disabled_hover_text("Önce yukarıdaki notu kaydedin");
                if edit.clicked() {
                    draft.note = Some(note.id);
                    draft.text.clone_from(&note.text);
                }
                if ui.button("Sil").clicked() {
                    *action = Some(Action::DeleteNote(note.id));
                }
            });
        });
    }

    fn sessions(
        &mut self,
        ui: &mut Ui,
        game_id: i64,
        sessions: &[&Session],
        input: &Input<'_>,
        action: &mut Option<Action>,
    ) {
        heading(ui, "Oynama geçmişi");
        if sessions.is_empty() {
            let text =
                "Oyun Merkezi açıkken oynadığınız süre burada birikir. Tepsideyken de sayar.";
            ui.label(RichText::new(text).color(theme::MUTED));
            return;
        }
        let expanded = self.expanded == Some(game_id);
        let shown = if expanded {
            sessions.len()
        } else {
            RECENT_SESSIONS
        };
        for (i, session) in sessions.iter().take(shown).enumerate() {
            card(ui, |ui| {
                let date = RichText::new(format_date(session.started_at)).small();
                ui.label(date.color(theme::MUTED));
                ui.horizontal(|ui| {
                    let duration = format_duration(session.seconds);
                    ui.label(RichText::new(duration).font(theme::bold(15.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let recording = i == 0 && input.running.contains(&game_id);
                        let delete = ui
                            .add_enabled(!recording, Button::new("Sil"))
                            .on_disabled_hover_text("Oyun açıkken süre hâlâ kaydediliyor");
                        if delete.clicked() {
                            *action = Some(Action::DeleteSession(session.id));
                        }
                    });
                });
            });
        }
        if sessions.len() > RECENT_SESSIONS {
            let label = if expanded {
                "Yalnızca sonuncuları göster".to_owned()
            } else {
                format!("Tümünü göster ({})", sessions.len())
            };
            if ui.button(label).clicked() {
                self.expanded = (!expanded).then_some(game_id);
            }
        }
    }
}

fn screenshots(
    ui: &mut Ui,
    game_id: i64,
    shots: &[&Screenshot],
    images: &mut Images,
    action: &mut Option<Action>,
) {
    ui.horizontal(|ui| {
        heading(ui, "Ekran görüntüleri");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !shots.is_empty() && ui.button("Klasörü aç").clicked() {
                *action = Some(Action::OpenScreenshots(game_id));
            }
        });
    });
    let gap = ui.spacing().item_spacing.x;
    let width = ((ui.available_width() - gap) / 2.0).floor();
    for row in shots.chunks(2) {
        ui.horizontal(|ui| {
            for shot in row {
                if thumbnail(ui, vec2(width, width * 9.0 / 16.0), shot, images) {
                    *action = Some(Action::OpenScreenshot(shot.id));
                }
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Dosyadan ekle").clicked() {
            *action = Some(Action::PickScreenshots(game_id));
        }
        let paste = ui.button("Panodan yapıştır").on_hover_text(format!(
            "{} ile aldığınız görüntüyü ekler (Ctrl+V)",
            platform::SCREENSHOT_KEYS
        ));
        if paste.clicked() {
            *action = Some(Action::PasteScreenshot(game_id));
        }
    });
    if shots.is_empty() {
        let text = "Görüntüleri pencerenin üzerine sürükleyip bırakarak da ekleyebilirsiniz.";
        ui.label(RichText::new(text).small().color(theme::MUTED));
    }
}

/// Ekran görüntüsünün küçük hâli; tıklanınca `true` döner.
pub(super) fn thumbnail(ui: &mut Ui, size: Vec2, shot: &Screenshot, images: &mut Images) -> bool {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui
        .interact(rect, Id::unique(("görüntü", shot.id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format_date(shot.taken_at));
    response.widget_info(|| {
        let name = format!("Ekran görüntüsü, {}", format_date(shot.taken_at));
        WidgetInfo::labeled(Role::Button, true, name)
    });
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(5);
        let painter = ui.painter();
        painter.rect_filled(rect, radius, theme::LINE);
        match images.get(&shot.path, Scale::Thumbnail) {
            Picture::Ready(texture) => {
                let uv = eframe::egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let white = eframe::egui::Color32::WHITE;
                let shape = eframe::egui::epaint::RectShape::filled(rect, radius, white);
                painter.add(shape.with_texture(texture.id, uv));
            }
            Picture::Loading => {}
            Picture::Broken => {
                painter.text(
                    rect.center(),
                    eframe::egui::Align2::CENTER_CENTER,
                    "Dosya bulunamadı",
                    eframe::egui::FontId::proportional(13.0),
                    theme::MUTED,
                );
            }
        }
        if response.hovered() || response.has_focus() {
            let stroke = Stroke::new(2.0, theme::TEXT);
            painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
        }
    }
    response.clicked()
}

fn heading(ui: &mut Ui, text: &str) -> eframe::egui::Response {
    ui.label(RichText::new(text).font(theme::bold(15.0)))
}

fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SHELF)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            contents(ui);
        });
}
