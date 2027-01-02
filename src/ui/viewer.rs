//! Ekran görüntüsünü büyük gösteren pencere.

use eframe::egui::{
    Align, Align2, Button, Color32, Context, FontId, Frame, Id, Key, Layout, Margin, Modal, Rect,
    RichText, Sense, pos2, vec2,
};

use super::theme;
use crate::images::{Images, Picture, Scale};
use crate::journal::Screenshot;
use crate::text::format_date;

pub enum Action {
    Close,
    Show(i64),
    Delete(i64),
}

/// `shots`: aynı oyunun görüntüleri, yeniden eskiye.
pub fn show(
    ctx: &Context,
    shot: &Screenshot,
    shots: &[&Screenshot],
    game: &str,
    images: &mut Images,
) -> Option<Action> {
    let index = shots.iter().position(|other| other.id == shot.id)?;
    let newer = index.checked_sub(1).map(|i| shots[i].id);
    let older = shots.get(index + 1).map(|shot| shot.id);
    let mut action = None;

    let frame = Frame::new()
        .fill(theme::SIDE)
        .corner_radius(10)
        .inner_margin(Margin::same(12));
    let size = ctx.content_rect().size() - vec2(80.0, 130.0);
    let response = Modal::new(Id::unique("görüntüleyici"))
        .frame(frame)
        .show(ctx, |ui| {
            let (area, _) = ui.allocate_exact_size(size, Sense::hover());
            let message = match images.get(&shot.path, Scale::Full) {
                Picture::Ready(texture) => {
                    let scale = (area.size() / texture.size).min_elem().min(1.0);
                    let rect = Rect::from_center_size(area.center(), texture.size * scale);
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(texture.id, rect, uv, Color32::WHITE);
                    None
                }
                Picture::Loading => Some("Açılıyor…"),
                Picture::Broken => {
                    Some("Görüntü dosyası bulunamadı. Taşınmış ya da silinmiş olabilir.")
                }
            };
            if let Some(message) = message {
                let font = FontId::proportional(15.0);
                let center = area.center();
                ui.painter()
                    .text(center, Align2::CENTER_CENTER, message, font, theme::MUTED);
            }
            ui.horizontal(|ui| {
                for (label, target) in [("Önceki", older), ("Sonraki", newer)] {
                    let button = ui.add_enabled(target.is_some(), Button::new(label));
                    if let (true, Some(id)) = (button.clicked(), target) {
                        action = Some(Action::Show(id));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Kapat").clicked() {
                        action = Some(Action::Close);
                    }
                    if ui.button("Sil").clicked() {
                        action = Some(Action::Delete(shot.id));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let text = format!("{game}, {}", format_date(shot.taken_at));
                        let label = RichText::new(text).color(theme::MUTED);
                        ui.add(eframe::egui::Label::new(label).truncate());
                    });
                });
            });
        });

    let pressed = |key| ctx.input(|i| i.key_pressed(key));
    if pressed(Key::Escape) || response.backdrop_response.clicked() {
        action = Some(Action::Close);
    } else if let (true, Some(id)) = (pressed(Key::ArrowLeft), older) {
        action = Some(Action::Show(id));
    } else if let (true, Some(id)) = (pressed(Key::ArrowRight), newer) {
        action = Some(Action::Show(id));
    }
    action
}
