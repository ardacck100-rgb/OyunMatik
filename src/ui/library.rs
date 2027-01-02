//! Kütüphane ekranı: filtreler, oyun rafı ve seçili oyunun paneli.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Panel, Pos2, Rect, RichText, Role, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, TextEdit, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use super::details::{self, Tab};
use super::game_journal::GameJournal;
use super::theme;
use crate::db::{Backup, Game, Source};
use crate::images::{Images, Picture, Scale};
use crate::journal::Journal;
use crate::save_finder::Search;
use crate::text::fold;

/// Kullanıcının ekranda istediği işlem; `App` tarafından yerine getirilir.
#[derive(Debug, Clone)]
pub enum Action {
    Rescan,
    AddGame,
    Play(i64),
    OpenFolder(i64),
    SetHidden(i64, bool),
    EditGame(i64),
    RemoveGame(i64),
    PickCover(i64),
    ResetCover(i64),
    PickSaveDir(i64),
    /// Son oynamada değişen dosyalardan kayıt klasörünü arar.
    FindSaveDir(i64),
    UseSaveDir(i64, PathBuf),
    OpenPath(PathBuf),
    StopBackups(i64),
    BackUpNow(i64),
    OpenBackups(i64),
    /// Yedeğin kimliği
    RestoreBackup(i64),
    DeleteBackup(i64),
    SaveNote {
        game_id: i64,
        /// Düzenlenen not; yeni notta boş.
        note: Option<i64>,
        text: String,
    },
    DeleteNote(i64),
    DeleteSession(i64),
    PickScreenshots(i64),
    PasteScreenshot(i64),
    OpenScreenshot(i64),
    /// Oyunun görüntü klasörü
    OpenScreenshots(i64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Filter {
    All,
    From(Source),
    NotInstalled,
    Hidden,
}

impl Filter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "Tüm oyunlar",
            Self::From(Source::Manual) => "Elle eklenenler",
            Self::From(source) => source.label(),
            Self::NotInstalled => "Kurulu olmayanlar",
            Self::Hidden => "Gizlenenler",
        }
    }

    fn accepts(self, game: &Game) -> bool {
        // Elle eklenen oyunun dosyası kaybolsa da raftan düşmez; panelinde
        // ne yapılacağı yazar.
        let on_shelf = game.installed || game.source == Source::Manual;
        match self {
            Self::Hidden => game.hidden,
            _ if game.hidden => false,
            Self::All => on_shelf,
            Self::From(source) => on_shelf && game.source == source,
            Self::NotInstalled => !game.installed,
        }
    }
}

/// Son taramada mağaza istemcilerinin durumu.
#[derive(Debug, Clone, Copy)]
pub struct LauncherState {
    pub source: Source,
    pub found: bool,
}

/// Ekranın dışarıdan okuduğu veriler.
pub struct Input<'a> {
    pub games: &'a [Game],
    pub launchers: &'a [LauncherState],
    pub backups: &'a [Backup],
    pub journal: &'a Journal,
    /// Şu anda çalışan oyunlar.
    pub running: &'a HashSet<i64>,
    /// Yedeği alınan ya da geri yüklenen oyunlar.
    pub busy: &'a HashSet<i64>,
    /// Kayıt klasörü aramaları
    pub save_searches: &'a HashMap<i64, Search>,
    pub scanning: bool,
}

pub struct LibraryView {
    filter: Filter,
    search: String,
    selected: Option<i64>,
    tab: Tab,
    pub journal: GameJournal,
}

impl LibraryView {
    pub fn new() -> Self {
        Self {
            filter: Filter::All,
            search: String::new(),
            selected: None,
            tab: Tab::Saves,
            journal: GameJournal::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, input: &Input<'_>, images: &mut Images) -> Option<Action> {
        let mut action = None;
        if ui.input(|i| i.key_pressed(Key::F5)) && !input.scanning {
            action = Some(Action::Rescan);
        }

        let visible = self.visible_games(input.games);
        // Panel her zaman raftaki bir oyunu gösterir; liste boşsa son seçim kalır.
        if let Some(first) = visible.first()
            && !visible.iter().any(|game| Some(game.id) == self.selected)
        {
            self.selected = Some(first.id);
        }
        if let Some(game) = input.games.iter().find(|g| Some(g.id) == self.selected) {
            Panel::right("oyun")
                .resizable(false)
                .exact_size(316.0)
                .frame(theme::side_frame())
                .show_separator_line(false)
                .show(ui, |ui| {
                    details::show(
                        ui,
                        game,
                        input,
                        &mut self.tab,
                        &mut self.journal,
                        images,
                        &mut action,
                    )
                });
        }

        let shelf = Frame::new().fill(theme::SHELF).inner_margin(Margin {
            left: 18,
            right: 8,
            top: 16,
            bottom: 0,
        });
        egui::CentralPanel::default().frame(shelf).show(ui, |ui| {
            self.toolbar(ui, input, &mut action);
            ui.add_space(8.0);
            if visible.is_empty() {
                self.empty(ui, input, &mut action);
            } else {
                self.shelf(ui, &visible, images, &mut action);
            }
        });
        action
    }

    /// Oyunu seçer ve filtre yüzünden görünmez kalmaması için bütün rafı açar.
    pub fn reveal(&mut self, id: i64) {
        self.filter = Filter::All;
        self.search.clear();
        self.selected = Some(id);
    }

    pub fn open_saves(&mut self, id: i64) {
        self.reveal(id);
        self.tab = Tab::Saves;
    }

    pub fn open_journal(&mut self, id: i64) {
        self.reveal(id);
        self.open_journal_tab();
    }

    pub fn open_journal_tab(&mut self) {
        self.tab = Tab::Journal;
    }

    /// Paneli açık olan oyun.
    pub fn selected(&self) -> Option<i64> {
        self.selected
    }

    /// Paneli açık ve günlüğü görünen oyun.
    pub fn open_journal_of(&self) -> Option<i64> {
        self.selected.filter(|_| self.tab == Tab::Journal)
    }

    fn visible_games<'a>(&self, games: &'a [Game]) -> Vec<&'a Game> {
        let search = fold(self.search.trim());
        games
            .iter()
            .filter(|game| self.filter.accepts(game) && fold(&game.name).contains(&search))
            .collect()
    }

    /// Kenar çubuğundaki listeler. Birine tıklanırsa `true` döner.
    pub fn filters(&mut self, ui: &mut Ui, games: &[Game], active: bool) -> bool {
        let mut chosen = false;
        let sources = Source::ALL.into_iter().map(Filter::From);
        let filters = std::iter::once(Filter::All)
            .chain(sources)
            .chain([Filter::NotInstalled, Filter::Hidden]);
        for filter in filters {
            let count = games.iter().filter(|g| filter.accepts(g)).count();
            let optional = !matches!(
                filter,
                Filter::All | Filter::From(Source::Steam | Source::Epic | Source::Manual)
            );
            if optional && count == 0 && self.filter != filter {
                continue;
            }
            let selected = active && self.filter == filter;
            if theme::nav_button(ui, selected, filter.label(), Some(count)).clicked() {
                self.filter = filter;
                chosen = true;
            }
        }
        chosen
    }

    fn toolbar(&mut self, ui: &mut Ui, input: &Input<'_>, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            // Dar pencerede sağdaki düğmelere yer kalır.
            let width = (ui.available_width() - 270.0).clamp(80.0, 260.0);
            let search = ui.add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Oyun ara")
                    .desired_width(width)
                    .margin(Margin::symmetric(10, 7)),
            );
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
                search.request_focus();
            }
            if !self.search.is_empty() && ui.button("Temizle").clicked() {
                self.search.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.0);
                if ui.button("Oyun ekle").clicked() {
                    *action = Some(Action::AddGame);
                }
                let label = if input.scanning {
                    "Taranıyor…"
                } else {
                    "Yeniden tara"
                };
                let rescan = ui
                    .add_enabled(!input.scanning, Button::new(label))
                    .on_hover_text("Kurulu oyunları şimdi yeniden arar (F5)");
                if rescan.clicked() {
                    *action = Some(Action::Rescan);
                }
            });
        });
    }

    fn empty(&mut self, ui: &mut Ui, input: &Input<'_>, action: &mut Option<Action>) {
        let (title, hint) = if input.games.is_empty() && input.scanning {
            (
                "Oyunlar aranıyor",
                "Oyun mağazalarının kayıtları taranıyor.".to_owned(),
            )
        } else if !self.search.trim().is_empty() {
            (
                "Eşleşen oyun yok",
                format!("“{}” bu listede bulunamadı.", self.search.trim()),
            )
        } else if self.filter == Filter::All {
            (
                "Rafta henüz oyun yok",
                "Steam ve Epic Games gibi mağazalardan kurduğunuz oyunlar burada kendiliğinden görünür. \
                 Başka yerden kurduklarınızı dosyasını seçerek ekleyebilirsiniz."
                    .to_owned(),
            )
        } else {
            (
                "Bu listede oyun yok",
                "Soldan başka bir liste seçin.".to_owned(),
            )
        };

        ui.add_space(ui.available_height() * 0.28);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(title).font(theme::display(28.0)));
            ui.scope(|ui| {
                ui.set_max_width(400.0);
                ui.label(RichText::new(hint).color(theme::MUTED));
            });
            ui.add_space(8.0);
            if !self.search.trim().is_empty() {
                if ui.button("Aramayı temizle").clicked() {
                    self.search.clear();
                }
            } else if matches!(self.filter, Filter::All | Filter::From(Source::Manual))
                && !input.scanning
                && theme::primary_button(ui, "Oyun ekle", true, 140.0).clicked()
            {
                *action = Some(Action::AddGame);
            }
        });
    }

    fn shelf(
        &mut self,
        ui: &mut Ui,
        games: &[&Game],
        images: &mut Images,
        action: &mut Option<Action>,
    ) {
        const GAP: f32 = 18.0;
        const MIN_WIDTH: f32 = 142.0;
        const TITLE_HEIGHT: f32 = 26.0;

        // Kaydırma çubuğuna yer bırakılır ki kutular altında kalmasın.
        let available = ui.available_width() - 22.0;
        let columns = ((available + GAP) / (MIN_WIDTH + GAP)).floor().max(1.0);
        let width = ((available + GAP) / columns - GAP).floor();
        let row_height = width * 1.5 + TITLE_HEIGHT;
        let columns = columns as usize;

        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ScrollArea::vertical()
            .auto_shrink(false)
            // Seçim çerçevesi kutunun dışına taşar; kenarda kesilmesin.
            .content_margin(Margin {
                left: 6,
                right: 0,
                top: 6,
                bottom: 12,
            })
            .show_rows(ui, row_height, games.len().div_ceil(columns), |ui, rows| {
                for row in rows {
                    ui.horizontal(|ui| {
                        for game in games.iter().skip(row * columns).take(columns) {
                            self.game_box(ui, game, vec2(width, row_height), images, action);
                        }
                    });
                }
            });
    }

    fn game_box(
        &mut self,
        ui: &mut Ui,
        game: &Game,
        size: egui::Vec2,
        images: &mut Images,
        action: &mut Option<Action>,
    ) {
        // Kimlik oyuna bağlı: liste kayınca çift tıklama başka oyuna geçmez.
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let id = Id::unique(("oyun", game.id));
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &game.name));

        if response.clicked() {
            self.selected = Some(game.id);
        }
        if response.double_clicked() && game.installed {
            *action = Some(Action::Play(game.id));
        }
        if response.has_focus() && response.gained_focus() {
            response.scroll_to_me(None);
        }

        let cover = Rect::from_min_size(rect.min, vec2(size.x, size.x * 1.5));
        paint_box(ui, cover, game, images);
        let selected = self.selected == Some(game.id);
        if selected || response.has_focus() {
            ui.painter().rect_stroke(
                cover.expand(2.0),
                CornerRadius::same(7),
                Stroke::new(
                    if selected { 3.0 } else { 2.0 },
                    if selected { theme::AMBER } else { theme::TEXT },
                ),
                StrokeKind::Outside,
            );
        } else if response.hovered() {
            ui.painter().rect_stroke(
                cover,
                CornerRadius::same(5),
                Stroke::new(1.5, theme::MUTED),
                StrokeKind::Outside,
            );
        }

        let color = if selected { theme::TEXT } else { theme::MUTED };
        let title = wrapped(&game.name, FontId::proportional(14.0), color, size.x, 1);
        let galley = ui.painter().layout_job(title);
        ui.painter()
            .galley(cover.left_bottom() + vec2(0.0, 8.0), galley, color);
    }
}

fn wrapped(text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: rows,
        break_anywhere: rows == 1,
        ..Default::default()
    };
    job
}

/// Oyunu, üst şeridinde platformu yazan bir kutu olarak çizer.
pub(super) fn paint_box(ui: &Ui, rect: Rect, game: &Game, images: &mut Images) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let strip_height = (rect.width() * 0.13).max(18.0);
    let strip = Rect::from_min_size(rect.min, vec2(rect.width(), strip_height));
    let art = Rect::from_min_max(pos2(rect.left(), strip.bottom()), rect.max);
    let bottom = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 5,
        se: 5,
    };

    if let Some(texture) = cover_texture(game, images) {
        // Şeridin kapladığı yer kadar kapağın üst ve altından eşit kırpılır.
        let crop = strip_height / rect.height() / 2.0;
        let uv = Rect::from_min_max(pos2(0.0, crop), pos2(1.0, 1.0 - crop));
        painter.add(
            egui::epaint::RectShape::filled(art, bottom, Color32::WHITE).with_texture(texture, uv),
        );
    } else {
        paint_placeholder(painter, art, bottom, game);
    }

    let (fill, ink) = match game.source {
        Source::Steam => (Color32::from_rgb(0x2C, 0x67, 0x9E), Color32::WHITE),
        Source::Epic => (Color32::from_rgb(0xDD, 0xE3, 0xE3), theme::SIDE),
        Source::Gog => (Color32::from_rgb(0x75, 0x46, 0x9B), Color32::WHITE),
        Source::Ubisoft => (Color32::from_rgb(0x1E, 0x7F, 0x8C), Color32::WHITE),
        Source::Ea => (Color32::from_rgb(0xB0, 0x56, 0x2A), Color32::WHITE),
        Source::Riot => (Color32::from_rgb(0xA8, 0x2C, 0x3A), Color32::WHITE),
        Source::Manual => (Color32::from_rgb(0x35, 0x74, 0x5C), Color32::WHITE),
    };
    painter.rect_filled(
        strip,
        CornerRadius {
            nw: 5,
            ne: 5,
            sw: 0,
            se: 0,
        },
        fill,
    );
    painter.text(
        strip.left_center() + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        game.source.label(),
        theme::bold(strip_height * 0.62),
        ink,
    );

    if !game.installed {
        painter.rect_filled(art, bottom, Color32::from_black_alpha(150));
    }
}

fn cover_texture(game: &Game, images: &mut Images) -> Option<egui::TextureId> {
    match images.get(game.cover.as_deref()?, Scale::Cover) {
        Picture::Ready(texture) => Some(texture.id),
        Picture::Loading | Picture::Broken => None,
    }
}

/// Listelerde kullanılan küçük kapak; platform şeridi yoktur.
pub(super) fn paint_mini(ui: &Ui, rect: Rect, game: &Game, images: &mut Images) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let radius = CornerRadius::same(4);
    let painter = ui.painter();
    match cover_texture(game, images) {
        Some(texture) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE);
            painter.add(shape.with_texture(texture, uv));
        }
        None => {
            painter.rect_filled(rect, radius, own_colors(game).0);
        }
    }
}

/// Kapağı olmayan oyunun koyu ve açık rengi.
fn own_colors(game: &Game) -> (Color32, Color32) {
    const COLORS: [(Color32, Color32); 6] = [
        (
            Color32::from_rgb(0x8C, 0x3B, 0x2E),
            Color32::from_rgb(0xA8, 0x4D, 0x3C),
        ),
        (
            Color32::from_rgb(0x2F, 0x5D, 0x73),
            Color32::from_rgb(0x3D, 0x74, 0x8D),
        ),
        (
            Color32::from_rgb(0x5B, 0x46, 0x78),
            Color32::from_rgb(0x70, 0x59, 0x90),
        ),
        (
            Color32::from_rgb(0x4E, 0x6B, 0x35),
            Color32::from_rgb(0x62, 0x83, 0x45),
        ),
        (
            Color32::from_rgb(0x8A, 0x3A, 0x5E),
            Color32::from_rgb(0xA4, 0x4C, 0x74),
        ),
        (
            Color32::from_rgb(0x8A, 0x5A, 0x22),
            Color32::from_rgb(0xA3, 0x6E, 0x30),
        ),
    ];
    COLORS[game.id.unsigned_abs() as usize % COLORS.len()]
}

/// Kapağı olmayan oyun için kendine ait renkte, adı büyük yazılı kapak.
fn paint_placeholder(painter: &egui::Painter, art: Rect, radius: CornerRadius, game: &Game) {
    let (base, light) = own_colors(game);
    painter.rect_filled(art, radius, base);

    // Kutunun üst köşesinden inen ışık; düz renk yüzeyi kutuya benzetir.
    let slope = art.width() * 0.55;
    let points: Vec<Pos2> = vec![
        art.left_top(),
        art.right_top(),
        pos2(art.right(), art.top() + slope * 0.35),
        pos2(art.left(), art.top() + slope * 1.35),
    ];
    painter.add(Shape::convex_polygon(points, light, Stroke::NONE));

    let padding = art.width() * 0.08;
    let title = wrapped(
        &game.name,
        theme::display(art.width() * 0.17),
        theme::TEXT,
        art.width() - 2.0 * padding,
        4,
    );
    let galley = painter.layout_job(title);
    let position = art.left_bottom() + vec2(padding, -padding - galley.size().y);
    painter.galley(position, galley, theme::TEXT);
}
