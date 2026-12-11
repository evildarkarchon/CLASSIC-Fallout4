# CLASSIC Rust Architecture Documentation

This document describes the current architecture used by the maintained Rust surfaces in CLASSIC.

## Architecture summary

CLASSIC uses Rust as the home for shared product logic, with thin consumer layers on top.

```text
classic-cli/ and classic-gui/
          -> cpp-bindings/classic-cpp-bridge
          -> business-logic/*-core
          -> foundation/*

ui-applications/classic-tui
          -> business-logic/*-core
          -> foundation/*
```

The Python and Node bindings retired under ADR-0013.

## Rules

- Keep business logic in `business-logic/*-core`.
- Keep the C++ bridge layer thin and consumer-driven.
- Preserve the shared Tokio runtime provided by Rust core facilities.
- Avoid duplicating the same logic across frontends.

## Key current-state notes

- The active Rust workspace root is the repository root.
- There is no maintained `classic_core` facade.
- There is no active `classic-rust/` workspace directory.
- Public API changes may require matching updates in the C++ bridge and `docs/api/`.

## Related docs

- `docs/development/rust_workspace_architecture.md`
- `docs/rust/development_with_rust.md`
