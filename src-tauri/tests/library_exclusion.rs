mod fixtures;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::dto::ExclusionKind;
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::{
    add_directory_checked, add_exclusion, list_directory_capsules, remove_exclusion,
};
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::storage::embeddings::{list_pending_topics, upsert_embedding_if_fresh};
use xmapseek_lib::storage::files::list_files_by_dir;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

#[test]
fn exclusion_segment_match_capsules_and_restore_pending_embed() {
    let ws = temp_workspace("xms_lib_excl");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    write_xmind_file(
        &root.join("root_map.xmind"),
        &[("s1", "Main", FixtureTopic::simple("r1", "Root Map"))],
    );
    write_xmind_file(
        &root.join("a/one.xmind"),
        &[("s1", "Main", FixtureTopic::simple("a1", "Alpha One"))],
    );
    write_xmind_file(
        &root.join("ab/two.xmind"),
        &[("s1", "Main", FixtureTopic::simple("ab1", "AB Two"))],
    );

    let storage = Storage::open(&ws.join("test.db")).unwrap();

    let dir = storage
        .write(|conn| {
            let (d, created) = add_directory_checked(conn, root.to_str().unwrap(), Some("Work"))?;
            assert!(created);
            // Duplicate add is idempotent
            let (d2, created2) = add_directory_checked(conn, root.to_str().unwrap(), None)?;
            assert!(!created2);
            assert_eq!(d.id, d2.id);

            // Ancestor / descendant overlap rejected
            let sub_err =
                add_directory_checked(conn, root.join("a").to_str().unwrap(), None).unwrap_err();
            assert_eq!(sub_err.code, ErrorCode::DirectoryOverlap);

            // Active model for pending-embed check on restore
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:fast@v1#s1".to_string(),
                    kind: "onnx".to_string(),
                    tier: Some("fast".to_string()),
                    display_name: "Fast".to_string(),
                    dim: 4,
                    schema_version: 1,
                    config_json: "{}".to_string(),
                    is_active: true,
                },
            )?;
            Ok(d)
        })
        .unwrap();

    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    // Capsules include root-direct ("") and "a", "ab"
    let capsules = storage
        .read(|conn| list_directory_capsules(conn, Some(dir.id)))
        .unwrap();
    assert_eq!(capsules.len(), 3);
    assert!(capsules
        .iter()
        .any(|c| c.subdir.is_empty() && c.file_count == 1 && !c.excluded));
    assert!(capsules
        .iter()
        .any(|c| c.subdir == "a" && c.file_count == 1 && !c.excluded));
    assert!(capsules
        .iter()
        .any(|c| c.subdir == "ab" && c.file_count == 1 && !c.excluded));

    // Root-direct collection cannot be excluded as a whole
    let root_excl_err = storage
        .write(|conn| add_exclusion(conn, dir.id, ExclusionKind::Dir, ""))
        .unwrap_err();
    assert_eq!(root_excl_err.code, ErrorCode::InvalidArgument);

    // Exclude "a": must materialize files.excluded=1 ONLY for "a/*", NOT "ab/*"
    let ex_a = storage
        .write(|conn| add_exclusion(conn, dir.id, ExclusionKind::Dir, "a"))
        .unwrap();
    assert_eq!(ex_a.affected_files, 1);

    let files = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap();
    let f_a = files.iter().find(|f| f.rel_path == "a/one.xmind").unwrap();
    let f_ab = files.iter().find(|f| f.rel_path == "ab/two.xmind").unwrap();
    let f_root = files
        .iter()
        .find(|f| f.rel_path == "root_map.xmind")
        .unwrap();
    assert!(f_a.excluded);
    assert!(!f_ab.excluded);
    assert!(!f_root.excluded);

    // Capsule reflects excluded=true for "a"
    let capsules_after = storage
        .read(|conn| list_directory_capsules(conn, None))
        .unwrap();
    assert!(
        capsules_after
            .iter()
            .find(|c| c.subdir == "a")
            .unwrap()
            .excluded
    );
    assert!(
        !capsules_after
            .iter()
            .find(|c| c.subdir == "ab")
            .unwrap()
            .excluded
    );

    // Embed topics in f_ab and f_root so only f_a's topic becomes pending upon restore
    let ab_topics = storage
        .read(|conn| list_topics_by_file(conn, f_ab.id))
        .unwrap();
    let root_topics = storage
        .read(|conn| list_topics_by_file(conn, f_root.id))
        .unwrap();
    storage
        .write(|conn| {
            for t in ab_topics.iter().chain(root_topics.iter()) {
                upsert_embedding_if_fresh(
                    conn,
                    t.id,
                    "onnx:fast@v1#s1",
                    &t.embed_hash,
                    &[1.0, 0.0, 0.0, 0.0],
                )?;
            }
            Ok(())
        })
        .unwrap();

    // While "a" is excluded, pending list for active model is empty
    let pending_before = storage
        .read(|conn| list_pending_topics(conn, "onnx:fast@v1#s1", 100))
        .unwrap();
    assert!(pending_before.is_empty());

    // Remove exclusion -> f_a restored immediately and its topic is pending for W3 worker
    let removed = storage
        .write(|conn| remove_exclusion(conn, ex_a.exclusion.id))
        .unwrap()
        .unwrap();
    assert_eq!(removed.affected_files, 1);
    assert_eq!(removed.pending_embed_topics, 1);

    let pending_after = storage
        .read(|conn| list_pending_topics(conn, "onnx:fast@v1#s1", 100))
        .unwrap();
    assert_eq!(pending_after.len(), 1);

    let _ = std::fs::remove_dir_all(&ws);
}
