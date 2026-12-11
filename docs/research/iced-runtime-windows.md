# Research: Iced Release, Single-Shared-Tokio-Runtime Executor, and Windows Renderer & Testing

**Ticket:** [#357](https://github.com/evildarkarchon/CLASSIC-Fallout4/issues/357) (Wayfinder map [#356](https://github.com/evildarkarchon/CLASSIC-Fallout4/issues/356))  
**Date verified:** 2026-12-11  
**Primary-source baseline:** [`iced-rs/iced` tag `0.14.0`](https://github.com/iced-rs/iced/tree/0.14.0), [`rust-windowing/winit` tag `v0.30.12`](https://github.com/rust-windowing/winit/tree/v0.30.12), [`gfx-rs/wgpu` tag `v27.0.1`](https://github.com/gfx-rs/wgpu/tree/v27.0.1), crates.io registry metadata, and the CLASSIC repository at `HEAD`.

---

## Summary of Findings

| Area | Verified Finding |
|---|---|
| **Latest stable Iced** | **`0.14.0`** (released 2025-12-07). Uses `edition = "2024"` and `rust-version = "1.88"`, fully compatible with CLASSIC's `edition = "2024"` / `rust-version = "1.96.0"` (`rustc 1.100.0`). |
| **Workspace dependency overlap** | `tokio`, `futures`, `thiserror`, `serde`, `semver`, `tracing`, `log`, `rustc-hash`, `rayon`, `indexmap`, and `encoding_rs` are semver-compatible. `winreg` is absent from Iced. Minor semver-incompatible duplicates: `parking_lot` (`0.12` via `wgpu` vs workspace `0.13`), `lru` (`0.16` transitive vs `0.19`), `pulldown-cmark` (`0.12` **only** if `iced/markdown` is enabled vs `0.13`), `sha2` (`0.10` **only** in dev-dep `iced_test` vs `0.11`), and `rfd` (`0.16` **only** if `iced/tester` is enabled vs `classic-tui`'s `0.15`). No hard Cargo resolution conflicts. |
| **Single shared Tokio runtime** | **Confirmed violation if `iced/tokio` default executor is used:** `iced_futures::backend::native::tokio::Executor` calls `tokio::runtime::Runtime::new()`. Instead, disable Iced's `tokio` and `thread-pool` features (`default-features = false`) and implement `iced::Executor` (`new`, `spawn`, `block_on`, `enter`) delegating to `classic_shared_core::get_runtime()`, attached via `Application::executor::<SharedTokioExecutor>()`. Zero `clippy.toml` overrides required. Caveat: disabling `iced/tokio` omits `iced::time::{every, repeat}` (trivially replaced via `Subscription::run_with` + workspace `tokio::time`). |
| **Windows rendering & chrome** | Enabling both `wgpu` and `tiny-skia` compiles `iced_renderer::fallback::Compositor<iced_wgpu, iced_tiny_skia>` (DX12/Vulkan/GL hardware or DX12 WARP first, automatic CPU `tiny-skia` over `softbuffer` fallback). `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` suppresses the console window. `window::Settings` and `iced::window::*` tasks cover logical size, position, maximize, and min-size; **two Windows caveats**: (1) `window::Settings::icon` / `window::set_icon` only sets Win32 `ICON_SMALL` (titlebar), not `ICON_BIG` (taskbar/Explorer), so embed `CLASSIC Data/graphics/CLASSIC.ico` in `.exe` resources via `build.rs`; (2) `window::Event` has no `Maximized` variant, so query `window::is_maximized(id)` on `Resized`/`CloseRequested` to preserve normal-state geometry. |
| **Headless & CI testing** | `iced_test 0.14.0` provides `Simulator` (pure headless UI/selector/event/snapshot testing; honors `ICED_TEST_BACKEND=tiny-skia` for GPU-free Windows CI) and `Emulator` / `.ice` runner (full `Program` + `P::Executor` + `Task` + `Subscription`; ignores `ICED_TEST_BACKEND`, relies on `wgpu`->`tiny-skia` fallback, and must run from synchronous `#[test]`, not `#[tokio::test]`). |

---

## 1. Latest Stable Iced Release, MSRV / Edition, and Dependency Footprint

### 1.1 Version, Edition, and MSRV

- **Latest stable release:** `iced = "0.14.0"` and `iced_test = "0.14.0"`, both published on **2025-12-07** ([GitHub release `0.14.0`](https://github.com/iced-rs/iced/releases/tag/0.14.0); [crates.io `iced`](https://crates.io/api/v1/crates/iced); [crates.io `iced_test`](https://crates.io/api/v1/crates/iced_test)).
- **Edition & MSRV:** Iced `0.14.0`'s `[workspace.package]` specifies `edition = "2024"` and `rust-version = "1.88"` ([`iced/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml)).
- **CLASSIC compatibility:** CLASSIC's Rust UI crates specify `edition = "2024"` and `rust-version = "1.96.0"` (`ui-applications/classic-tui/Cargo.toml`), and the current toolchain is `rustc 1.100.0`. Iced `0.14.0` is strictly older in MSRV (`1.88 <= 1.96.0`) and matches `edition = "2024"`.
- **Note on 0.14 API shape vs 0.13:** `iced::application(boot, update, view)` takes `boot` first (no longer `title` first), uses `Task` (replacing `Command`), and uses `Subscription::run` / `Subscription::run_with` (replacing `run_with_id`) ([`iced/src/application.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs); [`iced/futures/src/subscription.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/subscription.rs)).

### 1.2 Default Features and Recommended Feature Selection

In [`iced/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml):

```toml
default = ["wgpu", "tiny-skia", "crisp", "web-colors", "thread-pool", "linux-theme-detection", "x11", "wayland"]
```

For a Windows-focused CLASSIC GUI crate using the shared Tokio runtime, use `default-features = false` and opt in explicitly:

```toml
iced = { version = "0.14.0", default-features = false, features = [
    "wgpu",
    "tiny-skia",
    "crisp",
    "web-colors",
    # Add "image" (or "image-without-codecs" + selective codecs) if loading icons/raster images via iced::window::icon / iced::widget::image
    # Add "svg" / "canvas" / "markdown" / "advanced" only if actually needed by widgets
] }
```

Omitting `thread-pool` and `tokio` avoids pulling `futures/thread-pool` or `iced_futures`'s Tokio executor into production builds, and omitting `x11`, `wayland`, and `linux-theme-detection` avoids Linux-only feature plumbing (though those targets are already `cfg`-gated on Windows).

### 1.3 Workspace Dependency Overlap & Conflicts

Comparing CLASSIC's root `Cargo.toml` (`[workspace.dependencies]`) and `ui-applications/classic-tui/Cargo.toml` against [`iced/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml), [`iced/Cargo.lock@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.lock), and sub-crate manifests:

| Dependency | CLASSIC Workspace | Iced `0.14.0` Requirement (Locked) | Impact / Resolution |
|---|---|---|---|
| `tokio` | `1.54.1` (`full`) | `1.0` (`1.48.0`), optional behind `iced/tokio` | **Semver-compatible** (unifies to `1.54.1`). Not pulled by Iced at all when `iced/tokio` is disabled ([`iced/futures/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/Cargo.toml)). |
| `futures` | `0.3.32` | `0.3` (`0.3.31`, `std`, `async-await`) | **Semver-compatible** (unifies to `0.3.32`). |
| `winreg` | `0.56.0` | **None** (not in `iced/Cargo.lock@0.14.0`) | **Zero overlap.** |
| `pulldown-cmark` | `0.13.6` (`default-features = false`) | `0.12` (`0.12.2`), optional behind `iced/markdown` (`iced_widget/markdown`) | **Semver-incompatible duplicate (`0.12` + `0.13`) only if `iced/markdown` is enabled** ([`iced/widget/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/widget/Cargo.toml)). Cargo allows side-by-side resolution with no build failure; avoided completely if `iced/markdown` is left off. |
| `parking_lot` | `0.13.0` | `^0.12.3` (`0.12.5`), enabled via `wgpu/default` -> `parking_lot` | **Semver-incompatible duplicate (`0.12` + `0.13`)** when `iced/wgpu` is enabled ([crates.io `wgpu 27.0.1` deps](https://crates.io/api/v1/crates/wgpu/27.0.1/dependencies)). Coexists cleanly in Cargo. |
| `lru` | `0.19.1` | `0.16.2` (transitive in text/font stack) | **Semver-incompatible duplicate (`0.16` + `0.19`)**. Coexists cleanly in Cargo. |
| `sha2` | `0.11.1` | `0.10` (`0.10.9`), **only** in `iced_test` (`Snapshot::matches_hash`) | **Dev-dependency duplicate only** ([`iced/test/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/test/Cargo.toml)); zero production footprint. |
| `rfd` | `0.15` (in `classic-tui`) | `0.16` (`0.16.0`), **only** in optional `iced_tester` (`iced/tester` feature) | **Not pulled** unless `iced/tester` is enabled. |
| `thiserror`, `serde`, `semver`, `tracing`, `log`, `rustc-hash`, `indexmap`, `rayon`, `encoding_rs`, `memchr`, `aho-corasick`, `regex`, `memmap2`, `num_cpus`, `walkdir`, `directories` | Workspace versions | Semver-compatible versions in `iced 0.14.0` | **Unify cleanly** to CLASSIC's workspace versions. |
| `syn` | `3.0.10` (in `xtask`) | `2.0.111` (proc-macro build-dep) | Normal build-dep coexistence. |

**Workspace lints note:** Root `Cargo.toml` sets `[workspace.lints.rust] deprecated = "deny", unused = "deny"` and `[workspace.lints.cargo] unused_dependencies = "deny"`. External registry crates are compiled with `--cap-lints allow` by Cargo and are unaffected.

---

## 2. Single Shared Tokio Runtime Compliance (`AGENTS.md` Rule 5 & `clippy.toml`)

### 2.1 Does Iced's `tokio` Feature Create a Second Tokio Runtime?

**Yes.** In [`iced/futures/src/backend/native/tokio.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/backend/native/tokio.rs):

```rust
pub type Executor = tokio::runtime::Runtime;

impl crate::Executor for Executor {
    fn new() -> Result<Self, futures::io::Error> {
        tokio::runtime::Runtime::new()
    }
    ...
}
```

And [`iced/src/application.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs) defaults `Program::Executor` to `iced_futures::backend::default::Executor` (which resolves to `backend::native::tokio::Executor` whenever `feature = "tokio"` is enabled, per [`iced/futures/src/backend/default.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/backend/default.rs)). Calling `iced_winit::run` invokes `P::Executor::new()` ([`iced/winit/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs)), constructing an independent second `tokio::runtime::Runtime` that violates `AGENTS.md` rule 5 and `foundation/classic-shared-core/src/lib.rs`'s ONE RUNTIME RULE — even though `clippy.toml`'s `disallowed-methods` does not flag code inside external dependencies.

### 2.2 Exact `iced::Executor` Trait Signature and Custom Implementation

In [`iced/futures/src/executor.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/executor.rs), the trait has **four** methods (including `block_on` on non-wasm targets and `enter`):

```rust
pub trait Executor: Sized {
    fn new() -> Result<Self, futures::io::Error>
    where
        Self: Sized;

    fn spawn(&self, future: impl Future<Output = ()> + MaybeSend + 'static);

    #[cfg(not(target_arch = "wasm32"))]
    fn block_on<T>(&self, future: impl Future<Output = T>) -> T;

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        f()
    }
}
```

A thin custom executor over `classic_shared_core::get_runtime()` (which returns `&'static tokio::runtime::Runtime` from `foundation/classic-shared-core/src/lib.rs`) is:

```rust
pub struct SharedTokioExecutor;

impl iced::Executor for SharedTokioExecutor {
    fn new() -> Result<Self, iced::futures::io::Error> {
        // Ensure the shared runtime is initialized and reachable.
        let _ = classic_shared_core::get_runtime();
        Ok(Self)
    }

    fn spawn(&self, future: impl std::future::Future<Output = ()> + Send + 'static) {
        let _ = classic_shared_core::get_runtime().spawn(future);
    }

    fn block_on<T>(&self, future: impl std::future::Future<Output = T>) -> T {
        classic_shared_core::get_runtime().block_on(future)
    }

    fn enter<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = classic_shared_core::get_runtime().enter();
        f()
    }
}
```

Attach it to the application via `Application::executor::<SharedTokioExecutor>()` ([`iced/src/application.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs)):

```rust
iced::application(App::boot, App::update, App::view)
    .executor::<SharedTokioExecutor>()
    .subscription(App::subscription)
    .run()
```

### 2.3 Why Every Method Matters — `Task`, `Subscription`, `enter`, and `block_on`

Verified against [`iced/futures/src/runtime.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/runtime.rs), [`iced/runtime/src/task.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/task.rs), and [`iced/winit/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs):

1. **`spawn` powers `Task` and `Subscription`:**
   - `Task::perform`, `Task::future`, `Task::run`, `Task::stream`, `Task::batch`, `Task::then`, and `Task::chain` are pure `futures::Stream<Item = Action<T>>` pipelines (`iced/runtime/src/task.rs`). `iced_futures::Runtime::run` forwards each stream to the shell proxy and spawns that driving future via `self.executor.spawn(future)`.
   - `Subscription::run`, `Subscription::run_with`, and `iced::stream::channel` produce `futures::Stream` recipes. `iced_futures::Runtime::track` updates active subscriptions and spawns each new stream via `executor.spawn(future)`.
   - Because `SharedTokioExecutor::spawn` delegates to `classic_shared_core::get_runtime().spawn(...)`, every `Task`, `Subscription`, and `iced_winit::Proxy` worker runs on CLASSIC's single multi-threaded Tokio runtime (which enables both `enable_io()` and `enable_time()`, per `foundation/classic-shared-core/src/lib.rs`).
2. **`enter` is mandatory (do not leave the default no-op):**
   - `iced_winit::run` wraps `program.boot()`, `program.update()`, initial synchronous `Task` polling (`stream.poll_next_unpin`), and `program.subscription()` inside `runtime.enter(...)` ([`iced/winit/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs)).
   - `iced_futures::Runtime::track` likewise wraps `subscriptions.update(...)` inside `executor.enter(...)` ([`iced/futures/src/runtime.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/runtime.rs)).
   - Overriding `enter` with `let _guard = classic_shared_core::get_runtime().enter(); f()` guarantees that calling Tokio APIs synchronously inside `boot`, `update`, or a `Subscription::run_with` builder closure (such as `tokio::time::interval_at`, `tokio::spawn`, or `tokio::net`/`tokio::fs` setup) has an active Tokio reactor/timer context and will not panic with `"there is no reactor running"`.
3. **`block_on` safety and nested-runtime caveat:**
   - In `iced_winit/src/lib.rs`, `runtime.block_on(create_compositor)` is called **once** on the main OS/winit thread (outside any `runtime.enter` guard) when creating the first window's graphics compositor. That does not conflict with Tokio.
   - **Caveat for tests / callers:** Never call `Application::run()` or `iced_test::Emulator::new()` from inside a Tokio worker thread, `#[tokio::test]`, or `get_runtime().block_on(...)`, because `Executor::block_on` will invoke `get_runtime().block_on(...)` and panic with Tokio's nested-runtime error (`"Cannot start a runtime from within a runtime"`). Run `Emulator` tests as standard synchronous `#[test]` functions.
4. **Caveat when disabling `iced`'s `tokio` feature (`iced::time`):**
   - In [`iced/src/time.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/src/time.rs), `iced::time::every` and `iced::time::repeat` are re-exported from `iced_futures::backend::default::time::*`, which is only populated when `feature = "tokio"`, `feature = "smol"`, or `wasm32` is enabled ([`iced/futures/src/backend/native/tokio.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/backend/native/tokio.rs); `thread_pool.rs`'s `pub mod time {}` is empty).
   - With `iced`'s `tokio` feature disabled, `iced::time::now()` remains available, while `iced::time::every` and `iced::time::repeat` do not exist. If the GUI needs periodic timers (e.g., debounce or animation tick), write a ~10-line helper using `iced::Subscription::run_with` + `futures::stream::unfold` + workspace `tokio::time::interval_at` / `tokio::time::sleep` (identical to Iced's own implementation in `futures/src/backend/native/tokio.rs`). That works cleanly because `SharedTokioExecutor` implements both `enter` and `spawn` on `classic_shared_core::get_runtime()`.
5. **`clippy.toml` and source-audit compliance:**
   - `SharedTokioExecutor` never calls `tokio::runtime::Runtime::new`, `Builder::new_multi_thread`, `Builder::new_current_thread`, or `#[tokio::main]`, so it passes `clippy.toml` with **zero** `#[allow(clippy::disallowed_methods)]` attributes.
   - Note for a future GUI source audit modeled on `ui-applications/classic-tui/tests/shared_runtime_audit.rs`: `classic-tui`'s audit forbids `"block_on("` across all TUI dispatching files, whereas an Iced GUI crate has **one** legitimate `classic_shared_core::get_runtime().block_on(future)` inside `SharedTokioExecutor` (required by the `iced::Executor` trait). Isolate `SharedTokioExecutor` in a dedicated `executor.rs` module and audit every other source file to forbid `block_on(` and raw `.spawn(`.

---

## 3. Windows Rendering & Window Chrome

### 3.1 `wgpu` (DX12 / Vulkan / GL) vs `tiny-skia` Software Fallback

Verified in [`iced/renderer/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/renderer/src/lib.rs), [`iced/renderer/src/fallback.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/renderer/src/fallback.rs), [`iced/wgpu/src/window/compositor.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/wgpu/src/window/compositor.rs), [`iced/tiny_skia/src/window/compositor.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/tiny_skia/src/window/compositor.rs), and [`gfx-rs/wgpu` `v27.0.1`](https://github.com/gfx-rs/wgpu/blob/v27.0.1/wgpu-core/src/instance.rs):

- **Compile-time wiring:** When both `wgpu` and `tiny-skia` features are enabled on `iced`, `iced_renderer::Renderer` and `iced_renderer::Compositor` resolve to:
  - `fallback::Renderer<iced_wgpu::Renderer, iced_tiny_skia::Renderer>`
  - `fallback::Compositor<iced_wgpu::window::Compositor, iced_tiny_skia::window::Compositor>`
- **Windows `wgpu 27.0` backends:** `iced/wgpu` enables `iced_wgpu/default` -> `wgpu/default`, which enables `dx12`, `vulkan`, `gles`, `wgsl`, `std`, and `parking_lot` ([crates.io `wgpu 27.0.1`](https://crates.io/api/v1/crates/wgpu/27.0.1)). On Windows, `wgpu::Backends::all()` tries DX12, Vulkan, and GL/ANGLE (`iced_wgpu/src/settings.rs`).
- **Adapter selection and software fallback chain on Windows:**
  1. `iced_wgpu::window::Compositor::request` requests an adapter with `force_fallback_adapter: false` and `power_preference: wgpu::PowerPreference::from_env().unwrap_or(HighPerformance)`.
  2. In `wgpu-core v27.0.1` (`wgpu-core/src/instance.rs`), when `force_fallback_adapter` is `false`, adapters are ranked `DiscreteGpu` / `IntegratedGpu` -> `Other` -> `VirtualGpu` -> `Cpu` (which on Windows DX12 is the **Microsoft Basic Render Driver / WARP**, flagged via `DXGI_ADAPTER_FLAG_SOFTWARE` in `wgpu-hal/src/dx12/adapter.rs`). Thus on headless Windows VMs or machines without a hardware GPU, `wgpu` can select DX12 WARP automatically if WARP satisfies the surface and device limits.
  3. `iced_wgpu` tries `wgpu::Limits::default()` and then `wgpu::Limits::downlevel_defaults()` (with `max_bind_groups: 2, max_non_sampler_bindings: 2048`) to support older GPUs.
  4. If `wgpu` fails at any step (`NoAdapterFound`, `IncompatibleSurface`, `SurfaceCreationFailed`, `RequestDeviceFailed`) — for example on very old Windows GPUs, broken drivers, or stripped VMs without DX12/Vulkan — `fallback::Compositor::with_backend` automatically falls back to **`iced_tiny_skia::window::Compositor`**, which rasterizes on the CPU via `tiny-skia 0.11` and presents via `softbuffer 0.4` (Win32 GDI).
- **Runtime environment overrides (useful for support/debugging/CI):**
  - `ICED_BACKEND` (comma-separated, e.g. `ICED_BACKEND=tiny-skia` or `ICED_BACKEND=wgpu,tiny-skia`) — read by `fallback::Compositor::with_backend`.
  - `WGPU_BACKEND` (`dx12`, `vulkan`, `gl`) — read by `wgpu::Backends::from_env()` in `iced_wgpu`.
  - `WGPU_POWER_PREF` (`low`, `high`) — read by `wgpu::PowerPreference::from_env()`.
  - `ICED_PRESENT_MODE` (`vsync`, `no_vsync`, `fifo`, `fifo_relaxed`, `mailbox`, `immediate`) — read by `iced_wgpu::settings::present_mode_from_env()`.

### 3.2 Suppressing the Windows Console Window (`windows_subsystem`)

Per the [Rust Reference (`runtime.windows_subsystem`)](https://github.com/rust-lang/reference/blob/master/src/runtime.md):

```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```

- Must be placed at the binary crate root (`src/main.rs`); ignored on non-Windows targets and library crates.
- Using `cfg_attr(not(debug_assertions), ...)` keeps a console attached in debug builds (for `tracing`/stderr visibility during local development) while detaching cleanly in release GUI launches (`--release`). Note that once detached, `stdout`/`stderr` are not visible to users, so production logging should continue routing to files via `tracing-appender` (matching `classic-tui`).

### 3.3 Setting the `.ico` Window & Taskbar Icon on Windows

Verified in [`iced/src/window/icon.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/src/window/icon.rs), [`iced/core/src/window/settings/windows.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/settings/windows.rs), [`iced/winit/src/conversion.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/conversion.rs), and [`rust-windowing/winit` `v0.30.12` `src/platform_impl/windows/window.rs`](https://github.com/rust-windowing/winit/blob/v0.30.12/src/platform_impl/windows/window.rs):

- **CLASSIC's icon asset:** `CLASSIC Data/graphics/CLASSIC.ico`.
- **Titlebar icon (`ICON_SMALL`):**
  - With `iced`'s `image` feature enabled (`image 0.25` default features include the `ico` codec; see [crates.io `image 0.25.9`](https://crates.io/api/v1/crates/image/0.25.9)):
    ```rust
    let icon = iced::window::icon::from_file_data(
        include_bytes!("../../../CLASSIC Data/graphics/CLASSIC.ico"),
        Some(image::ImageFormat::Ico),
    ).ok();
    ```
    (Alternatively, without pulling `iced`'s full `image/default` codec suite, decode the `.ico` via `image = { version = "0.25", default-features = false, features = ["ico"] }` or the `ico` crate and pass raw RGBA8 bytes to `iced::window::icon::from_rgba(rgba, width, height)`, which needs no `iced/image` feature.)
  - Pass it via `window::Settings { icon, .. }` at startup or `iced::window::set_icon(id, icon)` at runtime.
- **Important Windows caveat — Taskbar / Alt+Tab / Explorer icon (`ICON_BIG`):**
  - `winit v0.30.12`'s `Window::set_window_icon` / `WindowAttributes::with_window_icon` **only sets Win32 `ICON_SMALL`** (`IconType::Small`). Taskbar/Alt+Tab `ICON_BIG` is controlled separately by `winit::platform::windows::WindowAttributesExtWindows::with_taskbar_icon` (`IconType::Big`).
  - `iced 0.14.0`'s `iced_winit::conversion::window_attributes` calls `.with_window_icon(...)` and does **not** expose `with_taskbar_icon` in `window::settings::PlatformSpecific` (Windows `PlatformSpecific` only exposes `drag_and_drop`, `skip_taskbar`, `undecorated_shadow`, and Windows 11 `corner_preference`).
  - **Recommended solution on Windows:** Embed `CLASSIC Data/graphics/CLASSIC.ico` as the executable's Win32 icon resource in `build.rs` (e.g., via `winresource` or `embed-resource` for `cfg(target_os = "windows")`). Windows automatically uses the `.exe`'s embedded resource icon for Explorer, shortcuts, taskbar, and Alt+Tab (`ICON_BIG`), while `window::Settings::icon` sets the live window titlebar (`ICON_SMALL`). (If runtime `ICON_BIG` override were ever needed, `iced::window::run(id, |w| ...)` exposes `raw_window_handle::HasWindowHandle` for the `HWND`, though `build.rs` resource embedding is cleaner and avoids `unsafe` Win32 calls — important because `classic-tui` sets `unsafe_code = "deny"`.)

### 3.4 Window Size, Position, Maximized State, and Minimum Size Enforcement

Verified in [`iced/core/src/window/settings.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/settings.rs), [`iced/core/src/window/event.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/event.rs), [`iced/core/src/window/position.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/position.rs), [`iced/runtime/src/window.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs), and [`iced/winit/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs):

| Capability | Startup (`window::Settings`) | Runtime `Task` (`iced::window::*`) | Subscription (`iced::window::*`) | Coordinate Units |
|---|---|---|---|---|
| **Size** | `settings.size: Size` | `window::size(id) -> Task<Size>`, `window::resize(id, size)` | `window::resize_events()` / `window::Event::Resized(Size)` / `Event::Opened { size, .. }` | Logical inner (client) pixels |
| **Position** | `settings.position: Position` (`Default`, `Centered`, `Specific(Point)`, `SpecificWith(fn(Size, Size) -> Point)`) | `window::position(id) -> Task<Option<Point>>`, `window::move_to(id, point)` | `window::Event::Moved(Point)` / `Event::Opened { position, .. }` | Logical outer pixels (`outer_position` / `set_outer_position`) |
| **Maximized** | `settings.maximized: bool` (added in `0.14.0`) | `window::is_maximized(id) -> Task<bool>`, `window::maximize(id, bool)`, `window::toggle_maximize(id)` | **None directly** (see caveat below) | Boolean |
| **Minimum size** | `settings.min_size: Option<Size>` | `window::set_min_size(id, Option<Size>)` (added in `0.14.0`) | — | Logical inner pixels (converted to physical via `window.state.scale_factor()`) |
| **Maximum size / resizable** | `settings.max_size`, `settings.resizable` | `window::set_max_size`, `window::set_resizable` | — | Logical inner pixels |
| **Close interception** | `settings.exit_on_close_request: bool` (set `false` to persist before closing) | `window::close(id)` | `window::close_requests()` -> `Subscription<Id>` | — |
| **Monitor bounds / DPI** | — | `window::monitor_size(id) -> Task<Option<Size>>`, `window::scale_factor(id) -> Task<f32>` | `window::Event::Rescaled(f32)` | Logical pixels / scale factor |

**Two Windows / CLASSIC integration caveats:**

1. **No `Maximized` variant in `window::Event` (and normal-state geometry persistence):** `classic-user-settings-core` (`business-logic/classic-user-settings-core/src/commit.rs`, `default_settings.rs`) persists per-tab `(maximized: bool, width: i64, height: i64)` where `width`/`height` are the **normal-state** dimensions (e.g., `main_tab` defaults `640x500`, `results_tab` `750x450`). In Iced `0.14.0`, maximizing or unmaximizing emits `window::Event::Resized(new_size)`, NOT a dedicated maximized event, and `new_size` while maximized is the maximized screen size. Therefore:
   - On `window::Event::Resized(size)` (and on `window::close_requests()` with `exit_on_close_request = false`), dispatch `window::is_maximized(id)` (and `window::size(id)` / `window::position(id)` as needed).
   - Only update the tracked normal-state `width`/`height` when `is_maximized == false`, so maximizing does not clobber the saved normal-state dimensions.
   - Because `window::Settings::maximized` and `window::Settings::size` can both be set at startup (and `window::resize` / `window::maximize` can be dispatched when switching tabs if preserving per-tab window geometry), restoring saved settings on startup works directly via `window::Settings`.
2. **Windows DWM invisible border padding on `Position::Specific`:** As documented in [`iced/core/src/window/position.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/position.rs), Windows 10/11 decorated windows include invisible resize-border padding in `outer_position()`. Reading via `window::position(id)` and restoring via `Position::Specific` / `window::move_to` is round-trip consistent on the same DPI, because both use `outer_position` / `set_outer_position`, though a saved `(0, 0)` will include that invisible border offset unless clamped against `window::monitor_size(id)` (also guard against restoring onto a disconnected secondary monitor).

---

## 4. Automated Testing (`iced_test 0.14.0`) and Windows CI Execution

Verified in [`iced/test/Cargo.toml@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/test/Cargo.toml), [`iced/test/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/test/src/lib.rs), [`iced/test/src/simulator.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/test/src/simulator.rs), [`iced/test/src/emulator.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/test/src/emulator.rs), [`iced/selector/src/lib.rs@0.14.0`](https://github.com/iced-rs/iced/blob/0.14.0/selector/src/lib.rs), and `.github/workflows/ci-rust.yml`.

### 4.1 Three Complementary Testing Layers in Iced `0.14.0`

1. **Pure MVU state tests (no `iced_test`, no renderer, no window):**
   - Call `App::update(&mut state, msg)` directly in sibling `*_tests.rs` unit tests (per `AGENTS.md` rule 11) and assert on state transitions. Zero GPU/windowing overhead.
2. **`iced_test::Simulator` — headless, side-effect-free UI interaction & snapshot testing:**
   - Wraps any `Element` (`simulator(app.view())`, `Simulator::with_settings`, `Simulator::with_size`, default `1024x768`).
   - Supports widget queries via `iced_selector::Selector`: `&str` / `String` (exact text match on `Text` and `TextInput`), `widget::Id`, `Point`, or custom `Selector` implementations (`Simulator::find`).
   - Simulates user input: `click(selector)`, `point_at(pos)`, `tap_key(key)`, `typewrite(text)`, and raw `simulate(events)`.
   - Collects emitted messages via `ui.into_messages()`, which the test feeds back into `app.update(msg)` in a deterministic loop — no tasks or subscriptions execute automatically.
   - Supports visual regression testing via `ui.snapshot(&theme)` -> `Snapshot::matches_image(path)` (PNG) and `Snapshot::matches_hash(path)` (SHA-256, named `<stem>-<renderer>.sha256`).
   - Bundles `Fira Sans` automatically (`iced_renderer/fira-sans` in `iced_test/Cargo.toml`) so text layout/snapshots are deterministic even without system fonts.
   - **Backend selection:** Reads `ICED_TEST_BACKEND` env var (`Simulator::with_size`), falling back through `fallback::Renderer::Headless::new` (`iced_wgpu` -> `iced_tiny_skia`).
3. **`iced_test::Emulator` & `.ice` end-to-end tests (`iced_test::run`):**
   - Runs a full `Program` headless with its real `P::Executor` (including `SharedTokioExecutor`), real `Task`s, real `Subscription`s, and `program::Preset`s for reproducible initial state.
   - Supports `emulator::Mode::{Zen, Patient, Immediate}` to wait for cascaded tasks, direct tasks, or return immediately, plus `.ice` script execution (`iced_test::run(program, tests_dir)`) and `iced_test::screenshot(...)`.
   - **Known `0.14.0` limitations in `Emulator` (`iced/test/src/emulator.rs`):**
     - Passes `backend: None` to `P::Renderer::new` — it does **not** read `ICED_TEST_BACKEND` (only `WGPU_BACKEND` is read by `iced_wgpu::Renderer::Headless::new`).
     - Several runtime actions are unimplemented `TODO` stubs in `0.14.0`: `Action::Clipboard`, `Action::System`, `Action::LoadFont`, `Action::Image`, `Action::Exit`, `Action::Reload`, and most mutating `window::Action`s (`Resize`, `Move`, `Maximize`, `SetMinSize` are ignored; `GetSize`/`GetMaximized`/`GetPosition` return static defaults `self.size`/`false`/`Point::ORIGIN`).
     - Calls `P::Executor::block_on(...)` synchronously during `Emulator::with_preset`, so `Emulator` tests must be plain synchronous `#[test]` functions (never `#[tokio::test]`).

### 4.2 Running on Windows CI Runners Without a Hardware GPU

In `.github/workflows/ci-rust.yml`, CI runs on `windows-latest` (no hardware GPU):
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- `cargo build --workspace --release`
- `cargo test --workspace --release -- --nocapture`
- `cargo test --workspace --release --all-features -- --nocapture`

**How `iced_test` behaves on `windows-latest`:**
- When both `wgpu` and `tiny-skia` are enabled on `iced`, `fallback::Renderer::Headless::new` tries `iced_wgpu` first (`wgpu::Backends::from_env().unwrap_or(Backends::PRIMARY)` -> Vulkan/DX12, which may match Microsoft Basic Render Driver / WARP) and automatically falls back to `iced_tiny_skia` if `wgpu` cannot create an adapter or device.
- **Recommended CI safeguard:** Set `ICED_TEST_BACKEND: tiny-skia` in `.github/workflows/ci-rust.yml` (or construct `Simulator<'_, Message, Theme, iced_tiny_skia::Renderer>` / set `ICED_TEST_BACKEND=tiny-skia` for deterministic tests) so `Simulator` skips DX12/WARP initialization completely and always uses CPU `tiny-skia` (`iced_tiny_skia::Renderer::Headless::new` requires no GPU, no window, and no display handle).
- **Important `--all-features` CI check:** Because `.github/workflows/ci-rust.yml` runs `cargo clippy --all-features` and `cargo test --all-features`, the new GUI crate MUST NOT expose a pass-through Cargo feature that enables `iced/tokio` or `iced/thread-pool` (or any feature that would change `Program::Executor` away from `SharedTokioExecutor`). Also note that `iced_test` as a `[dev-dependencies]` entry enables `iced_futures/thread-pool` in Cargo's feature unification for dev/test builds (`iced/test/Cargo.toml`), which only compiles `futures/thread-pool` (not Tokio) and has no effect on `SharedTokioExecutor` since the app explicitly binds `.executor::<SharedTokioExecutor>()`.

---

## 5. Risks & Actionable Takeaways for Downstream Tickets

1. **No `iced/tokio` feature in Cargo.toml:** Explicitly use `default-features = false` on `iced` and bind `.executor::<SharedTokioExecutor>()` in the GUI crate's boot path. Never expose a crate feature that turns on `iced/tokio`.
2. **Timer helper if needed:** Since `iced::time::{every, repeat}` are absent without `iced/tokio`, add a small internal `Subscription::run_with` + `tokio::time` helper if the GUI needs periodic ticks.
3. **Win32 icon requires both `build.rs` and `window::Settings::icon`:** `iced` only sets `ICON_SMALL` (titlebar). Embed `CLASSIC Data/graphics/CLASSIC.ico` as a Windows resource in `build.rs` so taskbar, Alt+Tab, and Explorer display the icon without `unsafe` Win32 calls.
4. **Window geometry persistence needs `is_maximized` tracking:** Query `window::is_maximized(id)` on `Resized` / `CloseRequested` (with `exit_on_close_request: false`) and only update normal-state `width`/`height` when not maximized, matching `classic-user-settings-core`'s contract.
5. **CI testing strategy:** Use pure MVU `update` unit tests + `iced_test::Simulator` with `ICED_TEST_BACKEND=tiny-skia` on `windows-latest` CI; avoid `#[tokio::test]` around `iced_test::Emulator` (nested `block_on` panic) and avoid relying on `Emulator`'s stubbed `window::Action` / `Clipboard` handlers.
6. **GUI runtime audit nuance:** Mirror `ui-applications/classic-tui/tests/shared_runtime_audit.rs` for the Iced GUI crate, permitting `get_runtime().block_on(` exclusively in `src/executor.rs` (`impl iced::Executor for SharedTokioExecutor`) while forbidding it everywhere else.
