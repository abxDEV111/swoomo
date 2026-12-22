# Swoomo

Linux screen recorder with smooth automatic zooms. Rust and Tauri 2. The full brief is `plan.md`; measured results and decisions are in `docs/decisions.md`.

## Rules

- Work one phase at a time. Do not start the next phase until every check passes and the owner has replied.
- Current phase: 0. Programs in `spikes/` are throwaway tests, not the app.
- For each check, show the command and its output. Record measurements in `docs/decisions.md`.
- If a finding breaks the plan, stop and report it instead of working around it.
- Never assume a desktop supports something. Ask at runtime and use the fallback in `plan.md`.
- Licence is `MIT OR Apache-2.0`. No GPL or AGPL dependencies. Do not copy code from Recordly or Cap.
- Never record typed characters. Input tests handle pointer devices only.
- All timestamps are `CLOCK_MONOTONIC` nanoseconds.
- Use feature IDs from `plan.md` (R3, Z1) in commit messages and tests.

## Commands

```bash
cargo build --release --workspace
cargo test --workspace
cargo clippy --workspace --all-targets
cargo deny check licenses
```

Spike output goes to `target/spikes/<run>/`. `virtual-input` moves the real pointer: warn the user before running it.
