# Personal OEE for teams: plan

**Status:** proposed, not built. **Last updated:** 2026-12-03
**Scope:** (1) team figures pooled from each member's days; (2) later, a dashboard that shows several teams side by side. Figures are **never** pooled across teams.
**Version:** team work is a minor release, chosen by the owner (NFR-003). The first commit with team code sets the version to **1.1.0** by hand (`Cargo.toml` and `scripts/bundle.sh`; `bump-version.sh` only raises the patch). Later team tasks raise the patch as usual: 1.1.1, 1.1.2, and so on.

Each task has an ID (T-xx) and a "Done when" check, as in `DESKTOP_BACKLOG.md`.

---

## Decisions so far

| Question | Answer | What it means |
|---|---|---|
| Are members on one office network? | No | No LAN-only design (no Bonjour hub, no peer-to-peer on the local network) |
| Who sees team figures? | Members; one of them reports to management | The app gets a team view and the CLI gives a report to pass on. "Lead" is not a role in the app (T-Q9) |
| Same cycle time across a team? | Yes, for now | The team sets the cycle time and the target together; members' apps follow both |
| Target when the cycle time changes? | The team sets a new target with it | Team settings show the most points possible in a normal day and warn, but still save, when the target is above it (PRD FR-046a, D-63) |
| Can it run as a service? | Yes | A small server is allowed when it's needed |
| T-Q1 Who sees each member's figures? | Everyone in the team | Every member sees team totals and each member's figures |
| T-Q2 Can a member keep a day private? | No | Every worked day is published. Only days with nothing logged (days off) are left out |
| T-Q3 How long can a published day be changed? | Set per team, 14 days by default (T-Q8) | `team.json` holds `edit_window_days`. Changes to older days stay local and aren't published |
| T-Q4 Which date does a day count under? | The member's local date | The summary records the member's time zone |
| T-Q5 What happens when a member leaves? | Their days are kept; they're shown as a former member | `team leave` marks the member as left. Past team figures don't change |
| T-Q6 Which sync service? | Any folder; test on Dropbox first (T-Q10) | `FolderChannel` takes a path. A team uses one service between them |
| T-Q9 Is the lead a role in the app? | No | Whoever takes the reports to management just uses the Team screen and `team report`. Any member can change team settings. Revisit if that causes trouble |
| T-Q7 Rules change in a new version? | Rescore days inside the edit window | Older summaries keep the rules they were made with, so reports already sent don't change |
| Can a member move team? | Yes, picked in the app; one team per day; takes effect today if today hasn't started (T-Q11), otherwise the next day | Past days stay with the old team and don't change. See "Moving to another team" |
| T-Q12 Can the last days before a move or leave still be changed for the old team? | Yes, inside the edit window | Only days after the membership's last day are frozen. The last day and earlier ones are republished when edited, until the team's edit window locks them (done in T-15) |
| T-Q13 Must `outbox.json` be safe against the app and the CLI writing it at once? | Not yet | It can only happen with the CLI's `--force` while the app is open. Revisit if a date goes missing from the outbox in practice |

## Options considered

| Option | Verdict |
|---|---|
| A. One app is the hub, others send to it | **No.** Laptops sleep and travel; members aren't on one network; the role is hard to hand over |
| B. Every app holds all team data | **No.** Every laptop keeps everyone's data; peer discovery across networks is hard; nothing we want needs it |
| C. Shared synced folder (iCloud Drive, Dropbox, OneDrive, Google Drive) | **Start here.** Almost no new code, because storage is already files. The folder share decides who is in the team |
| D. Small team server | **Move here when needed**: the multi-team dashboard, proper sign-in, or a folder that isn't reliable enough |
| E. Apps stay local; a sync layer sends to a "team channel" whose back end is C or D | **Chosen.** Build the channel once, back it with C, swap to D later |

Things that make this easy: each day file has **one writer**, so team data keyed by (team, member, date) never needs merging, and `oee-core` has no I/O, so a server or dashboard can link it and score with the same rules.

## What a member shares

Each member publishes one **team day summary** per worked day. It is the day's `DayInputs` (`oee-core/src/metrics.rs`) plus who and when:

```rust
pub struct TeamDaySummary {
    pub team: TeamId,
    pub member: MemberId,      // random id made on joining, new for each team; display name in member.json
    pub date: NaiveDate,       // the member's local date (T-Q4)
    pub time_zone: String,     // IANA name, e.g. "Europe/London"
    pub revision: u32,         // +1 each time the member's day changes; higher wins
    pub cycle_minutes: u32,    // must equal the team's
    pub rules_version: u32,    // new constant in oee-core, raised when scoring rules change (T-Q7)
    pub app_version: String,
    pub inputs: DayInputs,     // minutes, loss minutes by category, work, rework, target
}
```

**Not shared:** block notes, stop start/end times, per-block edits, `ui.json`, settings. The raw day file never leaves the machine.

A day with nothing logged (a day off) is not published, so it drops out of team figures the way it drops out of weekly ones (FR-052). Every other day is published; there is no private-day option (T-Q2).

**Edit window (T-Q3).** `team.json` holds `edit_window_days`, 14 by default, and any member can change it. A change to a day inside the window is published with a higher revision. A change to an older day is saved locally as now, but not published, and the app says the team copy is locked.

**Rules changes (T-Q7).** When the app starts with a higher `rules_version` than its last published summaries, it republishes the days still inside the edit window. Older summaries keep their `rules_version`, and reports show it when a week mixes versions.

## Team figures

- **Pool, then score.** Team day and team week figures add up members' `DayInputs` and then apply the formulas once, just like the week (FR-051, `week::week_report`). Never average members' OEE.
- **One cycle time and one target.** `team.json` holds the cycle time and the base target. On joining, the app uses both. Each summary's `inputs.target_points` comes from the team's target on that date. A summary whose `cycle_minutes` differs is not published, and the app says why. Reports skip and list any that turn up anyway.
- Target points already differ by day length (FR-047) and pool correctly as they are.

## Moving to another team

A member picks their team in the app. They are in one team on any date, or in none (personal use only).

- **When a move takes effect (T-Q11).** If today's day hasn't been started, the move takes effect today and today counts for the new team. If it has been started (today's day file exists), the move takes effect the next day and today stays with the current team.
- **The app warns before confirming**, naming the date the move starts: "From <date> your days count for <new team>. Days before that stay with <old team> and won't change." A move that starts tomorrow is shown as pending until midnight and can be cancelled.
- **Past days stay where they were.** Days up to the move stay published to the old team, and their team copy is frozen when the move takes effect, even if the old team's edit window is still open. Editing one of those days changes only the member's own copy.
- **The day file records its team.** At Start day the app writes the day's `team` (team id and member id) into the day file, the way `scored_with` records the settings. A day without `team` (every day before this feature, and days with no team) is never published. New field, `#[serde(default)]`, so old files still load.
- **The new team's cycle time and target start with the new team.** The first day in the new team uses that team's settings. Earlier days keep their own (`cycle_minutes` is already stored per day).
- **The old team sees a former member** from the move date (T-Q5). The new team sees a new member from the move date, with no history before it.
- **Membership history is kept locally** in `teams.json` in the data folder: one entry per team with team id, member id, folder (or server), `from` and `to` dates. `team_for(date)` looks up which team a date belongs to and is used when building past-day views.

## Keeping teams apart

Make pooling across teams something the code can't do, not just something the screen doesn't show:

- `TeamId` is part of every key: one folder per team (C), one tenant per team (D).
- The pooling function takes one team: `TeamAggregate::new(team, summaries)` returns an error if any summary belongs to another team.
- No command, endpoint or screen takes a list of teams and returns one figure.
- The multi-team dashboard draws N separate team panels, each computed on its own. There is no combined total, average or ranking.
- A member is in **one team per day**, so a day can only ever count for one team.
- A member gets a new `MemberId` in each team they join. Nothing links their rows in one team to their rows in another.
- (D) The dashboard holds one read token per team rather than one token that can read everything.

## The team channel

```rust
pub trait TeamChannel {
    fn publish(&self, summary: &TeamDaySummary) -> Result<()>;
    fn fetch(&self, team: &TeamId, from: NaiveDate, to: NaiveDate) -> Result<Vec<TeamDaySummary>>;
    fn team(&self, team: &TeamId) -> Result<TeamConfig>;   // name, cycle_minutes, base_target, version
}
```

The app publishes after `save_if_changed` writes today's day file, and whenever a past day is edited. Publishing does not stop the app working: if the channel is unavailable, a queue in the data folder holds pending summaries until it's back.

### C: folder back end

```
<shared folder>/
  team.json                     # team id, name, cycle_minutes and base_target (+ any pending change and its date), edit_window_days, data_format
  members/<member-id>/
    member.json                 # display name, joined date, left date (if any)
    days/YYYY-MM-DD.json        # TeamDaySummary
```

- Each member writes **only** their own `members/<member-id>/`, so the sync service never sees two writers on one file.
- Writes use the existing write-to-temp-then-rename.
- Readers skip anything that isn't `days/YYYY-MM-DD.json` (for example Dropbox "conflicted copy" files or temporary files).
- iCloud and OneDrive may keep only a placeholder until a file is opened. Treat a file that can't be read yet as "not here yet", never as an empty day.
- Any sync service works, because the channel only needs a folder path. A team must all use the same one (T-Q6).
- Weaknesses accepted for now: anyone with the folder can write in anyone's sub-folder or edit `team.json`. D fixes both.

**Dropbox first (T-Q10).** The first team folder is `~/Dropbox/Apps/personal-oee/`, shared in Dropbox with the team. Things to handle and test there:
- "Conflicted copy" files and `.DS_Store`: skipped by the file-name rule above.
- Online-only files (Dropbox's on-demand sync): a summary may not be downloaded yet. Treat a file that can't be read as "not here yet" and retry later.
- Each member's Dropbox path may differ, so the app stores the folder path per member in `teams.json`, never in `team.json`.
- Check that a folder created by hand inside `Apps/` can be shared like any other folder. If not, move it out of `Apps/`; nothing in the code depends on the location.

### D: server back end (later)

- New crate `oee-server` links `oee-core`. It is an HTTP JSON API with one tenant per team and the same `TeamChannel` operations.
- Members sign in with a per-member token issued by an invite; the dashboard and anyone reporting to management get read tokens per team.
- Hosted on a small VM or a Mac mini, with backups.
- Moving from C: the server reads an existing team folder once, then members point their apps at the server.

## Who sees what

Everyone in a team sees the team totals **and** each member's figures (T-Q1). Notes, stop times and edits are still never shared.

- **Members:** a Team screen in the app with team day and team week figures, the loss breakdown, and a row per member. Former members appear in past weeks, marked as former (T-Q5).
- **Whoever reports to management:** the same Team screen, plus `office-oee team report --team <id> --week [--text|--json|--csv]` with per-member rows. The CLI already produces reports for agents, so they or their agent can build a weekly report from it. There is no lead role: every member gets the same screens and commands.
- **Team settings:** any member can change the edit window (applies at once) or the cycle time and target. Cycle time and target change together and apply from the next day for everyone, so no day changes part-way; summaries are checked against the cycle time in force on their date. As in the app's Settings (D-63), the most points possible in a normal day is shown next to the target, and a target above it is warned about but allowed.

## Tasks

### Phase 1: team pooling on a shared folder (C)

- [x] T-01 `oee-core`: `TeamId`, `MemberId`, `TeamDaySummary`, `TeamAggregate` (one team only, refuses mismatched cycle). Done when: pooling 3 members' Appendix A days gives the same figures as summing them by hand, and a summary from another team is an error. *Status: done in `oee-core/src/team.rs` (1.1.0). The core type is `TeamDay<D>`, generic over the date so `oee-core` stays without a date library; the saved summary with time zone and app version belongs to the store (T-02). `TeamAggregate::new` refuses another team's day, keeps the highest revision of a member's date, and skips and lists a day whose cycle time isn't the team's on that date. Figures: `pooled`, `by_member`, `grouped` (per day or per week) and `rules_versions`. 9 tests in `oee-core/tests/team.rs`.*
- [x] T-02 `oee-store`: `TeamChannel` trait and `FolderChannel`, plus `team.json` and `member.json` read and write. Done when: two temporary data folders that share one team folder each see the other's summaries. *Status: done in `oee-store/src/team.rs` (1.1.1). A channel is one team's folder, so its methods take no team id: `team`, `save_team`, `members`, `save_member`, `publish`, `fetch(from, to)`. `fetch` returns the readable summaries and, separately, day files that can't be read yet (`not_ready`), which are never treated as empty days. `team.json` keeps the cycle time and target as a dated list (`TeamSetting`), so a pending change and past settings are both known. Saved summaries name each loss category. 9 tests, including sync leftovers (conflicted copies, `.DS_Store`, temp files, a placeholder file) and two data folders sharing one team folder.*
- [x] T-03 CLI: `team create`, `team join <folder>`, `team leave`, `team status`, `team set` (cycle time and target from the next day, with the D-63 warning; edit window), plus entries in `catalogue.rs` and `CLI_API.md`. Done when: `team join` adopts the team's cycle time and target, `team leave` sets the left date and keeps the member's days, and `team status` lists members, former members and last published dates. *Status: done in `oee-cli/src/team.rs` (1.1.2), plus `team cancel-move`. Which team each date belongs to is kept in `teams.json` in the person's own data folder (`oee-store/src/membership.rs`; built here rather than in T-08 because join, leave and move need it). Join, move and leave take effect today if today's day file doesn't exist, else tomorrow. Member ids are made from the name plus a random part that also depends on the team, so one person's ids in two teams differ. Also done here from D-63: `Settings::max_points()` in `oee-core`, `max_points` in `settings get/set`, and a `target_unreachable` warning in `notices` from `settings set`, `team set` and `team join`. 7 CLI tests in `oee-cli/tests/team.rs`, 6 store tests, 1 core test.*
- [x] T-04 App: publish the summary when a day is saved or edited inside the edit window, with an outbox queue for when the folder isn't available. Done when: editing yesterday raises its revision and the new figures reach the team folder, and editing a day outside the window says the team copy is locked and publishes nothing. *Status: done in `oee-store/src/publish.rs` (1.1.3), used by the app and the CLI. `publish_day` writes the summary only when the totals changed, raising the revision; today's totals are taken so far. A day isn't published when it has no team, the person has moved on (frozen), it's outside the edit window (locked) or its cycle time isn't the team's. An unreachable folder puts the date in `outbox.json`; the app retries every minute and the CLI before each publish. The app publishes after saving today or a past day, and today's totals once a minute; it shows a message only when the team copy wasn't updated. CLI day and block writes add a `team` notice. Also: a day started in a team uses the team's cycle time and target for that date (`settings_for`), and `oee_core::RULES_VERSION` (1) is saved in each summary. Tests: 8 in the store, 4 CLI, 2 app.*
- [x] T-05 CLI: `team report --day|--week` with text, JSON and CSV output and per-member rows, for reporting to management. Done when: the week report matches T-01's pooling, lists skipped summaries with reasons, and shows when a week mixes rules versions. *Status: done (1.1.4). `oee-store/src/team_report.rs` builds the figures (pooled, per member, per day, skipped with reasons, rules versions) and the CSV, for the CLI now and the Team screen next; summaries from another team found in the folder are skipped and listed. `team report [--week-of D | --day] [--csv] [--folder PATH]`. Also fixed in T-04's publishing: deleting a day inside the edit window takes its team copy out (`withdrawn`), since a day with nothing logged is never in team figures; an unreadable day file is never treated as deleted. Tests: 2 store, 2 CLI, 1 more publishing test.*
- [x] T-06 App: Team screen (team day and week, loss breakdown, a row per member, former members marked). Done when: it shows the same numbers as `team report`. *Status: done (1.1.5). A Team tab between Week and Calendar (`oee-app/src/team_screen.rs`), built from `team_report` so it always agrees with `office-oee team report`. It shows: the team's current cycle time, target and most possible points, with any pending change and a warning if it can't be reached; the week pooled as four tiles with week arrows; today so far; a row per member (former members marked) and the pooled team row; where time was lost; and everyone in the team with their status and last published day. Skipped days, mixed rules and files not yet synced are listed as notes. It shows a plain message when you're not in a team or the folder can't be read, and it refreshes every 5 seconds. Joining is still done in the CLI until T-08. Test: 1 app test that checks the tab against the report.*
- [x] T-07 Rules version: add a `RULES_VERSION` constant to `oee-core` and republish days inside the edit window when it goes up. Done when: raising the constant republishes the last N days and leaves older summaries alone. *Status: done (1.1.6). `RULES_VERSION` came in with T-04. `publish::republish_for_rules` re-sends every saved day inside the edit window (the widest of your teams'; each day is still locked by its own team's window) when `RULES_VERSION` is above the version recorded in `outbox.json`, then records it, so it runs once per version. Days outside the window keep their summaries, and the team report and Team tab note the mix. The app checks with its once-a-minute publish; the CLI checks after publishing the day it just saved. The outbox file is now kept while it records a rules version. Test: 1 store test (a 14-day window republishes the 20th and 25th under rules v2 and leaves the 5th on v1).*
- [x] T-08 Moving team: `teams.json` membership history, `team_for(date)`, a `team` field on `DayRecord` set at Start day, and a team picker in the app with the warning and a pending move that can be cancelled. `team join` for someone already in a team uses the same rule. Done when: picking a new team at 15:00 after starting the day leaves today and earlier days with the old team, and tomorrow's Start day records and publishes to the new team; picking a new team at 08:00 before starting the day makes today's Start day record the new team; and in both cases editing yesterday afterwards publishes nothing. *Status: done (1.1.7). Membership history was built in T-03 (`teams.json`). Join, move, leave and cancel now live in `oee-store/src/moves.rs`, shared by the CLI and the app; each is planned first, so the warning can be shown, then applied. `moves::team_for(date)`, and `moves::start_day` starts a day with the team's cycle time and target and records `team` on the day file (optional field, left out when empty, so old files load unchanged and `data_format` stays). A day recorded for one team is never published to another; days saved before T-08 fall back to the membership. The Team tab has the picker: Join a team… or Change team… (folder and name), Next shows the warning ("Today and earlier days stay with Team A…" or "from today"), and nothing changes until Move team or Join team is pressed. A waiting move shows Cancel move, which also puts back the staying team's cycle time and target. Leave team… asks first. Tests: 3 CLI (move at 15:00, move at 08:00, a started day stays with its team), 1 store, 2 app.*

Fixes from the review of T-01 to T-08:

- [x] T-09 Cancelling a move reopens only the membership that move ended. Now `Memberships::cancel_pending` (`membership.rs`) reopens any membership that ends the day before the move starts, so leaving after starting today, joining another team (from tomorrow) and then cancelling puts the person back in the team they left, and `moves::cancel_move` clears `left` in that team's folder. Done when: leave → join → cancel leaves the person in no team and the old team's `member.json` keeps its `left` date, while move → cancel still reopens the old team. *Status: done (1.1.8). Each membership in `teams.json` now records in `replaces` the member id of the membership its move ended (optional, left out when empty, so old files load unchanged). `cancel_pending` reopens only that one, and only if it still ends the day before the move. A join after leaving, or a first join, replaces nothing, so cancelling it leaves the person in no team and the old team's `left` date stays. A move saved by 1.1.7 or earlier has no `replaces`, so cancelling it leaves the person in no team; join the old team again if that happens. Tests: 1 store, 1 CLI (leave → join → cancel, checking both `teams.json` and the old team's `member.json`).*
- [x] T-10 The app's team picker works out the plan again when Join or Move team is pressed. Now the plan from Next is applied as it was, so if the day is started (Start day or the shortcut) or midnight passes in between, today moves to the new team after it started (breaking T-Q11; it can then never be published), and the saved copy of `teams.json` overwrites any change made meanwhile, such as a CLI `team leave`. Done when: starting the day between Next and Join makes the move start tomorrow and shows the new warning before anything is saved, and a change to `teams.json` made in between is kept. *Status: done (1.1.9). `moves::replan` works the join out again from the files as they are when Join team or Move team is pressed: `Same` saves the fresh plan (so the current `teams.json` is the one saved), `Changed` (a different start date or team being left) puts the new warning up with "Something changed since you pressed Next" and saves nothing until it is confirmed. Tests: 2 app (the day started between Next and Join; a CLI-style leave in between).*
- [x] T-11 The Team tab stops blocking the window. Now every 5 seconds, on the UI thread, it builds two reports and reads every day file of every member for all time just to find each member's last published day; in Dropbox or iCloud, reading an online-only file can wait for a download. Done when: last published days come from file names only (no file reads), and building the tab runs off the UI thread, showing the last result until the new one is ready. *Status: done (1.1.9). `TeamChannel::last_published` gives each member's latest day from the day-file names, opening none; the Team tab uses it. `team_screen::TeamLoader` builds the tab on a background thread every 5 seconds (or at once after a join, move or leave, or for another week) and the window shows the last figures, with their own week, until the new ones arrive; "Reading the team folder…" the first time. `team status` in the CLI is unchanged: it still reads every day file, because its `not_ready` counts the whole history and the CLI doesn't hold up a window. Tests: 1 store, 1 app.*
- [x] T-12 Cancelling a move puts back the person's own cycle time and target. Now joining saves the team's values into `settings.json` straight away; after cancelling a first join the app keeps them (`reapply_team_settings` returns early when no team stays), and `team cancel-move` in the CLI never restores settings. Done when: `moves::cancel_move` restores them for both the app and the CLI: the staying team's values, or the person's settings from before the join when no team stays. *Status: done (1.1.9). A join that waits for tomorrow keeps the person's cycle time and target in `settings_before` on its membership (optional, left out when empty). `moves::cancel_move` now returns `Cancelled` and puts back the staying team's settings for today, or, if no team stays or its folder can't be read, the ones from before the join; the app just reloads them (`reapply_team_settings` is gone) and `team cancel-move` reports them in `settings` (null when unchanged; a dry run reports without saving). A move saved before 1.1.9 has no `settings_before`, so cancelling it with no team staying leaves the settings as they are. Tests: 1 CLI (a first join cancelled; a move cancelled).*
- [x] T-13 A day started before the team folder can be read still gets the team's cycle time. Now `settings_for` silently falls back to local settings, which only took the team's values at join and miss any later `team set`, so after a team cycle change a member whose folder syncs late starts a day on the old cycle and it is refused as `wrong_cycle` every time. Done when: the last team settings read are kept in the data folder and used when `team.json` can't be read, and Start day says when it used them. *Status: done (1.1.9). Each time a team folder's `team.json` is read for a day's settings or for publishing (every minute in the app), its cycle time and target history is kept in `team_settings.json` in the data folder (written only when it changed). `publish::team_settings_for` uses it when the folder can't be read and says where the settings came from; `moves::start_day` returns that, and Start day shows a message in the app and a warning in the CLI's `notices`: `team_settings_kept`, or `team_settings_unread` (never read here: your own, and the day may not count). `Store::clear` and `is_empty` include the new file. Tests: 2 store, 1 CLI (the team moves to 40-minute blocks; the next morning the folder is missing, the day starts on 40 and publishes once the folder is back).*

Fixes from the review of develop against master (2026-12-03):

- [x] T-14 Publishing a day reads only the person's own team file. Now `try_publish` reads every member's file for the date and queues the day if any can't be read yet, so one teammate's online-only file keeps everyone else's day in the outbox, retried every minute with a false "couldn't reach the folder" message. Done when: another member's unreadable file for the date doesn't stop publishing, and only the person's own unreadable file queues the day. *Status: done (1.1.10). `TeamChannel::fetch_day(member, date)` reads only the person's own file, and `try_publish` uses it instead of `fetch`. A missing file is a first publish; only an unreadable own file queues the day. Test: a teammate's half-synced file for the same date leaves the day published at revision 2 with an empty outbox, and an unreadable own file queues it.*
- [x] T-15 A finished day is published whole. Now the app publishes today's totals so far, and if the Mac sleeps or the app is quit before the day ends, nothing publishes the finished day: the team copy keeps, say, the 15:00 totals. Also T-Q12: a team's days are frozen only after the membership's last day, so the last day before a move or leave (and earlier days) can still be republished inside the edit window; now `Frozen` is decided by the team on today's date, so the day before a move can't be put right. Done when: rolling over to a new day publishes the day before with its whole-day totals, and a day left part-published (the app quit at 15:00) is put right on the next run. After a move that started today, editing yesterday republishes it to the old team inside its edit window; days after the last day still publish nothing. *Status: done (1.1.11). Rolling over to a new date publishes the day that ended with its whole-day totals, even if nothing changed since its last save. `publish::publish_recent` republishes every saved day before today still inside its edit window; the app runs it once when it starts, so a day left part-published is put right (days already up to date come back `unchanged` and write nothing). T-Q12: the `frozen` outcome is gone. A day is published to the team whose membership covers it until that team's edit window locks it; days after the last day are no team's (`NoTeam`, no notice). Tests: 2 store (leaving keeps the last day publishable and later days not; `publish_recent` puts a 11:00 copy right), 1 app (rollover), and the two T-08 move tests now expect yesterday to republish to the old team and never to the new one.*
- [x] T-16 `team leave` while a move is waiting is refused. Now it ends the waiting move instead of the current team, says "You've left Team B", writes a `left` date before `joined` in Team B's folder and never puts back `settings_before`. The app hides Leave team while a move waits; the CLI doesn't. Done when: leaving with a move waiting fails with `move_pending` ("cancel the move first"), as `join` does. *Status: done (1.1.12). `Memberships::leave` takes today and refuses while a move is waiting, changing nothing. The CLI reports a waiting move as `move_pending` (with a hint to run `team cancel-move`) for both `join` and `leave`; other refused joins stay `cant_join`. Tests: 1 store, 1 CLI (leave and join refused with `teams.json` unchanged and Team B not showing a left date; after cancelling, leave ends Team A).*
- [x] T-17 A join, move or cancel that fails partway leaves the files agreeing. Now `apply_join` marks the person as left in the old team's folder before writing the new team's `member.json`, `teams.json` and `settings.json`, and `cancel_move` deletes the new team's `member.json` before saving `teams.json`, so a failure later (a read-only or full folder) leaves teammates seeing a "former" member who still publishes. Done when: a failure at any step leaves `teams.json` and both team folders as they were, or says what is left to put right. *Status: done (1.1.13). `moves.rs` keeps a journal: before each step of `apply_join`, `leave` and `cancel_move` it reads the file that step will change, and if a later step fails it puts every changed file back, newest first (a file that wasn't there is removed, with its member folder and an empty `members/`). A join now adds the member to the new team, then saves `teams.json`, then marks the old team, then saves settings; leave saves `teams.json` before marking the team. If a file can't be put back, the error is `MoveFailure::NotPutBack`, listing each file left changed (CLI `team_change_incomplete`, in `CLI_API.md`). `FolderChannel::member_file` gives a member's `member.json` path. Tests: 4 store (a move that can't mark the old team, a join that can't save settings, a cancel that can't reopen the old team, each leaving every file as it was; and a file that can't be put back is listed).*
- [x] T-18 Publishing runs off the window's thread. Now every save (each press of the downtime shortcut) and the once-a-minute timer read and write the shared folder on the window's thread, so a slow folder freezes the window. T-11 moved only the Team tab. Done when: saving and the minute timer hand publishing to a background worker (one at a time, so the outbox isn't written twice at once) and the window never waits on the team folder. *Status: done (1.1.14). `oee-app/src/publish_worker.rs` runs one publishing thread for the app. Saving today or a past day, rolling over to a new date, the once-per-run catch-up (`publish_recent`) and the once-a-minute work (rules republish, outbox, today so far) are sent to it as jobs and never waited on; results come back each frame and give the same messages as before. One thread means jobs run one at a time in order, so the app never writes the outbox twice at once. Jobs that pile up while the folder is slow are merged: only the last publish of each date runs. A job still waiting when the app quits is lost; the next run's `publish_recent` puts earlier days right and the minute timer republishes today. Still on the window's thread: Start day and the team picker read `team.json` once when pressed (not publishing). Tests: 2 app (sending never waits on a hung folder, jobs run one at a time and repeats merge; no data folder runs nothing), and the 3 publishing tests now wait for the thread.*
- [x] T-19 A team message comes back after publishing has worked again. Now `last_team_message` is never cleared, so "Couldn't reach Team A's folder…" shown in the morning is never shown again that run, even when the folder drops out again in the afternoon. Done when: a `Published` or `Unchanged` result clears it, and the same problem later is reported again. *Status: done (1.1.15). `publish_worker::TeamNotices` replaces `last_team_message`. A locked, wrong-cycle or couldn't-reach message is shown once while it repeats. A result that reached the team (`Published`, `Unchanged` or `Withdrawn`) clears a couldn't-reach message whatever its date, because the folder is back. It clears a locked or wrong-cycle message only when it's for the same date. Without that, today's once-a-minute publish would make an old locked day say so again every minute while it's being edited. Tests: 2 app (the folder drops out, comes back and drops out again, and the message is shown each time; a locked day is said once while today publishes in between, and again after its own success).*

Glossary follow-ups (2026-12-04): bring the docs and the app in line with the words chosen in `GLOSSARY.md`.

- [x] T-20 "Day off" replaces "Holiday" for a day with nothing logged (a weekend, a holiday, sick leave). Now the PRD's holiday rule (FR-045, FR-052, FR-053), the app's status pill and messages, and the CLI's text output say Holiday. The CLI's JSON status value `holiday` and the `holiday-week` seed scenario are a contract (C-xx): keep them, or rename with a note in `CLI_API.md`. Done when: no text a person reads in the app or the CLI's `--text` output says Holiday for a day with nothing logged, the PRD uses "day off", and `CLI_API.md` says what happened to the JSON value. *Status: done (1.1.16). The app says "Day off" on the status pill and "It counts as a day off" for an empty past day, and the Week and Team tabs say "days off left out". The PRD's rule is now the day-off rule (FR-045, FR-045a, FR-051 to FR-053, the data model and the decisions), with a changelog line. The dated changelog entries and finished backlog items keep their words. The contract values were renamed, not kept, because `--text` prints the JSON as it is: a day's `status` is `day-off` (was `holiday`), and the days CSV says `day_off`. The seed scenario is `day-off-week`, and `holiday-week` still works as an old name. `CLI_API.md` 5.4 records all three. In the code, `DayStatus::Holiday` and the Week tab's `Pill::Holiday` are now `DayOff`. README, ARCHITECTURE, examples/README and this plan follow suit. Afterwards (no version bump): test names, the finished backlog items that describe the app, and `web/index.html` (the browser prototype) say day off too. Tests: the existing ones now expect the new words; 1 store test seeds under both names, and 1 CLI test uses the old name.*
- [ ] T-21 "Lost time" for unplanned time lost; "downtime" only in "Planned downtime". Now the PRD says "downtime blocks", "uncategorised downtime" and "start downtime", and the app and CLI use "downtime" for the shortcut and its messages. Done when: the PRD and the text people read in the app and CLI say lost time (or "a stop" for the running shortcut), and the Availability formula's "Downtime minutes" is renamed "Lost minutes" or kept with a note. No change to how anything is scored.
- [ ] T-22 Team words: "move", "waiting move" and "team day summary". Now the Team tab's button says "Change team…", messages say "team copy" (for example "its copy of 2027-01-05 is locked"), and the code and docs say "pending move". Done when: the button reads "Move team…" (or "Join a team…" when in no team), messages say "summary" not "team copy", and the plan, CLI_API and code comments say "waiting move". The `cancel-move` command and JSON field names stay.
- [ ] T-23 "Moving to another team" in this plan matches T-Q12. Now it says a past day's team copy "is frozen when the move takes effect, even if the old team's edit window is still open", which T-15 changed. Done when: the section says days up to the last day of a membership are republished to the old team when edited, until its edit window locks them, and days after it go to no team or the new one. Docs only (no version bump).

### Phase 2: server and multi-team dashboard (D)

- [ ] T-24 `oee-server` with per-team tenants, member and read tokens, `HttpChannel` back end.
- [ ] T-25 Move a team from a folder to the server.
- [ ] T-26 Multi-team dashboard: N team panels, each computed separately, no combined figures.

## Open questions

**Open**
- _None at present._

**Resolved** (2026-12-03): T-Q1 to T-Q13, recorded in the table under "Decisions so far".
