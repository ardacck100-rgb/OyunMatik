//! Oynama sürelerinin ölçülmesi ve kaydedilmesi.

use std::collections::{HashMap, HashSet};

use crate::db::Db;

/// İki yoklama arası bundan uzunsa bilgisayar uyumuştur; o süre sayılmaz.
const LONGEST_GAP: i64 = 30;
/// Yanlışlıkla açıp kapatmalar günlüğü doldurmasın.
const SHORTEST_SESSION: i64 = 60;
/// Elektrik kesilirse en fazla bu kadar süre kaybolur.
const SAVE_EVERY: i64 = 60;

struct Session {
    started_at: i64,
    last_seen: i64,
    seconds: i64,
    saved_seconds: i64,
    /// Veritabanındaki kimliği; en kısa süre dolunca yazılır.
    id: Option<i64>,
}

pub struct Recorder {
    db: Db,
    open: HashMap<i64, Session>,
}

impl Recorder {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            open: HashMap::new(),
        }
    }

    /// `seen`: şu an süreci görünen oyunlar; `open`: kapandığı henüz
    /// kesinleşmeyenlerle birlikte açık sayılanlar. Günlüğe bir şey yazıldıysa
    /// `true` döner.
    pub fn update(&mut self, seen: &HashSet<i64>, open: &HashSet<i64>, now: i64) -> bool {
        for id in seen {
            let session = self.open.entry(*id).or_insert(Session {
                started_at: now,
                last_seen: now,
                seconds: 0,
                saved_seconds: 0,
                id: None,
            });
            let elapsed = now - session.last_seen;
            if (0..=LONGEST_GAP).contains(&elapsed) {
                session.seconds += elapsed;
            }
            session.last_seen = now;
        }
        let mut changed = false;
        self.open.retain(|game_id, session| {
            let still_open = open.contains(game_id);
            if !still_open || session.seconds - session.saved_seconds >= SAVE_EVERY {
                changed |= save(&self.db, *game_id, session);
            }
            still_open
        });
        changed
    }

    /// Açık oyunların o ana kadarki sürelerini yazar.
    pub fn finish(&mut self) {
        for (game_id, mut session) in self.open.drain() {
            save(&self.db, game_id, &mut session);
        }
    }
}

fn save(db: &Db, game_id: i64, session: &mut Session) -> bool {
    if session.seconds < SHORTEST_SESSION || session.seconds == session.saved_seconds {
        return false;
    }
    let (ended_at, seconds) = (session.last_seen, session.seconds);
    // Yazılamazsa (oyun kütüphaneden çıkarılmış olabilir) sonraki turda denenir.
    let result = match session.id {
        Some(id) => db.extend_session(id, ended_at, seconds),
        None => db
            .add_session(game_id, session.started_at, ended_at, seconds)
            .map(|id| session.id = Some(id)),
    };
    if result.is_ok() {
        session.saved_seconds = seconds;
    }
    result.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ManualGame;

    fn recorder() -> (Recorder, i64) {
        let db = Db::memory();
        let id = db
            .add_manual(&ManualGame {
                name: "Hades".into(),
                exe_path: "C:\\h.exe".into(),
                launch_args: String::new(),
            })
            .unwrap();
        (Recorder::new(db), id)
    }

    /// `from..=to` arasında her 3 saniyede bir yoklanmış gibi davranır.
    fn play(recorder: &mut Recorder, id: i64, from: i64, to: i64) {
        let on = HashSet::from([id]);
        for now in (from..=to).step_by(3) {
            recorder.update(&on, &on, now);
        }
    }

    #[test]
    fn measures_sessions_and_skips_sleep() {
        let (mut recorder, id) = recorder();
        let (on, off) = (HashSet::from([id]), HashSet::new());
        play(&mut recorder, id, 1000, 1300);
        // Oyun açıkken bilgisayar iki saat uyudu.
        play(&mut recorder, id, 8500, 8830);
        // Süreç kısa süre görünmez, sonra kapandığı kesinleşir.
        recorder.update(&off, &on, 8833);
        assert!(recorder.update(&off, &off, 8839));
        let sessions = recorder.db.sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        let session = &sessions[0];
        assert_eq!(
            (session.started_at, session.ended_at, session.seconds),
            (1000, 8830, 630)
        );
    }

    #[test]
    fn saves_while_playing_but_ignores_brief_launches() {
        let (mut recorder, id) = recorder();
        let off = HashSet::new();
        play(&mut recorder, id, 0, 45);
        recorder.update(&off, &off, 50);
        assert!(recorder.db.sessions().unwrap().is_empty());

        play(&mut recorder, id, 1002, 1002 + 99);
        let saved = |recorder: &Recorder| recorder.db.sessions().unwrap()[0].seconds;
        assert_eq!(saved(&recorder), 60);
        recorder.finish();
        assert_eq!(saved(&recorder), 99);
        assert_eq!(recorder.db.sessions().unwrap().len(), 1);
    }
}
