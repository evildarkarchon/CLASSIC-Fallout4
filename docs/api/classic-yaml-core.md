# `classic-yaml-core` API Guide (retired)

**This crate no longer exists.** It was absorbed into `classic-settings-core` during Phase 1 of the v9.1.0 consolidation milestone, its generic YAML items moved to [`classic_shared_core::yaml`](classic-shared-core.md#generic-yaml-yaml) in issues #239–#240, and `classic-settings-core` itself retired in issue #257 with no forwarding re-exports. Under [ADR-0028](../adr/0028-slim-stateless-classic-shared-core.md), the path-backed mtime-aware YAML-file cache (`load_yaml_file`, `clear_global_yaml_cache`, `yaml_cache_stats`) and `merge_keys()` also retired, leaving stateless in-memory `YamlOperations` in `classic_shared_core::yaml`.

Go to [`classic-shared-core.md`](classic-shared-core.md#yamloperations) for the surviving stateless `YamlOperations` surface.

This page is kept only so older inbound links resolve. It is not maintained, and it is intentionally absent from the ordered index in [`README.md`](README.md).

> Historical note: the previous revision of this page documented the crate under the retired `ClassicLib-rs/...` path root. See the [workspace migration matrix](../workspace-migration-matrix.md) for path translation.

Reference: [`AGENTS.md`](../../AGENTS.md).
