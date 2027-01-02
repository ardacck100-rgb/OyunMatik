//! Uygulama durumu: veritabanı, arka plan işleri ve ekranlar.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Context, Frame, Id, Layout, Margin, Panel, RichText, Ui, UiBuilder,
    ViewportCommand,
};

use crate::artwork;
use crate::backup::{self, Snapshot};
use crate::covers;
use crate::db::{self, Backup, BackupKind, Db, DbError, Game, Source, SyncSummary, Wish};
use crate::events::{Event, Events};
use crate::folders;
use crate::images::Images;
use crate::itad;
use crate::journal::{Journal, Screenshot};
use crate::monitor::{Change, Matcher, Monitor};
use crate::platform::{self, TrayEvent, autostart, instance::Instance, launch, tray::Tray};
use crate::prices::{self, Command, Reached, Update};
use crate::save_finder::{self, Search, Suggestion};
use crate::scan::{self, SourceScan};
use crate::screenshots::{self, Stored};
use crate::text::{fold, format_date, format_duration, format_size};
use crate::ui::deals::{self, DealsView};
use crate::ui::dialogs::{Confirm, Confirmed, Dialog, GameForm, Outcome};
use crate::ui::journal::{self, JournalView};
use crate::ui::library::{Action, Input, LauncherState, LibraryView};
use crate::ui::settings::{self, SettingsView, UpdateState};
use crate::ui::sidebar::{self, Screen};
use crate::ui::statistics::StatisticsView;
use crate::ui::theme;
use crate::ui::viewer;
use crate::update::{self, Installed};
use crate::worker::{self, Copies, CopyProblem, Job, Progress, Worker};

const NOTICE_DURATION: Duration = Duration::from_secs(6);
/// Kurulu oyunların kendiliğinden yeniden taranma aralığı.
const SCAN_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// Oyunlar kapanırken de kaydedebilir; dosyalar bu kadar saniye sonrasına dek oyunun sayılır.
const SAVING_TIME: i64 = 120;
/// Kendiliğinden aramadan önce oyunun son dosyalarını yazması için bekleme
const SEARCH_DELAY: Duration = Duration::from_secs(5);

/// Her iş parçacığı kendi bağlantısını kullanır.
pub struct Databases {
    pub ui: Db,
    pub backups: Db,
    pub prices: Db,
    pub covers: Db,
    pub playtime: Db,
}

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
    journal: Journal,
    running: HashSet<i64>,
    busy: HashSet<i64>,
    launchers: Vec<LauncherState>,
    library: LibraryView,
    images: Images,
    /// Yazıldığında eksik kapaklar indirilir.
    cover_fetcher: Sender<()>,
    dialog: Option<Dialog>,
    notice: Option<Notice>,
    scan: Option<Receiver<Vec<SourceScan>>>,
    /// Süren tarama kendiliğinden başladıysa yalnızca değişiklik bildirilir.
    quiet_scan: bool,
    screen: Screen,
    journal_view: JournalView,
    statistics: StatisticsView,
    /// Büyük gösterilen ekran görüntüsü
    viewed: Option<i64>,
    deals: DealsView,
    settings: SettingsView,
    wishes: Vec<Wish>,
    price_checks: Sender<Command>,
    checking_prices: bool,
    testing_key: bool,
    price_problem: Option<String>,
    updater: Sender<update::Command>,
    /// Kurulan yeni sürüm; çıkarken başlatılır.
    installed: Option<Installed>,
    /// Son bildirime tıklanınca açılacak ekran.
    notified_screen: Screen,
    /// O ekranda kayıtları gösterilecek oyun
    notified_game: Option<i64>,
    save_searches: HashMap<i64, Search>,
    events: Events,
    inbox: Receiver<Event>,
    monitor: Monitor,
    worker: Worker,
    /// Simge eklenemediyse yoktur; o zaman pencereyi kapatmak uygulamadan çıkar.
    tray: Option<Tray>,
    hidden: bool,
    /// Tepside başlatıldı ve pencere henüz ekrandaki yerine alınmadı.
    off_screen: bool,
    quitting: bool,
}

impl App {
    /// `background`: pencere gösterilmeden tepside başlanır.
    pub fn new(
        ctx: &Context,
        databases: Databases,
        data_dir: PathBuf,
        instance: Instance,
        background: bool,
    ) -> Self {
        theme::install(ctx);
        let (sender, inbox) = channel();
        let events = Events::new(sender, ctx.clone());

        let worker = {
            let events = events.clone();
            Worker::start(databases.backups, backups_dir(&data_dir), move |progress| {
                events.send(Event::Backup(progress));
            })
        };
        // Kapanan oyun doğrudan işçiye bildirilir; yedek arayüzü beklemez.
        let monitor = {
            let (events, jobs) = (events.clone(), worker.queue());
            Monitor::start(databases.playtime, move |change| match change {
                Change::Running(running) => events.send(Event::Running(running)),
                Change::TimeRecorded => events.send(Event::TimeRecorded),
                Change::Closed(game_id) => {
                    let kind = BackupKind::Auto;
                    let _ = jobs.send(Job::Backup { game_id, kind });
                    events.send(Event::Closed(game_id));
                }
            })
        };
        let tray = {
            let events = events.clone();
            Tray::start(background, move |event| {
                events.send(match event {
                    TrayEvent::Show => Event::ShowWindow,
                    TrayEvent::NotificationClicked => Event::NotificationClicked,
                    TrayEvent::Quit => Event::Quit,
                });
            })
        };
        {
            let events = events.clone();
            instance.on_show_request(move || events.send(Event::ShowWindow));
        }

        let cover_fetcher = {
            let events = events.clone();
            artwork::start(databases.covers, covers_dir(&data_dir), move || {
                events.send(Event::CoverFetched);
            })
        };
        let price_checks = {
            let events = events.clone();
            prices::start(databases.prices, move |update| {
                events.send(Event::Prices(update));
            })
        };
        let updater = {
            let events = events.clone();
            update::start(move |progress| events.send(Event::Update(progress)))
        };
        {
            let events = events.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(SCAN_INTERVAL);
                    events.send(Event::AutoScan);
                }
            });
        }

        let hidden = background && tray.as_ref().is_some_and(Tray::has_icon);
        if hidden {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        let db = databases.ui;
        let key = db.setting(prices::API_KEY).unwrap_or_default();
        let copy_dir = db.setting(worker::COPY_DIR).unwrap_or_default();
        let copy_dir = copy_dir.map(PathBuf::from);
        let mut app = Self {
            db,
            data_dir,
            games: Vec::new(),
            backups: Vec::new(),
            journal: Journal::default(),
            running: HashSet::new(),
            busy: HashSet::new(),
            launchers: Vec::new(),
            library: LibraryView::new(),
            images: Images::new(ctx),
            cover_fetcher,
            dialog: None,
            notice: None,
            scan: None,
            quiet_scan: false,
            screen: Screen::Library,
            journal_view: JournalView::new(),
            statistics: StatisticsView::new(),
            viewed: None,
            deals: DealsView::new(),
            settings: SettingsView::new(key, autostart::is_enabled(), copy_dir),
            wishes: Vec::new(),
            price_checks,
            checking_prices: false,
            testing_key: false,
            price_problem: None,
            updater,
            installed: None,
            notified_screen: Screen::Library,
            notified_game: None,
            save_searches: HashMap::new(),
            events,
            inbox,
            monitor,
            worker,
            tray,
            hidden,
            off_screen: background,
            quitting: false,
        };
        if background && !hidden {
            // Tepsi yoksa pencere görünmeyen yerde kalmamalı.
            app.show_window(ctx);
        }
        app.reload();
        app.reload_journal();
        app.reload_wishes();
        app.start_scan(ctx, false);
        app.copy_backups();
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
        self.monitor.watch(installed.map(Matcher::new).collect());
    }

    fn reload_journal(&mut self) {
        match self.db.journal() {
            Ok(journal) => self.journal = journal,
            Err(error) => self.error(error.to_string()),
        }
    }

    fn reload_wishes(&mut self) {
        match self.db.wishes() {
            Ok(mut wishes) => {
                wishes.sort_by_cached_key(|wish| (fold(&wish.title), wish.id));
                self.wishes = wishes;
            }
            Err(error) => self.error(error.to_string()),
        }
    }

    fn start_scan(&mut self, ctx: &Context, quiet: bool) {
        if self.scan.is_some() {
            // Kullanıcı istediyse süren sessiz taramanın sonucu da gösterilir.
            self.quiet_scan &= quiet;
            return;
        }
        self.quiet_scan = quiet;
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
                // Mağazaların saydığı süreler de yenilenir.
                self.reload_journal();
                self.fetch_covers();
                if self.quiet_scan {
                    if summary != SyncSummary::default() {
                        self.info(summary_text(summary));
                    }
                    return;
                }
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

    fn copy_backups(&self) {
        let _ = self.worker.queue().send(Job::Copy);
    }

    fn show_copies(&mut self, copies: Option<Copies>) {
        let previous = std::mem::replace(&mut self.settings.copies, copies);
        let problem = |copies: &Option<Copies>| match copies.as_ref()?.problem.as_ref()? {
            CopyProblem::Failed(error) => Some(error.clone()),
            CopyProblem::Missing => None,
        };
        let new = problem(&self.settings.copies);
        if let Some(error) = new.filter(|error| Some(error) != problem(&previous).as_ref()) {
            self.error(format!("Yedekler ikinci klasöre kopyalanamadı. {error}."));
        }
    }

    fn pick_copy_dir(&mut self, frame: &eframe::Frame) {
        let mut picker = rfd::FileDialog::new()
            .set_title("Yedeklerin kopyalanacağı klasörü seç")
            .set_parent(frame);
        if let Some(dir) = self.settings.copy_dir.as_deref().filter(|dir| dir.is_dir()) {
            picker = picker.set_directory(dir);
        }
        let Some(dir) = picker.pick_folder() else {
            return;
        };
        let save_dirs: Vec<&Path> = self
            .games
            .iter()
            .filter_map(|game| game.save_dir.as_deref())
            .collect();
        match folders::check_copy_dir(&dir, &self.data_dir, &save_dirs) {
            Ok(()) => self.set_copy_dir(Some(dir)),
            Err(problem) => self.error(problem),
        }
    }

    fn set_copy_dir(&mut self, dir: Option<PathBuf>) {
        let result = match &dir {
            Some(dir) => self
                .db
                .set_setting(worker::COPY_DIR, &dir.to_string_lossy()),
            None => self.db.delete_setting(worker::COPY_DIR),
        };
        if let Err(error) = result {
            self.error(error.to_string());
            return;
        }
        self.settings.copy_dir = dir;
        self.settings.copies = None;
        self.copy_backups();
    }

    fn fetch_covers(&self) {
        // İş parçacığı uygulama kapanana kadar yaşar.
        let _ = self.cover_fetcher.send(());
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

    /// Günlükteki değişiklikten sonra; başarılıysa `true` döner.
    fn finish_journal(&mut self, result: Result<(), DbError>) -> bool {
        let saved = result.is_ok();
        match result {
            Ok(()) => self.reload_journal(),
            Err(error) => self.error(error.to_string()),
        }
        saved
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
                    self.notify(title, &text, Screen::Library);
                }
            }
            Event::Backup(Progress::Copies(copies)) => self.show_copies(copies),
            Event::Prices(update) => self.handle_prices(update),
            Event::Update(progress) => self.handle_update(progress, ctx),
            Event::Closed(game_id) => self.search_after_closing(game_id),
            Event::SavesFound {
                game_id,
                found,
                automatic,
            } => self.show_found_saves(game_id, found, automatic),
            Event::TimeRecorded => self.reload_journal(),
            Event::ScreenshotsStored {
                game_id,
                stored,
                problems,
            } => self.add_screenshots(game_id, &stored, &problems),
            Event::CoverFetched => self.reload(),
            Event::AutoScan => {
                self.start_scan(ctx, true);
                // İkinci klasörün diski yeni takılmış olabilir.
                self.copy_backups();
            }
            Event::Info(text) => self.info(text),
            Event::Error(text) => self.error(text),
            Event::ShowWindow => self.show_window(ctx),
            Event::NotificationClicked => {
                self.screen = self.notified_screen;
                if let Some(id) = self.notified_game {
                    self.library.open_saves(id);
                }
                self.show_window(ctx);
            }
            Event::Quit => self.quit(ctx),
        }
    }

    fn notify(&mut self, title: &str, text: &str, screen: Screen) {
        self.notified_screen = screen;
        self.notified_game = None;
        if let Some(tray) = &self.tray {
            tray.notify(title, text);
        }
    }

    fn show_window(&mut self, ctx: &Context) {
        self.hidden = false;
        if std::mem::take(&mut self.off_screen) {
            let center = ViewportCommand::center_on_screen(ctx);
            let fallback = ViewportCommand::OuterPosition(egui::pos2(80.0, 80.0));
            ctx.send_viewport_cmd(center.unwrap_or(fallback));
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn handle_prices(&mut self, update: Update) {
        match update {
            Update::Found { query, result } => {
                let hits = match result {
                    Ok(hits) => Some(hits),
                    Err(error) => {
                        self.error(error);
                        None
                    }
                };
                self.deals.search_finished(query, hits);
            }
            Update::Checking => self.checking_prices = true,
            Update::Checked { result, quiet } => {
                self.checking_prices = false;
                self.reload_wishes();
                self.price_problem = result.err();
                if let (Some(problem), false) = (&self.price_problem, quiet) {
                    self.error(problem.clone());
                }
            }
            Update::TargetsReached(reached) => {
                let (title, text) = target_notification(&reached);
                if let (Some(first), true) = (reached.first(), self.hidden) {
                    self.deals.select(first.wish_id);
                }
                self.notify(&title, &text, Screen::Wishlist);
            }
            Update::KeyTested(result) => {
                self.testing_key = false;
                match result {
                    Ok(()) => {
                        self.info("API anahtarı çalışıyor");
                        self.price_problem = None;
                        let _ = self.price_checks.send(Command::CheckAll);
                    }
                    Err(error) => self.error(error),
                }
            }
        }
    }

    fn run_deals(&mut self, action: deals::Action) {
        let check = |command| {
            // İş parçacığı uygulama kapanana kadar yaşar.
            let _ = self.price_checks.send(command);
        };
        match action {
            deals::Action::Search(query) => check(Command::Search(query)),
            deals::Action::Refresh => check(Command::CheckAll),
            deals::Action::Add(hit) => match self.db.add_wish(hit.catalog, &hit.id, &hit.title) {
                Ok(id) => {
                    check(Command::CheckOne(id));
                    self.deals.select(id);
                    self.reload_wishes();
                }
                Err(error) => self.error(error.to_string()),
            },
            deals::Action::Remove(id) => match self.db.delete_wish(id) {
                Ok(()) => self.reload_wishes(),
                Err(error) => self.error(error.to_string()),
            },
            deals::Action::SetTarget(id, target) => {
                match self.db.set_target(id, target.as_ref()) {
                    Ok(()) => {
                        if target.is_some() {
                            // Fiyat zaten hedefteyse bildirim hemen gelir.
                            check(Command::CheckOne(id));
                        }
                        self.reload_wishes();
                        self.info(match target {
                            Some(target) => {
                                format!("Fiyat {target} ya da altına inince bildirim gelecek")
                            }
                            None => "Hedef fiyat kaldırıldı".to_owned(),
                        });
                    }
                    Err(error) => self.error(error.to_string()),
                }
            }
            deals::Action::OpenUrl(url) => self.open_url(url),
            deals::Action::OpenSettings => self.screen = Screen::Settings,
        }
    }

    fn run_settings(&mut self, action: settings::Action, ctx: &Context, frame: &eframe::Frame) {
        match action {
            settings::Action::PickCopyDir => self.pick_copy_dir(frame),
            settings::Action::StopCopies => self.set_copy_dir(None),
            settings::Action::OpenFolder(dir) => self.open_folder(dir),
            settings::Action::SetAutostart(enabled) => {
                if let Err(error) = autostart::set_enabled(enabled) {
                    self.error(format!("Başlangıç ayarı değiştirilemedi: {error}"));
                }
                self.settings.autostart = autostart::is_enabled();
            }
            settings::Action::SaveKey(key) => {
                let result = if key.is_empty() {
                    self.db.delete_setting(prices::API_KEY)
                } else {
                    self.db.set_setting(prices::API_KEY, &key)
                };
                match result {
                    Ok(()) => {
                        if key.is_empty() {
                            self.info("API anahtarı silindi");
                        } else {
                            self.testing_key = true;
                            let _ = self.price_checks.send(Command::TestKey);
                        }
                        self.settings.key_saved(key);
                    }
                    Err(error) => self.error(error.to_string()),
                }
            }
            settings::Action::CheckUpdate => {
                let _ = self.updater.send(update::Command::Check);
            }
            settings::Action::DownloadUpdate(release) => {
                self.settings.update = UpdateState::Downloading(release.clone(), 0);
                let _ = self.updater.send(update::Command::Download(release));
            }
            settings::Action::InstallUpdate(file) => self.install_update(&file, ctx),
            settings::Action::OpenReleases => self.open_url(update::RELEASES_PAGE.to_owned()),
            settings::Action::OpenKeyPage => self.open_url(itad::KEY_PAGE.to_owned()),
        }
    }

    /// Güncellemeden sonraki ilk açılışta.
    pub fn show_updated(&mut self) {
        // Açılış taramasının sıradan iletisi bunun üstüne yazmasın.
        self.quiet_scan = true;
        self.info(format!(
            "Oyun Merkezi {} sürümüne güncellendi",
            update::CURRENT
        ));
    }

    fn handle_update(&mut self, progress: update::Progress, ctx: &Context) {
        use update::Progress;
        let state = &mut self.settings.update;
        match progress {
            // Bulunmuş bir sürüm varken yapılan denetim ekranı değiştirmez.
            Progress::Checking if state.release().is_none() => *state = UpdateState::Checking,
            Progress::Checking => {}
            Progress::Checked(_) if matches!(state, UpdateState::Downloaded(..)) => {}
            Progress::Checked(Ok(Some(release))) => {
                let version = release.version.to_string();
                *state = UpdateState::Available(release);
                let key = format!("update_notified:{version}");
                if self.hidden && self.db.mark_once(&key).unwrap_or(false) {
                    self.notify(
                        &format!("Oyun Merkezi {version} yayımlandı"),
                        "Görmek ve kurmak için tıklayın.",
                        Screen::Settings,
                    );
                }
            }
            Progress::Checked(Ok(None)) => *state = UpdateState::Current,
            Progress::Checked(Err(problem)) => {
                if state.release().is_none() {
                    *state = UpdateState::CheckFailed(problem);
                }
            }
            Progress::Downloading(percent) => {
                if let UpdateState::Downloading(_, shown) = state {
                    *shown = percent;
                }
            }
            Progress::Downloaded(result) => {
                let Some(release) = state.release().cloned() else {
                    return;
                };
                match result {
                    Ok(file) => {
                        *state = UpdateState::Downloaded(release, file.clone());
                        self.install_update(&file, ctx);
                    }
                    Err(problem) => *state = UpdateState::Failed(release, problem),
                }
            }
        }
    }

    /// İndirilen sürümü yerine koyar ve uygulamayı yeniden başlatmak için kapatır.
    fn install_update(&mut self, file: &Path, ctx: &Context) {
        // İndirme sürerken yazılmaya başlanmış bir şey yeniden başlatmayla kaybolmasın.
        if self.dialog.is_some() || self.library.journal.unsaved().next().is_some() {
            self.info(
                "Yeni sürüm indirildi. Yazdığınızı kaydedip Ayarlar'dan kurulumu tamamlayın.",
            );
            return;
        }
        match update::install(file) {
            Ok(installed) => {
                self.installed = Some(installed);
                self.close(ctx);
            }
            Err(problem) => {
                if let Some(release) = self.settings.update.release().cloned() {
                    self.settings.update = UpdateState::Failed(release, problem);
                }
            }
        }
    }

    fn open_url(&self, url: String) {
        self.in_background(move || launch::open_url(&url).err().map(Event::Error));
    }

    /// Pencerenin kapatma düğmesi uygulamayı tepsiye indirir.
    fn handle_close(&mut self, ctx: &Context) {
        if self.quitting || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if !self.tray.as_ref().is_some_and(Tray::has_icon) {
            self.quit(ctx);
            return;
        }
        self.hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        if self.db.mark_once("tray_hint").unwrap_or(false) {
            self.notify(
                "Oyun Merkezi tepside çalışıyor",
                "Oynama süresini kaydetmeye ve kayıtları yedeklemeye devam eder. Çıkmak için simgeye sağ tıklayın.",
                Screen::Library,
            );
        }
    }

    fn quit(&mut self, ctx: &Context) {
        let names = |ids: &HashSet<i64>| {
            let games = self.games.iter().filter(|game| ids.contains(&game.id));
            let names: Vec<_> = games.map(|game| game.name.as_str()).collect();
            names.join(", ")
        };
        let mut warnings = Vec::new();
        if !self.running.is_empty() {
            let open = names(&self.running);
            let backed_up = self
                .games
                .iter()
                .any(|game| game.save_dir.is_some() && self.running.contains(&game.id));
            warnings.push(if backed_up {
                format!(
                    "{open} hâlâ açık. Şimdi çıkarsanız bundan sonra oynadığınız süre kaydedilmez \
                     ve oyun kapandığında kayıtları yedeklenmez."
                )
            } else {
                format!(
                    "{open} hâlâ açık. Şimdi çıkarsanız bundan sonra oynadığınız süre kaydedilmez."
                )
            });
        }
        let unsaved: HashSet<i64> = self.library.journal.unsaved().collect();
        if !unsaved.is_empty() {
            warnings.push(format!(
                "{} için yazdığınız not henüz kaydedilmedi.",
                names(&unsaved)
            ));
        }
        if !warnings.is_empty() {
            self.show_window(ctx);
            self.dialog = Some(Dialog::Confirm(Confirm {
                title: "Oyun Merkezi'nden çıkılsın mı?",
                text: warnings.join("\n\n"),
                warnings: Vec::new(),
                button: "Çık",
                action: Confirmed::Quit,
            }));
            return;
        }
        self.close(ctx);
    }

    fn close(&mut self, ctx: &Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn run(&mut self, action: Action, ctx: &Context, frame: &eframe::Frame) {
        let find = |id: i64| self.games.iter().find(|game| game.id == id).cloned();
        match action {
            Action::Rescan => self.start_scan(ctx, false),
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
            Action::FindSaveDir(id) => self.find_saves(id, false),
            Action::UseSaveDir(id, dir) => {
                if let Some(game) = find(id) {
                    self.use_save_dir(&game, dir);
                }
            }
            Action::OpenPath(dir) => self.open_folder(dir),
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
            Action::SaveNote {
                game_id,
                note,
                text,
            } => {
                let result = match note {
                    Some(id) => self.db.edit_note(id, &text),
                    None => self.db.add_note(game_id, &text),
                };
                if self.finish_journal(result) {
                    self.library.journal.note_saved(game_id);
                }
            }
            Action::DeleteNote(id) => {
                self.dialog = Some(Dialog::Confirm(Confirm {
                    title: "Notu sil",
                    text: "Bu not kalıcı olarak silinsin mi?".to_owned(),
                    warnings: Vec::new(),
                    button: "Notu sil",
                    action: Confirmed::DeleteNote(id),
                }));
            }
            Action::DeleteSession(id) => {
                if let Some(session) = self.journal.sessions.iter().find(|s| s.id == id) {
                    self.dialog = Some(Dialog::Confirm(Confirm {
                        title: "Oynama kaydını sil",
                        text: format!(
                            "{} tarihli {} oynama kaydı silinsin mi? Oyunun toplam süresinden düşülür.",
                            format_date(session.started_at),
                            format_duration(session.seconds)
                        ),
                        warnings: Vec::new(),
                        button: "Kaydı sil",
                        action: Confirmed::DeleteSession(id),
                    }));
                }
            }
            Action::PickScreenshots(id) => {
                let picked = rfd::FileDialog::new()
                    .set_title("Ekran görüntülerini seç")
                    .add_filter("Görüntüler", &["jpg", "jpeg", "png", "webp"])
                    .set_parent(frame)
                    .pick_files();
                if let Some(files) = picked {
                    self.import_screenshots(id, files);
                }
            }
            Action::PasteScreenshot(id) => {
                self.store_screenshots(id, |dir| vec![screenshots::from_clipboard(dir)]);
            }
            Action::OpenScreenshot(id) => self.viewed = Some(id),
            Action::OpenScreenshots(id) => {
                let newest = self.journal.screenshots.iter().find(|s| s.game_id == id);
                if let Some(folder) = newest.and_then(|shot| shot.path.parent()) {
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
        let mut warnings: Vec<_> = backups
            .next()
            .and_then(|backup| backup.path.parent())
            .map(|folder| {
                format!(
                    "Kayıt yedekleri listeden çıkar ama silinmez. Yerleri: {}",
                    folder.display()
                )
            })
            .into_iter()
            .collect();
        if warnings.is_empty() && game.save_dir.is_some() {
            text.push_str(" Kayıtları artık yedeklenmez.");
        }
        let played = self.journal.playtime(game.id).is_some();
        if played || self.journal.notes.iter().any(|n| n.game_id == game.id) {
            warnings.push("Oynama süresi ve notları kalıcı olarak silinir.".to_owned());
        }
        let shots = &self.journal.screenshots;
        if let Some(shot) = shots.iter().find(|shot| shot.game_id == game.id) {
            let folder = shot.path.parent().unwrap_or(&shot.path);
            warnings.push(format!(
                "Ekran görüntüleri günlükten çıkar ama silinmez. Yerleri: {}",
                folder.display()
            ));
        }
        self.dialog = Some(Dialog::Confirm(Confirm {
            title: "Kütüphaneden kaldır",
            text,
            warnings,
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
        if game.source != Source::Manual {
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
        self.use_save_dir(game, dir);
    }

    fn use_save_dir(&mut self, game: &Game, dir: PathBuf) {
        if let Err(problem) = folders::check_save_dir(&dir, &game.install_dir, &self.data_dir) {
            self.error(problem);
            return;
        }
        let result = self.db.set_save_dir(game.id, Some(&dir));
        let saved = result.is_ok();
        self.finish(result);
        if saved {
            self.save_searches.remove(&game.id);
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

    /// Kayıt klasörü seçilmemiş oyun kapanınca, ilk öneri bulunana kadar.
    fn search_after_closing(&mut self, game_id: i64) {
        let game = self.games.iter().find(|game| game.id == game_id);
        let wanted = game.is_some_and(|game| game.save_dir.is_none());
        let suggested = self.db.setting(&saves_found_key(game_id)).ok().flatten();
        let just_played = self
            .last_played(game_id)
            .is_some_and(|played| *played.end() >= db::now());
        if wanted && suggested.is_none() && just_played {
            self.find_saves(game_id, true);
        }
    }

    /// Son oturumun başlangıcı ve kayıtların yazılmış olabileceği son an.
    fn last_played(&self, game_id: i64) -> Option<RangeInclusive<i64>> {
        let mut sessions = self.journal.sessions.iter();
        let last = sessions.find(|session| session.game_id == game_id)?;
        Some(last.started_at..=last.ended_at + SAVING_TIME)
    }

    fn find_saves(&mut self, game_id: i64, automatic: bool) {
        let game = self.games.iter().find(|game| game.id == game_id).cloned();
        let (Some(game), Some(played)) = (game, self.last_played(game_id)) else {
            return;
        };
        self.save_searches.insert(game_id, Search::Running);
        let data_dir = self.data_dir.clone();
        self.in_background(move || {
            if automatic {
                thread::sleep(SEARCH_DELAY);
            }
            Some(Event::SavesFound {
                game_id,
                found: save_finder::find(&game, &played, &data_dir),
                automatic,
            })
        });
    }

    fn show_found_saves(&mut self, game_id: i64, found: Vec<Suggestion>, automatic: bool) {
        let game = self.games.iter().find(|game| game.id == game_id);
        // Arama sürerken klasör elle seçilmiş ya da oyun kaldırılmış olabilir.
        let Some(game) = game.filter(|game| game.save_dir.is_none()) else {
            self.save_searches.remove(&game_id);
            return;
        };
        let name = game.name.clone();
        let any = !found.is_empty();
        if any || !automatic {
            self.save_searches.insert(game_id, Search::Done(found));
        } else {
            self.save_searches.remove(&game_id);
        }
        if any
            && automatic
            && self
                .db
                .mark_once(&saves_found_key(game_id))
                .unwrap_or(false)
        {
            self.notify(
                &format!("{name}: kayıt klasörü bulundu"),
                "Kayıtlarınızın yedeklenmesi için tıklayıp klasörü onaylayın.",
                Screen::Library,
            );
            self.notified_game = Some(game_id);
        }
    }

    fn import_screenshots(&mut self, game_id: i64, files: Vec<PathBuf>) {
        self.store_screenshots(game_id, move |dir| {
            files
                .iter()
                .map(|file| screenshots::import(file, dir))
                .collect()
        });
    }

    /// Görüntüleri arka planda oyunun klasörüne kopyalar.
    fn store_screenshots(
        &self,
        game_id: i64,
        store: impl FnOnce(&Path) -> Vec<Result<Stored, String>> + Send + 'static,
    ) {
        let Some(game) = self.games.iter().find(|game| game.id == game_id) else {
            return;
        };
        let dir = self
            .screenshots_dir()
            .join(backup::folder_name(&game.name, game.id));
        self.in_background(move || {
            let (mut stored, mut problems) = (Vec::new(), Vec::new());
            for result in store(&dir) {
                match result {
                    Ok(shot) => stored.push(shot),
                    Err(problem) => problems.push(problem),
                }
            }
            Some(Event::ScreenshotsStored {
                game_id,
                stored,
                problems,
            })
        });
    }

    fn add_screenshots(&mut self, game_id: i64, stored: &[Stored], problems: &[String]) {
        let mut result = Ok(());
        for shot in stored {
            result = result.and(self.db.add_screenshot(game_id, shot.taken_at, &shot.path));
        }
        if !self.finish_journal(result) {
            return;
        }
        match problems {
            [] if stored.len() == 1 => self.info("Ekran görüntüsü eklendi"),
            [] => self.info(format!("{} ekran görüntüsü eklendi", stored.len())),
            [first] => self.error(first.as_str()),
            [first, rest @ ..] => self.error(format!("{first} (ve {} sorun daha)", rest.len())),
        }
    }

    fn delete_screenshot(&mut self, id: i64) {
        let shot = self.journal.screenshots.iter().find(|shot| shot.id == id);
        let path = shot.map(|shot| shot.path.clone());
        let result = self.db.delete_screenshot(id);
        if self.finish_journal(result)
            && let Some(path) = path.filter(|path| path.starts_with(self.screenshots_dir()))
        {
            let _ = std::fs::remove_file(path);
        }
        if self.viewed == Some(id) {
            self.viewed = None;
        }
    }

    fn screenshots_dir(&self) -> PathBuf {
        self.data_dir.join("ekran-goruntuleri")
    }

    /// Pencereye bırakılan dosyaları ve Ctrl+V ile yapıştırılan görüntüyü alır.
    fn receive_screenshots(&mut self, ctx: &Context) {
        if self.dialog.is_some() || self.viewed.is_some() {
            return;
        }
        let (dropped, pasted) = ctx.input(|i| {
            let dropped: Vec<PathBuf> = i
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            let pasted = i.events.iter().find_map(|event| match event {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            });
            (dropped, pasted)
        });
        let in_library = self.screen == Screen::Library;
        if !dropped.is_empty() {
            match self.library.selected().filter(|_| in_library) {
                Some(id) => {
                    self.library.open_journal_tab();
                    self.import_screenshots(id, dropped);
                }
                None => self.error(
                    "Ekran görüntüsü eklemek için önce kütüphaneden bir oyun seçin, sonra dosyayı bırakın.",
                ),
            }
        }
        if let Some(image) = pasted
            && let Some(id) = self.library.open_journal_of().filter(|_| in_library)
        {
            self.store_screenshots(id, move |dir| {
                let [width, height] = image.resolution();
                let rgba = image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| pixel.to_srgba_unmultiplied())
                    .collect();
                vec![screenshots::save_pixels(width, height, rgba, dir)]
            });
        }
    }

    /// Dosya sürüklenirken nereye ekleneceğini gösterir.
    fn drop_hint(&self, ctx: &Context) {
        if self.screen != Screen::Library
            || self.dialog.is_some()
            || ctx.input(|i| i.raw.hovered_files.is_empty())
        {
            return;
        }
        let selected = self.library.selected();
        let Some(game) = self.games.iter().find(|game| Some(game.id) == selected) else {
            return;
        };
        let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("birak"));
        let painter = ctx.layer_painter(layer);
        let area = ctx.content_rect();
        painter.rect_filled(area, 0.0, theme::SIDE.gamma_multiply(0.85));
        painter.text(
            area.center(),
            egui::Align2::CENTER_CENTER,
            format!("{} günlüğüne eklemek için bırakın", game.name),
            theme::display(28.0),
            theme::TEXT,
        );
    }

    fn show_viewer(&mut self, ctx: &Context) {
        if self.dialog.is_some() {
            return;
        }
        let all = &self.journal.screenshots;
        let Some(shot) = all.iter().find(|shot| Some(shot.id) == self.viewed) else {
            self.viewed = None;
            return;
        };
        let shots: Vec<&Screenshot> = all.iter().filter(|s| s.game_id == shot.game_id).collect();
        let game = self.games.iter().find(|game| game.id == shot.game_id);
        let name = game.map_or("", |game| game.name.as_str());
        match viewer::show(ctx, shot, &shots, name, &mut self.images) {
            None => {}
            Some(viewer::Action::Close) => self.viewed = None,
            Some(viewer::Action::Show(id)) => self.viewed = Some(id),
            Some(viewer::Action::Delete(id)) => {
                self.dialog = Some(Dialog::Confirm(Confirm {
                    title: "Ekran görüntüsünü sil",
                    text: "Bu görüntü günlükten ve diskten kalıcı olarak silinsin mi? \
                           Eklerken seçtiğiniz asıl dosya silinmez."
                        .to_owned(),
                    warnings: Vec::new(),
                    button: "Görüntüyü sil",
                    action: Confirmed::DeleteScreenshot(id),
                }));
            }
        }
    }

    fn covers_dir(&self) -> PathBuf {
        covers_dir(&self.data_dir)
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
                    .set_parent(frame);
                if !platform::GAME_FILE_TYPES.is_empty() {
                    picker = picker.add_filter("Oyun dosyaları", platform::GAME_FILE_TYPES);
                }
                if let Some(dir) = form.exe_dir() {
                    picker = picker.set_directory(dir);
                }
                if let Some(exe) = picker.pick_file() {
                    form.set_exe(exe);
                }
            }
            Outcome::PickGameDir => {
                let Dialog::Game(form) = dialog else { return };
                let mut picker = rfd::FileDialog::new()
                    .set_title("Oyunun klasörünü seç")
                    .set_parent(frame);
                if let Some(dir) = form.game_dir() {
                    picker = picker.set_directory(dir);
                }
                if let Some(dir) = picker.pick_folder() {
                    form.set_game_dir(dir);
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
                        self.fetch_covers();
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
                    Confirmed::Quit => self.close(ctx),
                    Confirmed::RemoveGame(id) => self.remove_game(id),
                    Confirmed::Restore { game_id, backup_id } => {
                        self.start_job(game_id, Job::Restore { game_id, backup_id });
                    }
                    Confirmed::DeleteBackup { game_id, backup_id } => {
                        self.start_job(game_id, Job::Delete { game_id, backup_id });
                    }
                    Confirmed::DeleteNote(id) => {
                        let result = self.db.delete_note(id);
                        self.finish_journal(result);
                    }
                    Confirmed::DeleteSession(id) => {
                        let result = self.db.delete_session(id);
                        self.finish_journal(result);
                    }
                    Confirmed::DeleteScreenshot(id) => self.delete_screenshot(id),
                }
            }
        }
    }

    fn remove_game(&mut self, id: i64) {
        let game = self.games.iter().find(|game| game.id == id);
        let covers = game.map(|game| [game.custom_cover.clone(), game.fetched_cover.clone()]);
        let result = self.db.delete_manual(id);
        if result.is_ok() {
            for cover in covers.into_iter().flatten() {
                self.discard_cover(cover);
            }
            self.library.journal.note_saved(id);
        }
        self.finish(result);
        self.reload_journal();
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

/// Kayıt klasörünün bir kez önerildiğini gösteren ayarın adı
fn saves_found_key(game_id: i64) -> String {
    format!("saves_found:{game_id}")
}

fn covers_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("kapaklar")
}

fn target_notification(reached: &[Reached]) -> (String, String) {
    match reached {
        [one] => (
            format!("{} hedef fiyata indi", one.title),
            format!(
                "{} mağazasında {} (hedefiniz {})",
                one.deal.shop, one.deal.price, one.target
            ),
        ),
        many => (
            format!("{} oyun hedef fiyata indi", many.len()),
            many.iter()
                .map(|one| format!("{}: {}", one.title, one.deal.price))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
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
        self.images.update(&ctx);
        self.receive_screenshots(&ctx);
        self.notice_bar(ui);

        let input = Input {
            games: &self.games,
            launchers: &self.launchers,
            backups: &self.backups,
            journal: &self.journal,
            running: &self.running,
            busy: &self.busy,
            save_searches: &self.save_searches,
            scanning: self.scan.is_some() && !self.quiet_scan,
        };
        // egui'nin otomatik kimlikleri önceki bileşen sayısına bağlıdır. Sabit
        // kimlik sayesinde ileti çubuğu görünüp kaybolduğunda arama kutusu ve
        // düğmeler odağını yitirmez.
        let content = UiBuilder::new().scope_id(Id::unique("icerik"));
        let mut library_action = None;
        let mut journal_action = None;
        let mut deals_action = None;
        let mut settings_action = None;
        ui.scope_builder(content, |ui| {
            let library = &mut self.library;
            let release = self.settings.update.release();
            let new_version = release.map(|release| release.version.to_string());
            let wishes = self.wishes.len();
            sidebar::show(ui, &mut self.screen, library, &input, wishes, new_version);
            match self.screen {
                Screen::Library => {
                    library_action = library.show(ui, &input, &mut self.images);
                }
                Screen::Journal => {
                    let images = &mut self.images;
                    let view = &mut self.journal_view;
                    journal_action = view.show(ui, &self.games, &self.journal, images);
                }
                Screen::Statistics => {
                    let view = &mut self.statistics;
                    journal_action = view.show(ui, &self.games, &self.journal);
                }
                Screen::Wishlist => {
                    let input = deals::Input {
                        wishes: &self.wishes,
                        has_key: self.settings.has_key(),
                        checking: self.checking_prices,
                        problem: self.price_problem.as_deref(),
                    };
                    deals_action = self.deals.show(ui, &input);
                }
                Screen::Settings => {
                    settings_action = self.settings.show(ui, self.testing_key);
                }
            }
        });
        if let Some(action) = library_action {
            self.run(action, &ctx, frame);
        }
        match journal_action {
            None => {}
            Some(journal::Action::OpenGame(id)) => {
                self.library.open_journal(id);
                self.screen = Screen::Library;
            }
            Some(journal::Action::OpenScreenshot(id)) => self.viewed = Some(id),
        }
        if let Some(action) = deals_action {
            self.run_deals(action);
        }
        if let Some(action) = settings_action {
            self.run_settings(action, &ctx, frame);
        }
        self.show_viewer(&ctx);
        self.show_dialog(&ctx, frame);
        self.drop_hint(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.monitor.finish();
        // Başlamış bir yedekleme ya da geri yükleme yarıda kesilmez.
        self.worker.finish();
        if let Some(installed) = &self.installed
            && let Err(problem) = installed.launch(self.hidden)
        {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Oyun Merkezi")
                .set_description(problem)
                .show();
        }
    }
}
