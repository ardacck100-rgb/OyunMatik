//! Oyun günlüğü: oynama süreleri, notlar ve ekran görüntüleri.

use std::collections::{BTreeMap, HashMap};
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
        }
    }

    pub fn playtime(&self, game_id: i64) -> Option<Playtime> {
        self.playtimes.get(&game_id).copied()
    }

    /// Verilen günden bu yana en çok oynanandan aza doğru oyunlar ve süreleri.
    pub fn most_played(&self, since: Option<NaiveDate>) -> Vec<(i64, i64)> {
        let mut totals: HashMap<i64, i64> = HashMap::new();
        for day in &self.days {
            if since.is_some_and(|since| day.date < since) {
                break;
            }
            for entry in day.entries.iter().filter(|entry| entry.seconds > 0) {
                *totals.entry(entry.game_id).or_default() += entry.seconds;
            }
        }
        let mut totals: Vec<_> = totals.into_iter().collect();
        totals.sort_by_key(|(game_id, seconds)| (std::cmp::Reverse(*seconds), *game_id));
        totals
    }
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
        let total = journal.playtime(1).unwrap();
        assert_eq!((total.seconds, total.last_played), (5200, today + 200));
        assert_eq!(journal.playtime(9), None);
    }
}
