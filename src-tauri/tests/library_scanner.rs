mod fixtures;

#[cfg(windows)]
use std::fs::OpenOptions;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::dto::DirectoryState;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{
    scan_directory, scan_directory_with_items, ScannerConfig, WalkItem,
};
use xmapseek_lib::storage::directories::get_directory;
use xmapseek_lib::storage::files::{get_file_by_key, list_files_by_dir};
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

#[test]
fn scanner_fast_skip_deleted_files_and_offline_preserves_index() {
    let ws = temp_workspace("xms_lib_scan");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    let f1 = root.join("one.xmind");
    let f2 = root.join("sub/two.xmind");
    write_xmind_file(&f1, &[("s1", "Main", FixtureTopic::simple("t1", "First"))]);
    write_xmind_file(&f2, &[("s1", "Main", FixtureTopic::simple("t2", "Second"))]);

    let storage = Storage::open(&ws.join("scan.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let cfg = ScannerConfig {
        sharing_retry_delays_ms: [10, 20, 30],
    };

    let rep1 = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(rep1.added, 2);
    assert_eq!(rep1.skipped, 0);
    assert!(!rep1.offline);
    assert!(rep1.walk_complete);

    // Second scan with no file changes -> fast skipped via size+mtime, rev stays 1
    let rep2 = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(rep2.skipped, 2);
    assert_eq!(rep2.added, 0);
    assert_eq!(rep2.modified, 0);
    let rec1 = storage
        .read(|conn| get_file_by_key(conn, dir.id, "one.xmind"))
        .unwrap()
        .unwrap();
    assert_eq!(rec1.rev, 1);

    // Corrupt file on disk after valid index -> isolated as stale, old topics preserved
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(&f1, b"not a zip archive").unwrap();
    let rep3 = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(rep3.failed, 1);
    let rec1_stale = storage
        .read(|conn| get_file_by_key(conn, dir.id, "one.xmind"))
        .unwrap()
        .unwrap();
    assert_eq!(rec1_stale.status, "stale");
    assert_eq!(
        storage
            .read(|conn| list_topics_by_file(conn, rec1_stale.id))
            .unwrap()
            .len(),
        1
    );

    // Delete f2 from disk -> removed after complete walk
    std::fs::remove_file(&f2).unwrap();
    let rep4 = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(rep4.removed, 1);
    assert_eq!(
        storage
            .read(|conn| list_files_by_dir(conn, dir.id))
            .unwrap()
            .len(),
        1
    );

    // Directory becomes unreachable (offline) -> marked offline, existing index NOT deleted
    std::fs::remove_dir_all(&root).unwrap();
    let rep_off = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert!(rep_off.offline);
    assert_eq!(
        storage
            .read(|conn| get_directory(conn, dir.id))
            .unwrap()
            .unwrap()
            .state,
        DirectoryState::Offline
    );
    assert_eq!(
        storage
            .read(|conn| list_files_by_dir(conn, dir.id))
            .unwrap()
            .len(),
        1
    );

    let _ = std::fs::remove_dir_all(&ws);
}

#[cfg(windows)]
#[test]
fn scanner_retries_windows_sharing_violation_and_marks_stale_if_still_locked() {
    use std::os::windows::fs::OpenOptionsExt;

    let ws = temp_workspace("xms_lib_lock");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();
    let locked_path = root.join("locked.xmind");
    write_xmind_file(
        &locked_path,
        &[("s1", "Main", FixtureTopic::simple("r1", "Initial"))],
    );

    let storage = Storage::open(&ws.join("lock.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let cfg = ScannerConfig {
        sharing_retry_delays_ms: [15, 25, 35],
    };
    scan_directory(&storage, dir.id, &cfg, None).unwrap();

    // Hold exclusive share_mode(0) lock while modifying mtime/content
    let _exclusive = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&locked_path)
        .unwrap();

    // Force scanner past size+mtime fast-skip by marking parser_version=0 or touching mtime?
    // Since we hold exclusive lock, mark status='stale' or parser_version=0 in DB to force read attempt.
    storage
        .write(|conn| {
            conn.execute("UPDATE files SET parser_version = 0", [])?;
            Ok(())
        })
        .unwrap();

    let rep = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(rep.failed, 1);

    let rec = storage
        .read(|conn| get_file_by_key(conn, dir.id, "locked.xmind"))
        .unwrap()
        .unwrap();
    assert_eq!(rec.status, "stale");
    assert_eq!(rec.last_error.as_deref(), Some("FILE_IN_USE"));
    // Old topic preserved
    assert_eq!(
        storage
            .read(|conn| list_topics_by_file(conn, rec.id))
            .unwrap()
            .len(),
        1
    );

    drop(_exclusive);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn scanner_incomplete_walk_preserves_existing_index_on_subdir_error() {
    let ws = temp_workspace("xms_lib_walk_err");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    let keep_file = root.join("keep/a.xmind");
    let hidden_subdir_file = root.join("restricted/b.xmind");
    write_xmind_file(
        &keep_file,
        &[("s1", "Main", FixtureTopic::simple("k1", "KeepNode"))],
    );
    write_xmind_file(
        &hidden_subdir_file,
        &[("s1", "Main", FixtureTopic::simple("r1", "RestrictedNode"))],
    );

    let storage = Storage::open(&ws.join("walk_err.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let cfg = ScannerConfig {
        sharing_retry_delays_ms: [10, 20, 30],
    };

    let full_rep = scan_directory(&storage, dir.id, &cfg, None).unwrap();
    assert_eq!(full_rep.added, 2);
    assert!(full_rep.walk_complete);
    assert_eq!(full_rep.walk_errors, 0);

    // Simulate WalkDir failing inside a subdirectory (depth > 0) while root remains reachable.
    let partial_items = vec![
        WalkItem::File(keep_file),
        WalkItem::Error {
            depth: 1,
            reason: "Access is denied".to_string(),
        },
    ];
    let err_rep = scan_directory_with_items(&storage, dir.id, &cfg, None, partial_items).unwrap();
    assert!(!err_rep.offline);
    assert!(!err_rep.walk_complete);
    assert_eq!(err_rep.walk_errors, 1);
    assert_eq!(err_rep.removed, 0);

    // Both files and their topics must remain intact (no vanished-file diff deletion!).
    let files = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap();
    assert_eq!(files.len(), 2);
    let lost_rec = storage
        .read(|conn| get_file_by_key(conn, dir.id, "restricted/b.xmind"))
        .unwrap()
        .expect("file in unreadable subdir must not be deleted");
    assert_eq!(
        storage
            .read(|conn| list_topics_by_file(conn, lost_rec.id))
            .unwrap()
            .len(),
        1
    );

    let _ = std::fs::remove_dir_all(&ws);
}
