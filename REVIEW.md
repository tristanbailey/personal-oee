# Review instructions

## What Important means here

Reserve Important for findings that would break behavior, leak data,
or block a rollback: incorrect logic, unscoped database queries, PII
in logs or error messages, and migrations that aren't backward
compatible. Style, naming, and refactoring suggestions are Nit at
most.

## Cap the nits

Report at most five Nits per review.

## Do not report

- Anything CI already enforces: lint, formatting, type errors
- Generated files under `target/tmp/` and any `*.lock` file
- Test-only code that intentionally violates production rules

## Always check

- New API routes have an integration test
- Log lines don't include email addresses, user IDs, or request bodies
- Database queries are scoped to the caller's tenant


## One-way and two-way doors

Every commit message ends with `Door: one-way` (hard or impossible to undo once
shipped) or `Door: two-way` (a revert undoes it). Check the label against the diff:

- No `Door:` line: report as Important, "Commit message doesn't say one-way or two-way door."
- Says two-way, but the diff holds a one-way change: report as Important and name the change.
- A one-way door: report one Important finding titled "One-way door: needs a manual
  review", saying what can't be undone and who it affects.

One-way doors in this repo:
- The layout of saved files changes (`days/*.json`, `calendar.json`, settings,
  `imported.json`, `teams.json`, `outbox.json`): a field removed, renamed or retyped,
  a new field without `#[serde(default)]`, or `FORMAT_VERSION` raised. Files the new
  version writes may not load in an older one.
- Files in the data folder or a team's shared folder are deleted, moved or rewritten.
- The CLI contract in `docs/CLI_API.md` breaks: a command, flag, JSON field or exit code
  removed or renamed.
- The way a day is scored changes, which changes figures already published to a team.
