#![allow(missing_docs)]
//! Criterion benchmarks for `classic-database-core` against the public `FormIdValueLookup` facade.

use classic_database_core::FormIdValueLookup;
use classic_shared_core::get_runtime;
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;
use std::path::PathBuf;

#[path = "../../../benches/common/mod.rs"]
mod common;
#[path = "../../../benches/common/db_fixtures.rs"]
mod db_fixtures;

fn open_single_lookup(db_path: PathBuf, table_name: &str) -> FormIdValueLookup {
    get_runtime()
        .block_on(FormIdValueLookup::sqlite(db_path, table_name.to_string()))
        .expect("single-database FormIdValueLookup initialization should succeed")
}

fn open_multi_lookup(db_paths: Vec<PathBuf>, table_name: &str) -> FormIdValueLookup {
    get_runtime()
        .block_on(FormIdValueLookup::sqlite_databases(
            db_paths,
            table_name.to_string(),
        ))
        .expect("multi-database FormIdValueLookup initialization should succeed")
}

fn single_lookup_benchmarks(c: &mut Criterion) {
    let runtime = get_runtime();
    let fixture = runtime
        .block_on(db_fixtures::DeterministicDbFixture::create(
            db_fixtures::FixtureConfig::default(),
        ))
        .expect("deterministic fixture generation should succeed");

    let mut group = c.benchmark_group("db_single_lookup");
    group.throughput(Throughput::Elements(1));

    let lookup = open_single_lookup(fixture.db_paths[0].clone(), &fixture.table_name);
    let (hit_formid, hit_plugin) = fixture.single_hit_pair();
    let (miss_formid, miss_plugin) = fixture.miss_pair();

    group.bench_function(BenchmarkId::from_parameter("cold_hit"), |b| {
        b.iter(|| {
            lookup.clear_cache();
            let outcome = runtime
                .block_on(lookup.lookup(&hit_formid, &hit_plugin))
                .expect("single lookup should not error");
            black_box(outcome);
        });
    });

    runtime
        .block_on(lookup.lookup(&hit_formid, &hit_plugin))
        .expect("cache warm-up lookup should succeed");

    group.bench_function(BenchmarkId::from_parameter("warm_hit"), |b| {
        b.iter(|| {
            let outcome = runtime
                .block_on(lookup.lookup(&hit_formid, &hit_plugin))
                .expect("single lookup should not error");
            black_box(outcome);
        });
    });

    group.bench_function(BenchmarkId::from_parameter("cold_miss"), |b| {
        b.iter(|| {
            lookup.clear_cache();
            let outcome = runtime
                .block_on(lookup.lookup(&miss_formid, &miss_plugin))
                .expect("single lookup should not error");
            black_box(outcome);
        });
    });

    group.finish();
    runtime
        .block_on(lookup.close())
        .expect("FormIdValueLookup close should succeed");
}

fn batch_lookup_benchmarks(c: &mut Criterion) {
    let runtime = get_runtime();
    let fixture = runtime
        .block_on(db_fixtures::DeterministicDbFixture::create(
            db_fixtures::FixtureConfig::default(),
        ))
        .expect("deterministic fixture generation should succeed");

    let mut group = c.benchmark_group("db_batch_lookup");
    let lookup = open_single_lookup(fixture.db_paths[0].clone(), &fixture.table_name);

    let scenarios: [(&str, usize); 8] = [
        ("cold_pairs_7", 7),
        ("cold_pairs_8", 8),
        ("cold_pairs_16", 16),
        ("cold_pairs_64", 64),
        ("cold_pairs_128", 128),
        ("cold_pairs_256", 256),
        ("cold_pairs_512", 512),
        ("cold_pairs_1024", 1_024),
    ];

    for (scenario_id, pair_count) in scenarios {
        let pairs = fixture.mixed_pairs(pair_count, 5);
        group.throughput(Throughput::Elements(pair_count as u64));

        group.bench_with_input(
            BenchmarkId::from_parameter(scenario_id),
            &pairs,
            |b, pairs| {
                b.iter_batched(
                    || pairs.clone(),
                    |pairs| {
                        lookup.clear_cache();
                        let outcomes = runtime
                            .block_on(lookup.lookup_batch(pairs))
                            .expect("batch lookup should not error");
                        black_box(outcomes.len());
                    },
                    BatchSize::SmallInput,
                );
            },
        );
    }

    let warm_pairs = fixture.mixed_pairs(128, 5);
    runtime
        .block_on(lookup.lookup_batch(warm_pairs.clone()))
        .expect("batch cache warm-up should succeed");
    group.throughput(Throughput::Elements(warm_pairs.len() as u64));
    group.bench_with_input(
        BenchmarkId::from_parameter("warm_pairs_128"),
        &warm_pairs,
        |b, pairs| {
            b.iter_batched(
                || pairs.clone(),
                |pairs| {
                    let outcomes = runtime
                        .block_on(lookup.lookup_batch(pairs))
                        .expect("warm batch lookup should not error");
                    black_box(outcomes.len());
                },
                BatchSize::SmallInput,
            );
        },
    );

    group.finish();
    runtime
        .block_on(lookup.close())
        .expect("FormIdValueLookup close should succeed");
}

fn multi_db_lookup_benchmarks(c: &mut Criterion) {
    let runtime = get_runtime();
    let fixture = runtime
        .block_on(db_fixtures::DeterministicDbFixture::create(
            db_fixtures::FixtureConfig::default(),
        ))
        .expect("deterministic fixture generation should succeed");

    let lookup = open_multi_lookup(fixture.db_paths.clone(), &fixture.table_name);
    let (secondary_formid, secondary_plugin) = fixture.secondary_only_hit_pair();
    let (miss_formid, miss_plugin) = fixture.miss_pair();

    let mut single_group = c.benchmark_group("db_multi_db_lookup");
    single_group.throughput(Throughput::Elements(1));

    single_group.bench_function(BenchmarkId::from_parameter("secondary_only_hit"), |b| {
        b.iter(|| {
            lookup.clear_cache();
            let outcome = runtime
                .block_on(lookup.lookup(&secondary_formid, &secondary_plugin))
                .expect("multi-db single lookup should not error");
            black_box(outcome);
        });
    });

    single_group.bench_function(BenchmarkId::from_parameter("miss_all"), |b| {
        b.iter(|| {
            lookup.clear_cache();
            let outcome = runtime
                .block_on(lookup.lookup(&miss_formid, &miss_plugin))
                .expect("multi-db miss lookup should not error");
            black_box(outcome);
        });
    });

    single_group.finish();

    let mut batch_group = c.benchmark_group("db_multi_db_batch");
    let secondary_pair = (secondary_formid, secondary_plugin);

    for (scenario_id, pair_count) in [
        ("secondary_only_batch_1", 1_usize),
        ("mixed_multi_db_batch_64", 64),
        ("mixed_multi_db_batch_256", 256),
        ("mixed_multi_db_batch_1024", 1_024),
    ] {
        let pairs: Vec<(String, String)> = if pair_count == 1 {
            vec![secondary_pair.clone()]
        } else {
            let mut mixed = fixture.mixed_pairs(pair_count, 5);
            for (idx, slot) in mixed.iter_mut().enumerate() {
                if idx % 3 == 1 {
                    *slot = secondary_pair.clone();
                }
            }
            mixed
        };

        batch_group.throughput(Throughput::Elements(pairs.len() as u64));
        batch_group.bench_with_input(
            BenchmarkId::from_parameter(scenario_id),
            &pairs,
            |b, pairs| {
                b.iter_batched(
                    || pairs.clone(),
                    |pairs| {
                        lookup.clear_cache();
                        let outcomes = runtime
                            .block_on(lookup.lookup_batch(pairs))
                            .expect("multi-db batch lookup should not error");
                        black_box(outcomes.len());
                    },
                    BatchSize::SmallInput,
                );
            },
        );
    }

    batch_group.finish();
    runtime
        .block_on(lookup.close())
        .expect("FormIdValueLookup close should succeed");
}

criterion_group! {
    name = benches;
    config = common::config::configure_criterion();
    targets =
        single_lookup_benchmarks,
        batch_lookup_benchmarks,
        multi_db_lookup_benchmarks
}

criterion_main!(benches);
