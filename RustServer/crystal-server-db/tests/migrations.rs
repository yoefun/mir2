use crystal_server_core::account::AccountStore;
use crystal_server_db::SqliteAccountStore;
use rusqlite::Connection;
use std::path::PathBuf;

struct TestDb(PathBuf);

impl TestDb {
    fn new() -> Self {
        let instant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "crystal-test-{}-{instant}.sqlite",
            std::process::id()
        )))
    }
}
impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn adding_pk_points_to_existing_character_stats_is_idempotent() {
    let path = TestDb::new();
    Connection::open(&path.0)
        .unwrap()
        .execute_batch(
            "
        CREATE TABLE character_stats(
          account_id TEXT NOT NULL, idx INTEGER NOT NULL,
          hp INTEGER NOT NULL, mp INTEGER NOT NULL,
          experience INTEGER NOT NULL, gold INTEGER NOT NULL, credit INTEGER NOT NULL,
          PRIMARY KEY(account_id,idx)
        );
        INSERT INTO character_stats VALUES('old',17,316,106,4800000000,3333333,108);
    ",
        )
        .unwrap();
    for (before, after) in [(0, 200), (200, 99), (99, 0)] {
        let db = SqliteAccountStore::open(&path.0).unwrap();
        let mut stats = db.load_character_stats("old", 17).unwrap().unwrap();
        assert_eq!(
            (
                stats.hp,
                stats.mp,
                stats.experience,
                stats.gold,
                stats.credit,
                stats.pk_points
            ),
            (316, 106, 4800000000, 3333333, 108, before)
        );
        stats.pk_points = after;
        db.save_character_stats("old", 17, &stats).unwrap();
        assert_eq!(
            db.load_character_stats("old", 17)
                .unwrap()
                .unwrap()
                .pk_points,
            after
        );
    }
}
