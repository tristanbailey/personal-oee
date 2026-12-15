# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Personal OEE is a Mac desktop app (Rust, eframe/egui) that tracks a working day in blocks of one cycle time (20 minutes by default, a setting from 5 to 100) and scores it with OEE. Requirements are in `docs/PRD.md` (FR-/NFR- IDs); the app's task list is `docs/DESKTOP_BACKLOG.md` (D-xx IDs); the CLI contract is `docs/CLI_API.md` (C-xx IDs). Code comments cite these IDs.

## Commands

```sh
cargo test                                   # whole workspace
cargo test -p oee-app a_new_day_does_not     # one test, by crate and name filter
scripts/bundle.sh [debug]                    # build dist/PersonalOEE.app; debug adds practice mode (fake clock)
scripts/bump-version.sh                      # patch version +0.0.1 (see Rules)
OEE_DATA_DIR="$PWD/examples/week" dist/PersonalOEE.app/Contents/MacOS/PersonalOEE   # app on throwaway data
office-oee --data-dir examples/week --date 2026-11-04 report week --text            # CLI on throwaway data
```

Useful env vars: `OEE_DATA_DIR` (data folder), `OEE_NOW` (fixed clock for the CLI), `PERSONAL_OEE_HIDDEN=1` (start in menu bar only), `PERSONAL_OEE_MINI=1`, `PERSONAL_OEE_THEME`.

## Architecture

Cargo workspace of four crates, layered:

- `oee-core`: pure logic, no I/O. `DayRecord` (`timeline.rs`) stores `start`, `end`, the day's own `cycle_minutes`, planned windows, downtime events and per-block `edits` (plus `finalised` and the settings it was scored with). **Blocks are derived** from those on a grid of the day's cycle time, never stored, so any change to a day is a change to those fields; code that lays out or counts blocks must use `cycle_minutes`, not 20. `Tracker` (`tracker.rs`) is the live state machine (Work / Downtime / Planned / Ended) driven by `tick(now)`. `rules.rs`, `metrics.rs`, `week.rs` hold the OEE maths (checked against PRD Appendix A in `tests/appendix_a.rs`).
- `oee-store`: JSON files in the data dir (`days/YYYY-MM-DD.json`, `calendar.json`, settings), lock file, clock, and the "start day" helpers shared by app and CLI.
- `oee-cli`: the `office-oee` binary. Command definitions, the machine-readable catalogue (`catalogue.rs`) and the tests that run the binary against a temp data dir (`oee-cli/tests`). A new command needs an entry in `catalogue.rs` and `docs/CLI_API.md`.
- `oee-app`: the egui app. `main.rs` holds `App` and the big `update()` loop (roll-over at a new date, disk reload, tick, screens); the other files are screens and widgets. Closing the window hides it; the process keeps running in the menu bar. Logic that lives inline in `update()` is hard to test, so pull it into a pure function when you change it.

The app keeps today's day in memory and saves on change; it also reloads if the file changed on disk (CLI `--force` edits). Day files are plain JSON; `data_format` changes only when the file layout does, and new fields use `#[serde(default)]` so old files still load.

## Rules

- **Versioning (NFR-003):** every completed change to code raises the patch version in the same commit via `scripts/bump-version.sh` (edits `Cargo.toml` and `scripts/bundle.sh`). Code means anything that changes the built app or CLI: Rust source, dependencies, the bundle script. A change with no new code (docs, plans, README, notes) does not bump. Never bump minor or major; the owner decides. After committing a bump, tag that commit with the version: 1.1.9 gets `git tag -a v1.1.9 -m v1.1.9`. Tag only commits that change the version, and push the tag along with the branch (`git push origin v1.1.9`) when pushing.
- Run `cargo test` before committing. Commit only when asked.
- **Door trailer:** every commit message ends with `Door: one-way` or `Door: two-way`, before the `Co-Authored-By` line. One-way means hard or impossible to undo once shipped: see `REVIEW.md` for what counts here (saved file layout, data folder files, the CLI contract, scoring). `scripts/hooks/commit-msg` refuses a commit without it, and `scripts/hooks/post-commit` starts a background `/code-review` of any `Door: one-way` commit on `develop`, writing its findings to `.git/code-review/<sha>.md`; read that file and show the findings to the owner before pushing such a commit. Install both with `git config core.hooksPath scripts/hooks`.
- `personal-oee-prd.md` in the repo root is an untracked scratch file; leave it out of commits (use `git add -u`).
- Use a throwaway data folder (`OEE_DATA_DIR`, `--data-dir`) for experiments, not the real one in `~/Library/Application Support/PersonalOEE/`.
