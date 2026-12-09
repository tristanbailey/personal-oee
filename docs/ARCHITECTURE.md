# Personal OEE: architecture

A high-level map of the code, and how it reads and writes data. Rules and requirements are in [`PRD.md`](PRD.md); the command-line contract is in [`CLI_API.md`](CLI_API.md).

## The three ideas that explain most of it

1. **There is no database.** The data store is a folder of small JSON files, one per day.
2. **Blocks are never saved.** A day file records what happened (hours, planned windows, stops, your corrections). The blocks and every OEE figure are worked out from that each time.
3. **Two programs share one set of rules.** The desktop app and the `office-oee` tool call the same engine and the same storage code. They differ in how long they hold data in memory.

## Layers

```mermaid
flowchart TD
    APP["oee-app<br/>desktop app: screens, menus, mini widget,<br/>shortcut, notifications"]
    CLI["oee-cli<br/>office-oee: JSON commands for agents and tests"]
    STORE["oee-store<br/>files, data location, lock, seeds, checks,<br/>weekly figures, form rules"]
    CORE["oee-core<br/>day model, blocks, live tracker, OEE maths<br/>(no file access)"]
    DISK[("Data folder<br/>JSON files")]

    APP --> STORE
    CLI --> STORE
    APP --> CORE
    CLI --> CORE
    STORE --> CORE
    STORE <--> DISK
```

Arrows between crates mean "depends on". `oee-core` knows nothing about the others.

| Crate | Owns | Start reading at |
|---|---|---|
| `oee-core` | What a day is, how blocks are derived, the live state, the maths, CSV text | `timeline.rs`, `tracker.rs` |
| `oee-store` | Everything saved, and logic both programs need | `store.rs` |
| `oee-app` | What you see, and when the app loads and saves | `main.rs` (`App`, `update`) |
| `oee-cli` | Command parsing, output format, exit codes | `lib.rs`, `day.rs` |

Almost all day and calendar files go through `Store` in `oee-store/src/store.rs`. The exceptions are the lock file (`lock.rs`) and CSV exports, which are written to a folder you choose.

## The data folder

| Who | Which folder |
|---|---|
| App | `OEE_DATA_DIR` if set, otherwise `~/Library/Application Support/PersonalOEE/` |
| CLI, reading | `--data-dir` or `OEE_DATA_DIR`, otherwise the real folder |
| CLI, writing | Must say which: `--data-dir` / `OEE_DATA_DIR`, or `--real`. Otherwise it refuses (exit 7) |

| File | Holds | App reads it | App writes it |
|---|---|---|---|
| `days/YYYY-MM-DD.json` | One working day. No file means a day off | Today at launch and at midnight; others when you view them | When that day changes |
| `calendar.json` | Weekly breaks and meetings | **At launch only** | When you edit the calendar |
| `settings.json` | Day hours, target, cycle time, shortcut, goal | **At launch only** | When you press Save in Settings |
| `ui.json` | The last screen open | At launch | When you change screen |
| `.lock` | The running app's process id | Not read by the app | At launch; removed on quit |

### What every read and write does

- **Writes** go to a temporary file that is then renamed over the real one. If the program crashes part-way, the old file survives. There is no explicit flush to disk, so this does not promise the same after a power cut.
- **A write replaces the whole file.** Nothing is merged.
- **Every file carries `"version": 1`.** Files without it load as before. A higher number is refused.
- **New fields have defaults**, so older day files still load.

## What is inside a day

```mermaid
flowchart LR
    subgraph saved["Saved in the day file (DayRecord)"]
        A["start, end, cycle_minutes"]
        B["planned windows"]
        C["downtime stops<br/>+ down_since for a running stop"]
        D["edits per block:<br/>type, category, Rework, note"]
        E["finalised, scored_with"]
    end
    subgraph derived["Worked out each time, never saved"]
        F["Blocks"]
        G["Day totals"]
        H["Availability × Efficiency × Quality = OEE"]
        I["Week, trend, goal and streak"]
    end
    A --> F
    B --> F
    C --> F
    D --> F
    F --> G
    E --> G
    G --> H
    G --> I
```

Blocks are built in this order (`DayRecord::blocks_until`):

1. Cut the day into blocks of `cycle_minutes` (20 by default).
2. Mark the blocks covered by planned windows.
3. Give each stop its number of lost blocks, on the free blocks it overlaps most.
4. Treat the rest as Work, then apply your edits on top.

Two consequences:

- **Changing a rule can change how past days look**, because their blocks are rebuilt under the new rule.
- **Each day keeps its own cycle time.** A day started in the app or with `day start` also keeps the settings it was started with (`scored_with`), so later settings changes don't re-score it. Seeded days have no `scored_with`, so they are scored with the current settings.

## The live day

`Tracker` wraps today's `DayRecord` and adds a mode. The mode is **not saved**: it is rebuilt from the record and the clock.

```mermaid
stateDiagram-v2
    [*] --> Work: start day
    Work --> Downtime: toggle
    Downtime --> Work: toggle, stop is recorded
    Work --> Planned: planned window starts
    Downtime --> Planned: window starts, stop is closed
    Planned --> Work: window ends
    Work --> Ended: finish time, or End day
    Downtime --> Ended: finish time, or End day
    Planned --> Ended: finish time, or End day
    Ended --> Work: extend the day
```

`Tracker::resume(record, settings, now)` loads a saved day and runs the clock forward to `now`. This is how the app catches up after a restart, and how each CLI command works.

## How the app talks to the store

The app **keeps data in memory** and treats the files as its saved copy.

```mermaid
sequenceDiagram
    participant U as You
    participant A as App (memory)
    participant S as Store (files)

    Note over A,S: Launch
    A->>S: read ui, settings, calendar, today
    A->>S: write .lock
    A->>A: Tracker::resume(today, now)

    loop Every frame, at least once a second
        A->>A: new date? save old day, load new one
        A->>S: once a second, re-read today's file
        Note right of A: Reload if the file changed and<br/>the app has nothing unsaved
        A->>A: tick(now)
        U->>A: toggle, edit, categorise
        A->>S: save only what differs from the last save
    end

    Note over A,S: Quit: remove .lock
```

- **There is no Save button for days.** At the end of each frame the app compares the record with the last text it saved (`save_if_changed`) and writes if they differ. The calendar works the same way.
- **Every day is saved through `oee_store::days::Days`** (T-30): `save` or `delete` writes the file on the window's thread, and `publish` (the day, then a rules republish and the outbox) runs on the publishing thread. The app decides when; `Days` decides what and in which order.
- **A day file the app can't read is never saved over.** If it is today's, Start day is not offered until the file is repaired or moved aside.
- **A past day** you open is a second in-memory copy (`PastDay`), saved the same way (`save_past_day_if_changed`).
- **The mini widget has no data of its own.** It reads and changes the same `Tracker`.
- **The Week screen caches** the shown week for 2 seconds and the full history for 5 seconds.
- **CSV export** reads every saved day and writes into the folder you pick.

## How the CLI talks to the store

The CLI **keeps nothing between commands**.

```mermaid
sequenceDiagram
    participant G as Agent or you
    participant C as office-oee
    participant S as Store (files)

    G->>C: command, data location, clock
    C->>C: choose the folder
    alt it is a write and the app holds .lock
        C-->>G: app_running, exit 6 (unless --force)
    end
    C->>S: read settings, calendar and the day
    C->>C: resume to --now, apply one change
    C->>S: save (not with --dry-run)
    C-->>G: one line of JSON and an exit code
```

Day and block writes save through `oee_store::days::Days`, as the app does, then publish the day to its team straight away and add a `team` notice. That sequence is for day and block commands. Reports read many days and write nothing. `calendar` and `settings` commands change their own file. `data seed` and `data reset` clear the folder. `sim run` works in a private temporary folder.

Because the clock is an input (`--now`), the same files and command give the same result.

## Where the two can collide

The lock stops a normal CLI write while the app is open. With `--force`, or if you edit files by hand, this is what happens:

| Changed outside the app | Does the open app notice? | Risk |
|---|---|---|
| Today's day | Yes, within about a second | Low. If the app has an unsaved change, its copy wins |
| A past day that is open in the app | No | The app's next edit to that day overwrites the outside change |
| Calendar | No, not until restart | New days use the old calendar. An edit in the app overwrites the file |
| Settings | No, not until restart | Pressing Save in the app overwrites the file |

The lock also doesn't stop a second copy of the app from opening on the same folder, and it isn't an operating-system lock: a CLI command checks it once, before writing.

## Weak points in the current design

These come from reading the code. None has been reproduced in the running app.

1. **Unreadable settings can be overwritten.** The app falls back to the defaults, and pressing Save in Settings replaces the file. (Day files are protected: see "How the app talks to the store".)
2. **Reports skip unreadable days without saying so.** `load_week` and `load_all` leave them out, so a damaged day looks like a day off or is missing from totals. `office-oee check` finds them.
3. **Loading, saving and screen drawing are mixed in `App::update`.** The load and save helpers have tests, but the order they run in each frame is harder to test.
4. **Reading grows with history.** Trends, streaks and "all days" exports read every day file, and the Week screen repeats this every 5 seconds. This is fine for a few years of small files, but nothing limits it.

## Where to make a change

| To change | Go to | Also check |
|---|---|---|
| A block or scoring rule | `oee-core` | Past days are rebuilt under the new rule |
| What a day stores | `DayRecord` in `timeline.rs` | Give new fields a default; raise `FORMAT_VERSION` only if the layout changes |
| A new saved file | `store.rs` | `clear`, `is_empty` and `check.rs` |
| A week figure (Week tab and `report week`) | `oee-store/src/weekly.rs` | Wording stays in each caller ([ADR 0001](adr/0001-weekly-is-the-shared-week-seam.md)) |
| Saving or publishing a day | `oee-store/src/days.rs` | The app's publishing thread (`publish_worker.rs`) only decides when |
| A screen | `oee-app` | Save through the existing helpers |
| A command | `oee-cli` | `catalogue.rs` and `CLI_API.md` |
