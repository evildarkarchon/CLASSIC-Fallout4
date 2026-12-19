#![allow(missing_docs)]
// `#[tokio::test]` expands to a runtime builder that clippy.toml's single-runtime guard cannot skip.
#![allow(clippy::disallowed_methods)]

use classic_file_io_core::{read_text_file, read_text_file_sync};
use memmap2::MmapOptions;
use std::fs::File;
use tempfile::TempDir;

const PHASE6_MMAP_SIZES: &[(usize, &str)] = &[
    (1_048_576 + 4_096, "1mb_plus_4kb"),
    (4 * 1_048_576, "4mb"),
    (16 * 1_048_576, "16mb"),
];

fn generate_utf8_content(size: usize) -> Vec<u8> {
    let line = "Fallout 4 v1.10.163 - Buffout 4 v1.26.2 - [RSP+50] 0x7FF123456789\n";
    let mut content = Vec::with_capacity(size);

    while content.len() < size {
        let remaining = size - content.len();
        if remaining >= line.len() {
            content.extend_from_slice(line.as_bytes());
        } else {
            content.extend_from_slice(&line.as_bytes()[..remaining]);
        }
    }

    content
}

fn decode_reference(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned();
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let (decoded, _, _) = encoding_rs::UTF_8.decode(bytes);
        return decoded.into_owned();
    }
    let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
    decoded.into_owned()
}

#[allow(unsafe_code)]
fn map_shared(file: &File) -> Result<memmap2::Mmap, String> {
    unsafe { MmapOptions::new().map(file).map_err(|err| err.to_string()) }
}

#[allow(unsafe_code)]
fn map_copy(file: &File) -> Result<memmap2::MmapMut, String> {
    unsafe {
        MmapOptions::new()
            .map_copy(file)
            .map_err(|err| err.to_string())
    }
}

#[allow(unsafe_code)]
fn map_copy_read_only(file: &File) -> Result<memmap2::Mmap, String> {
    unsafe {
        MmapOptions::new()
            .map_copy_read_only(file)
            .map_err(|err| err.to_string())
    }
}

#[tokio::test]
async fn test_phase6_mmap_variants_preserve_decode_contract_above_threshold() {
    let temp_dir = TempDir::new().expect("create temp dir");

    for (size, label) in PHASE6_MMAP_SIZES {
        let path = temp_dir.path().join(format!("{label}.log"));
        let fixture = generate_utf8_content(*size);
        std::fs::write(&path, &fixture).expect("write phase 6 mmap fixture");

        let expected = String::from_utf8(fixture).expect("fixture stays valid utf-8");

        let actual_async = read_text_file(&path)
            .await
            .expect("decode production async mmap content");
        assert_eq!(
            actual_async, expected,
            "async mmap contract changed for {label}"
        );

        let actual_sync = read_text_file_sync(&path).expect("decode production sync mmap content");
        assert_eq!(
            actual_sync, expected,
            "sync mmap contract changed for {label}"
        );

        let file = File::open(&path).expect("open mmap fixture");
        let shared = map_shared(&file).expect("map shared variant");
        assert_eq!(
            decode_reference(&shared),
            expected,
            "shared mmap decode contract changed for {label}"
        );

        let copy = map_copy(&file).expect("map copy variant");
        assert_eq!(
            decode_reference(&copy),
            expected,
            "copy mmap decode contract changed for {label}"
        );

        let copy_read_only = map_copy_read_only(&file).expect("map copy read only variant");
        assert_eq!(
            decode_reference(&copy_read_only),
            expected,
            "copy-read-only mmap decode contract changed for {label}"
        );
    }
}

#[tokio::test]
async fn test_below_and_above_mmap_threshold_match_for_utf8_bom_and_8kb_multibyte_boundary() {
    let temp_dir = TempDir::new().expect("create temp dir");

    // Place a 3-byte UTF-8 em-dash across byte offset 8191..8194 (straddling 8192).
    let mut prefix = vec![0xEF, 0xBB, 0xBF];
    prefix.resize(8191, b'A');
    prefix.extend_from_slice("—ok—\n".as_bytes());

    let small_path = temp_dir.path().join("small_bom_8kb.log");
    std::fs::write(&small_path, &prefix).expect("write small fixture");

    let mut large = prefix.clone();
    while large.len() < 1_048_576 + 4_096 {
        large.extend_from_slice(b"Fallout 4 v1.10.163 - Buffout 4\n");
    }
    let large_path = temp_dir.path().join("large_bom_8kb.log");
    std::fs::write(&large_path, &large).expect("write large fixture");

    let small_expected = std::str::from_utf8(&prefix[3..]).expect("small utf-8");
    let large_expected = std::str::from_utf8(&large[3..]).expect("large utf-8");

    assert_eq!(read_text_file(&small_path).await.unwrap(), small_expected);
    assert_eq!(read_text_file_sync(&small_path).unwrap(), small_expected);
    assert_eq!(read_text_file(&large_path).await.unwrap(), large_expected);
    assert_eq!(read_text_file_sync(&large_path).unwrap(), large_expected);
}
