# AGENTS.md

Read these rules and applicable docs before every change to understand the architecture and impact scope.

## Architecture

1. Keep modules single-responsibility, loosely coupled, and strictly unidirectional; communicate via public interfaces with no circular dependencies or internal intrusion.
2. Reuse existing utilities and helpers before creating new ones.
3. Preserve encapsulation and hide implementation details behind clean public interfaces and concise READMEs.

## Context Management

1. Manage `AGENTS.md` and `README.md` hierarchically: `AGENTS.md` defines local development rules; `README.md` describes responsibilities, structure, public interfaces, and sub-module navigation.
2. Write all docs in minimalist prose; keep them concise and free of unnecessary detail.
3. Keep key architecture decisions in the codebase so code, tests, and docs evolve together.

## Growth

1. Evolve in small, atomic steps; maintain code quality and clear technical debt promptly.
2. Never change core architecture, public contracts, or development rules, leak secrets, or run destructive operations without authorization.

## Minimalism

1. Keep exploratory experiments isolated from production code, reproducible, and traceable.
2. Keep production code minimal: no redundant code, duplication, dead code, or unnecessary files and dependencies.
3. Review file and code lifecycle after each change; consolidate, archive, or remove unused items.

## Verification

1. Run applicable builds, tests, static checks, and architecture checks for every change.
2. Enforce automatable rules through scripts, tests, or CI.

## Versioning & Style

1. Commit and sync after every stable change.
2. Language: write all code comments, docs, tests, and commit messages in English only (except localized strings under `ui/locales/` and locale names in `ui/i18n.js`).
3. Timestamps: commit with `TZ=UTC`.

## Experiments

1. Use experiments to explore divergent approaches when production hits a bottleneck; research prior art and references first.
2. Keep experiments isolated under `experiments/` without modifying files outside that directory.
3. Record hypotheses, parameters, intermediate outputs, and results for analysis.

## Project-Specific

1. UI minimalism: keep copy minimal, prefer icons over text, and avoid redundant decoration or long explanations.
2. Versioning & cross-platform releases: `src-tauri/Cargo.toml` is the single source of truth for the app version (omit `"version"` in `src-tauri/tauri.conf.json`, never hardcode versions in `ui/` or `tests/`, and sync `src-tauri/Cargo.lock` via `cargo update --workspace --offline --manifest-path src-tauri/Cargo.toml`; enforced by `tests/arch_test.py`). Minor/major milestones (`X.Y.0`) auto-release via CI on `main`; patch versions (`X.Y.Z`) release on demand via `workflow_dispatch`.
3. Rendering & performance: route continuous UI animations through `ui/render-kit.js` (capped FPS, low-res atmospheric buffers, pre-baked sprites, dirty-checked DOM/IPC); forbid dynamic `backdrop-filter`, SVG `drop-shadow`, and unthrottled `requestAnimationFrame`; guard new hot paths in `tests/perf_test.py` or Rust unit benchmarks.
