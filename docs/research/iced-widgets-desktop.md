# Research: Iced Widgets, Markdown Viewer, Drag-and-Drop, Windowing, and Desktop Integrations

- **Ticket:** [evildarkarchon/CLASSIC-Fallout4#358](https://github.com/evildarkarchon/CLASSIC-Fallout4/issues/358)
- **Parent Map:** [evildarkarchon/CLASSIC-Fallout4#356](https://github.com/evildarkarchon/CLASSIC-Fallout4/issues/356)
- **Verified Crate Versions (crates.io):**
  - `iced = "0.14.0"` (MSRV `1.88`, released `2025-12-07`; resolves `iced_widget = "0.14.2"`, `winit = "0.30"`, `window_clipboard = "0.5.1"`, `resvg = "0.45"`, `cosmic-text = "0.15"`) — [iced 0.14.0 release](https://github.com/iced-rs/iced/releases/tag/0.14.0), [Cargo.toml](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L157-L238)
  - `rfd = "0.18.0"` (MSRV `1.92`; `ui-applications/classic-tui/Cargo.toml` currently pins `"0.15"`) — [crates.io/crates/rfd](https://crates.io/crates/rfd/0.18.0)
  - `notify = "9.0.0"` / `notify-debouncer-mini = "0.8.0"` (MSRV `1.91`) — [crates.io/crates/notify](https://crates.io/crates/notify/9.0.0), [crates.io/crates/notify-debouncer-mini](https://crates.io/crates/notify-debouncer-mini/0.8.0)
  - `arboard = "3.7.0"` (MSRV `1.71`; `ui-applications/classic-tui/Cargo.toml` uses `"3"`) — [crates.io/crates/arboard](https://crates.io/crates/arboard/3.7.0)
  - `open = "5.4.5"` (MSRV `1.70`; `ui-applications/classic-tui/Cargo.toml` uses `"5"`) — [crates.io/crates/open](https://crates.io/crates/open/5.4.5)
- **Workspace Baseline:** `rust-version = "1.96.0"`, Rust Edition `2024`, `tokio = "1.54.1"`, `futures = "0.3.32"`, `pulldown-cmark = "0.13.6"` (`Cargo.toml`, `ui-applications/classic-tui/Cargo.toml`).

---

## Executive Summary

| Area | Decision / Verified Reality | Key Gotchas for CLASSIC |
| --- | --- | --- |
| **1. `iced::widget::markdown`** | Enable `iced` feature `"markdown"` (optional `"highlighter"`). Supports H1–H6, bold/italic/strikethrough, inline code, fenced code blocks, lists, task lists, blockquotes, horizontal rules, GFM tables, and `https:`/`file:` links. | **(a)** No text drag-selection (`iced-rs/iced#36`); **(b)** O(N²) `Content::parse` bug (`iced-rs/iced#3547`) — feed ~32 KB blank-line chunks to `Content::push_str`; **(c)** `Content`/`Item`/`Text` are `!Send` (`Cell`/`RefCell`); **(d)** Indented code blocks & raw HTML are dropped; **(e)** Headings are not bold by default, and `Style::from_palette` resets font to `Family::SansSerif` (must explicitly set `Font::with_name("Inter")`). |
| **2. Windows Drag-and-Drop** | Enabled by default (`PlatformSpecific::drag_and_drop = true`). `winit 0.30` OLE `IDropTarget` reads `CF_HDROP` via `DragQueryFileW` (supports long paths, files, and folders). Emits 1 `FileHovered`/`FileDropped` per path, 1 `FilesHoveredLeft` on leave. | **(a)** Drops are **window-scoped** — `winit` ignores cursor `_pt` on `DragEnter`/`DragOver`/`Drop` and suppresses `WM_MOUSEMOVE` during OLE drag, so sub-window rect hit-testing and dynamic `DROPEFFECT_NONE` cursors on other tabs are unavailable. Gate drops by `window::Id` + active tab in `update()` (matching `mainwindow.cpp` tab-0 forwarding). **(b)** `Drop` does **not** emit `FilesHoveredLeft`; clear hover UI on both `FilesHoveredLeft` and `FileDropped`. |
| **3. Windowing & Modals** | **`iced::daemon`** is **required** if Papyrus Monitor remains a detached non-modal window (`iced::application::view` ignores `window::Id`). Modals use `stack! + opaque + mouse_area`. | **(a)** `daemon` neither opens an initial window nor exits when all windows close — manage `window::open`, `window::close_requests()` (`exit_on_close_request: false` on main window to persist geometry), and `iced::exit()`. **(b)** `opaque()` only captures mouse button presses (`Mouse::ButtonPressed`) — it does **not** block `Tab` focus traversal (`Stack::operate` walks base layer), scroll wheel events, or global keyboard subscriptions. |
| **4. Desktop Integrations** | `rfd 0.18` `AsyncFileDialog` (with `window::run` HWND parenting), `notify-debouncer-mini 0.8` (native `tokio`/`futures` feature), `arboard 3.7` vs `iced::clipboard`, `open 5.4.5` (`shellexecute-on-windows`) + `CommandExt::raw_arg` for `explorer.exe /select`, bundled `Inter` TTFs + `iced` `svg` feature. | **(a)** `iced::clipboard::write` silently logs errors without returning `Result`; `arboard` retries 5×5ms on Windows lock contention and returns `Result`. **(b)** `open::that` explicitly neutralizes `/select,` as an unsafe Explorer switch — use `explorer.exe` + `CommandExt::raw_arg` directly. **(c)** `rfd::AsyncFileDialog` uses a dedicated STA thread (safe with our shared Tokio runtime). |

---

## 1. `iced::widget::markdown` in Iced 0.14.0 (`iced_widget` 0.14.2)

### 1.1 Feature Flag and Dependency Overlap
- **Feature flag:** Enable `markdown` on `iced` (`Cargo.toml` forwards `iced/markdown` -> `iced_widget/markdown`) — [iced/Cargo.toml#L42-L43](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L42-L43). Optional `highlighter` feature enables syntax highlighting in fenced code blocks via `iced_highlighter` (`two-face`/`syntect`) — [iced/Cargo.toml#L68-L69](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L68-L69), [widget/src/markdown.rs#L3-L4](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L3-L4).
- **`pulldown-cmark` version:** `iced_widget 0.14.2` depends on `pulldown-cmark = "^0.12"` — [iced/Cargo.toml#L211](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L211), [crates.io/crates/iced_widget/0.14.2](https://crates.io/crates/iced_widget/0.14.2). CLASSIC's root workspace pins `pulldown-cmark = "0.13.6"` (`Cargo.toml:136`). Because `0.12` and `0.13` are semver-distinct, Cargo allows both in `Cargo.lock` without conflict, though downstream crates should be aware of the duplicate dependency.

### 1.2 Supported CommonMark / GFM Constructs vs. CLASSIC Autoscan Reports
`iced_widget::markdown` parses with `pulldown_cmark::Parser::new_with_broken_link_callback` using `ENABLE_YAML_STYLE_METADATA_BLOCKS | ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS | ENABLE_TABLES | ENABLE_STRIKETHROUGH | ENABLE_TASKLISTS` — [widget/src/markdown.rs#L560-L567](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L560-L567).

| Construct | CLASSIC Needs (`markdown.rs`, `markdownviewer.cpp`) | `iced::widget::markdown` 0.14 Support | Source / Caveats |
| --- | --- | --- | --- |
| Headings (`H1`–`H6`) | Bold, sized `22/18/15/13px` (`cpp-bindings/classic-cpp-bridge/src/markdown.rs:34-53`) | **Supported** (`Item::Heading(HeadingLevel, Text)`) | **Not bold by default**: `markdown::heading()` only sets `.size(...)` ([widget/src/markdown.rs#L1296-L1306](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1296-L1306)). Override `Viewer::heading` (or apply `Font { weight: Weight::Bold, .. }`) to match CLASSIC's bold headers. |
| Paragraphs, Bold, Italic, Strikethrough | Heavily used in Autoscan Reports | **Supported** (`Item::Paragraph`, `Span::Standard { strong, emphasis, strikethrough, .. }`) | Bold/italic override `Font::weight` and `Font::style` on `style.font` ([widget/src/markdown.rs#L323-L336](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L323-L336)). Requires all 4 static `Inter` faces loaded. |
| Bullet & Ordered Lists | Used throughout reports | **Supported** (`Item::List { start, bullets }`, `Bullet::Point`, `Bullet::Task`) | Supports nested lists and GFM checkboxes ([widget/src/markdown.rs#L1335-L1415](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1335-L1415)). |
| Inline Code | Used for plugin names / paths | **Supported** (`Event::Code` -> `Span::Standard { code: true }`) | Styled with `inline_code_font`, `inline_code_color`, `inline_code_highlight`, `inline_code_padding` ([widget/src/markdown.rs#L317-L322](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L317-L322)). |
| Fenced Code Blocks (` ``` `) | Used for log excerpts / snippets | **Supported** (`Item::CodeBlock`) | Rendered in horizontal `scrollable` with one `rich_text` per line ([widget/src/markdown.rs#L1418-L1449](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1418-L1449)). |
| **Indented Code Blocks** (4+ spaces) | CLASSIC reports sometimes contain indented `-----` or indented lines (`cpp-bindings/classic-cpp-bridge/src/markdown.rs:113-135`) | **NOT supported** | Line 695 only matches `Tag::CodeBlock(CodeBlockKind::Fenced(language))`; `CodeBlockKind::Indented` falls through to `_ => None` ([widget/src/markdown.rs#L695-L764](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L695-L764)). CLASSIC's `normalize_report_content` (currently inside `classic-cpp-bridge/src/markdown.rs`) must be extracted into pure Rust core and run before `markdown::Content` parsing. |
| Horizontal Rules (`---` / `-----`) | Section dividers (`mainwindow.cpp:1576`, `markdown.rs:125-182`) | **Supported** (`Item::Rule` -> `rule::horizontal(2)`) | [widget/src/markdown.rs#L1011-L1013](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1011-L1013), [L1478-L1486](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1478-L1486). |
| Blockquotes | Styled in `markdownviewer.cpp:126` | **Supported** (`Item::Quote` -> `rule::vertical(4)` + nested items) | [widget/src/markdown.rs#L1452-L1475](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1452-L1475). |
| GFM Tables | Optional / future report sections | **Supported** (`Item::Table` -> `iced::widget::table` in horizontal `scrollable`) | Column alignment (`Left`/`Center`/`Right`) supported ([widget/src/markdown.rs#L1489-L1539](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1489-L1539)). |
| Links (`https:` & `file:`) | Both schemes used in reports & scan outputs (`mainwindow.cpp:95-108`) | **Supported** (`Uri = String`, verbatim `dest_url`) | Any URI scheme is forwarded untouched to `on_link_click` ([widget/src/markdown.rs#L69-L72](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L69-L72), [L643-L646](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L643-L646)). |
| Raw HTML (`HtmlBlock`/`InlineHtml`) | Not expected in Autoscan Reports | **Ignored** (`_ => None`) | [widget/src/markdown.rs#L1027](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1027). |

### 1.3 Custom Link Click Handling (`https:` vs `file:`)
- `markdown::view(&items, settings)` returns `Element<'a, markdown::Uri, Theme, Renderer>` (`Uri = String`), or callers implement `markdown::Viewer::on_link_click(url: Uri) -> Message` with `markdown::view_with(...)` — [widget/src/markdown.rs#L1197-L1231](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1197-L1231), [L1563-L1572](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1563-L1572).
- `iced::widget::markdown` never opens URLs directly; it publishes `Message::LinkClicked(uri)` into `update()`, giving CLASSIC full control to:
  1. Allowlist `https://` links (opening via `open::that_detached` in a background task — matching `mainwindow.cpp:1728-1748` defense-in-depth).
  2. Parse `file://` links to local paths (e.g., via `url::Url::to_file_path`) and either reveal in Explorer (`explorer.exe /select`) or open the local file/folder after path validation.
  3. Reject unexpected schemes (`javascript:`, `data:`, `http:`, custom handlers).

### 1.4 Font Zoom / Scaling and Default Font Override
- `markdown::Settings` exposes `pub` fields `text_size`, `h1_size`..`h6_size`, `code_size`, `spacing`, and `style: markdown::Style`, plus `Settings::with_text_size(text_size, style)` — [widget/src/markdown.rs#L1033-L1086](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1033-L1086).
- CLASSIC's Qt viewer zooms `80%`–`200%` in `10%` steps (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`, base `13px` body, `22/18/15px` H1–H3, `12px` code — `classic-gui/src/widgets/markdownviewer.h:37-41`, `classic-gui/src/widgets/markdownviewer.cpp:86-95, 116-129`). In Iced, multiply those base pixel sizes by `zoom_percent as f32 / 100.0` when building `markdown::Settings` in `view()`.
- **Cache friendliness:** `markdown::Text::spans(&self, style: Style)` caches `Arc<[text::Span]>` keyed only on `Style` (not `Settings` pixel sizes), so zooming does not reallocate parsed spans or re-parse Markdown — [widget/src/markdown.rs#L274-L283](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L274-L283).
- **Font override trap:** `markdown::Style::from_palette` sets `font: Font::default()` (`Family::SansSerif`), and `Span::view` sets `.font(style.font)` explicitly on every non-code span — [widget/src/markdown.rs#L338](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L338), [L1123](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1123). `iced_graphics` maps `span.font.unwrap_or(text.font)` straight to `cosmic_text::Family::SansSerif` ([graphics/src/text/paragraph.rs#L136](https://github.com/iced-rs/iced/blob/0.14.0/graphics/src/text/paragraph.rs#L136), [graphics/src/text.rs#L270](https://github.com/iced-rs/iced/blob/0.14.0/graphics/src/text.rs#L270)), which **ignores** `Application::default_font(Font::with_name("Inter"))`. Callers **must** set `style.font = Font::with_name("Inter")` explicitly in `markdown::Style`.

### 1.5 Text Selection & `Copy All`
- **No drag-to-select in `markdown` or `rich_text`:** `iced_widget::text::Rich::update` leaves `_clipboard` unused and only handles left-click press/release on link spans (`mouse::Interaction::Pointer` on links, `None` elsewhere) — [widget/src/text/rich.rs#L375-L463](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text/rich.rs#L375-L463). Text selection on static/rich text remains an open upstream feature request — [iced-rs/iced#36](https://github.com/iced-rs/iced/issues/36).
- **`Copy All` parity:** Store the report's raw Markdown (or plain-text projection) alongside `markdown::Content` in state; wire the `Copy All` button (matching `markdownviewer.cpp:75-81`) to copy that text via `iced::clipboard::write` or `arboard` and start a 1500 ms timer/task to reset `"Copied!"` -> `"Copy All"`.
- **Per-block copy option:** Iced's own `markdown` example shows wrapping `Viewer::code_block` in `hover(..., copy_button)` for one-click snippet copying — [examples/markdown/src/main.rs#L274-L295](https://github.com/iced-rs/iced/blob/0.14.0/examples/markdown/src/main.rs#L274-L295).
- **Impact on scan-run dialogs (`mainwindow.cpp:97-109`):** Because Qt's `QMessageBox` with `Qt::TextBrowserInteraction` lets users both select error text and click `file:` links, the Iced equivalent should pair rendered rich/markdown text (clickable `file:`/`https:` links) with an explicit `"Copy Message"` button (or a read-only `text_editor` when free-form text selection is required).

### 1.6 Performance and Limitations on Large Autoscan Reports
1. **Quadratic `Content::parse` / `markdown::parse` bug ([iced-rs/iced#3547](https://github.com/iced-rs/iced/issues/3547)):** Inside `parse_with`'s `produce` closure, every top-level `Item` executes `state.leftover = markdown[source.start..].to_owned()`, copying the entire remainder of the input string on every item — [widget/src/markdown.rs#L615](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L615). Benchmarks in `#3547` show `0.25 MB` = `14 ms`, `1 MB` = `240 ms`, `4 MB` = `2.645 s` (quadratic), whereas feeding `Content::push_str` in ~32 KB slices split at `\n\n` (blank-line) boundaries drops `4 MB` to `50 ms` (linear). **Required mitigation:** Always parse reports via a helper that feeds `Content::push_str` in ~32 KB blank-line-delimited chunks rather than calling `Content::parse(&whole_report)`.
2. **`markdown::Content`, `Item`, and `Text` are `!Send`:** `markdown::Text` contains `Cell<Option<Style>>` and `RefCell<Arc<[text::Span]>>` — [widget/src/markdown.rs#L254-L259](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L254-L259). Because Iced requires `Message: Send + 'static` ([src/application.rs#L86](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs#L86), [src/daemon.rs#L34](https://github.com/iced-rs/iced/blob/0.14.0/src/daemon.rs#L34)), `markdown::Content` **cannot** be constructed inside `Task::perform` and returned in a `Message`. File reading + `normalize_report_content` run async off-thread and send `String` back; chunked `Content::push_str` runs on the UI thread (and for unusually huge reports, can be spread across frames via `push_str` chunks).
3. **Unvirtualized widget tree:** `markdown::view_with` builds a single `column(blocks)` containing every `Item` (and `code_block` builds a `column` with one `rich_text` per line) on every `view()` call — [widget/src/markdown.rs#L1225-L1230](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1225-L1230), [L1430-L1436](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1430-L1436). There is no viewport virtualization in `markdown::view` or `scrollable`; for very large reports (e.g., thousands of items), consider capping/paginating or wrapping unchanged report views in `iced::widget::lazy` (`lazy` feature) if profiling shows layout latency.

---

## 2. Native File/Folder Drag-and-Drop on Windows in Iced 0.14.0

### 2.1 Event Flow and Multi-File / Folder Behavior
- **Enabled by default on Windows:** `window::settings::PlatformSpecific::default()` sets `drag_and_drop: true` ([core/src/window/settings/windows.rs#L24-L32](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/settings/windows.rs#L24-L32)), which `iced_winit` wires to `winit`'s `.with_drag_and_drop(true)` ([winit/src/conversion.rs#L99-L100](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/conversion.rs#L99-L100)).
- **Win32 OLE `IDropTarget` implementation (`winit v0.30.13`):**
  - `FileDropHandler::iterate_filenames` queries `CF_HDROP` and enumerates items with `DragQueryFileW`, dynamically sizing the UTF-16 buffer per item (so paths longer than `MAX_PATH` are supported) — [winit/src/platform_impl/windows/drop_handler.rs#L161-L200](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L161-L200).
  - **Files and folders** are both carried in `CF_HDROP` and arrive identically as `PathBuf`.
  - **Multi-item drops:** On `DragEnter`, `winit` emits **one `WindowEvent::HoveredFile(PathBuf)` per item** -> `window::Event::FileHovered(PathBuf)`. On `Drop`, `winit` emits **one `WindowEvent::DroppedFile(PathBuf)` per item** -> `window::Event::FileDropped(PathBuf)`. On `DragLeave`, `winit` emits **one single `WindowEvent::HoveredFileCancelled`** -> `window::Event::FilesHoveredLeft` (only if `hovered_is_valid` was true) — [drop_handler.rs#L79-L155](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L79-L155), [core/src/window/event.rs#L48-L76](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/event.rs#L48-L76), [winit/src/conversion.rs#L334-L342](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/conversion.rs#L334-L342).
  - **Non-file drags** (e.g., browser URLs or plain text lacking `CF_HDROP`): `GetData` returns `DV_E_FORMATETC`, setting `hovered_is_valid = false` and `*pdwEffect = DROPEFFECT_NONE`; **no** Iced events are emitted ([drop_handler.rs#L96-L101](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L96-L101), [L201-L205](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L201-L205)).

### 2.2 Scoping Drop Targets and Practical Gotchas
1. **No sub-window drop-zone hit-testing:** `winit`'s `DragEnter`, `DragOver`, and `Drop` callbacks ignore `_pt: *const POINTL`, unconditionally return `*pdwEffect = DROPEFFECT_COPY` across the entire window whenever `CF_HDROP` is present, and Windows does not deliver `WM_MOUSEMOVE` (`CursorMoved`) while OLE drag-and-drop is active — [drop_handler.rs#L79-L155](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L79-L155). Consequently, Iced 0.14 **cannot** restrict drops to a single widget's bounding box or change the OS drag cursor to `DROPEFFECT_NONE` on non-Main tabs.
2. **View/tab & window scoping IS exact:** Subscribe via `window::events()` (yields `(window::Id, window::Event)` — [runtime/src/window.rs#L216-L224](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L216-L224)). In `update()`:
   - Ignore events whose `window::Id != self.main_window_id` (or disable `drag_and_drop: false` on secondary windows like Papyrus Monitor via `PlatformSpecific`).
   - When `active_tab == Tab::MainOptions && active_modal.is_none()`, accept `FileDropped(path)` into `targeted_input_paths` (deduplicating case-insensitively on Windows).
   - On any other tab, ignore the drop and display `"Switch to the Main Options tab to add targeted scan inputs."` — matching `classic-gui/src/app/mainwindow.cpp:1952-2047` (where Qt already forwards drops over the entire `MainWindow` on tab 0).
3. **Clear hover state on `FileDropped` too:** `FileDropHandler::Drop` does **not** emit `HoveredFileCancelled` (`FilesHoveredLeft`) ([drop_handler.rs#L133-L155](https://github.com/rust-windowing/winit/blob/v0.30.13/src/platform_impl/windows/drop_handler.rs#L133-L155)). Failing to clear `is_file_hovered = false` on `FileDropped` leaves a drop-zone highlight stuck after dropping.
4. **No explicit "drop batch complete" event:** Multi-file drops arrive as back-to-back `FileDropped(PathBuf)` events. Either update the status line incrementally (`"Targeted Scan: N paths selected"`) or accumulate counts across events within the same frame/short debounce if exact `"Added X, skipped Y duplicates"` batch messages are desired.

---

## 3. Windowing Model Ergonomics on Windows (`application` vs `daemon` & Modals)

### 3.1 `iced::application` vs `iced::daemon`
| Aspect | `iced::application` | `iced::daemon` | Primary Source |
| --- | --- | --- | --- |
| Initial window | Auto-opens 1 window from `.window(Settings)` | Opens **no** window; `boot()` must return `window::open(settings)` | [src/application.rs#L148-L150](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs#L148-L150), [src/daemon.rs#L76-L78](https://github.com/iced-rs/iced/blob/0.14.0/src/daemon.rs#L76-L78), [winit/src/lib.rs#L106-L111](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs#L106-L111) |
| Per-window `view` / `title` / `theme` | **Single-window only** (`Instance::view` ignores `_window: window::Id`) | Receives `window::Id` in `view`, `title`, `theme`, `scale_factor` | [src/application.rs#L136-L142](https://github.com/iced-rs/iced/blob/0.14.0/src/application.rs#L136-L142), [src/daemon.rs#L92-L98](https://github.com/iced-rs/iced/blob/0.14.0/src/daemon.rs#L92-L98), [examples/multi_window/src/main.rs#L55-L150](https://github.com/iced-rs/iced/blob/0.14.0/examples/multi_window/src/main.rs#L55-L150) |
| Exit when last window closes | Automatic (`!is_daemon && window_manager.is_empty()` -> `Control::Exit`) | **Manual** — must return `iced::exit()` from `update()` | [winit/src/lib.rs#L1043-L1056](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs#L1043-L1056), [src/daemon.rs#L22-L25](https://github.com/iced-rs/iced/blob/0.14.0/src/daemon.rs#L22-L25) |
| Window close interception | Set `exit_on_close_request: false` + subscribe to `window::close_requests()` | Same (`exit_on_close_request` is per-window in `window::Settings`) | [core/src/window/settings.rs#L92-L100](https://github.com/iced-rs/iced/blob/0.14.0/core/src/window/settings.rs#L92-L100), [winit/src/lib.rs#L1084-L1106](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs#L1084-L1106) |
| Clipboard across multiple windows | Single window owns clipboard | Automatically reconnects clipboard to another open window if the owner closes | [winit/src/lib.rs#L1403-L1410](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/lib.rs#L1403-L1410) |

**Architectural recommendation for CLASSIC:**
- `classic-gui/src/app/papyrusdialog.cpp:10-12` implements Papyrus Monitor as a **detached, non-modal window** (`setModal(false)`, `min_size = 380×320`) so users can interact with the main window while monitoring live stats.
- Because `iced::application` cannot render distinct views per window, choose **`iced::daemon`** up front if Papyrus Monitor remains a detached OS window (only consider `iced::application` if Papyrus Monitor is intentionally redesigned as an in-app panel/drawer).
- **Recommended `daemon` lifecycle pattern:**
  1. `boot()` calls `let (main_id, open_main) = window::open(window::Settings { exit_on_close_request: false, .. })` and stores `main_window_id: window::Id` and `papyrus_window_id: Option<window::Id>` — [runtime/src/window.rs#L272-L281](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L272-L281).
  2. Opening Papyrus Monitor: if `papyrus_window_id` is `Some(id)`, call `window::gain_focus(id)` ([runtime/src/window.rs#L431-L433](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L431-L433)); otherwise open with `min_size: Some(Size::new(380.0, 320.0))`, `exit_on_close_request: true`, and `PlatformSpecific { drag_and_drop: false, .. }`.
  3. Closing Papyrus Monitor: subscribe to `window::close_events()` ([runtime/src/window.rs#L238-L246](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L238-L246)); when `id == papyrus_id`, clear `papyrus_window_id = None` and stop the Papyrus monitoring subscription (mirroring `PapyrusDialog::closeEvent` emitting `stopRequested()`).
  4. Closing Main Window: subscribe to `window::close_requests()` ([runtime/src/window.rs#L260-L268](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L260-L268)); when `id == main_id`, query/persist final per-tab geometry (`window::size` + `window::is_maximized`), stop Papyrus monitoring if active, and return `iced::exit()`.

### 3.2 In-App Modal Overlays, Backdrops, and Keyboard / Focus Trapping
Iced's official modal pattern wraps the base view and centered modal dialog in `stack!` + `opaque` + `mouse_area` — [examples/modal/src/main.rs#L194-L221](https://github.com/iced-rs/iced/blob/0.14.0/examples/modal/src/main.rs#L194-L221):
```rust
stack![
    base,
    opaque(
        mouse_area(center(opaque(dialog)).style(backdrop_style))
            .on_press(Message::DismissModal)
    )
]
```
**Critical gaps verified in Iced 0.14 source (must be handled explicitly by CLASSIC):**
1. **`opaque()` only blocks mouse clicks and hover cursors:** `Opaque::update` only calls `shell.capture_event()` for `Event::Mouse(mouse::Event::ButtonPressed(_))` over its bounds, and `Opaque::mouse_interaction` returns `Interaction::Idle` so `Stack` levitates the cursor for layers below — [widget/src/helpers.rs#L660-L706](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/helpers.rs#L660-L706), [widget/src/stack.rs#L266-L274](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/stack.rs#L266-L274).
2. **`Mouse::WheelScrolled` passes through `opaque()`:** Scrolling the mouse wheel over a modal backdrop will still scroll an underlying `scrollable` (e.g., the Results report viewer) unless a small custom backdrop widget captures `Event::Mouse(mouse::Event::WheelScrolled { .. })`.
3. **`Tab` / `Shift+Tab` focus leaks into the base layer:** `Stack::operate` traverses **all** children (both base and modal overlay) — [widget/src/stack.rs#L210-L229](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/stack.rs#L210-L229). Calling `operation::focus_next()` (as in `examples/modal/src/main.rs:72-82`) will cycle focus into `text_input` fields behind the modal unless a custom modal wrapper skips `operate()` on the base layer while a modal is open.
4. **Global keyboard shortcuts & `Escape` handling:** Global `event::listen()` / `keyboard::listen()` subscriptions still fire while a modal is active. Route `Key::Named(Named::Escape)` to dismiss dismissible modals (`Settings`, `About`, `Help`, confirmation prompts — but **not** blocking/mandatory prompts like `LocalIgnoreRecoveryPrompt` unless Cancel is valid), and guard tab/zoom shortcuts (`Ctrl+=`, `Ctrl+-`, `Ctrl+0`) with `if self.active_modal.is_none()`.

---

## 4. Desktop Integrations Compatible with Iced `Task` / `Subscription`

All integrations below obey `AGENTS.md` Rule 5 (single shared Tokio runtime from `classic_shared_core::get_runtime()`, no extra Tokio runtimes).

### 4.1 Async Native File & Folder Pickers (`rfd 0.18.0`)
- **How `rfd` runs on Windows:** `AsyncFileDialog::{pick_folder, pick_folders, pick_file, pick_files, save_file}` spawns a dedicated OS thread (`std::thread::spawn`) that initializes COM in STA mode (`CoInitializeEx(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)`), shows the native Vista+ `IFileDialog` (`FOS_PICKFOLDERS`, `FOS_ALLOWMULTISELECT`), calls `CoUninitialize()`, and resolves an internal `oneshot` `Future` — [rfd/src/backend/win_cid/file_dialog.rs#L14-L140](https://github.com/PolyMeilex/rfd/blob/0.18.0/src/backend/win_cid/file_dialog.rs#L14-L140), [rfd/src/backend/win_cid/utils.rs#L16-L35](https://github.com/PolyMeilex/rfd/blob/0.18.0/src/backend/win_cid/utils.rs#L16-L35), [rfd/src/backend/win_cid/file_dialog/dialog_ffi.rs#L129-L174](https://github.com/PolyMeilex/rfd/blob/0.18.0/src/backend/win_cid/file_dialog/dialog_ffi.rs#L129-L174).
- **Compatibility:** Runtime-agnostic `Future` (no Tokio runtime inside `rfd`), never blocks the Iced UI thread or Tokio worker pool.
- **Native window parenting in Iced 0.14:** Both `iced_runtime 0.14` and `rfd 0.18` use `raw-window-handle = "0.6"`. Iced's official `editor` example demonstrates parenting `AsyncFileDialog` to the Iced window's Win32 `HWND` via `window::run` — [examples/editor/src/main.rs#L101-L104](https://github.com/iced-rs/iced/blob/0.14.0/examples/editor/src/main.rs#L101-L104), [L257-L269](https://github.com/iced-rs/iced/blob/0.14.0/examples/editor/src/main.rs#L257-L269), [runtime/src/window.rs#L463-L478](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/window.rs#L463-L478):
  ```rust
  window::run(self.main_window_id, move |window| {
      let mut dialog = rfd::AsyncFileDialog::new()
          .set_title("Select Staging Mods Folder")
          .set_parent(&window);
      if let Some(dir) = initial_dir {
          dialog = dialog.set_directory(dir);
      }
      async move { dialog.pick_folder().await.map(|h| h.path().to_path_buf()) }
  })
  .then(Task::future)
  .map(Message::StagingFolderPicked)
  ```
- **Version alignment note:** `ui-applications/classic-tui/Cargo.toml:51` currently depends on `rfd = "0.15"`; consider lifting `rfd = "0.18"` to `[workspace.dependencies]` (Windows-only or `not(linux)` if avoiding GTK3/4 deps on Linux) so the workspace has a single version.

### 4.2 Filesystem Watching (`notify 9.0.0` / `notify-debouncer-mini 0.8.0`)
- **First-class async channel support:** `notify-debouncer-mini 0.8.0` provides built-in `tokio` and `futures` features implementing `DebounceEventHandler` directly for `tokio::sync::mpsc::UnboundedSender<DebounceEventResult>` and `futures::channel::mpsc::UnboundedSender<DebounceEventResult>` — [notify-debouncer-mini/src/lib.rs#L201-L213](https://github.com/notify-rs/notify/blob/debouncer-mini-0.8.0/notify-debouncer-mini/src/lib.rs#L201-L213), [crates.io/crates/notify-debouncer-mini/0.8.0](https://crates.io/crates/notify-debouncer-mini/0.8.0).
- **Defaults tailored to live Results refresh:** `Config::default()` sets `EventKindMask::CORE` (excluding noisy read/access events) and a `500 ms` debounce timeout with `batch_mode = true`, and delivers `DebouncedEventBatch::Rescan` immediately (bypassing the debounce timer) if Windows `ReadDirectoryChangesW` overflows — [notify-debouncer-mini/src/lib.rs#L72-L75](https://github.com/notify-rs/notify/blob/debouncer-mini-0.8.0/notify-debouncer-mini/src/lib.rs#L72-L75), [L142-L150](https://github.com/notify-rs/notify/blob/debouncer-mini-0.8.0/notify-debouncer-mini/src/lib.rs#L142-L150).
- **Declarative Iced `Subscription` integration:** Use `Subscription::run_with(watched_dirs, build_watch_stream)` with `iced::stream::channel` — [futures/src/subscription.rs#L198-L208](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/subscription.rs#L198-L208), [futures/src/stream.rs#L11-L20](https://github.com/iced-rs/iced/blob/0.14.0/futures/src/stream.rs#L11-L20):
  - Keep the `Debouncer<RecommendedWatcher>` owned inside the `stream::channel` async closure and watch each existing report directory with `RecursiveMode::NonRecursive` (matching `QFileSystemWatcher::addPath` in `classic-gui/src/controllers/resultscontroller.cpp:104-106`).
  - **Pause/resume during scans (`resultscontroller.cpp:223-251`):** When `self.scan_in_progress || self.report_dirs.is_empty()`, return `Subscription::none()`. Iced automatically cancels and drops the stream (stopping the OS watcher thread cleanly). When the scan finishes (or `report_dirs` changes), returning `Subscription::run_with(dirs, ...)` restarts the watcher automatically because the `Hash` identity changes.

### 4.3 System Clipboard (`iced::clipboard` vs `arboard 3.7.0`)
Both backends delegate to `clipboard-win = "^5"` on Windows — [window_clipboard/Cargo.toml#L23-L24](https://github.com/hecrj/window_clipboard/blob/0.5.1/Cargo.toml#L23-L24), [window_clipboard/src/platform/windows.rs#L1-L25](https://github.com/hecrj/window_clipboard/blob/0.5.1/src/platform/windows.rs#L1-L25), [arboard/src/platform/windows.rs#L532-L564](https://github.com/1Password/arboard/blob/v3.7.0/src/platform/windows.rs#L532-L564).

| Criterion | `iced::clipboard` (`window_clipboard 0.5.1`) | `arboard 3.7.0` (already in `classic-tui`) |
| --- | --- | --- |
| Extra dependencies | None (built into `iced_runtime`/`iced_winit`) | Already used by `classic-tui` (`Cargo.toml:47`) |
| API shape | `iced::clipboard::write(text) -> Task<T>` ([runtime/src/clipboard.rs#L49-L54](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/clipboard.rs#L49-L54)) | Synchronous; wrap in `Task::perform(tokio::task::spawn_blocking(...), ...)` |
| Windows lock contention handling | Uses `clipboard_win::set_clipboard_string` (0 ms retry loop) | 5 attempts with **5 ms sleep** between attempts (Chromium/Firefox pattern) — [arboard/src/platform/windows.rs#L533-L561](https://github.com/1Password/arboard/blob/v3.7.0/src/platform/windows.rs#L533-L561) |
| Error reporting to UI | **None** — swallows `Err` with `log::warn!` ([winit/src/clipboard.rs#L75-L80](https://github.com/iced-rs/iced/blob/0.14.0/winit/src/clipboard.rs#L75-L80)) | Returns `Result<(), arboard::Error>` (`Error::ClipboardOccupied`, etc.) |

**Recommendation:** Use `iced::clipboard::write` for simple zero-boilerplate writes where silent failure is acceptable, **or** prefer `arboard` inside `spawn_blocking` (shared with `classic-tui`) for `Copy All` so CLASSIC only displays `"Copied!"` on `Ok(())` and surfaces an error status if another Windows process holds the clipboard lock.

### 4.4 Opening URLs, Folders, and Revealing Files in Windows Explorer
- **Opening `https:` URLs and folders (`open 5.4.5`):**
  - Default Windows behavior in `open 5.4.5` invokes `powershell.exe -NoProfile -NonInteractive` reading the target from `OPEN_RS_TARGET` env var (preventing `cmd /c start` shell injection, with `CREATE_NO_WINDOW`), falling back to `explorer.exe` — [open-rs/src/windows.rs#L66-L93](https://github.com/Byron/open-rs/blob/v5.4.5/src/windows.rs#L66-L93), [open-rs/src/powershell.ps1](https://github.com/Byron/open-rs/blob/v5.4.5/src/powershell.ps1).
  - **Recommended feature:** Enable `open = { version = "5.4", features = ["shellexecute-on-windows"] }` and call `open::that_detached(...)` inside `Task::perform` / `spawn_blocking`. With `shellexecute-on-windows`, `that_detached` calls Win32 `ShellExecuteExW` (and `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` for directories) directly without spawning PowerShell — [open-rs/Cargo.toml#L22-L29](https://github.com/Byron/open-rs/blob/v5.4.5/Cargo.toml#L22-L29), [open-rs/src/lib.rs#L388-L406](https://github.com/Byron/open-rs/blob/v5.4.5/src/lib.rs#L388-L406), [open-rs/src/windows.rs#L292-L333](https://github.com/Byron/open-rs/blob/v5.4.5/src/windows.rs#L292-L333).
  - Keep `mainwindow.cpp:1728-1748`'s defense-in-depth rule: validate remote CTA/article URLs to `https://` before handing to `open::that_detached`.
- **Revealing a file in Windows Explorer (`explorer.exe /select`):**
  - **Do NOT use `open::that` for `/select,`:** `open-rs` explicitly detects and neutralizes `/select,` via `is_explorer_option` (prefixing `.\`) — [open-rs/src/windows.rs#L41-L64](https://github.com/Byron/open-rs/blob/v5.4.5/src/windows.rs#L41-L64).
  - **Correct Windows invocation:** Mirror `classic-gui/src/controllers/resultscontroller.cpp:340-366` (`QProcess::setNativeArguments`) using Rust's [`std::os::windows::process::CommandExt::raw_arg`](https://doc.rust-lang.org/std/os/windows/process/trait.CommandExt.html#tymethod.raw_arg), because standard `.arg()` applies MSVCRT quote escaping that breaks `explorer.exe /select,"<path with spaces>"`:
    ```rust
    #[cfg(windows)]
    fn reveal_file_in_explorer(path: &std::path::Path) -> std::io::Result<()> {
        use std::os::windows::process::CommandExt;
        let native = path.to_string_lossy().replace('/', "\\");
        // Guard against embedded quotes/newlines before raw_arg
        if native.contains(['"', '\r', '\n']) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid path"));
        }
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{native}\""))
            .spawn()
            .map(|_| ())
    }
    ```
    Fall back to `open::that_detached(parent_dir)` if the file does not exist or `explorer.exe` fails (matching `resultscontroller.cpp:195-214`). Note that `explorer.exe` routinely exits with status `1` even on success, so use `.spawn()` (detached) rather than checking exit code.

### 4.5 Bundling `Inter` TTF Fonts and SVG Icons
- **Bundling `Inter` TTF fonts:**
  - Repo already carries all 4 static faces: `classic-gui/resources/fonts/Inter/Inter-{Regular,Italic,Bold,BoldItalic}.ttf` (`classic-gui/src/app/typography.cpp:17-22`).
  - Register all 4 faces on `iced::daemon` (or `iced::application`) via `.font(include_bytes!(...).as_slice())` and set `.default_font(Font::with_name("Inter"))` — [src/daemon.rs#L173-L187](https://github.com/iced-rs/iced/blob/0.14.0/src/daemon.rs#L173-L187), [core/src/font.rs#L34-L39](https://github.com/iced-rs/iced/blob/0.14.0/core/src/font.rs#L34-L39).
  - `FontSystem::load_font` feeds bytes into `cosmic_text::FontSystem`'s `fontdb` and deduplicates `Cow::Borrowed` slices by pointer address — [graphics/src/text.rs#L150-L164](https://github.com/iced-rs/iced/blob/0.14.0/graphics/src/text.rs#L150-L164). `Font { weight: Weight::Bold, style: Style::Italic, ..Font::with_name("Inter") }` resolves directly to the registered static faces.
  - Remember to set `markdown::Style { font: Font::with_name("Inter"), .. }` (see §1.4).
- **Bundling SVG icons (`iced` `"svg"` feature):**
  - Repo currently carries `classic-gui/resources/icons/chevron-down.svg` and `chevron-up.svg`.
  - Enable `iced` feature `"svg"` (`iced_widget/svg` + `iced_renderer/svg` -> `iced_wgpu/svg` & `iced_tiny_skia/svg` backed by `resvg 0.45` / `usvg`) — [iced/Cargo.toml#L36-L37](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L36-L37), [iced/Cargo.toml#L214](https://github.com/iced-rs/iced/blob/0.14.0/Cargo.toml#L214), [renderer/Cargo.toml#L21](https://github.com/iced-rs/iced/blob/0.14.0/renderer/Cargo.toml#L21).
  - Embed at compile time via `svg::Handle::from_memory(include_bytes!(...).as_slice())` (`Cow::Borrowed` hashed by `FxHasher` into a stable `u64` id) — [core/src/svg.rs#L89-L101](https://github.com/iced-rs/iced/blob/0.14.0/core/src/svg.rs#L89-L101).
  - Support dynamic theme tinting via `svg(handle).width(12).height(12).style(|theme, _status| svg::Style { color: Some(...) })` — [widget/src/svg.rs#L121-L127](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/svg.rs#L121-L127), [examples/svg/src/main.rs#L28-L38](https://github.com/iced-rs/iced/blob/0.14.0/examples/svg/src/main.rs#L28-L38).
  - **Caching note:** `wgpu::image::vector::Cache` parses each `usvg::Tree` once and caches rasterized atlas entries keyed by `(id, width, height, color)` ([wgpu/src/image/vector.rs#L36-L120](https://github.com/iced-rs/iced/blob/0.14.0/wgpu/src/image/vector.rs#L36-L120)). Fixed-size UI icons incur zero per-frame re-rasterization; first SVG load initializes `usvg::fontdb` with system fonts once.
