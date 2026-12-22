# Rust Testing Guide

## Overview

This guide covers testing patterns, fixtures, and coverage requirements for CLASSIC's Rust crates. The Rust components follow a three-layer architecture with pure business logic (`-core` crates), the C++ bridge (`classic-cpp-bridge`), and applications.

## Rust Test Structure

```
<repo root>/
├── foundation/
│   └── classic-shared-core/
│       └── tests/                    # Foundation layer tests
│           ├── dependency_boundary.rs
│           └── yaml_dead_code_audit.rs
│
├── business-logic/
│   ├── classic-database-core/
│   │   └── tests/
│   │       └── integration_tests.rs  # Database pool tests
│   ├── classic-config-core/
│   │   └── tests/
│   │       └── integration_tests.rs  # Configuration loading tests
│   └── ... (other -core crates)
│
└── ui-applications/
    └── classic-tui/
        └── tests/
            ├── widget_integration_tests.rs
            ├── memory_tests.rs
            └── dirty_tracking_tests.rs
```

`ui-applications/` holds only the TUI. The Rust CLI that used to sit beside it was retired in
favor of the C++ CLI at `classic-cli/`, which is a CMake project rather than a cargo crate —
test it through `classic-cli/build_cli.ps1 -Test`, never `cargo test`.

## Running Rust Tests

### Run All Rust Tests

```bash
# From workspace root
cargo test --workspace

# Run with output
cargo test --workspace -- --nocapture
```

### Run Tests for Specific Crate

```bash
# Run classic-shared-core tests (includes the generic YAML module)
cargo test -p classic-shared-core

# Run classic-database-core tests (requires async runtime)
cargo test -p classic-database-core

# Run classic-config-core tests
cargo test -p classic-config-core
```

### Run Integration Tests Only

```bash
# Run all integration tests
cargo test --workspace --test integration_tests

# Run specific crate integration tests
cargo test -p classic-shared-core --test dependency_boundary
```

## Test Patterns

### 1. Use `tempfile` for File System Tests

Always use temporary files/directories for tests that interact with the filesystem.

```rust
use tempfile::{tempdir, NamedTempFile};
use std::fs;

#[test]
fn test_file_operation() {
    let temp_dir = tempdir().expect("Failed to create temp dir");
    let file_path = temp_dir.path().join("test.yaml");
    
    fs::write(&file_path, "key: value").expect("Failed to write");
    
    // Test operations...
    
    // temp_dir is automatically cleaned up when dropped
}
```

### 2. Use `serial_test` for Global State

When tests modify global state (caches, metrics), use `#[serial]` to prevent interference.

```rust
use serial_test::serial;

#[test]
#[serial]
fn test_shared_state() {
    // Reset process-wide state before test
    reset_shared_state();
    
    // Test operations...
}
```

### 3. Use `#[tokio::test]` for Async Tests

For async operations (database, file I/O), use the tokio test runtime.

```rust
#[tokio::test]
async fn test_async_database_operation() {
    let pool = DatabasePool::new(Some(4), Duration::from_secs(60), "TestTable".to_string());
    pool.initialize(vec![db_path]).await.expect("Init should succeed");
    
    let result = pool.get_entry("12345678", "Plugin.esp", None).await;
    assert!(result.is_ok());
    
    pool.close().await.expect("Close should succeed");
}
```

### 4. Test Module Organization

Organize tests into logical modules within the test file.

```rust
//! Integration tests for my-crate

mod file_workflows {
    use super::*;
    
    #[test]
    fn test_complete_workflow() { /* ... */ }
}

mod cache_workflows {
    use super::*;
    
    #[test]
    fn test_cache_hit_miss() { /* ... */ }
}

mod error_handling {
    use super::*;
    
    #[test]
    fn test_file_not_found() { /* ... */ }
}
```

### 5. Concurrent Access Testing

Test thread-safety with multiple threads/tasks.

```rust
use std::sync::Arc;
use std::thread;

#[test]
fn test_concurrent_access() {
    let shared_resource = Arc::new(MyResource::new());
    
    let handles: Vec<_> = (0..4).map(|_| {
        let resource = shared_resource.clone();
        thread::spawn(move || {
            for _ in 0..100 {
                resource.operation();
            }
        })
    }).collect();
    
    for handle in handles {
        handle.join().expect("Thread should complete");
    }
}
```

## Coverage Requirements

### Overall Target

- **Business logic crates (`-core`)**: 60%+ line coverage
- **Foundation crates**: 80%+ line coverage

### Per-Crate Requirements

| Crate | Current | Target | Priority |
|-------|---------|--------|----------|
| classic-database-core | 11% | 60% | CRITICAL |
| classic-file-io-core/core.rs | 15% | 70% | CRITICAL |
| classic-config-core/yamldata.rs | 0% | 70% | HIGH |
| classic-scanlog-core (5 modules) | 0% | 60% | HIGH |
| classic-file-io-core/encoding.rs | 53% | 80% | MEDIUM |

### Well-Covered Crates (No Action Needed)

Historical rows: `classic-message-core` (100%, retired under ADR-0029),
`classic-pybridge-core` (100%), `classic-constants-core` (89%), and
`classic-shared-core` `performance_core` (98-100%, retired under ADR-0028) were
measured before those crates or modules left the workspace; they are kept only
as a record and no longer name maintained code.

### Running Coverage Locally

```bash
# Install cargo-llvm-cov
cargo install cargo-llvm-cov

# Run coverage for workspace
cargo llvm-cov --workspace

# Generate HTML report
cargo llvm-cov --workspace --html

# View report
start target/llvm-cov/html/index.html  # Windows
open target/llvm-cov/html/index.html   # macOS

```

## Test Fixtures and Helpers

### Creating Test Databases

```rust
/// Create a temporary SQLite database with test data.
async fn create_test_database(
    table_name: &str,
    entries: &[(&str, &str, &str)], // (formid, plugin, entry)
) -> Result<(NamedTempFile, PathBuf), DatabaseError> {
    let temp_file = NamedTempFile::with_suffix(".db")?;
    let db_path = temp_file.path().to_path_buf();

    let conn_str = format!("sqlite://{}?mode=rwc", db_path.display());
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&conn_str)
        .await?;

    // Create table
    let create_sql = format!(
        "CREATE TABLE {} (formid TEXT, plugin TEXT, entry TEXT, PRIMARY KEY (formid, plugin))",
        table_name
    );
    sqlx::query(&create_sql).execute(&pool).await?;

    // Insert test data
    for (formid, plugin, entry) in entries {
        let insert_sql = format!(
            "INSERT INTO {} (formid, plugin, entry) VALUES (?, ?, ?)",
            table_name
        );
        sqlx::query(&insert_sql)
            .bind(*formid)
            .bind(*plugin)
            .bind(*entry)
            .execute(&pool)
            .await?;
    }

    pool.close().await;
    Ok((temp_file, db_path))
}
```

### Test YAML Content Fixtures

```rust
/// Minimal valid main YAML content for testing
fn minimal_main_yaml() -> &'static str {
    r#"
CLASSIC_Info:
  version: "7.31.0"
  version_date: "2024-01-15"
catch_log_records:
  - "LAND"
  - "REFR"
"#
}

/// Minimal valid game YAML content for testing
fn minimal_game_yaml() -> &'static str {
    r#"
Game_Info:
  XSE_Acronym: "F4SE"
  GameVersion: "1.10.163"
"#
}
```

### Shared Test Utilities

Consider creating a test utilities crate or module in `classic-shared-core` for:

- Temporary file creation helpers
- Mock YAML data generators
- Test database setup/teardown
- Common assertion helpers

## Common Anti-Patterns

### ❌ Don't Hardcode Paths

```rust
// BAD
let path = Path::new("C:\\Users\\Test\\config.yaml");

// GOOD
let temp_dir = tempdir().unwrap();
let path = temp_dir.path().join("config.yaml");
```

### ❌ Don't Ignore Test Cleanup

```rust
// BAD
#[test]
fn test_cache() {
    // Modifies global cache, leaves it dirty
    GLOBAL_CACHE.insert("key", "value");
}

// GOOD
#[test]
#[serial]
fn test_cache() {
    clear_global_cache();
    GLOBAL_CACHE.insert("key", "value");
    // Clear at end or use RAII guard
}
```

### ❌ Don't Block on Async Code

```rust
// BAD - blocks the test runtime
#[test]
fn test_async_code() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async_function());  // May cause issues
}

// GOOD - use tokio::test
#[tokio::test]
async fn test_async_code() {
    async_function().await;
}
```

### ❌ Don't Use Shared State Without Synchronization

```rust
// BAD - race condition
static mut COUNTER: u32 = 0;

#[test]
fn test_increment() {
    unsafe { COUNTER += 1; }  // Data race!
}

// GOOD - use Arc/Mutex or serial_test
#[test]
#[serial]
fn test_increment() {
    let counter = Arc::new(AtomicU32::new(0));
    // Thread-safe operations
}
```

## CI Integration

The GitHub Actions CI workflow includes dedicated Rust jobs that run independently:

1. **Rust Formatting** (10 min timeout)
   - `cargo fmt --all -- --check`
   - Non-blocking (formatting issues don't fail CI)

2. **Rust Linting** (60 min timeout)
   - `cargo clippy --workspace --all-targets --all-features -- -D warnings`
   - Clippy warnings treated as errors

3. **Rust Build** (60 min timeout)
   - `cargo build --workspace --release`

4. **Rust Tests**
   - Two test phases:
     1. `cargo test --workspace` - Full workspace unit, integration, and doc-tests (with `debug_assertions` enabled; dev-dependencies unify `classic-scangame-core/test-support`)
     2. `cargo test -p classic-scanlog-core --features mimalloc` - Targeted optional-feature pass without rebuilding unrelated crates
   - Full backtrace enabled (`RUST_BACKTRACE=full`)
   - Output captured (`--nocapture`)

5. **Coverage** (future)
   - `cargo llvm-cov` with 55% minimum threshold

## Writing New Tests

When adding tests to Rust crates:

1. **Choose Test Type**
   - Unit tests: In `src/` files with `#[cfg(test)]` module
   - Integration tests: In `tests/` directory

2. **Use Appropriate Attributes**
   - `#[test]` for sync tests
   - `#[tokio::test]` for async tests
   - `#[serial]` for tests touching global state

3. **Follow Naming Conventions**
   - Test files: `test_*.rs` or `*_tests.rs`
   - Test functions: `test_*`
   - Test modules: `mod tests { ... }`

4. **Document Test Purpose**
   - Add `///` doc comments to test functions
   - Group related tests in modules

5. **Handle Cleanup**
   - Use `tempfile` for filesystem tests
   - Clear caches in tests that modify global state
   - Close database connections explicitly

## Troubleshooting

### Test Hangs

```bash
# Run with timeout
cargo test --workspace -- --test-threads=1

# Check for deadlocks
RUST_BACKTRACE=1 cargo test -p problematic-crate
```

### Flaky Tests

- Use `#[serial]` for tests that share state
- Increase timeouts for async operations
- Check for race conditions in concurrent tests

### Coverage Not Updating

```bash
# Clean and rebuild
cargo clean
cargo llvm-cov --workspace
```

## Related Documentation

- [CLAUDE.md](../../CLAUDE.md) - Main project documentation
- [Rust Workspace Architecture](../development/rust_workspace_architecture.md)
- [Async Development Guide](../development/async_development_guide.md)
