//! İstatistik ekranı: haftalık ve aylık oynama süresi, en çok oynanan oyunlar.

use std::collections::HashMap;

use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{
    Align, Align2, Button, CentralPanel, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin,
    Panel, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

use super::journal::{Action, ranking_rows};
use super::theme;
use crate::db::Game;
use crate::journal::Journal;
use crate::stats::{Span, Unit, grid_step};
use crate::text::{format_duration, format_month, format_range, format_short_date, short_month};

/// Grafikte aynı anda görünen hafta ya da ay sayısı
const SHOWN: u32 = 12;
const CHART_HEIGHT: f32 = 230.0;

pub struct StatisticsView {
    unit: Unit,
    /// Grafiğin son çubuğu kaç dönem önce?
    back: u32,
    /// Seçili dönemin ilk günü; seçilmediyse en yenisi gösterilir.
    selected: Option<NaiveDate>,
}

struct Bar {
    span: Span,
    seconds: i64,
}

impl StatisticsView {
    pub fn new() -> Self {
        Self {
            unit: Unit::Week,
            back: 0,
            selected: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, games: &[Game], journal: &Journal) -> Option<Action> {
        // Günlükteki gibi, raftan gizlenen oyunlar burada da görünmez.
        let games: HashMap<i64, &Game> = games
            .iter()
            .filter(|game| !game.hidden)
            .map(|game| (game.id, game))
            .collect();
        let visible = |played: Vec<(i64, i64)>| -> Vec<(&Game, i64)> {
            let games = &games;
            played
                .into_iter()
                .filter_map(|(id, seconds)| Some((*games.get(&id)?, seconds)))
                .collect()
        };
        let mut action = None;

        Panel::right("toplam")
            .resizable(false)
            .exact_size(316.0)
            .frame(theme::side_frame())
            .show_separator_line(false)
            .show(ui, |ui| {
                all_time(ui, &visible(journal.most_played(None)), &mut action);
            });

        let frame = Frame::new().fill(theme::SHELF).inner_margin(Margin {
            left: 24,
            right: 24,
            top: 16,
            bottom: 0,
        });
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.label(RichText::new("İstatistikler").font(theme::display(28.0)));
            ui.add_space(4.0);
            let today = Local::now().date_naive();
            let oldest = journal
                .sessions
                .last()
                .and_then(|session| crate::text::local_date(session.started_at));
            self.controls(ui, today, oldest);
            ui.add_space(8.0);

            let played = |span: Span| visible(journal.played_between(span.first, span.last));
            let total = |played: &[(&Game, i64)]| played.iter().map(|(_, seconds)| seconds).sum();
            let spans = self.unit.spans(today, self.back, SHOWN);
            let bars: Vec<Bar> = spans
                .into_iter()
                .map(|span| Bar {
                    span,
                    seconds: total(&played(span)),
                })
                .collect();
            let Some(newest) = bars.last() else { return };
            let chosen = bars
                .iter()
                .find(|bar| Some(bar.span.first) == self.selected)
                .unwrap_or(newest);
            if let Some(clicked) = chart(ui, self.unit, &bars, chosen.span) {
                self.selected = Some(clicked);
            }
            ui.add_space(12.0);

            let previous = chosen.span.first.pred_opt();
            let previous = previous.and_then(|day| self.unit.span(day, 0));
            let previous: Option<i64> = previous.map(|span| total(&played(span)));
            let days = journal
                .days
                .iter()
                .filter(|day| (chosen.span.first..=chosen.span.last).contains(&day.date))
                .filter(|day| {
                    let mut entries = day.entries.iter();
                    entries.any(|e| e.seconds > 0 && games.contains_key(&e.game_id))
                })
                .count();
            let current = chosen.span.last >= today;
            ui.label(RichText::new(span_title(self.unit, chosen.span)).font(theme::display(22.0)));
            if chosen.seconds == 0 {
                let text = if journal.sessions.is_empty() {
                    "Oyun Merkezi açıkken oynadığınız süre burada hafta hafta birikir."
                } else {
                    "Bu dönemde kayıtlı oynama yok."
                };
                ui.label(RichText::new(text).color(theme::MUTED));
                return;
            }
            let compared = comparison(self.unit, chosen.seconds, previous, current);
            let summary = format!(
                "{days} farklı günde toplam {}. {compared}",
                format_duration(chosen.seconds)
            );
            ui.label(RichText::new(summary).color(theme::MUTED));
            ui.add_space(4.0);
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                // Kaydırma çubuğu sürelerin üstüne gelmesin.
                ui.set_max_width(ui.available_width().min(620.0) - 16.0);
                ranking_rows(ui, &played(chosen.span), &mut action);
                ui.add_space(12.0);
            });
        });
        action
    }

    fn controls(&mut self, ui: &mut Ui, today: NaiveDate, oldest: Option<NaiveDate>) {
        let narrow = ui.available_width() < 480.0;
        ui.horizontal(|ui| {
            for (unit, label) in [(Unit::Week, "Haftalık"), (Unit::Month, "Aylık")] {
                let button = Button::selectable(self.unit == unit, label);
                if ui.add(button.min_size(vec2(96.0, 32.0))).clicked() && self.unit != unit {
                    *self = Self {
                        unit,
                        ..Self::new()
                    };
                }
            }
            if !narrow {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.paging(ui, today, oldest);
                });
            }
        });
        if narrow {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                self.paging(ui, today, oldest);
            });
        }
    }

    /// Daha eski ve daha yeni dönemlere geçiş; sağdan sola eklenir.
    fn paging(&mut self, ui: &mut Ui, today: NaiveDate, oldest: Option<NaiveDate>) {
        let name = match self.unit {
            Unit::Week => "hafta",
            Unit::Month => "ay",
        };
        let first = self.unit.span(today, self.back + SHOWN - 1);
        let has_older = oldest
            .zip(first)
            .is_some_and(|(oldest, first)| oldest < first.first);
        let newer = Button::new(format!("Sonraki {SHOWN} {name}"));
        if ui.add_enabled(self.back > 0, newer).clicked() {
            self.back = self.back.saturating_sub(SHOWN);
            self.selected = None;
        }
        let older = Button::new(format!("Önceki {SHOWN} {name}"));
        if ui.add_enabled(has_older, older).clicked() {
            self.back += SHOWN;
            self.selected = None;
        }
    }
}

fn all_time(ui: &mut Ui, ranking: &[(&Game, i64)], action: &mut Option<Action>) {
    let total: i64 = ranking.iter().map(|(_, seconds)| seconds).sum();
    ui.label(RichText::new("En çok oynananlar").font(theme::display(22.0)));
    let text = if total == 0 {
        "Henüz kayıtlı oynama yok.".to_owned()
    } else {
        format!(
            "Bütün zamanlarda toplam {}. Steam'in önceden saydığı süreler de dahildir.",
            format_duration(total)
        )
    };
    ui.label(RichText::new(text).color(theme::MUTED));
    ui.add_space(8.0);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ranking_rows(ui, ranking, action);
    });
}

fn span_title(unit: Unit, span: Span) -> String {
    match unit {
        Unit::Week => format_range(span.first, span.last),
        Unit::Month => format_month(span.first),
    }
}

fn comparison(unit: Unit, seconds: i64, previous: Option<i64>, current: bool) -> String {
    let (name, this) = match unit {
        Unit::Week => ("haftadan", "Bu hafta"),
        Unit::Month => ("aydan", "Bu ay"),
    };
    // Bitmemiş dönem öncekinden hep az görünürdü.
    if current {
        return format!("{this} henüz bitmedi.");
    }
    match previous {
        None | Some(0) => String::new(),
        Some(previous) if previous == seconds => format!("Önceki {name} farkı yok."),
        Some(previous) => {
            let direction = if seconds > previous { "fazla" } else { "az" };
            let difference = format_duration((seconds - previous).abs());
            format!("Önceki {name} {difference} {direction}.")
        }
    }
}

/// Çubuk grafiği çizer; tıklanan dönemin ilk gününü döndürür.
fn chart(ui: &mut Ui, unit: Unit, bars: &[Bar], chosen: Span) -> Option<NaiveDate> {
    const AXIS_WIDTH: f32 = 52.0;
    const LABEL_HEIGHT: f32 = 24.0;
    const VALUE_HEIGHT: f32 = 20.0;
    let small = FontId::proportional(13.0);
    let size = vec2(ui.available_width(), CHART_HEIGHT);
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    let plot = Rect::from_min_max(
        pos2(area.left() + AXIS_WIDTH, area.top() + VALUE_HEIGHT),
        pos2(area.right(), area.bottom() - LABEL_HEIGHT),
    );
    let longest = bars.iter().map(|bar| bar.seconds).max().unwrap_or(0);
    let step = grid_step(longest);
    let lines = (longest + step - 1) / step;
    let top = (lines * step).max(step) as f32;
    let y = |seconds: i64| plot.bottom() - plot.height() * seconds as f32 / top;

    for line in 0..=lines.max(1) {
        let height = y(line * step);
        let color = if line == 0 {
            theme::LINE
        } else {
            theme::SURFACE
        };
        ui.painter()
            .hline(plot.x_range(), height, Stroke::new(1.0, color));
        let text = if line == 0 {
            "0".to_owned()
        } else {
            format_duration(line * step)
        };
        ui.painter().text(
            pos2(plot.left() - 8.0, height),
            Align2::RIGHT_CENTER,
            text,
            small.clone(),
            theme::MUTED,
        );
    }

    let mut clicked = None;
    let slot = plot.width() / bars.len() as f32;
    // Dar pencerede etiketler birbirine girmesin; sonuncusu hep yazılır.
    let label_every = (44.0 / slot).ceil().max(1.0) as usize;
    for (index, bar) in bars.iter().enumerate() {
        let left = plot.left() + slot * index as f32;
        // Kısa çubuğa da kolay tıklansın diye bütün sütun tıklanabilir.
        let column = Rect::from_min_max(pos2(left, area.top()), pos2(left + slot, area.bottom()));
        let response = ui
            .interact(column, ui.scope_id().with(bar.span.first), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let title = span_title(unit, bar.span);
        let duration = if bar.seconds == 0 {
            "Oynanmadı".to_owned()
        } else {
            format_duration(bar.seconds)
        };
        let selected = bar.span == chosen;
        let spoken = format!("{title}: {duration}");
        response
            .widget_info(|| WidgetInfo::selected(Role::Button, true, selected, spoken.as_str()));
        if response.clicked() {
            clicked = Some(bar.span.first);
        }

        let color = if selected {
            theme::AMBER
        } else if response.hovered() {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let width = (slot * 0.58).clamp(4.0, 40.0);
        let center = column.center().x;
        if bar.seconds > 0 {
            let height = (plot.bottom() - y(bar.seconds)).max(2.0);
            let shape = Rect::from_min_max(
                pos2(center - width / 2.0, plot.bottom() - height),
                pos2(center + width / 2.0, plot.bottom()),
            );
            let radius = CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            };
            ui.painter().rect_filled(shape, radius, color);
            if selected {
                let font = theme::bold(13.0);
                let value = ui
                    .painter()
                    .layout_no_wrap(duration.clone(), font, theme::TEXT);
                let left = (center - value.size().x / 2.0).min(area.right() - value.size().x);
                let top = shape.top() - 4.0 - value.size().y;
                ui.painter().galley(pos2(left, top), value, theme::TEXT);
            }
        }
        let label = match unit {
            Unit::Week => format_short_date(bar.span.first),
            Unit::Month if bar.span.first.month() == 1 => bar.span.first.year().to_string(),
            Unit::Month => short_month(bar.span.first).to_owned(),
        };
        if (bars.len() - 1 - index).is_multiple_of(label_every) {
            ui.painter().text(
                pos2(center, area.bottom()),
                Align2::CENTER_BOTTOM,
                label,
                small.clone(),
                if selected { theme::TEXT } else { theme::MUTED },
            );
        }
        if response.has_focus() {
            let ring = Stroke::new(1.5, theme::TEXT);
            ui.painter()
                .rect_stroke(column, CornerRadius::same(4), ring, StrokeKind::Inside);
        }
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(title).font(theme::bold(15.0)));
            ui.label(duration);
        });
    }
    clicked
}
