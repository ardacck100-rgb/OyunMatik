//! İstek listesi ekranı: oyun arama, fiyatlar ve hedef fiyat.

use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, ComboBox, CornerRadius, CursorIcon, FontId,
    Frame, Id, Key, Label, Layout, Margin, Panel, Rect, RichText, Role, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, TextEdit, Ui, WidgetInfo, pos2, vec2,
};

use super::theme;
use crate::db::Wish;
use crate::itad::{Deal, SearchHit};
use crate::money::{LIRA, Money, currency_label, parse_cents};
use crate::prices::CHECK_HOURS;
use crate::text::format_date;

pub enum Action {
    Search(String),
    Add(SearchHit),
    Remove(i64),
    SetTarget(i64, Option<Money>),
    Refresh,
    OpenUrl(String),
    OpenWebsite,
    OpenSettings,
}

pub struct Input<'a> {
    pub wishes: &'a [Wish],
    pub has_key: bool,
    pub checking: bool,
    /// Son otomatik denetimin hatası
    pub problem: Option<&'a str>,
}

enum Results {
    None,
    Searching,
    Found { query: String, hits: Vec<SearchHit> },
}

/// Seçili oyunun hedef fiyat kutusu.
struct TargetEditor {
    wish: i64,
    text: String,
    currency: String,
}

pub struct DealsView {
    query: String,
    results: Results,
    selected: Option<i64>,
    editor: Option<TargetEditor>,
}

impl DealsView {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            results: Results::None,
            selected: None,
            editor: None,
        }
    }

    pub fn select(&mut self, id: i64) {
        self.selected = Some(id);
    }

    pub fn search_finished(&mut self, query: String, hits: Option<Vec<SearchHit>>) {
        self.results = match hits {
            Some(hits) => Results::Found { query, hits },
            None => Results::None,
        };
    }

    pub fn show(&mut self, ui: &mut Ui, input: &Input<'_>) -> Option<Action> {
        let mut action = None;
        if !input.wishes.iter().any(|w| Some(w.id) == self.selected) {
            self.selected = input.wishes.first().map(|wish| wish.id);
        }
        let selected = input.wishes.iter().find(|w| Some(w.id) == self.selected);
        if let Some(wish) = selected {
            Panel::right("istek")
                .resizable(false)
                .exact_size(316.0)
                .frame(theme::side_frame())
                .show_separator_line(false)
                .show(ui, |ui| self.details(ui, wish, &mut action));
        }

        let frame = Frame::new().fill(theme::SHELF).inner_margin(Margin {
            left: 24,
            right: 16,
            top: 16,
            bottom: 12,
        });
        CentralPanel::default().frame(frame).show(ui, |ui| {
            if !input.has_key {
                no_key(ui, &mut action);
                return;
            }
            self.toolbar(ui, input, &mut action);
            Panel::bottom("fiyat-kaynagi")
                .frame(Frame::new())
                .resizable(false)
                .show_separator_line(false)
                .show(ui, |ui| footer(ui, input, &mut action));
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(4.0);
                self.search_results(ui, input, &mut action);
                if input.wishes.is_empty() && matches!(self.results, Results::None) {
                    ui.add_space(ui.available_height() * 0.28);
                    message(
                        ui,
                        "İstek listeniz boş",
                        "Yukarıdan bir oyun arayıp ekleyin. Hedef fiyat verirseniz, fiyat o tutara \
                         inince bildirim gelir.",
                    );
                }
                for wish in input.wishes {
                    self.wish_row(ui, wish);
                }
            });
        });
        action
    }

    fn toolbar(&mut self, ui: &mut Ui, input: &Input<'_>, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(Id::unique("istek-arama"))
                    .hint_text("Eklemek için oyun ara")
                    .desired_width(260.0)
                    .margin(Margin::symmetric(10, 7)),
            );
            let searching = matches!(self.results, Results::Searching);
            let ready = !self.query.trim().is_empty() && !searching;
            let label = if searching { "Aranıyor…" } else { "Ara" };
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let clicked = ui.add_enabled(ready, Button::new(label)).clicked();
            if ready && (entered || clicked) {
                self.results = Results::Searching;
                *action = Some(Action::Search(self.query.trim().to_owned()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if input.checking {
                    "Yenileniyor…"
                } else {
                    "Fiyatları yenile"
                };
                let ready = !input.checking && !input.wishes.is_empty();
                if ui.add_enabled(ready, Button::new(label)).clicked() {
                    *action = Some(Action::Refresh);
                }
            });
        });
        ui.add_space(8.0);
    }

    fn search_results(&mut self, ui: &mut Ui, input: &Input<'_>, action: &mut Option<Action>) {
        let Results::Found { query, hits } = &self.results else {
            return;
        };
        let mut close = false;
        ui.horizontal(|ui| {
            let title = if hits.is_empty() {
                format!("“{query}” bulunamadı")
            } else {
                format!("“{query}” için sonuçlar")
            };
            ui.label(RichText::new(title).font(theme::bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.button("Sonuçları kapat").clicked();
            });
        });
        for hit in hits {
            ui.horizontal(|ui| {
                let listed = input.wishes.iter().any(|wish| wish.itad_id == hit.id);
                let label = if listed { "Listede" } else { "Ekle" };
                let button = Button::new(label).min_size(vec2(72.0, 30.0));
                if ui.add_enabled(!listed, button).clicked() {
                    *action = Some(Action::Add(hit.clone()));
                }
                if let Some(note) = hit.note {
                    ui.label(RichText::new(note).small().color(theme::MUTED));
                }
                ui.add(Label::new(&hit.title).truncate());
            });
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        if close {
            self.results = Results::None;
        }
    }

    fn wish_row(&mut self, ui: &mut Ui, wish: &Wish) {
        let size = vec2(ui.available_width() - 8.0, 68.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let response = ui
            .interact(rect, Id::unique(("istek", wish.id)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &wish.title));
        if response.clicked() {
            self.selected = Some(wish.id);
        }
        if !ui.is_rect_visible(rect) {
            return;
        }

        let selected = self.selected == Some(wish.id);
        let radius = CornerRadius::same(5);
        let painter = ui.painter();
        let fill = if response.hovered() {
            theme::SURFACE_HOVER
        } else {
            theme::SURFACE
        };
        painter.rect_filled(rect, radius, fill);
        if selected || response.has_focus() {
            let color = if selected { theme::AMBER } else { theme::TEXT };
            let stroke = Stroke::new(2.0, color);
            painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
        }

        let best = cheapest_per_currency(wish);
        let inner = rect.shrink2(vec2(14.0, 12.0));
        let price_left = paint_prices(ui, inner, wish, &best);

        let text = Rect::from_min_max(inner.min, pos2(price_left - 16.0, inner.max.y));
        let painter = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
        painter.text(
            text.left_top(),
            Align2::LEFT_TOP,
            &wish.title,
            theme::bold(17.0),
            theme::TEXT,
        );
        let target = wish.target.as_ref().map(|target| format!("Hedef {target}"));
        let shop = best.first().map(|deal| match deal.cut {
            0 => deal.shop.clone(),
            cut => format!("{}, %{cut} indirim", deal.shop),
        });
        let note = [shop, target]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("   ");
        painter.text(
            text.left_bottom(),
            Align2::LEFT_BOTTOM,
            note,
            FontId::proportional(14.0),
            theme::MUTED,
        );
    }

    fn details(&mut self, ui: &mut Ui, wish: &Wish, action: &mut Option<Action>) {
        ScrollArea::vertical()
            .id_salt(wish.id)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.add(Label::new(RichText::new(&wish.title).font(theme::display(26.0))).wrap());
                if let Some(low) = &wish.history_low {
                    let text = format!("Bugüne kadarki en düşük fiyat {low}");
                    ui.label(RichText::new(text).color(theme::MUTED));
                }
                ui.add_space(8.0);
                self.target_editor(ui, wish, action);

                ui.add_space(12.0);
                ui.label(RichText::new("Mağazalar").font(theme::bold(15.0)));
                if wish.deals.is_empty() {
                    let text = match wish.checked_at {
                        Some(_) => "Türkiye'de satışta olan bir mağaza bulunamadı.",
                        None => "Fiyatlar henüz alınmadı.",
                    };
                    ui.label(RichText::new(text).color(theme::MUTED));
                }
                for deal in &wish.deals {
                    deal_row(ui, deal, action);
                }

                ui.add_space(12.0);
                let remove =
                    Button::new("Listeden çıkar").min_size(vec2(ui.available_width(), 34.0));
                if ui.add(remove).clicked() {
                    *action = Some(Action::Remove(wish.id));
                }
            });
    }

    fn target_editor(&mut self, ui: &mut Ui, wish: &Wish, action: &mut Option<Action>) {
        // Yalnızca oyunun satıldığı para birimleri sunulur; kur çevrilmez.
        let mut currencies: Vec<&str> = Vec::new();
        for deal in &wish.deals {
            if !currencies.contains(&deal.price.currency.as_str()) {
                currencies.push(&deal.price.currency);
            }
        }
        if currencies.is_empty() {
            currencies.push(LIRA);
        }
        if let Some(target) = &wish.target
            && !currencies.contains(&target.currency.as_str())
        {
            currencies.push(&target.currency);
        }

        let stale = self.editor.as_ref().is_none_or(|editor| {
            editor.wish != wish.id
                // Fiyatlar sonradan geldiyse varsayılan birim güncellenir.
                || (editor.text.is_empty() && !currencies.contains(&editor.currency.as_str()))
        });
        if stale {
            let target = wish.target.as_ref();
            self.editor = Some(TargetEditor {
                wish: wish.id,
                text: target.map(Money::amount).unwrap_or_default(),
                currency: target.map_or(currencies[0], |t| &t.currency).to_owned(),
            });
        }
        let Some(editor) = &mut self.editor else {
            return;
        };

        let label = ui.label(RichText::new("Hedef fiyat").font(theme::bold(15.0)));
        let mut entered = false;
        ui.horizontal(|ui| {
            let field = ui
                .add(
                    TextEdit::singleline(&mut editor.text)
                        .id(Id::unique(("hedef", wish.id)))
                        .hint_text("Örneğin 250")
                        .desired_width(150.0)
                        .margin(Margin::symmetric(10, 7)),
                )
                .labelled_by(label.id);
            entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if currencies.len() > 1 {
                ComboBox::from_id_salt("para-birimi")
                    .width(70.0)
                    .selected_text(currency_label(&editor.currency))
                    .show_ui(ui, |ui| {
                        for code in &currencies {
                            let label = currency_label(code);
                            ui.selectable_value(&mut editor.currency, (*code).to_owned(), label);
                        }
                    });
            } else {
                ui.label(currency_label(&editor.currency));
            }
        });

        let cents = parse_cents(&editor.text);
        let target = cents.map(|cents| Money::new(cents, &editor.currency));
        if cents.is_none() && !editor.text.trim().is_empty() {
            let hint = "Tutarı 249,90 gibi yazın.";
            ui.label(RichText::new(hint).small().color(theme::DANGER));
        } else if currencies[0] != LIRA && !wish.deals.is_empty() {
            let hint = format!(
                "Bu oyunun TL fiyatı yok; fiyatlar {} olarak geliyor.",
                currencies.join(", ")
            );
            ui.label(RichText::new(hint).small().color(theme::MUTED));
        }

        let mut clear = false;
        ui.horizontal(|ui| {
            let ready = target.is_some() && target != wish.target;
            let save = theme::primary_button(ui, "Hedefi kaydet", ready, 130.0);
            if ready && (save.clicked() || entered) {
                *action = Some(Action::SetTarget(wish.id, target));
            }
            if wish.target.is_some() && ui.button("Hedefi kaldır").clicked() {
                clear = true;
            }
        });
        if clear {
            self.editor = None;
            *action = Some(Action::SetTarget(wish.id, None));
        }
    }
}

/// Her para biriminin en ucuz teklifi. Birimler birbirine çevrilmediği için
/// hangisinin daha ucuz olduğuna kullanıcı karar verir.
fn cheapest_per_currency(wish: &Wish) -> Vec<&Deal> {
    let mut best: Vec<&Deal> = Vec::new();
    for deal in &wish.deals {
        if !best.iter().any(|b| b.price.currency == deal.price.currency) {
            best.push(deal);
        }
    }
    best
}

/// Fiyatları satırın sağına yazar; hedefe inen fiyat etiket içinde görünür.
/// Kullanılan alanın sol kenarını döndürür.
fn paint_prices(ui: &Ui, rect: Rect, wish: &Wish, best: &[&Deal]) -> f32 {
    let painter = ui.painter();
    if best.is_empty() {
        let text = if wish.checked_at.is_some() {
            "Satışta değil"
        } else {
            "Fiyat bekleniyor"
        };
        let drawn = painter.text(
            rect.right_center(),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(14.0),
            theme::MUTED,
        );
        return drawn.left();
    }

    let mut left = rect.right();
    for deal in best.iter().take(3) {
        let reached = wish.target.as_ref().is_some_and(|t| t.covers(&deal.price));
        let (ink, old_ink) = if reached {
            (theme::ON_AMBER, theme::ON_AMBER)
        } else {
            (theme::TEXT, theme::MUTED)
        };
        let price = painter.layout_no_wrap(deal.price.to_string(), theme::display(22.0), ink);
        let old = (deal.cut > 0).then(|| {
            let font = FontId::proportional(13.0);
            painter.layout_no_wrap(deal.regular.to_string(), font, old_ink)
        });
        let old_size = old.as_ref().map_or(vec2(0.0, 0.0), |old| old.size());
        let width = price.size().x.max(old_size.x);
        let height = price.size().y + old_size.y;
        let area = Rect::from_min_size(
            pos2(left - width - 10.0, rect.center().y - height / 2.0),
            vec2(width, height),
        );
        if reached {
            paint_tag(painter, area.expand2(vec2(10.0, 4.0)));
        }
        if let Some(old) = old {
            let at = pos2(area.right() - old_size.x, area.top());
            painter.galley(at, old, old_ink);
            let y = at.y + old_size.y / 2.0;
            painter.hline(at.x..=area.right(), y, Stroke::new(1.0, old_ink));
        }
        let at = pos2(area.right() - price.size().x, area.top() + old_size.y);
        painter.galley(at, price, ink);
        left = area.left() - 30.0;
    }
    left + 10.0
}

/// Sol ucu sivri, delikli fiyat etiketi.
fn paint_tag(painter: &egui::Painter, rect: Rect) {
    let tip = 12.0;
    let points = vec![
        pos2(rect.left() - tip, rect.center().y),
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    painter.add(Shape::convex_polygon(points, theme::AMBER, Stroke::NONE));
    let hole = pos2(rect.left() - 1.0, rect.center().y);
    painter.circle_filled(hole, 2.5, Color32::from_rgb(0x5A, 0x43, 0x10));
}

fn deal_row(ui: &mut Ui, deal: &Deal, action: &mut Option<Action>) {
    let frame = Frame::new()
        .fill(theme::SHELF)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            let price = RichText::new(deal.price.to_string()).font(theme::bold(16.0));
            ui.label(price);
            if deal.cut > 0 {
                let old = RichText::new(deal.regular.to_string())
                    .small()
                    .strikethrough();
                ui.label(old.color(theme::MUTED));
                ui.label(RichText::new(format!("%{} indirim", deal.cut)).small());
            }
        });
        if let Some(voucher) = &deal.voucher {
            ui.label(RichText::new(format!("Kupon koduyla: {voucher}")).small());
        }
        let label = Button::new(&deal.shop)
            .right_text("Mağazaya git")
            .truncate();
        if ui
            .add(label.min_size(vec2(ui.available_width(), 30.0)))
            .clicked()
        {
            *action = Some(Action::OpenUrl(deal.url.clone()));
        }
    });
}

fn no_key(ui: &mut Ui, action: &mut Option<Action>) {
    ui.add_space(ui.available_height() * 0.28);
    message(
        ui,
        "Fiyatlar için API anahtarı gerekiyor",
        "Oyun fiyatları IsThereAnyDeal'den alınır. Anahtarınızı bir kez Ayarlar'a girmeniz yeterli.",
    );
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        if theme::primary_button(ui, "Ayarları aç", true, 140.0).clicked() {
            *action = Some(Action::OpenSettings);
        }
    });
}

fn message(ui: &mut Ui, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).font(theme::display(28.0)));
        ui.scope(|ui| {
            ui.set_max_width(420.0);
            ui.label(RichText::new(text).color(theme::MUTED));
        });
    });
}

fn footer(ui: &mut Ui, input: &Input<'_>, action: &mut Option<Action>) {
    ui.add_space(8.0);
    if let Some(problem) = input.problem {
        ui.label(RichText::new(problem).small().color(theme::DANGER));
    }
    ui.horizontal(|ui| {
        let checked = input.wishes.iter().filter_map(|wish| wish.checked_at).min();
        let text = match checked {
            Some(time) => format!(
                "Fiyatlar {} itibarıyla; {CHECK_HOURS} saatte bir yenilenir. Kaynak:",
                format_date(time)
            ),
            None => "Fiyat kaynağı:".to_owned(),
        };
        ui.label(RichText::new(text).small().color(theme::MUTED));
        if ui
            .link(RichText::new("IsThereAnyDeal.com").small())
            .clicked()
        {
            *action = Some(Action::OpenWebsite);
        }
    });
}
