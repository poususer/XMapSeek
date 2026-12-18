mod fixtures;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::library::add_exclusion_impl;
use xmapseek_lib::commands::tree::copy_branch_markdown_impl;
use xmapseek_lib::desktop::clipboard::MemoryClipboard;
use xmapseek_lib::dto::ExclusionKind;
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::storage::files::list_files_by_dir;
use xmapseek_lib::storage::Storage;

#[test]
fn copy_branch_markdown_formats_indent_escapes_specials_and_checks_exclusions() {
    let ws = temp_workspace("xms_copy_md");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("doc.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "1. Root *bold* [link](url) <tag>",
                "Line1 #heading\n> quote _em_ | pipe",
                vec!["tag*1", "a[b]"],
                vec![
                    FixtureTopic::with_children(
                        "c1",
                        "Child - one",
                        "",
                        vec![],
                        vec![FixtureTopic::simple("gc1", "Grandchild ~tilde~")],
                    ),
                    FixtureTopic::simple("c2", "Child two `code`"),
                ],
            ),
        )],
    );

    let storage = Storage::open(&ws.join("copy.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
    let file = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let cb = MemoryClipboard::new();
    let res = copy_branch_markdown_impl(&storage, &cb, file.id, "root").unwrap();
    assert_eq!(res.node_count, 4);

    let expected = [
        r"- 1\. Root \*bold\* \[link\]\(url\) \<tag\>",
        r"  [tag\*1, a\[b\]]",
        r"  Line1 \#heading",
        r"  \> quote \_em\_ \| pipe",
        r"  - Child \- one",
        r"    - Grandchild \~tilde\~",
        r"  - Child two \`code\`",
    ]
    .join("\n");

    let actual = cb.get_text().unwrap();
    assert_eq!(actual, expected);
    assert_eq!(res.bytes, expected.len() as u64);

    // Missing topic -> NOT_FOUND
    assert_eq!(
        copy_branch_markdown_impl(&storage, &cb, file.id, "no-such-topic")
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    // Excluded file -> NOT_FOUND
    add_exclusion_impl(
        &storage,
        None,
        dir.id,
        ExclusionKind::File,
        "doc.xmind".into(),
    )
    .unwrap();
    assert_eq!(
        copy_branch_markdown_impl(&storage, &cb, file.id, "root")
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn copy_branch_markdown_rejects_payload_exceeding_4_mib() {
    let ws = temp_workspace("xms_copy_4mib");
    let maps = ws.join("maps");
    // Build incompressible varied topic notes (~9 KiB x 500 = ~4.5 MiB) so ZIP inflation stays well under 200:1.
    let mut entries: Vec<(String, String, String)> = Vec::with_capacity(500);
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    for idx in 0..500 {
        let mut note = String::with_capacity(9200);
        for _ in 0..9200 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            note.push(alphabet[(state as usize) % alphabet.len()] as char);
        }
        entries.push((format!("n-{idx}"), format!("Topic {idx}"), note));
    }
    let children: Vec<FixtureTopic<'_>> = entries
        .iter()
        .map(|(id, title, note)| FixtureTopic::with_children(id, title, note, vec![], vec![]))
        .collect();
    write_xmind_file(
        &maps.join("huge.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children("root", "Huge", "", vec![], children),
        )],
    );

    let storage = Storage::open(&ws.join("huge.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
    let file = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let cb = MemoryClipboard::new();
    let err = copy_branch_markdown_impl(&storage, &cb, file.id, "root").unwrap_err();
    assert_eq!(err.code, ErrorCode::ClipboardError);
    assert!(cb.get_text().is_none());

    let _ = std::fs::remove_dir_all(&ws);
}
