//! Oyun günlüğü ekranı: bütün oyunların gün gün dökümü ve oynama süreleri.

use std::collections::HashMap;

use chrono::{Days, Local, NaiveDate};
use eframe::egui::{
    Align, Button, CentralPanel, CornerRadius, Frame, Label, Layout, Margin, Panel, Rect, RichText,
    ScrollArea, Sense, Ui, vec2,
};

use super::game_journal::thumbnail;
use super::library::paint_mini;
use super::theme;
use crate::db::Game;
use crate::images::Images;
use crate::journal::{Entry, Journal};
use crate::text::{format_day, format_duration, format_time};

const DAYS_PER_PAGE: usize = 30;
const TOP_GAMES: usize = 10;

pub enum Action {
    OpenGame(i64),
    OpenScreenshot(i64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Period {
    Week,
    Month,
    All,
}

impl Period {
    fn start(self, today: NaiveDate) -> Option<NaiveDate> {
        let days = match self {
            Self::Week => 6,
            Self::Month => 29,
            Self::All => return None,
        };
        today.checked_sub_days(Days::new(days))
    }
}

pub struct JournalView {
    period: Period,
    shown_days: usize,
}

impl JournalView {
    pub fn new() -> Self {
        Self {
            period: Period::Week,
            shown_days: DAYS_PER_PAGE,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        games: &[Game],
        journal: &Journal,
        images: &mut Images,
    ) -> Option<Action> {
        // Raftan gizlenen oyunlar burada da görünmez.
        let games: HashMap<i64, &Game> = games
            .iter()
            .filter(|game| !game.hidden)
            .map(|game| (game.id, game))
            .collect();
        let today = Local::now().date_naive();
        let mut action = None;

        Panel::right("süreler")
            .resizable(false)
            .exact_size(316.0)
            .frame(theme::side_frame())
            .show_separator_line(false)
            .show(ui, |ui| {
                self.ranking(ui, &games, journal, today, &mut action)
            });

        let frame = Frame::new().fill(theme::SHELF).inner_margin(Margin {
            left: 24,
            right: 16,
            top: 16,
            bottom: 0,
        });
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.label(RichText::new("Oyun günlüğü").font(theme::display(28.0)));
            ui.add_space(4.0);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let mut days = journal
                    .days
                    .iter()
                    .map(|day| {
                        let entries: Vec<_> = day
                            .entries
                            .iter()
                            .filter_map(|entry| Some((entry, *games.get(&entry.game_id)?)))
                            .collect();
                        (day.date, entries)
                    })
                    .filter(|(_, entries)| !entries.is_empty())
                    .peekable();
                if days.peek().is_none() {
                    empty(ui);
                    return;
                }
                for (date, entries) in days.by_ref().take(self.shown_days) {
                    day_heading(ui, date, today, &entries);
                    for (entry, game) in entries {
                        entry_row(ui, entry, game, images, &mut action);
                    }
                    ui.add_space(16.0);
                }
                if days.peek().is_some() && ui.button("Daha eski günleri göster").clicked() {
                    self.shown_days += DAYS_PER_PAGE;
                }
                ui.add_space(12.0);
            });
        });
        action
    }

    fn ranking(
        &mut self,
        ui: &mut Ui,
        games: &HashMap<i64, &Game>,
        journal: &Journal,
        today: NaiveDate,
        action: &mut Option<Action>,
    ) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
            for (period, label) in [
                (Period::Week, "7 gün"),
                (Period::Month, "30 gün"),
                (Period::All, "Tümü"),
            ] {
                let selected = self.period == period;
                let button = Button::selectable(selected, label).min_size(vec2(width, 32.0));
                if ui.add(button).clicked() {
                    self.period = period;
                }
            }
        });
        let ranking: Vec<_> = journal
            .most_played(self.period.start(today))
            .into_iter()
            .filter_map(|(id, seconds)| Some((*games.get(&id)?, seconds)))
            .collect();
        let total: i64 = ranking.iter().map(|(_, seconds)| seconds).sum();
        ui.add_space(8.0);
        let caption = match self.period {
            Period::Week => "Son 7 günde oynadığınız süre",
            Period::Month => "Son 30 günde oynadığınız süre",
            Period::All => "Toplam oynadığınız süre (Steam'in saydıklarıyla)",
        };
        ui.label(RichText::new(caption).color(theme::MUTED));
        let text = if total == 0 {
            "Henüz yok".to_owned()
        } else {
            format_duration(total)
        };
        ui.label(RichText::new(text).font(theme::display(34.0)));
        ui.add_space(8.0);

        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ranking_rows(ui, &ranking, action);
        });
    }
}

/// Oyunlar ve en uzununa oranla çizilen süreleri.
pub(super) fn ranking_rows(ui: &mut Ui, ranking: &[(&Game, i64)], action: &mut Option<Action>) {
    let longest = ranking.first().map_or(1, |(_, seconds)| *seconds).max(1);
    for (game, seconds) in ranking.iter().take(TOP_GAMES) {
        let duration = format_duration(*seconds);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(duration).small());
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        game_link(ui, game, 15.0, action);
                    });
                });
            });
            let size = vec2(ui.available_width(), 6.0);
            let (track, _) = ui.allocate_exact_size(size, Sense::hover());
            let share = *seconds as f32 / longest as f32;
            let bar = vec2((track.width() * share).max(6.0), track.height());
            let bar = Rect::from_min_size(track.min, bar);
            let radius = CornerRadius::same(3);
            ui.painter().rect_filled(track, radius, theme::SURFACE);
            ui.painter().rect_filled(bar, radius, theme::MUTED);
        });
        ui.add_space(4.0);
    }
}

fn day_heading(ui: &mut Ui, date: NaiveDate, today: NaiveDate, entries: &[(&Entry, &Game)]) {
    let played: i64 = entries.iter().map(|(entry, _)| entry.seconds).sum();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format_day(date, today)).font(theme::display(22.0)));
        if played > 0 {
            ui.label(RichText::new(format_duration(played)).color(theme::MUTED));
        }
    });
}

fn entry_row(
    ui: &mut Ui,
    entry: &Entry,
    game: &Game,
    images: &mut Images,
    action: &mut Option<Action>,
) {
    let frame = Frame::new()
        .fill(theme::SURFACE)
        .corner_radius(5)
        .inner_margin(Margin::same(12));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width() - 8.0);
        ui.horizontal_top(|ui| {
            let (cover, _) = ui.allocate_exact_size(vec2(48.0, 72.0), Sense::hover());
            paint_mini(ui, cover, game, images);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if entry.seconds > 0 {
                            let duration = format_duration(entry.seconds);
                            ui.label(RichText::new(duration).font(theme::display(20.0)));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            game_link(ui, game, 17.0, action);
                        });
                    });
                });
                if !entry.sessions.is_empty() {
                    let times: Vec<_> = entry
                        .sessions
                        .iter()
                        .map(|s| {
                            format!("{}–{}", format_time(s.started_at), format_time(s.ended_at))
                        })
                        .collect();
                    let times = RichText::new(times.join(", ")).small();
                    ui.add(Label::new(times.color(theme::MUTED)).wrap());
                }
                for note in &entry.notes {
                    ui.add(Label::new(&note.text).wrap());
                }
                if !entry.screenshots.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for shot in &entry.screenshots {
                            if thumbnail(ui, vec2(144.0, 81.0), shot, images) {
                                *action = Some(Action::OpenScreenshot(shot.id));
                            }
                        }
                    });
                }
            });
        });
    });
}

/// Tıklanınca oyunun günlüğünü açan ad.
fn game_link(ui: &mut Ui, game: &Game, size: f32, action: &mut Option<Action>) {
    let name = RichText::new(&game.name).font(theme::bold(size));
    let button = Button::new(name.color(theme::TEXT)).frame(false).truncate();
    let response = ui
        .add(button)
        .on_hover_cursor(eframe::egui::CursorIcon::PointingHand)
        .on_hover_text("Oyunun günlüğünü aç");
    if response.clicked() {
        *action = Some(Action::OpenGame(game.id));
    }
}

fn empty(ui: &mut Ui) {
    ui.add_space(ui.available_height() * 0.28);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Günlük henüz boş").font(theme::display(28.0)));
        ui.scope(|ui| {
            ui.set_max_width(420.0);
            let text = "Bir oyun açın; oynadığınız süre burada gün gün birikir. Not ve ekran \
                        görüntüsü eklemek için oyunun Günlük bölümünü kullanın.";
            ui.label(RichText::new(text).color(theme::MUTED));
        });
    });
}
