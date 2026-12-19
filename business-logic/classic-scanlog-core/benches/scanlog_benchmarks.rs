#![allow(missing_docs)]
//! Criterion benchmarks for active `classic-scanlog-core` public Focused Semantic Analyzers.
//!
//! Benchmarks the three active public analyzer seams using real crash log
//! fixtures from `benches/fixtures/` and deterministic SQLite FormID fixtures:
//! - `scanlog_formid_resolution` (`FormIDFindingAnalyzer` + SQLite `FormIdValueLookup`)
//! - `named_record_finding_analyzer` (`NamedRecordFindingAnalyzer`)
//! - `phase5_mod_guidance_analyzer` (`ModGuidanceAnalyzer`)
//!
//! # Running Benchmarks
//!
//! ```bash
//! # Quick mode (development)
//! BENCH_MODE=quick cargo bench -p classic-scanlog-core --bench scanlog_benchmarks
//!
//! # Thorough mode (baseline establishment)
//! BENCH_MODE=thorough cargo bench -p classic-scanlog-core --bench scanlog_benchmarks
//!
//! # Verify benchmark compiles and executes
//! cargo bench -p classic-scanlog-core --bench scanlog_benchmarks -- --test
//! ```

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::collections::HashSet;
use std::hint::black_box;

// Import shared benchmark configuration from workspace benches/common/
#[path = "../../../benches/common/mod.rs"]
mod common;
#[path = "../../../benches/common/db_fixtures.rs"]
mod db_fixtures;

use classic_config_core::CoreModEntry;
use classic_database_core::FormIdValueLookup;
use classic_scanlog_core::{
    FormIDFindingAnalysisInput, FormIDFindingAnalyzer, FormIDPlugin, ModGuidanceAnalysisInput,
    ModGuidanceAnalyzer, NamedRecordFindingAnalysisInput, NamedRecordFindingAnalyzer,
};
use classic_shared_core::get_runtime;
use indexmap::IndexMap;

// =============================================================================
// Real Crash Log Fixtures (embedded at compile time)
// =============================================================================

/// Small crash log (~15 KB) - quick iteration
const SAMPLE_LOG_SMALL: &str = include_str!("fixtures/crash-0DB9300.log");

/// Medium crash log (~37 KB) - realistic workload
const SAMPLE_LOG_MEDIUM: &str = include_str!("fixtures/crash-12624.log");

/// Large crash log (~61 KB) - stress testing
const SAMPLE_LOG_LARGE: &str = include_str!("fixtures/crash-2022-06-05-12-58-02.log");

// =============================================================================
// Helper Functions
// =============================================================================

/// Creates record types for named-record analyzer benchmarks.
fn create_record_types() -> Vec<String> {
    vec![
        "NPC_".to_string(),
        "WEAP".to_string(),
        "ARMO".to_string(),
        "CELL".to_string(),
        "WRLD".to_string(),
        "ACHR".to_string(),
        "REFR".to_string(),
        "CONT".to_string(),
        "DOOR".to_string(),
        "MISC".to_string(),
    ]
}

fn create_phase5_important_entries() -> Vec<CoreModEntry> {
    vec![
        CoreModEntry {
            detect: "Unofficial Fallout 4 Patch.esp".to_string(),
            name: "Unofficial Fallout 4 Patch".to_string(),
            description: "Install the unofficial patch for baseline stability coverage."
                .to_string(),
            gpu: None,
            gpu_mismatch_warning: None,
            exclude_when: None,
        },
        CoreModEntry {
            detect: "f4se_plugin_preloader".to_string(),
            name: "F4SE Plugin Preloader".to_string(),
            description: "Important XSE module path for hotspot matching.".to_string(),
            gpu: None,
            gpu_mismatch_warning: None,
            exclude_when: None,
        },
        CoreModEntry {
            detect: "bakascrapheap".to_string(),
            name: "Baka ScrapHeap".to_string(),
            description: "Synthetic important-mod literal benchmark token.".to_string(),
            gpu: None,
            gpu_mismatch_warning: None,
            exclude_when: None,
        },
        CoreModEntry {
            detect: "x-cell-fo4.dll".to_string(),
            name: "X-Cell".to_string(),
            description: "Synthetic XSE-module benchmark token.".to_string(),
            gpu: None,
            gpu_mismatch_warning: None,
            exclude_when: None,
        },
    ]
}

fn create_phase5_important_xse_modules() -> HashSet<String> {
    HashSet::from([
        "f4se_plugin_preloader.dll".to_string(),
        "x-cell-fo4.dll".to_string(),
    ])
}

/// Bench-local fixture loader for `PLUGINS:` load-order entries.
fn extract_fixture_plugins(content: &str) -> IndexMap<String, String> {
    const SECTION_ANCHORS: &[&str] = &[
        "SYSTEM SPECS:",
        "PROBABLE CALL STACK:",
        "MODULES:",
        "REGISTERS:",
        "STACK:",
    ];

    let mut in_plugins = false;
    let mut plugins = IndexMap::new();
    let mut seen_lower = HashSet::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if !in_plugins {
            if trimmed.starts_with("PLUGINS:") {
                in_plugins = true;
            }
            continue;
        }
        if SECTION_ANCHORS
            .iter()
            .any(|anchor| trimmed.starts_with(anchor))
        {
            break;
        }
        let Some(rest) = trimmed.strip_prefix('[') else {
            continue;
        };
        let Some((raw_id, raw_name)) = rest.split_once(']') else {
            continue;
        };
        let name = raw_name.trim();
        let lower_name = name.to_ascii_lowercase();
        if !(lower_name.ends_with(".esm")
            || lower_name.ends_with(".esp")
            || lower_name.ends_with(".esl"))
        {
            continue;
        }
        let normalized_id = raw_id.replace(':', "").to_ascii_uppercase();
        if normalized_id.is_empty() || !seen_lower.insert(lower_name) {
            continue;
        }
        plugins.insert(name.to_string(), normalized_id);
    }

    assert!(
        !plugins.is_empty(),
        "fixture should contain a populated PLUGINS section"
    );
    plugins
}

// =============================================================================
// FormID Resolution Benchmarks (`rust-db-baseline`)
// =============================================================================

fn formid_resolution_db_benchmarks(c: &mut Criterion) {
    let runtime = get_runtime();
    let fixture = runtime
        .block_on(db_fixtures::DeterministicDbFixture::create(
            db_fixtures::FixtureConfig::default(),
        ))
        .expect("deterministic fixture generation should succeed");

    let mut group = c.benchmark_group("scanlog_formid_resolution");
    let lookup = runtime
        .block_on(FormIdValueLookup::sqlite_databases(
            vec![fixture.db_paths[0].clone()],
            fixture.table_name.clone(),
        ))
        .expect("database fixture initialization should succeed");

    let analyzer = FormIDFindingAnalyzer::new(lookup.clone());

    let crashlog_plugins: IndexMap<String, String> =
        fixture.plugin_prefix_pairs().into_iter().collect();
    let plugins = crashlog_plugins
        .iter()
        .map(|(name, prefix)| FormIDPlugin { name, prefix })
        .collect::<Vec<_>>();

    for (scenario_id, formid_count) in [
        ("cold_small_32", 32usize),
        ("cold_medium_128", 128usize),
        ("cold_large_512", 512usize),
    ] {
        let callstack_lines = fixture.formid_callstack_lines(formid_count);
        group.throughput(Throughput::Elements(formid_count as u64));

        group.bench_with_input(
            BenchmarkId::new("resolve_with_db", scenario_id),
            &callstack_lines,
            |b, lines| {
                b.iter(|| {
                    lookup.clear_cache();
                    let result = runtime
                        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
                            crash_lines: lines,
                            plugins: plugins.clone(),
                        }))
                        .expect("formid resolution should succeed");
                    black_box(result.findings.len())
                });
            },
        );
    }

    // Warm-cache run that exercises the same resolution path without cache clearing.
    let warm_lines = fixture.formid_callstack_lines(128);
    runtime
        .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
            crash_lines: &warm_lines,
            plugins: plugins.clone(),
        }))
        .expect("warm cache priming should succeed");

    group.bench_with_input(
        BenchmarkId::new("resolve_with_db", "warm_medium_128"),
        &warm_lines,
        |b, lines| {
            b.iter(|| {
                let result = runtime
                    .block_on(analyzer.analyze(FormIDFindingAnalysisInput {
                        crash_lines: lines,
                        plugins: plugins.clone(),
                    }))
                    .expect("formid resolution should succeed");
                black_box(result.findings.len())
            });
        },
    );

    group.finish();
    runtime
        .block_on(lookup.close())
        .expect("FormID value lookup close should succeed");
}

// =============================================================================
// Named Record Finding Analyzer Benchmarks
// =============================================================================

fn named_record_finding_analyzer_benchmarks(c: &mut Criterion) {
    let mut group = c.benchmark_group("named_record_finding_analyzer");
    let record_types = create_record_types();

    let logs = [
        ("small_15kb", SAMPLE_LOG_SMALL),
        ("medium_37kb", SAMPLE_LOG_MEDIUM),
        ("large_61kb", SAMPLE_LOG_LARGE),
    ];

    for (name, content) in logs {
        let bytes = content.len();
        group.throughput(Throughput::Bytes(bytes as u64));

        group.bench_with_input(BenchmarkId::new("analyze", name), content, |b, content| {
            let analyzer =
                NamedRecordFindingAnalyzer::new(record_types.clone(), Vec::new()).unwrap();
            let lines: Vec<String> = content.lines().map(str::to_string).collect();
            b.iter(|| {
                analyzer.analyze(NamedRecordFindingAnalysisInput {
                    crash_lines: &lines,
                })
            });
        });
    }

    group.finish();
}

// =============================================================================
// Mod Guidance Analyzer Benchmarks
// =============================================================================

fn phase5_mod_guidance_analyzer_benchmarks(c: &mut Criterion) {
    let important_entries = create_phase5_important_entries();
    let fixture_plugins = extract_fixture_plugins(SAMPLE_LOG_LARGE);
    let fixture_xse_modules = create_phase5_important_xse_modules();
    let input = ModGuidanceAnalysisInput {
        plugins: &fixture_plugins,
        user_gpu: Some("amd"),
        xse_modules: &fixture_xse_modules,
    };
    let analyzer = ModGuidanceAnalyzer::new(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        important_entries.clone(),
    )
    .expect("semantic Mod Guidance analyzer should build");

    let mut guidance_group = c.benchmark_group("phase5_mod_guidance_analyzer");
    guidance_group.bench_function("construction", |b| {
        b.iter(|| {
            ModGuidanceAnalyzer::new(
                Vec::new(),
                Vec::new(),
                Vec::new(),
                important_entries.clone(),
            )
            .expect("semantic Mod Guidance analyzer should build")
        });
    });
    guidance_group.bench_function("aggregate_analysis", |b| {
        b.iter(|| {
            analyzer
                .analyze(black_box(input))
                .expect("semantic Mod Guidance analysis should succeed")
        });
    });
    guidance_group.finish();
}

// =============================================================================
// Criterion Group Configuration
// =============================================================================

criterion_group! {
    name = benches;
    config = common::config::configure_criterion();
    targets =
        formid_resolution_db_benchmarks,
        named_record_finding_analyzer_benchmarks,
        phase5_mod_guidance_analyzer_benchmarks
}

criterion_main!(benches);
