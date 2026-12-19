// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use super::*;
use tempfile::TempDir;

#[tokio::test]
async fn read_and_write_text_file_round_trip_without_caching_stale_bytes() {
    let dir = TempDir::new().expect("create temp dir");
    let path = dir.path().join("report.md");

    write_text_file(&path, "first version\n")
        .await
        .expect("write initial text");
    assert_eq!(
        read_text_file(&path).await.expect("read initial async"),
        "first version\n"
    );
    assert_eq!(
        read_text_file_sync(&path).expect("read initial sync"),
        "first version\n"
    );

    // Out-of-band overwrite must be immediately visible (stateless, zero stale cache).
    std::fs::write(&path, "second version\n").expect("overwrite out-of-band");
    assert_eq!(
        read_text_file(&path).await.expect("read updated async"),
        "second version\n"
    );
    assert_eq!(
        read_text_file_sync(&path).expect("read updated sync"),
        "second version\n"
    );
}

#[tokio::test]
async fn read_text_file_strips_utf8_bom_and_decodes_windows_1252_below_threshold() {
    let dir = TempDir::new().expect("create temp dir");

    let bom_path = dir.path().join("utf8_bom.log");
    let mut bom_bytes = vec![0xEF, 0xBB, 0xBF];
    bom_bytes.extend_from_slice("Fallout 4 — Crash Log\n".as_bytes());
    std::fs::write(&bom_path, &bom_bytes).expect("write bom fixture");

    assert_eq!(
        read_text_file(&bom_path).await.expect("async bom read"),
        "Fallout 4 — Crash Log\n"
    );
    assert_eq!(
        read_text_file_sync(&bom_path).expect("sync bom read"),
        "Fallout 4 — Crash Log\n"
    );

    let win1252_path = dir.path().join("win1252.log");
    let win1252_bytes = [
        b'P', b'r', b'i', b'c', b'e', b':', b' ', 0x80, b' ', 0x93, b'O', b'K', 0x94,
    ];
    std::fs::write(&win1252_path, win1252_bytes).expect("write win1252 fixture");

    assert_eq!(
        read_text_file(&win1252_path)
            .await
            .expect("async win1252 read"),
        "Price: € \u{201C}OK\u{201D}"
    );
    assert_eq!(
        read_text_file_sync(&win1252_path).expect("sync win1252 read"),
        "Price: € \u{201C}OK\u{201D}"
    );
}

#[tokio::test]
async fn read_text_file_above_mmap_threshold_matches_small_file_bom_and_8kb_boundary_semantics() {
    let dir = TempDir::new().expect("create temp dir");

    // 1. UTF-8 BOM + multi-byte UTF-8 character straddling byte 8192 at >= 1 MB.
    let mut large_utf8_bom = vec![0xEF, 0xBB, 0xBF];
    // Fill up to byte 8191 so a 3-byte UTF-8 sequence ("—": E2 80 94) spans 8191..8194.
    large_utf8_bom.resize(8191, b'a');
    large_utf8_bom.extend_from_slice("—boundary—\n".as_bytes());
    while large_utf8_bom.len() < (MMAP_THRESHOLD as usize) + 4096 {
        large_utf8_bom.extend_from_slice(b"Fallout 4 v1.10.163 - Buffout 4\n");
    }

    let utf8_path = dir.path().join("large_utf8_bom.log");
    std::fs::write(&utf8_path, &large_utf8_bom).expect("write large utf8 bom");
    let expected_utf8 = std::str::from_utf8(&large_utf8_bom[3..])
        .expect("payload after BOM is valid UTF-8")
        .to_owned();

    assert_eq!(
        read_text_file(&utf8_path).await.expect("async large utf8"),
        expected_utf8
    );
    assert_eq!(
        read_text_file_sync(&utf8_path).expect("sync large utf8"),
        expected_utf8
    );

    // 2. Large Windows-1252 file (>= 1 MB) where invalid UTF-8 only appears AFTER byte 8192.
    let mut large_win1252 = vec![b'x'; (MMAP_THRESHOLD as usize) + 128];
    large_win1252[16_384] = 0x80; // Euro sign well past the old 8 KB prefix window.
    let win_path = dir.path().join("large_win1252.log");
    std::fs::write(&win_path, &large_win1252).expect("write large win1252");

    let async_decoded = read_text_file(&win_path)
        .await
        .expect("async large win1252");
    let sync_decoded = read_text_file_sync(&win_path).expect("sync large win1252");
    assert_eq!(async_decoded, sync_decoded);
    assert!(
        async_decoded.contains('€'),
        "expected late Windows-1252 byte 0x80 to decode as Euro sign rather than replacement char"
    );
}

#[tokio::test]
async fn read_text_file_handles_empty_and_missing_files() {
    let dir = TempDir::new().expect("create temp dir");

    let empty = dir.path().join("empty.log");
    std::fs::write(&empty, b"").expect("write empty");
    assert_eq!(read_text_file(&empty).await.expect("async empty"), "");
    assert_eq!(read_text_file_sync(&empty).expect("sync empty"), "");

    let missing = dir.path().join("missing.log");
    assert!(matches!(
        read_text_file(&missing).await,
        Err(FileIOError::IoError(_))
    ));
    assert!(matches!(
        read_text_file_sync(&missing),
        Err(FileIOError::IoError(_))
    ));
}

#[tokio::test]
async fn write_text_file_does_not_create_missing_parent_directories() {
    let dir = TempDir::new().expect("create temp dir");
    let nested = dir.path().join("missing_parent").join("report.md");

    assert!(matches!(
        write_text_file(&nested, "hello").await,
        Err(FileIOError::IoError(_))
    ));
}
