use rusqlite::Connection;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::storage::schema::{configure_connection, migrate, user_version, SCHEMA_VERSION};
use xmapseek_lib::storage::Storage;

fn temp_db_path(name: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("xms_test_{name}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir.join("test.db")
}

#[test]
fn opens_wal_foreign_keys_busy_timeout_and_all_tables() {
    let db_path = temp_db_path("mig_open");
    let storage = Storage::open(&db_path).expect("open storage");

    storage
        .read(|conn| {
            let journal: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0))?;
            assert_eq!(journal.to_lowercase(), "wal");

            let fk: i64 = conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0))?;
            assert_eq!(fk, 1);

            let busy: i64 = conn.query_row("PRAGMA busy_timeout;", [], |r| r.get(0))?;
            assert_eq!(busy, 5000);

            let ver = user_version(conn)?;
            assert_eq!(ver, SCHEMA_VERSION);

            for table in [
                "directories",
                "files",
                "topics",
                "topic_lex",
                "topics_fts",
                "exclusions",
                "embeddings",
                "model_registry",
                "settings",
            ] {
                let count: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name = ?1",
                    [table],
                    |r| r.get(0),
                )?;
                assert_eq!(count, 1, "missing table {table}");
            }
            Ok(())
        })
        .unwrap();

    // FTS5 smoke check
    storage
        .write(|conn| {
            conn.execute(
                "INSERT INTO topics_fts(rowid, terms) VALUES(42, 't004e2d t006587')",
                [],
            )?;
            let rowid: i64 = conn.query_row(
                "SELECT rowid FROM topics_fts WHERE topics_fts MATCH 't004e2d'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(rowid, 42);
            Ok(())
        })
        .unwrap();

    let _ = fs::remove_dir_all(db_path.parent().unwrap());
}

#[test]
fn migration_is_idempotent_and_rejects_newer_schema() {
    let db_path = temp_db_path("mig_idem");
    let storage = Storage::open(&db_path).unwrap();
    storage
        .write(|conn| {
            conn.execute(
                "INSERT INTO settings(key, value) VALUES('shortcut', 'Alt+Space')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    drop(storage);

    // Re-open idempotently preserves data
    let storage2 = Storage::open(&db_path).unwrap();
    storage2
        .read(|conn| {
            let val: String = conn.query_row(
                "SELECT value FROM settings WHERE key = 'shortcut'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(val, "Alt+Space");
            assert_eq!(user_version(conn)?, 1);
            Ok(())
        })
        .unwrap();

    // Simulate newer DB version
    storage2
        .write(|conn| {
            conn.execute_batch("PRAGMA user_version = 99;")?;
            Ok(())
        })
        .unwrap();
    drop(storage2);

    let err = match Storage::open(&db_path) {
        Ok(_) => panic!("expected VersionMismatch"),
        Err(e) => e,
    };
    assert_eq!(err.code, ErrorCode::VersionMismatch);

    let _ = fs::remove_dir_all(db_path.parent().unwrap());
}

#[test]
fn interrupted_migration_rolls_back_and_recovers() {
    let db_path = temp_db_path("mig_recover");
    let mut conn = Connection::open(&db_path).unwrap();
    configure_connection(&conn, false).unwrap();

    // Simulate an aborted transaction during migration
    {
        let tx = conn.transaction().unwrap();
        tx.execute_batch("CREATE TABLE directories(id INTEGER PRIMARY KEY);")
            .unwrap();
        // drop tx without commit -> rollback
    }
    assert_eq!(user_version(&conn).unwrap(), 0);
    let table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'directories'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(table_count, 0);

    // Subsequent migrate brings database cleanly to v1
    migrate(&mut conn, Some(&db_path)).unwrap();
    assert_eq!(user_version(&conn).unwrap(), 1);

    drop(conn);
    let _ = fs::remove_dir_all(db_path.parent().unwrap());
}
