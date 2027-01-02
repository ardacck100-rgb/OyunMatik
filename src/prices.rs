//! İstek listesindeki fiyatları düzenli olarak denetleyen iş parçacığı.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::db::{self, Db, Wish};
use crate::itad;
use crate::shops::{Catalog, Deal, GamePrices, SearchHit};
use crate::steam_store;

/// Ayarlar tablosundaki adlar
pub const API_KEY: &str = "itad_key";
const LAST_CHECK: &str = "prices_checked_at";

/// Fiyatlar günde birkaç kez değişir; API'yi gereksiz yormamak için yeterli.
pub const CHECK_HOURS: i64 = 6;
/// Otomatik denetim başarısız olursa yeniden denemeden önceki bekleme.
const RETRY_SECONDS: i64 = 15 * 60;
const FIRST_TICK: Duration = Duration::from_secs(5);
const TICK: Duration = Duration::from_secs(60);

pub enum Command {
    Search(String),
    /// Bütün liste
    CheckAll,
    /// Yeni eklenen ya da hedefi değişen tek oyun
    CheckOne(i64),
    /// Kaydedilen anahtarın çalıştığını doğrular
    TestKey,
}

pub enum Update {
    Found {
        query: String,
        result: Result<Vec<SearchHit>, String>,
    },
    Checking,
    /// `quiet`: kullanıcı istemeden yapılan denetim; hatası yalnızca listede yazar.
    Checked {
        result: Result<(), String>,
        quiet: bool,
    },
    TargetsReached(Vec<Reached>),
    KeyTested(Result<(), String>),
}

/// Hedef fiyatına inen oyun.
pub struct Reached {
    pub wish_id: i64,
    pub title: String,
    pub deal: Deal,
    pub target: String,
}

pub fn start(db: Db, report: impl Fn(Update) + Send + 'static) -> Sender<Command> {
    let (sender, commands) = channel();
    let checker = Checker {
        db,
        itad: itad::Client::new(),
        steam: steam_store::Client::new(),
    };
    thread::spawn(move || run(&checker, &commands, &report));
    sender
}

fn run(checker: &Checker, commands: &Receiver<Command>, report: &impl Fn(Update)) {
    let mut wait = FIRST_TICK;
    let mut last_attempt = 0;
    loop {
        let command = match commands.recv_timeout(wait) {
            Ok(command) => command,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                wait = TICK;
                let now = db::now();
                if !is_due(now, checker.last_check(), last_attempt) {
                    continue;
                }
                if checker.has_work() {
                    last_attempt = now;
                    report(Update::Checking);
                    let result = checker.check(None, report);
                    report(Update::Checked {
                        result,
                        quiet: true,
                    });
                }
                continue;
            }
        };
        match command {
            Command::Search(query) => {
                let result = checker.search(&query);
                report(Update::Found { query, result });
            }
            Command::TestKey => report(Update::KeyTested(checker.test_key())),
            Command::CheckAll => {
                report(Update::Checking);
                let result = checker.check(None, report);
                report(Update::Checked {
                    result,
                    quiet: false,
                });
            }
            Command::CheckOne(id) => {
                report(Update::Checking);
                let result = checker.check(Some(id), report);
                report(Update::Checked {
                    result,
                    quiet: false,
                });
            }
        }
    }
}

/// Duvar saatine bakılır ki uykudan uyanan bilgisayar hemen denetlesin. Fark
/// mutlak alınır; saat geri alınırsa denetim takılıp kalmaz.
fn is_due(now: i64, last_check: i64, last_attempt: i64) -> bool {
    (now - last_check).abs() >= CHECK_HOURS * 3600 && (now - last_attempt).abs() >= RETRY_SECONDS
}

struct Checker {
    db: Db,
    itad: itad::Client,
    steam: steam_store::Client,
}

impl Checker {
    fn key(&self) -> Result<Option<String>, String> {
        self.db.setting(API_KEY).map_err(|e| e.to_string())
    }

    /// Hiç denetlenmediyse 0.
    fn last_check(&self) -> i64 {
        let stored = self.db.setting(LAST_CHECK).ok().flatten();
        stored.and_then(|time| time.parse().ok()).unwrap_or(0)
    }

    fn has_work(&self) -> bool {
        let has_key = self.key().is_ok_and(|key| key.is_some());
        let checkable = |wish: &Wish| has_key || wish.catalog == Catalog::Steam;
        self.db
            .wishes()
            .is_ok_and(|wishes| wishes.iter().any(checkable))
    }

    fn test_key(&self) -> Result<(), String> {
        let key = self.key()?.unwrap_or_default();
        match self.itad.search(&key, "Portal") {
            Ok(_) => Ok(()),
            Err(error) => Err(error.explain(Catalog::Itad)),
        }
    }

    /// Anahtar girilmişse bütün mağazalarda, yoksa Steam'de arar.
    fn search(&self, query: &str) -> Result<Vec<SearchHit>, String> {
        match self.key()? {
            Some(key) => self
                .itad
                .search(&key, query)
                .map_err(|error| error.explain(Catalog::Itad)),
            None => self
                .steam
                .search(query)
                .map_err(|error| error.explain(Catalog::Steam)),
        }
    }

    fn prices(
        &self,
        catalog: Catalog,
        ids: &[String],
    ) -> Result<HashMap<String, GamePrices>, String> {
        let prices = match catalog {
            Catalog::Steam => self.steam.prices(ids),
            Catalog::Itad => {
                let key = self.key()?.ok_or(
                    "IsThereAnyDeal ile eklediğiniz oyunların fiyatı için Ayarlar'dan API \
                     anahtarınızı girin.",
                )?;
                self.itad.prices(&key, ids)
            }
        };
        prices.map_err(|error| error.explain(catalog))
    }

    fn check(&self, only: Option<i64>, report: &impl Fn(Update)) -> Result<(), String> {
        let mut problem = None;
        let mut reached = Vec::new();
        let mut any_checked = false;
        for catalog in [Catalog::Steam, Catalog::Itad] {
            // Bir kaynaktaki sorun diğerinin fiyatlarını engellemez.
            match self.check_catalog(catalog, only, &mut reached) {
                Ok(checked) => any_checked |= checked,
                Err(error) => problem = Some(error),
            }
        }
        if only.is_none() && any_checked {
            self.db
                .set_setting(LAST_CHECK, &db::now().to_string())
                .map_err(|e| e.to_string())?;
        }
        if !reached.is_empty() {
            report(Update::TargetsReached(reached));
        }
        problem.map_or(Ok(()), Err)
    }

    /// Fiyatı sorulan oyun varsa `true` döner.
    fn check_catalog(
        &self,
        catalog: Catalog,
        only: Option<i64>,
        reached: &mut Vec<Reached>,
    ) -> Result<bool, String> {
        let wishes = || -> Result<Vec<Wish>, String> {
            let mut wishes = self.db.wishes().map_err(|e| e.to_string())?;
            wishes.retain(|wish| wish.catalog == catalog && only.is_none_or(|id| wish.id == id));
            Ok(wishes)
        };
        let ids: Vec<String> = wishes()?.into_iter().map(|wish| wish.catalog_id).collect();
        if ids.is_empty() {
            return Ok(false);
        }
        let prices = self.prices(catalog, &ids)?;

        // İstek sürerken liste ya da hedefler değişmiş olabilir; yeniden okunur.
        for wish in wishes()? {
            if !ids.contains(&wish.catalog_id) {
                continue;
            }
            let found = prices.get(&wish.catalog_id).cloned().unwrap_or_default();
            let (notified, hit) = evaluate(&wish, &found.deals);
            self.db
                .store_prices(wish.id, &found, notified)
                .map_err(|e| e.to_string())?;
            if let (Some(deal), Some(target)) = (hit, &wish.target) {
                reached.push(Reached {
                    wish_id: wish.id,
                    title: wish.title,
                    deal,
                    target: target.to_string(),
                });
            }
        }
        Ok(true)
    }
}

/// Hedefe inildiyse haber verilecek teklifi bulur. Aynı fiyat için bir kez
/// haber verilir; fiyat daha da düşerse ya da hedefin üstüne çıkıp yeniden
/// inerse tekrar verilir. İlk değer, saklanacak son haber verilen fiyattır.
fn evaluate(wish: &Wish, deals: &[Deal]) -> (Option<i64>, Option<Deal>) {
    let Some(target) = &wish.target else {
        return (None, None);
    };
    let best = deals
        .iter()
        .filter(|deal| deal.price.currency == target.currency)
        .min_by_key(|deal| deal.price.cents);
    match best {
        // Mağaza geçici olarak listede yoksa durum değişmez.
        None => (wish.notified, None),
        Some(deal) if !target.covers(&deal.price) => (None, None),
        Some(deal) => match wish.notified {
            Some(notified) if notified <= deal.price.cents => (Some(notified), None),
            _ => (Some(deal.price.cents), Some(deal.clone())),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::{LIRA, Money};

    fn deal(cents: i64, currency: &str) -> Deal {
        let price = Money::new(cents, currency);
        Deal {
            shop: "Mağaza".into(),
            regular: price.clone(),
            price,
            cut: 0,
            voucher: None,
            url: String::new(),
        }
    }

    fn wish(target: Option<Money>) -> Wish {
        Wish {
            id: 1,
            catalog: Catalog::Steam,
            catalog_id: "a".into(),
            title: "Hades".into(),
            target,
            notified: None,
            history_low: None,
            checked_at: None,
            deals: vec![],
        }
    }

    #[test]
    fn notifies_once_per_price_drop() {
        let mut wish = wish(Some(Money::new(30_000, LIRA)));
        let mut step = |cents: i64| {
            let (notified, hit) = evaluate(&wish, &[deal(cents, LIRA), deal(100, "USD")]);
            wish.notified = notified;
            hit.is_some()
        };
        assert!(!step(35_000));
        assert!(step(30_000));
        assert!(!step(30_000));
        assert!(step(25_000)); // daha da düştü
        assert!(!step(28_000));
        assert!(!step(40_000)); // indirim bitti
        assert!(step(28_000)); // yeniden başladı
        assert_eq!(evaluate(&wish, &[]), (Some(28_000), None));
    }

    #[test]
    fn target_only_matches_its_own_currency() {
        assert_eq!(evaluate(&wish(None), &[deal(1, LIRA)]), (None, None));
        let wish = wish(Some(Money::new(30_000, LIRA)));
        assert_eq!(evaluate(&wish, &[deal(999, "USD")]), (None, None));
    }

    #[test]
    fn automatic_checks_wait_and_survive_clock_changes() {
        let hours = |h: i64| h * 3600;
        assert!(!is_due(hours(100), hours(95), 0));
        assert!(is_due(hours(100), hours(94), 0));
        assert!(is_due(hours(100), hours(200), 0));
        assert!(!is_due(hours(100), hours(50), hours(100) - 60));
    }
}
