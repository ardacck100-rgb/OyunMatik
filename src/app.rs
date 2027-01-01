//! Uygulama durumu: veritabanı, arka plan işleri ve ekranlar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Context, Frame, Id, Layout, Margin, Panel, RichText, Ui, UiBuilder,
    ViewportCommand,
};

use crate::backup::Snapshot;
use crate::covers::{self, Covers};
use crate::db::{Backup, BackupKind, Db, DbError, Game, SyncSummary};
use crate::events::{Event, Events};
use crate::folders;
use crate::instance::Instance;
use crate::launch;
use crate::monitor::{self, Matcher};
use crate::scan::{self, SourceScan};
use crate::text::{fold, format_date, format_size};
use crate::tray::{Tray, TrayEvent};
use crate::ui::dialogs::{Confirm, Confirmed, Dialog, GameForm, Outcome};
use crate::ui::library::{Action, Input, LauncherState, LibraryView};
use crate::ui::theme;
use crate::worker::{self, Job, Progress, Worker};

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
    backups: Vec<Backup>,
    running: HashSet<i64>,
    busy: HashSet<i64>,
    launchers: Vec<LauncherState>,
    library: LibraryView,
    covers: Covers,
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    scan: Option<Receiver<Vec<SourceScan>>>,
    events: Events,
    inbox: Receiver<Event>,
    /// Süreç izleyicisine güncel oyun listesini iletir.
    watch_list: Sender<Vec<Matcher>>,
    worker: Worker,
    /// Simge eklenemediyse yoktur; o zaman pencereyi kapatmak uygulamadan çıkar.
    tray: Option<Tray>,
    hidden: bool,
    quitting: bool,
}

impl App {
    /// Yedekleme işçisi kendi veritabanı bağlantısını (`worker_db`) kullanır.
    pub fn new(
        ctx: &Context,
        db: Db,
        worker_db: Db,
        data_dir: PathBuf,
        instance: Instance,
    ) -> Self {
        theme::install(ctx);
        let (sender, inbox) = channel();
        let events = Events::new(sender, ctx.clone());

        let worker = {
            let events = events.clone();
            Worker::start(worker_db, backups_dir(&data_dir), move |progress| {
                events.send(Event::Backup(progress));
            })
        };
        // Kapanan oyun doğrudan işçiye bildirilir; yedek arayüzü beklemez.
        let watch_list = {
            let (events, jobs) = (events.clone(), worker.queue());
            monitor::start(
                move |running| events.send(Event::Running(running)),
                move |game_id| {
                    let kind = BackupKind::Auto;
                    let _ = jobs.send(Job::Backup { game_id, kind });
                },
            )
        };
        let tray = {
            let events = events.clone();
            Tray::start(move |event| {
                events.send(match event {
                    TrayEvent::Show => Event::ShowWindow,
                    TrayEvent::Quit => Event::Quit,
                });
            })
        };
        {
            let events = events.clone();
            instance.on_show_request(move || events.send(Event::ShowWindow));
        }

        let mut app = Self {
            db,
            data_dir,
            games: Vec::new(),
            backups: Vec::new(),
            running: HashSet::new(),
            busy: HashSet::new(),
            launchers: Vec::new(),
            library: LibraryView::new(),
            covers: Covers::new(ctx),
            dialog: None,
            notice: None,
            scan: None,
            events,
            inbox,
            watch_list,
            worker,
            tray,
            hidden: false,
            quitting: false,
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
        match self.db.backups() {
            Ok(backups) => self.backups = backups,
            Err(error) => self.error(error.to_string()),
        }
        let installed = self.games.iter().filter(|game| game.installed);
        let _ = self.watch_list.send(installed.map(Matcher::new).collect());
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

    /// İşi arayüzü bekletmeden yapar; sonucunu alt çubukta gösterir.
    fn in_background(&self, job: impl FnOnce() -> Option<Event> + Send + 'static) {
        let events = self.events.clone();
        thread::spawn(move || {
            if let Some(event) = job() {
                events.send(event);
            }
        });
    }

    fn handle_event(&mut self, event: Event, ctx: &Context) {
        match event {
            Event::Running(running) => self.running = running,
            Event::Backup(Progress::Started { game_id }) => {
                self.busy.insert(game_id);
            }
            Event::Backup(Progress::Finished { game_id, outcome }) => {
                self.busy.remove(&game_id);
                self.reload();
                let (title, text) = match outcome {
                    worker::Outcome::Quiet => return,
                    worker::Outcome::Done(text) => {
                        self.info(text.as_str());
                        ("Oyun Merkezi", text)
                    }
                    worker::Outcome::Failed(text) => {
                        self.error(text.as_str());
                        ("Kayıt yedeği sorunu", text)
                    }
                };
                let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
                if self.hidden || !focused {
                    self.notify(title, &text);
                }
            }
            Event::Info(text) => self.info(text),
            Event::Error(text) => self.error(text),
            Event::ShowWindow => {
                self.hidden = false;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            Event::Quit => self.quit(ctx),
        }
    }

    fn notify(&self, title: &str, text: &str) {
        if let Some(tray) = &self.tray {
            tray.notify(title, text);
        }
    }

    /// Pencerenin kapatma düğmesi uygulamayı tepsiye indirir.
    fn handle_close(&mut self, ctx: &Context) {
        if self.quitting || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if self.tray.is_none() {
            self.quit(ctx);
            return;
        }
        self.hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        if self.db.mark_once("tray_hint").unwrap_or(false) {
            self.notify(
                "Oyun Merkezi tepside çalışıyor",
                "Oyunlar kapanınca kayıtları yedeklemeye devam eder. Çıkmak için simgeye sağ tıklayın.",
            );
        }
    }

    fn quit(&mut self, ctx: &Context) {
        let open: Vec<_> = self
            .games
            .iter()
            .filter(|game| game.save_dir.is_some() && self.running.contains(&game.id))
            .map(|game| game.name.as_str())
            .collect();
        if !open.is_empty() {
            let answer = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("Oyun Merkezi")
                .set_description(format!(
                    "{} hâlâ açık. Şimdi çıkarsanız oyun kapandığında kayıtları yedeklenmez.\n\nYine de çıkılsın mı?",
                    open.join(", ")
                ))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn run(&mut self, action: Action, ctx: &Context, frame: &eframe::Frame) {
        let find = |id: i64| self.games.iter().find(|game| game.id == id).cloned();
        match action {
            Action::Rescan => self.start_scan(ctx),
            Action::AddGame => self.dialog = Some(Dialog::Game(GameForm::default())),
            Action::Play(id) => {
                if let Some(game) = find(id) {
                    self.info(format!("{} başlatılıyor", game.name));
                    self.in_background(move || launch::start(&game).err().map(Event::Error));
                }
            }
            Action::OpenFolder(id) => {
                if let Some(game) = find(id) {
                    self.open_folder(game.install_dir);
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
                if let Some(game) = find(id) {
                    self.confirm_remove(&game);
                }
            }
            Action::PickCover(id) => self.pick_cover(id, frame),
            Action::ResetCover(id) => self.set_cover(id, None),
            Action::PickSaveDir(id) => {
                if let Some(game) = find(id) {
                    self.pick_save_dir(&game, frame);
                }
            }
            Action::StopBackups(id) => {
                let result = self.db.set_save_dir(id, None);
                self.finish(result);
            }
            Action::BackUpNow(game_id) => {
                let kind = BackupKind::Manual;
                self.start_job(game_id, Job::Backup { game_id, kind });
            }
            Action::OpenBackups(id) => {
                let newest = self.backups.iter().find(|backup| backup.game_id == id);
                if let Some(folder) = newest.and_then(|backup| backup.path.parent()) {
                    self.open_folder(folder.to_path_buf());
                }
            }
            Action::RestoreBackup(id) => self.confirm_restore(id),
            Action::DeleteBackup(id) => {
                if let Some(backup) = self.backups.iter().find(|backup| backup.id == id) {
                    self.dialog = Some(Dialog::Confirm(Confirm {
                        title: "Yedeği sil",
                        text: format!(
                            "{} tarihli yedek kalıcı olarak silinsin mi? Oyunun şu anki kayıtları değişmez.",
                            format_date(backup.created_at)
                        ),
                        warnings: Vec::new(),
                        button: "Yedeği sil",
                        action: Confirmed::DeleteBackup {
                            game_id: backup.game_id,
                            backup_id: id,
                        },
                    }));
                }
            }
        }
    }

    fn start_job(&mut self, game_id: i64, job: Job) {
        self.busy.insert(game_id);
        let _ = self.worker.queue().send(job);
    }

    fn open_folder(&self, folder: PathBuf) {
        self.in_background(move || launch::open_folder(&folder).err().map(Event::Error));
    }

    fn confirm_remove(&mut self, game: &Game) {
        let mut text = format!(
            "{} kütüphaneden kaldırılsın mı? Oyunun diskteki dosyalarına dokunulmaz.",
            game.name
        );
        let mut backups = self.backups.iter().filter(|b| b.game_id == game.id);
        let warnings = backups
            .next()
            .and_then(|backup| backup.path.parent())
            .map(|folder| {
                format!(
                    "Kayıt yedekleri listeden çıkar ama silinmez. Yerleri: {}",
                    folder.display()
                )
            });
        if warnings.is_none() && game.save_dir.is_some() {
            text.push_str(" Kayıtları artık yedeklenmez.");
        }
        self.dialog = Some(Dialog::Confirm(Confirm {
            title: "Kütüphaneden kaldır",
            text,
            warnings: warnings.into_iter().collect(),
            button: "Kaldır",
            action: Confirmed::RemoveGame(game.id),
        }));
    }

    fn confirm_restore(&mut self, backup_id: i64) {
        let Some(backup) = self.backups.iter().find(|backup| backup.id == backup_id) else {
            return;
        };
        let Some(game) = self.games.iter().find(|game| game.id == backup.game_id) else {
            return;
        };
        let mut warnings = Vec::new();
        if game.save_dir.as_ref() != Some(&backup.source_dir) {
            warnings.push(format!(
                "Bu yedek başka bir klasörden alınmış: {}",
                backup.source_dir.display()
            ));
        }
        if game.launch_uri.is_some() {
            warnings.push(format!(
                "Bulut kaydı açıksa {} oyunu açarken hangi kaydın kullanılacağını sorabilir. \
                 Bu bilgisayardaki kaydı seçin.",
                game.source.label()
            ));
        }
        self.dialog = Some(Dialog::Confirm(Confirm {
            title: "Kaydı geri yükle",
            text: format!(
                "{} kayıtları {} tarihli yedeğe döndürülsün mü? Şu anki kayıtlar önce ayrıca yedeklenir.",
                game.name,
                format_date(backup.created_at)
            ),
            warnings,
            button: "Geri yükle",
            action: Confirmed::Restore {
                game_id: game.id,
                backup_id,
            },
        }));
    }

    fn pick_save_dir(&mut self, game: &Game, frame: &eframe::Frame) {
        let mut picker = rfd::FileDialog::new()
            .set_title(format!("{} kayıt klasörünü seç", game.name))
            .set_parent(frame);
        let start = game.save_dir.clone().filter(|dir| dir.is_dir());
        if let Some(dir) = start.or_else(folders::usual_save_location) {
            picker = picker.set_directory(dir);
        }
        let Some(dir) = picker.pick_folder() else {
            return;
        };
        if let Err(problem) = folders::check_save_dir(&dir, &game.install_dir, &self.data_dir) {
            self.error(problem);
            return;
        }
        let result = self.db.set_save_dir(game.id, Some(&dir));
        let saved = result.is_ok();
        self.finish(result);
        if saved {
            // Yanlış klasör seçildiyse boyutundan anlaşılır.
            self.in_background(move || {
                Some(match Snapshot::read(&dir) {
                    Ok(Some(found)) => Event::Info(format!(
                        "Kayıt klasörü seçildi: {} dosya, {}",
                        found.file_count(),
                        format_size(found.size())
                    )),
                    Ok(None) => Event::Error(format!("Klasör bulunamadı: {}", dir.display())),
                    Err(error) => Event::Error(format!("Bu klasör yedeklenemez. {error}.")),
                })
            });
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
            Outcome::Confirmed(confirmed) => {
                self.dialog = None;
                match confirmed {
                    Confirmed::RemoveGame(id) => self.remove_game(id),
                    Confirmed::Restore { game_id, backup_id } => {
                        self.start_job(game_id, Job::Restore { game_id, backup_id });
                    }
                    Confirmed::DeleteBackup { game_id, backup_id } => {
                        self.start_job(game_id, Job::Delete { game_id, backup_id });
                    }
                }
            }
        }
    }

    fn remove_game(&mut self, id: i64) {
        let cover = self.custom_cover(id);
        let result = self.db.delete_manual(id);
        if result.is_ok() {
            self.discard_cover(cover);
        }
        self.finish(result);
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

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("yedekler")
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
        while let Ok(event) = self.inbox.try_recv() {
            self.handle_event(event, ctx);
        }
        self.handle_close(ctx);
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
            backups: &self.backups,
            running: &self.running,
            busy: &self.busy,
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

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Başlamış bir yedekleme ya da geri yükleme yarıda kesilmez.
        self.worker.finish();
    }
}
