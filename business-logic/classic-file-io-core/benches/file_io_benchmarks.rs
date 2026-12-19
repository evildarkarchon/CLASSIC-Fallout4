#![allow(missing_docs)]
//! Criterion benchmarks for `classic-file-io-core` stateless text I/O, encoding
//! detection, SHA-256 hashing, and Phase 6 mmap variant comparisons.
//!
//! # Running Benchmarks
//!
//! ```bash
//! # Quick mode (development)
//! BENCH_MODE=quick cargo bench -p classic-file-io-core --bench file_io_benchmarks
//!
//! # Verify benchmark compiles
//! cargo bench -p classic-file-io-core --bench file_io_benchmarks -- --test
//! ```

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use memmap2::MmapOptions;
use std::fs::File;
use std::hint::black_box;
use std::path::Path;
use tempfile::TempDir;

#[path = "../../../benches/common/mod.rs"]
#[allow(dead_code)]
mod common;

use classic_file_io_core::{EncodingDetector, FileHasher, read_text_file, read_text_file_sync};

const PHASE6_MMAP_SIZES: &[(usize, &str)] = &[
    (1_048_576 + 4_096, "1mb_plus_4kb"),
    (4 * 1_048_576, "4mb"),
    (16 * 1_048_576, "16mb"),
];

#[derive(Clone, Copy, Debug)]
enum MmapVariant {
    Map,
    MapCopy,
    MapCopyReadOnly,
}

impl MmapVariant {
    const ALL: [Self; 3] = [Self::Map, Self::MapCopy, Self::MapCopyReadOnly];

    const fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::MapCopy => "map_copy",
            Self::MapCopyReadOnly => "map_copy_read_only",
        }
    }
}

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

fn generate_utf8_bom_content(size: usize) -> Vec<u8> {
    let mut content = vec![0xEF, 0xBB, 0xBF];
    let text = generate_utf8_content(size.saturating_sub(3));
    content.extend_from_slice(&text);
    content
}

fn generate_windows_1252_content(size: usize) -> Vec<u8> {
    let mut content = Vec::with_capacity(size);
    let patterns: Vec<u8> = vec![
        0x80, b'E', b'u', b'r', b'o', b' ', 0x93, b'H', b'e', b'l', b'l', b'o', 0x94, b' ', b'B',
        b'r', b'a', b'n', b'd', 0x99, b' ',
    ];

    while content.len() < size {
        let remaining = size - content.len();
        let pattern_len = patterns.len().min(remaining);
        content.extend_from_slice(&patterns[..pattern_len]);
    }

    content
}

fn decode_mmap_bytes(bytes: &[u8]) -> String {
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
fn map_file_shared(file: &File) -> Result<memmap2::Mmap, String> {
    // SAFETY: The benchmark keeps the file handle alive for the full mapping lifetime
    // and only reads bytes from a stable synthetic input file.
    unsafe { MmapOptions::new().map(file).map_err(|err| err.to_string()) }
}

#[allow(unsafe_code)]
fn map_file_copy(file: &File) -> Result<memmap2::MmapMut, String> {
    // SAFETY: The benchmark keeps the file handle alive for the full mapping lifetime
    // and only reads bytes from a stable synthetic input file.
    unsafe {
        MmapOptions::new()
            .map_copy(file)
            .map_err(|err| err.to_string())
    }
}

#[allow(unsafe_code)]
fn map_file_copy_read_only(file: &File) -> Result<memmap2::Mmap, String> {
    // SAFETY: The benchmark keeps the file handle alive for the full mapping lifetime
    // and only reads bytes from a stable synthetic input file.
    unsafe {
        MmapOptions::new()
            .map_copy_read_only(file)
            .map_err(|err| err.to_string())
    }
}

fn read_file_with_variant(path: &Path, variant: MmapVariant) -> Result<String, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;

    match variant {
        MmapVariant::Map => Ok(decode_mmap_bytes(&map_file_shared(&file)?)),
        MmapVariant::MapCopy => Ok(decode_mmap_bytes(&map_file_copy(&file)?)),
        MmapVariant::MapCopyReadOnly => Ok(decode_mmap_bytes(&map_file_copy_read_only(&file)?)),
    }
}

fn phase6_mmap_variants(c: &mut Criterion) {
    let mut group = c.benchmark_group("phase6_mmap_variants");
    let temp_dir = TempDir::new().expect("create phase 6 temp dir");

    let inputs: Vec<_> = PHASE6_MMAP_SIZES
        .iter()
        .map(|(size, label)| {
            let path = temp_dir.path().join(format!("phase6-{label}.log"));
            std::fs::write(&path, generate_utf8_content(*size))
                .expect("write phase 6 mmap bench file");
            (*size, *label, path)
        })
        .collect();

    for (size, label, path) in &inputs {
        group.throughput(Throughput::Bytes(*size as u64));

        for variant in MmapVariant::ALL {
            group.bench_with_input(BenchmarkId::new(variant.name(), label), path, |b, path| {
                b.iter(|| {
                    black_box(
                        read_file_with_variant(path, variant)
                            .expect("phase 6 mmap variant should decode synthetic UTF-8"),
                    )
                });
            });
        }
    }

    group.finish();
}

fn encoding_detection_benchmarks(c: &mut Criterion) {
    let mut group = c.benchmark_group("encoding_detection");
    let sizes = [(1024, "1kb"), (10 * 1024, "10kb"), (100 * 1024, "100kb")];

    for (size, name) in sizes {
        let content = generate_utf8_content(size);
        group.throughput(Throughput::Bytes(content.len() as u64));

        group.bench_with_input(
            BenchmarkId::new("detect_utf8", name),
            &content,
            |b, content| {
                let detector = EncodingDetector::new();
                b.iter(|| detector.detect(content));
            },
        );
    }

    for (size, name) in sizes {
        let content = generate_utf8_bom_content(size);
        group.throughput(Throughput::Bytes(content.len() as u64));

        group.bench_with_input(
            BenchmarkId::new("detect_utf8_bom", name),
            &content,
            |b, content| {
                let detector = EncodingDetector::new();
                b.iter(|| detector.detect(content));
            },
        );
    }

    for (size, name) in sizes {
        let content = generate_windows_1252_content(size);
        group.throughput(Throughput::Bytes(content.len() as u64));

        group.bench_with_input(
            BenchmarkId::new("detect_windows1252", name),
            &content,
            |b, content| {
                let detector = EncodingDetector::new();
                b.iter(|| detector.detect(content));
            },
        );
    }

    let medium_content = generate_utf8_content(10 * 1024);
    group.bench_function("detect_name_utf8_10kb", |b| {
        let detector = EncodingDetector::new();
        b.iter(|| detector.detect_name(&medium_content));
    });

    group.finish();
}

fn stateless_text_and_hash_benchmarks(c: &mut Criterion) {
    let mut group = c.benchmark_group("stateless_file_io");
    let temp_dir = TempDir::new().expect("create temp dir");

    let small_path = temp_dir.path().join("small.txt");
    let medium_path = temp_dir.path().join("medium.txt");
    std::fs::write(&small_path, generate_utf8_content(1024)).expect("write small file");
    std::fs::write(&medium_path, generate_utf8_content(64 * 1024)).expect("write medium file");

    // Bench-local runtime so the measured loop owns its executor; benches are never shipped.
    #[allow(clippy::disallowed_methods)]
    let rt = tokio::runtime::Runtime::new().unwrap();

    group.bench_function("read_text_file_1kb_async", |b| {
        b.iter(|| rt.block_on(async { black_box(read_text_file(&small_path).await.ok()) }));
    });

    group.bench_function("read_text_file_1kb_sync", |b| {
        b.iter(|| black_box(read_text_file_sync(&small_path).ok()));
    });

    group.bench_function("read_text_file_64kb_sync", |b| {
        b.iter(|| black_box(read_text_file_sync(&medium_path).ok()));
    });

    group.bench_function("hash_file_64kb", |b| {
        b.iter(|| black_box(FileHasher::hash_file(&medium_path).ok()));
    });

    group.finish();
}

criterion_group! {
    name = benches;
    config = common::config::configure_criterion();
    targets =
        encoding_detection_benchmarks,
        stateless_text_and_hash_benchmarks,
        phase6_mmap_variants
}

criterion_main!(benches);
