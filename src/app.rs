//! Uygulama durumu: veritabanı, arka plan işleri ve ekranlar.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Context, Frame, Id, Layout, Margin, Panel, RichText, Ui, UiBuilder,
};

use crate::covers::{self, Covers};
use crate::db::{Db, DbError, Game, SyncSummary};
use crate::launch;
use crate::scan::{self, SourceScan};
use crate::text::fold;
use crate::ui::dialogs::{Dialog, GameForm, Outcome};
use crate::ui::library::{Action, Input, LauncherState, LibraryView};
use crate::ui::theme;

const NOTICE_DURATION: Duration = Duration::from_secs(6);

/// Alt çubuktaki ileti. Hatalar kullanıcı kapatana kadar kalır.
struct Notice {
    text: String,
    expires: Option<Instant>,
}

pub struct App {
    db: Db,
    data_dir: PathBuf,
    games: Vec<Game>,
    launchers: Vec<LauncherState>,
    library: LibraryView,
    covers: Covers,
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    scan: Option<Receiver<Vec<SourceScan>>>,
    /// Arka planda çalışan başlatma işlerinden gelen hatalar.
    errors: (Sender<String>, Receiver<String>),
}

impl App {
    pub fn new(ctx: &Context, db: Db, data_dir: PathBuf) -> Self {
        theme::install(ctx);
        let mut app = Self {
            db,
            data_dir,
            games: Vec::new(),
            launchers: Vec::new(),
            library: LibraryView::new(),
            covers: Covers::new(ctx),
            dialog: None,
            notice: None,
            scan: None,
            errors: channel(),
        };
        app.reload();
        app.start_scan(ctx);
        app
    }

    fn reload(&mut self) {
        match self.db.games() {
            Ok(mut games) => {
                games.sort_by_cached_key(|game| (fold(&game.name), game.id));
                self.games = games;
            }
            Err(error) => self.error(error.to_string()),
        }
    }

    fn start_scan(&mut self, ctx: &Context) {
        if self.scan.is_some() {
            return;
        }
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            // Alıcı yalnızca uygulama kapanırken yok olur.
            let _ = sender.send(scan::scan_all());
            ctx.request_repaint();
        });
        self.scan = Some(receiver);
    }

    fn poll_scan(&mut self) {
        let Some(receiver) = &self.scan else { return };
        let scans = match receiver.try_recv() {
            Ok(scans) => scans,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.scan = None;
                self.error("Tarama beklenmedik şekilde durdu. Yeniden tarayın.");
                return;
            }
        };
        self.scan = None;
        self.launchers = scans
            .iter()
            .map(|scan| LauncherState {
                source: scan.source,
                found: scan.launcher_found,
            })
            .collect();
        match self.db.apply_scans(&scans) {
            Ok(summary) => {
                self.reload();
                let warnings: Vec<_> = scans.iter().flat_map(|s| &s.warnings).collect();
                match warnings.split_first() {
                    Some((first, [])) => self.error(first.as_str()),
                    Some((first, rest)) => {
                        self.error(format!("{first} (ve {} sorun daha)", rest.len()));
                    }
                    None => self.info(summary_text(summary)),
                }
            }
            Err(error) => self.error(error.to_string()),
        }
    }

    fn info(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            expires: Some(Instant::now() + NOTICE_DURATION),
        });
    }

    fn error(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            expires: None,
        });
    }

    /// Veritabanı değişikliğinden sonra listeyi yeniler ya da hatayı gösterir.
    fn finish(&mut self, result: Result<(), DbError>) {
        match result {
            Ok(()) => self.reload(),
            Err(error) => self.error(error.to_string()),
        }
    }

    /// İşi arayüzü bekletmeden yapar; hata olursa alt çubukta gösterir.
    fn in_background(
        &self,
        ctx: &Context,
        job: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let sender = self.errors.0.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            if let Err(error) = job() {
                let _ = sender.send(error);
                ctx.request_repaint();
            }
        });
    }

    fn run(&mut self, action: Action, ctx: &Context, frame: &eframe::Frame) {
        let find = |id: i64| self.games.iter().find(|game| game.id == id).cloned();
        match action {
            Action::Rescan => self.start_scan(ctx),
            Action::AddGame => self.dialog = Some(Dialog::Game(GameForm::default())),
            Action::Play(id) => {
                if let Some(game) = find(id) {
                    self.info(format!("{} başlatılıyor", game.name));
                    self.in_background(ctx, move || launch::start(&game));
                }
            }
            Action::OpenFolder(id) => {
                if let Some(game) = find(id) {
                    self.in_background(ctx, move || launch::open_folder(&game.install_dir));
                }
            }
            Action::SetHidden(id, hidden) => {
                let result = self.db.set_hidden(id, hidden);
                self.finish(result);
            }
            Action::EditGame(id) => {
                self.dialog = find(id).map(|game| Dialog::Game(GameForm::edit(&game)));
            }
            Action::RemoveGame(id) => {
                self.dialog = find(id).map(|game| Dialog::ConfirmRemove {
                    id,
                    name: game.name,
                });
            }
            Action::PickCover(id) => self.pick_cover(id, frame),
            Action::ResetCover(id) => self.set_cover(id, None),
        }
    }

    fn covers_dir(&self) -> PathBuf {
        self.data_dir.join("kapaklar")
    }

    fn pick_cover(&mut self, id: i64, frame: &eframe::Frame) {
        let picked = rfd::FileDialog::new()
            .set_title("Kapak görseli seç")
            .add_filter("Görseller", &["jpg", "jpeg", "png", "webp"])
            .set_parent(frame)
            .pick_file();
        let Some(source) = picked else { return };
        match covers::import(&source, &self.covers_dir(), id) {
            Ok(cover) => self.set_cover(id, Some(&cover)),
            Err(error) => self.error(error),
        }
    }

    fn set_cover(&mut self, id: i64, cover: Option<&Path>) {
        let previous = self.custom_cover(id);
        let result = self.db.set_custom_cover(id, cover);
        if result.is_ok() {
            self.discard_cover(previous);
        }
        self.finish(result);
    }

    fn custom_cover(&self, id: i64) -> Option<PathBuf> {
        let game = self.games.iter().find(|game| game.id == id)?;
        game.custom_cover.clone()
    }

    /// Kullanılmayan kapak kopyasını siler; kullanıcının asıl görseline dokunmaz.
    fn discard_cover(&self, cover: Option<PathBuf>) {
        if let Some(cover) = cover.filter(|path| path.starts_with(self.covers_dir())) {
            let _ = std::fs::remove_file(cover);
        }
    }

    fn show_dialog(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        match dialog.show(ctx) {
            Outcome::Open => {}
            Outcome::Cancelled => self.dialog = None,
            Outcome::PickExe => {
                let Dialog::Game(form) = dialog else { return };
                let mut picker = rfd::FileDialog::new()
                    .set_title("Oyun dosyasını seç")
                    .add_filter("Oyun dosyaları", &["exe", "bat", "cmd"])
                    .set_parent(frame);
                if let Some(dir) = form.exe_dir() {
                    picker = picker.set_directory(dir);
                }
                if let Some(exe) = picker.pick_file() {
                    form.set_exe(exe);
                }
            }
            Outcome::Save { id, game } => {
                let result = match id {
                    Some(id) => self.db.update_manual(id, &game).map(|()| id),
                    None => self.db.add_manual(&game),
                };
                match result {
                    Ok(id) => {
                        self.dialog = None;
                        self.reload();
                        self.library.reveal(id);
                        self.info(format!("{} kaydedildi", game.name));
                    }
                    Err(error) => {
                        if let Dialog::Game(form) = dialog {
                            form.error = Some(error.to_string());
                        }
                    }
                }
            }
            Outcome::Remove(id) => {
                self.dialog = None;
                let cover = self.custom_cover(id);
                let result = self.db.delete_manual(id);
                if result.is_ok() {
                    self.discard_cover(cover);
                }
                self.finish(result);
            }
        }
    }

    fn notice_bar(&mut self, ui: &mut Ui) {
        let Some(notice) = &self.notice else { return };
        let is_error = notice.expires.is_none();
        let frame = Frame::new()
            .fill(theme::SURFACE)
            .inner_margin(Margin::symmetric(16, 6));
        let mut close = false;
        Panel::bottom("ileti")
            .frame(frame)
            .resizable(false)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("Kapat").clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let color = if is_error { theme::DANGER } else { theme::TEXT };
                        let label = egui::Label::new(RichText::new(&notice.text).color(color));
                        ui.add(label.truncate()).on_hover_text(&notice.text);
                    });
                });
            });
        if close {
            self.notice = None;
        }
    }
}

fn summary_text(summary: SyncSummary) -> String {
    match (summary.added, summary.removed) {
        (0, 0) => "Kütüphane güncel".to_owned(),
        (added, 0) => format!("{added} yeni oyun bulundu"),
        (0, removed) => format!("{removed} oyun artık kurulu değil"),
        (added, removed) => {
            format!("{added} yeni oyun bulundu, {removed} oyun artık kurulu değil")
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_scan();
        while let Ok(error) = self.errors.1.try_recv() {
            self.error(error);
        }
        if let Some(expires) = self.notice.as_ref().and_then(|notice| notice.expires) {
            match expires.checked_duration_since(Instant::now()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.notice = None,
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.covers.update(&ctx);
        self.notice_bar(ui);

        let input = Input {
            games: &self.games,
            launchers: &self.launchers,
            scanning: self.scan.is_some(),
        };
        // egui'nin otomatik kimlikleri önceki bileşen sayısına bağlıdır. Sabit
        // kimlik sayesinde ileti çubuğu görünüp kaybolduğunda arama kutusu ve
        // düğmeler odağını yitirmez.
        let library = UiBuilder::new().scope_id(Id::unique("kutuphane"));
        let action = ui
            .scope_builder(library, |ui| {
                self.library.show(ui, &input, &mut self.covers)
            })
            .inner;
        if let Some(action) = action {
            self.run(action, &ctx, frame);
        }
        self.show_dialog(&ctx, frame);
    }
}
