# Repository Guidelines

## Project Structure & Module Organization

This repository is a Rust desktop application built with GPUI Kit. `src/main.rs` defines the sign-in interface and application flow; `src/mattermost.rs` contains Mattermost API requests, response models, and related unit tests. `Cargo.toml` declares the package and dependencies, and `Cargo.lock` pins dependency versions. There are currently no separate asset or integration-test directories.

## Design & Behavior Reference

This client closely follows https://github.com/mattermost/desktop for desktop UI conventions, interaction patterns, and Mattermost behavior.

## Build, Test, and Development Commands

- `cargo run` builds and launches the desktop application.
- `cargo check` checks compilation without producing a release binary.
- `cargo test` runs unit tests, including the tests in `src/mattermost.rs`.
- `cargo fmt --check` checks Rust formatting; run `cargo fmt` to apply it.

Run these commands from the repository root. The first build may take longer while Cargo compiles dependencies.

## Coding Style & Naming Conventions

Use standard Rust formatting: four-space indentation, rustfmt line wrapping, and idiomatic Rust naming. Use `UpperCamelCase` for types and traits, `snake_case` for functions, modules, and variables, and `SCREAMING_SNAKE_CASE` for constants. Keep UI behavior in `main.rs` and Mattermost request/model logic in `mattermost.rs`; add a module when a responsibility grows beyond a clear boundary. Prefer explicit error messages at API boundaries and serde attributes for API field-name differences.

## Testing Guidelines

Use Rust's built-in test framework with `#[cfg(test)]` modules and descriptive `#[test]` function names. Keep focused tests next to the behavior they cover. Run `cargo test` after changing application logic; use `cargo fmt --check` and `cargo check` to catch formatting and compile issues. No coverage threshold is configured.

## Commit & Pull Request Guidelines

The available Git history contains only an initial commit, so no project-specific commit convention is established. Use concise imperative subjects, such as `Add login error handling`. Pull requests should explain the user-visible change, summarize implementation choices, list verification commands and results, and include screenshots for UI changes. Link a related issue when one exists.

## Security & Configuration

Do not commit passwords, access tokens, or environment-specific server details. Keep credentials in runtime input and avoid logging them. Validate server URLs and API responses at the network boundary.

## Agent skills

### Issue tracker

Issues and specs are tracked as GitHub Issues in `RushabhJoshi/ChotaMatter` via the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Domain docs

Single-context layout (`GLOSSARY.md` and `docs/adr/` at the repo root, created lazily as needed). See `docs/agents/domain.md`.
