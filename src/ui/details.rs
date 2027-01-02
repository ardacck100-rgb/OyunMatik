//! Seçili oyunun paneli: başlatma, kayıt yedekleri ve oyun bilgileri.

use std::path::Path;

use eframe::egui::{
    Align, Button, Frame, Label, Layout, Margin, RichText, ScrollArea, Sense, Ui, vec2,
};

use super::game_journal::GameJournal;
use super::library::{Action, Input, paint_box};
use super::theme;
use crate::db::{Backup, Game, Source};
use crate::images::Images;
use crate::platform;
use crate::save_finder::{Search, Suggestion};
use crate::text::{format_date, format_duration, format_size};
use crate::worker::KEPT_AUTO_BACKUPS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Saves,
    Journal,
    Info,
}

pub fn show(
    ui: &mut Ui,
    game: &Game,
    input: &Input<'_>,
    tab: &mut Tab,
    journal: &mut GameJournal,
    images: &mut Images,
    action: &mut Option<Action>,
) {
    let running = input.running.contains(&game.id);
    header(ui, game, input, images, action);

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
        for (value, label) in [
            (Tab::Saves, "Kayıtlar"),
            (Tab::Journal, "Günlük"),
            (Tab::Info, "Bilgiler"),
        ] {
            let button = Button::selectable(*tab == value, label).min_size(vec2(width, 32.0));
            if ui.add(button).clicked() {
                *tab = value;
            }
        }
    });
    ui.add_space(4.0);

    ScrollArea::vertical()
        .id_salt((game.id, *tab as u8))
        .auto_shrink(false)
        // Kaydırma çubuğu içeriğin üstüne binmesin.
        .content_margin(Margin {
            right: 10,
            ..Margin::ZERO
        })
        .show(ui, |ui| match tab {
            Tab::Saves => saves(ui, game, input, running, action),
            Tab::Journal => journal.show(ui, game, input, images, action),
            Tab::Info => info(ui, game, action),
        });
}

fn header(
    ui: &mut Ui,
    game: &Game,
    input: &Input<'_>,
    images: &mut Images,
    action: &mut Option<Action>,
) {
    let running = input.running.contains(&game.id);
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(112.0, 168.0), Sense::hover());
        paint_box(ui, rect, game, images);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.add(Label::new(RichText::new(&game.name).font(theme::display(24.0))).wrap());
            if let Some(size) = game.size_bytes {
                let size = format!("Diskte {}", format_size(size));
                ui.label(RichText::new(size).color(theme::MUTED));
            }
            if let Some(played) = input.journal.total(game.id) {
                let label = ui.label(format!("{} oynandı", format_duration(played.seconds)));
                if played.from_store {
                    label.on_hover_text(format!(
                        "{} bu oyunu Oyun Merkezi'nden önce de saymış. Gün gün döküm yalnızca \
                         Oyun Merkezi'nin kaydettiği süreyi gösterir.",
                        game.source.label()
                    ));
                }
                if let Some(last) = played.last_played.filter(|_| !running) {
                    let last = format!("Son oynama: {}", format_date(last));
                    let last = RichText::new(last).small().color(theme::MUTED);
                    ui.add(Label::new(last).wrap());
                }
            }
            if running {
                ui.label(RichText::new("Şu anda açık").color(theme::AMBER));
            }
        });
    });
    ui.add_space(4.0);
    let width = ui.available_width();
    if theme::primary_button(ui, "Oyna", game.installed && !running, width).clicked() {
        *action = Some(Action::Play(game.id));
    }
    if !game.installed {
        let hint = match game.source {
            Source::Manual => {
                "Oyun dosyası yerinde değil. Bilgiler bölümünden Düzenle'ye basıp yeni konumunu seçin."
                    .to_owned()
            }
            source => format!(
                "Bu oyun şu anda kurulu değil. {} üzerinden yeniden kurabilirsiniz.",
                source.label()
            ),
        };
        ui.label(RichText::new(hint).color(theme::DANGER));
    }
}

fn saves(ui: &mut Ui, game: &Game, input: &Input<'_>, running: bool, action: &mut Option<Action>) {
    let busy = input.busy.contains(&game.id);
    let backups: Vec<&Backup> = input
        .backups
        .iter()
        .filter(|b| b.game_id == game.id)
        .collect();

    match &game.save_dir {
        None => {
            ui.label(
                "Kayıt klasörünü seçerseniz oyun her kapandığında kayıtlarınızın tarihli bir yedeği alınır.",
            );
            ui.label(
                RichText::new(platform::SAVE_PLACES)
                    .small()
                    .color(theme::MUTED),
            );
            ui.add_space(4.0);
            find_saves(ui, game, input, running, action);
        }
        Some(dir) => {
            let label = if busy {
                "Çalışıyor…"
            } else {
                "Şimdi yedekle"
            };
            wide_button(ui, label, !busy, Action::BackUpNow(game.id), action);
            ui.add_space(4.0);
            location(ui, "Kayıt klasörü", dir);
            ui.horizontal(|ui| {
                if ui.button("Değiştir").clicked() {
                    *action = Some(Action::PickSaveDir(game.id));
                }
                let stop = ui
                    .button("Yedeklemeyi durdur")
                    .on_hover_text("Alınmış yedekler silinmez");
                if stop.clicked() {
                    *action = Some(Action::StopBackups(game.id));
                }
            });
        }
    }

    if backups.is_empty() {
        if game.save_dir.is_some() {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Henüz yedek yok. İlk yedek oyun kapanınca alınır.")
                    .color(theme::MUTED),
            );
        }
        return;
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} yedek", backups.len())).font(theme::bold(15.0)))
            .on_hover_text(format!(
                "Oyun kapanınca alınan son {KEPT_AUTO_BACKUPS} yedek tutulur. \
                 Diğerleri siz silmedikçe kalır."
            ));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Klasörü aç").clicked() {
                *action = Some(Action::OpenBackups(game.id));
            }
        });
    });
    let blocked = if running {
        Some("Geri yüklemek için önce oyunu kapatın")
    } else if game.save_dir.is_none() {
        Some("Önce kayıt klasörünü seçin")
    } else {
        None
    };
    for backup in backups {
        backup_row(ui, backup, busy, blocked, action);
    }
}

/// Kayıt klasörü seçilmemiş oyunda öneriler ve seçme düğmeleri.
fn find_saves(
    ui: &mut Ui,
    game: &Game,
    input: &Input<'_>,
    running: bool,
    action: &mut Option<Action>,
) {
    let id = game.id;
    let search = input.save_searches.get(&id);
    let played = input.journal.playtime(id).is_some();
    match search {
        Some(Search::Done(found)) if !found.is_empty() => {
            ui.label(RichText::new("Olası kayıt klasörleri").font(theme::bold(15.0)));
            for suggestion in found {
                suggestion_card(ui, id, suggestion, action);
            }
        }
        Some(Search::Done(_)) => {
            ui.label(
                "Son oynadığınızda kayda benzeyen bir dosya değişmemiş. Oyunda kayıt yapıp \
                 kapattıktan sonra yeniden arayın ya da klasörü kendiniz seçin.",
            );
        }
        Some(Search::Running) | None => {}
    }
    let searching = matches!(search, Some(Search::Running));
    let label = match search {
        Some(Search::Running) => "Aranıyor…",
        Some(Search::Done(_)) => "Yeniden ara",
        None => "Kayıt klasörünü bul",
    };
    let ready = played && !running && !searching;
    wide_button(ui, label, ready, Action::FindSaveDir(id), action);
    if !played || running {
        let hint = "Bulmak için oyunda kayıt yapıp oyunu kapatın; en az bir dakika oynamış olmanız \
                    gerekir.";
        ui.label(RichText::new(hint).small().color(theme::MUTED));
    }
    wide_button(
        ui,
        "Klasörü kendim seçeceğim",
        true,
        Action::PickSaveDir(id),
        action,
    );
}

fn suggestion_card(ui: &mut Ui, id: i64, found: &Suggestion, action: &mut Option<Action>) {
    let frame = Frame::new()
        .fill(theme::SHELF)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add(Label::new(found.dir.to_string_lossy()).wrap());
        let note = format!("Son oynadığınızda {} dosya değişti", found.files);
        ui.label(RichText::new(note).small().color(theme::MUTED));
        ui.horizontal(|ui| {
            if ui.button("Bu klasörü kullan").clicked() {
                *action = Some(Action::UseSaveDir(id, found.dir.clone()));
            }
            if ui.button("Klasörü aç").clicked() {
                *action = Some(Action::OpenPath(found.dir.clone()));
            }
        });
    });
}

fn backup_row(
    ui: &mut Ui,
    backup: &Backup,
    busy: bool,
    blocked: Option<&str>,
    action: &mut Option<Action>,
) {
    let frame = Frame::new()
        .fill(theme::SHELF)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(format_date(backup.created_at)).font(theme::bold(15.0)));
        let note = format!(
            "{}, {}",
            backup.kind.label(),
            format_size(backup.size_bytes)
        );
        ui.label(RichText::new(note).small().color(theme::MUTED));
        ui.horizontal(|ui| {
            let mut restore = ui.add_enabled(!busy && blocked.is_none(), Button::new("Geri yükle"));
            if let Some(reason) = blocked {
                restore = restore.on_disabled_hover_text(reason);
            }
            if restore.clicked() {
                *action = Some(Action::RestoreBackup(backup.id));
            }
            if ui.add_enabled(!busy, Button::new("Sil")).clicked() {
                *action = Some(Action::DeleteBackup(backup.id));
            }
        });
    });
}

fn info(ui: &mut Ui, game: &Game, action: &mut Option<Action>) {
    let place = match game.source {
        Source::Manual => game.exe_path.as_deref().unwrap_or(&game.install_dir),
        _ => &game.install_dir,
    };
    location(ui, "Konum", place);
    if let Some(dir) = game.separate_dir() {
        location(ui, "Oyunun klasörü", dir);
    }
    ui.add_space(4.0);

    let id = game.id;
    let manual = game.source == Source::Manual;
    let visibility = if game.hidden {
        "Rafa geri koy"
    } else {
        "Raftan gizle"
    };
    for (shown, label, enabled, chosen) in [
        (
            true,
            "Klasörü aç",
            game.install_dir.is_dir(),
            Action::OpenFolder(id),
        ),
        (true, "Kapağı değiştir", true, Action::PickCover(id)),
        (
            game.custom_cover.is_some(),
            "Seçtiğim kapağı kaldır",
            true,
            Action::ResetCover(id),
        ),
        (manual, "Düzenle", true, Action::EditGame(id)),
        (true, visibility, true, Action::SetHidden(id, !game.hidden)),
        (manual, "Kütüphaneden kaldır", true, Action::RemoveGame(id)),
    ] {
        if shown {
            wide_button(ui, label, enabled, chosen, action);
        }
    }
}

fn location(ui: &mut Ui, title: &str, path: &Path) {
    ui.label(RichText::new(title).font(theme::bold(14.0)));
    let path = RichText::new(path.to_string_lossy())
        .small()
        .color(theme::MUTED);
    ui.add(Label::new(path).wrap());
}

fn wide_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    chosen: Action,
    action: &mut Option<Action>,
) {
    let button = Button::new(label).min_size(vec2(ui.available_width(), 34.0));
    if ui.add_enabled(enabled, button).clicked() {
        *action = Some(chosen);
    }
}
