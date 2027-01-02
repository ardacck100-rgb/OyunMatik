//! Sol kenar çubuğu: ekranlar arasında geçiş.

use eframe::egui::{Align, Layout, Panel, RichText, ScrollArea, Ui};

use super::library::{Input, LibraryView};
use super::theme;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Screen {
    Library,
    Journal,
    Statistics,
    Wishlist,
    Settings,
}

pub fn show(
    ui: &mut Ui,
    screen: &mut Screen,
    library: &mut LibraryView,
    input: &Input<'_>,
    wish_count: usize,
    new_version: Option<String>,
) {
    Panel::left("kenar")
        .resizable(false)
        .exact_size(220.0)
        .frame(theme::side_frame())
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.label(RichText::new("Oyun Merkezi").font(theme::display(28.0)));
            ui.add_space(12.0);
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                let selected = *screen == Screen::Settings;
                if theme::nav_button(ui, selected, "Ayarlar", None).clicked() {
                    *screen = Screen::Settings;
                }
                if let Some(version) = new_version {
                    let label = format!("Yeni sürüm: {version}");
                    if theme::nav_button(ui, false, &label, None).clicked() {
                        *screen = Screen::Settings;
                    }
                }
                for launcher in input.launchers.iter().rev().filter(|l| !l.found) {
                    let text = format!("{} bu bilgisayarda bulunamadı", launcher.source.label());
                    ui.label(RichText::new(text).small().color(theme::MUTED));
                }
                ui.add_space(8.0);
                // Küçük pencerede listeler Ayarlar'ın üstüne taşmasın, kaysın.
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        if library.filters(ui, input.games, *screen == Screen::Library) {
                            *screen = Screen::Library;
                        }
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(8.0);
                        let selected = *screen == Screen::Journal;
                        if theme::nav_button(ui, selected, "Oyun günlüğü", None).clicked() {
                            *screen = Screen::Journal;
                        }
                        let selected = *screen == Screen::Statistics;
                        if theme::nav_button(ui, selected, "İstatistikler", None).clicked() {
                            *screen = Screen::Statistics;
                        }
                        let selected = *screen == Screen::Wishlist;
                        if theme::nav_button(ui, selected, "İstek listesi", Some(wish_count))
                            .clicked()
                        {
                            *screen = Screen::Wishlist;
                        }
                    });
                });
            });
        });
}
