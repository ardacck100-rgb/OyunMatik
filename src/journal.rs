//! Oyun günlüğü: oynama süreleri, notlar ve ekran görüntüleri.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use chrono::NaiveDate;

use crate::text::local_date;

/// Oyunun bir kez açılıp kapanması.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: i64,
    pub game_id: i64,
    pub started_at: i64,
    pub ended_at: i64,
    /// Bilgisayarın uyuduğu süre sayılmadığı için `ended_at - started_at`
    /// değerinden az olabilir.
    pub seconds: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: i64,
    pub game_id: i64,
    pub written_at: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Screenshot {
    pub id: i64,
    pub game_id: i64,
    pub taken_at: i64,
    pub path: PathBuf,
}

/// Bir oyunun toplam oynama bilgisi.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Playtime {
    pub seconds: i64,
    pub last_played: i64,
}

/// Mağazanın saydığı süre; Oyun Merkezi'nden önce oynananı da kapsar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StorePlaytime {
    pub seconds: i64,
    pub last_played: Option<i64>,
}

/// Mağazanın ve Oyun Merkezi'nin saydığı sürelerin uzun olanı. İkisi aynı
/// oturumları saydığı için toplanmaz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Total {
    pub seconds: i64,
    pub last_played: Option<i64>,
    pub from_store: bool,
}

/// Bir oyunun bir gündeki bütün kayıtları, eskiden yeniye.
#[derive(Debug, Default)]
pub struct Entry {
    pub game_id: i64,
    pub seconds: i64,
    pub sessions: Vec<Session>,
    pub notes: Vec<Note>,
    pub screenshots: Vec<Screenshot>,
    latest: i64,
}

pub struct Day {
    pub date: NaiveDate,
    /// Son yapılan en üstte.
    pub entries: Vec<Entry>,
}

/// Bütün listeler yeniden eskiye sıralıdır.
#[derive(Default)]
pub struct Journal {
    pub sessions: Vec<Session>,
    pub notes: Vec<Note>,
    pub screenshots: Vec<Screenshot>,
    pub days: Vec<Day>,
    playtimes: HashMap<i64, Playtime>,
    store_times: HashMap<i64, StorePlaytime>,
}

impl Journal {
    pub fn new(sessions: Vec<Session>, notes: Vec<Note>, screenshots: Vec<Screenshot>) -> Self {
        let mut playtimes: HashMap<i64, Playtime> = HashMap::new();
        let mut days: BTreeMap<NaiveDate, HashMap<i64, Entry>> = BTreeMap::new();
        let mut add = |game_id: i64, time: i64, change: &dyn Fn(&mut Entry)| {
            // Gece yarısını geçen oturum başladığı güne yazılır.
            let Some(date) = local_date(time) else { return };
            let entry = days.entry(date).or_default().entry(game_id).or_default();
            entry.game_id = game_id;
            entry.latest = entry.latest.max(time);
            change(entry);
        };
        for session in sessions.iter().rev() {
            let playtime = playtimes.entry(session.game_id).or_default();
            playtime.seconds += session.seconds;
            playtime.last_played = playtime.last_played.max(session.ended_at);
            add(session.game_id, session.started_at, &|entry| {
                entry.seconds += session.seconds;
                entry.sessions.push(session.clone());
            });
        }
        for note in notes.iter().rev() {
            add(note.game_id, note.written_at, &|entry| {
                entry.notes.push(note.clone());
            });
        }
        for shot in screenshots.iter().rev() {
            add(shot.game_id, shot.taken_at, &|entry| {
                entry.screenshots.push(shot.clone());
            });
        }
        let days = days
            .into_iter()
            .rev()
            .map(|(date, entries)| {
                let mut entries: Vec<Entry> = entries.into_values().collect();
                entries.sort_by_key(|entry| (std::cmp::Reverse(entry.latest), entry.game_id));
                Day { date, entries }
            })
            .collect();
        Self {
            sessions,
            notes,
            screenshots,
            days,
            playtimes,
            store_times: HashMap::new(),
        }
    }

    pub fn with_store_times(mut self, times: HashMap<i64, StorePlaytime>) -> Self {
        self.store_times = times;
        self
    }

    pub fn total(&self, game_id: i64) -> Option<Total> {
        let own = self.playtime(game_id);
        let store = self.store_times.get(&game_id);
        let own_seconds = own.map_or(0, |own| own.seconds);
        let store_seconds = store.map_or(0, |store| store.seconds);
        (own.is_some() || store.is_some()).then(|| Total {
            seconds: own_seconds.max(store_seconds),
            last_played: own
                .map(|own| own.last_played)
                .max(store.and_then(|store| store.last_played)),
            from_store: store_seconds > own_seconds,
        })
    }

    /// Yalnızca Oyun Merkezi'nin saydığı süre
    pub fn playtime(&self, game_id: i64) -> Option<Playtime> {
        self.playtimes.get(&game_id).copied()
    }

    /// Verilen günden bu yana en çok oynanandan aza doğru oyunlar ve süreleri.
    /// Gün verilmezse mağazaların saydığı eski süreler de katılır.
    pub fn most_played(&self, since: Option<NaiveDate>) -> Vec<(i64, i64)> {
        match since {
            Some(since) => self.played_between(since, NaiveDate::MAX),
            None => {
                let games: HashSet<i64> = self
                    .playtimes
                    .keys()
                    .chain(self.store_times.keys())
                    .copied()
                    .collect();
                ranked(
                    games
                        .into_iter()
                        .filter_map(|id| Some((id, self.total(id)?.seconds))),
                )
            }
        }
    }

    /// İki gün arasında (ikisi de dahil) oynanan oyunlar ve süreleri.
    pub fn played_between(&self, first: NaiveDate, last: NaiveDate) -> Vec<(i64, i64)> {
        let mut totals: HashMap<i64, i64> = HashMap::new();
        for day in &self.days {
            if day.date < first {
                break;
            }
            if day.date > last {
                continue;
            }
            for entry in day.entries.iter().filter(|entry| entry.seconds > 0) {
                *totals.entry(entry.game_id).or_default() += entry.seconds;
            }
        }
        ranked(totals)
    }
}

fn ranked(totals: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    let mut totals: Vec<_> = totals.into_iter().collect();
    totals.sort_by_key(|(game_id, seconds)| (std::cmp::Reverse(*seconds), *game_id));
    totals
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Days, Local, TimeZone};

    #[test]
    fn groups_by_day_and_ranks_games() {
        let noon = Local.with_ymd_and_hms(2027, 1, 10, 12, 0, 0).unwrap();
        let (today, yesterday) = (noon.timestamp(), noon.timestamp() - 86_400);
        let session = |id, game_id, started_at, seconds| Session {
            id,
            game_id,
            started_at,
            ended_at: started_at + seconds,
            seconds,
        };
        let journal = Journal::new(
            vec![
                session(3, 2, today + 500, 100),
                session(2, 1, today, 200),
                session(1, 1, yesterday, 5000),
            ],
            vec![Note {
                id: 1,
                game_id: 1,
                written_at: today + 900,
                text: "not".into(),
            }],
            vec![],
        );
        let date = noon.date_naive();
        assert_eq!(journal.days.len(), 2);
        assert_eq!(journal.days[0].date, date);
        let order: Vec<_> = journal.days[0].entries.iter().map(|e| e.game_id).collect();
        assert_eq!(order, [1, 2]); // Not daha sonra yazıldı.
        assert_eq!(journal.most_played(Some(date)), [(1, 200), (2, 100)]);
        assert_eq!(
            journal.most_played(date.checked_sub_days(Days::new(1))),
            [(1, 5200), (2, 100)]
        );
        let before = date.pred_opt().unwrap();
        assert_eq!(journal.played_between(before, before), [(1, 5000)]);
        let total = journal.playtime(1).unwrap();
        assert_eq!((total.seconds, total.last_played), (5200, today + 200));
        assert_eq!(journal.playtime(9), None);
    }
}
