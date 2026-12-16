# Personal OEE Work System — PRD

**Owner:** Tristan
**Status:** Draft — all requirements captured, no open questions
**Last updated:** 2026-12-09

---

## 1. Overview
_What the system is and the problem it solves._

- A Pomodoro-style work tracker that measures personal output in OEE terms.
- Work runs in fixed **20-minute blocks** (the default; the cycle time is a setting, D-61), back to back, across the whole working day.
- Every block is either **Work**, **Lost time** (one of five categories), or **Planned Downtime** (breaks and meetings).
- Work blocks earn **points**. Rework is tracked separately as a Quality loss.

## 2. Goals & Success Measures
_What "working" looks like._

- The aim is the **target**: 20 Work points on a default day (FR-046).
- Efficiency measures the work done in the time that ran, not progress to the target (FR-048).
- Baseline when the target was set: **12–14 points** a day.

## 3. OEE Model
_How Overall Equipment Effectiveness is applied to personal work._

| Factor | Personal definition | How it's measured |
|---|---|---|
| Availability | Share of planned time not lost | See FR-044 |
| Performance (Efficiency) | Work done in the time that ran | (Work − 0.5 × Rework) × cycle time ÷ run time (FR-048) |
| Quality | Work not lost to errors | (Work − 0.5 × Rework) ÷ Work (FR-049) |

**OEE = Availability × Efficiency × Quality** (FR-050)

## 4. Users & Context
_Who uses it, when, on what device._

- Single user (Tristan), during the working day.
- Runs as a **desktop app**, used alongside normal work.

## 5. Functional Requirements
_Grouped by area. IDs stay stable so they can map to app features later._

### 5.1 Timer & Day
- **FR-001** — Timer runs in work blocks of one cycle time: 20 minutes by default, changeable in Settings. A change applies from the next day started, and each day keeps the cycle time it started with (D-61). The other rules below say 20 minutes for the default; with a different cycle time they scale (Change Over counts as half a block, and the part-block leeway is a quarter of a block).
- **FR-002** — All blocks in a day are the **same length**: that day's cycle time (FR-001), 20 minutes by default.
- **FR-003** — Once the day starts, the timer runs continuously. Each cycle rolls straight into the next until the day ends.
- **FR-003a** — There are **no breaks between cycles**.
- **FR-004** — Each day has a start and finish time. Default working day: **09:00–17:40** (520 min = 26 whole blocks).
- **FR-005** — Optional early start: the day can begin before 09:00.
- **FR-006** — Optional extension: extra time can be added after 17:40. Extend adds at least one cycle time, rounded up to a whole block, and says how many minutes it adds ("Extend 30 min" on a 30-minute day). A day never finishes after midnight (D-65).
- **FR-006a** — Early-start and extension time is **added to the day's total available time**.

### 5.2 Categories & Lost Time
- **FR-007** — Each completed block is tagged with a **work category**.
- **FR-008** — The default category is **Work**. Every other category is a type of **lost time**.
- **FR-009** — Lost time falls into one of five **fixed** categories:

| Lost-time category | Description | OEE factor |
|---|---|---|
| System Down | The computer or system isn't accessible, or work isn't possible. Also the default for uncategorised lost time (FR-026) | Availability |
| Change Over | A slight loss of time from context switching between tasks. Counts as ½ a lost block, 10 min (FR-015) | Availability |
| Idle | Doing a non-work task, or taking an unscheduled break | Availability |
| Management | Managing others, or in an unplanned meeting to discuss work rather than do it | Availability |
| Wait | Waiting for other people or a dependency to be ready | Availability |

_All lost time is a time loss (FR-023), so every category reduces Availability through Lost minutes (FR-044)._

- **FR-024** — The category list is **fixed** and can't be edited by the user.
- **FR-025** — Each block can have free-text **notes**.
- **FR-011** — A **keyboard shortcut** starts a **stop**: from then on the time is lost. The same or a second shortcut ends the stop and returns to Work.
- **FR-011a** — The shortcut is **global**: it works across the whole computer, even when the app isn't in focus.
- **FR-012** — Lost blocks are **categorised later**. There is no prompt at the moment a stop starts.
- **FR-013** — Lost time is always recorded in whole blocks, even if the start-to-stop period is shorter.
- **FR-014** — **5-minute leeway:** a stop of 5 minutes or less is ignored, and the block counts as Work.
- **FR-015** — **Change Over** blocks count as only **10 minutes of lost time (½ value)**, but still display as a 20-minute block.
- **FR-016** — A stop that crosses the boundary between two cycles counts as **1 lost block**, not 2.
- **FR-017** — Lost blocks are counted from the **duration** of the stop, not from how many cycles it touches. Every full block length (20 minutes by default) is 1 block, and a remainder over the leeway (5 minutes by default) adds 1 more block.

  `lost_blocks = floor(d / 20) + (1 if d mod 20 > 5 else 0)`

| Stop duration | Lost blocks | Source |
|---|---|---|
| ≤ 5 min | 0 (counts as Work) | FR-014 |
| 10 min (crossing a boundary) | 1 | FR-016 |
| 30 min | 2 | Stated |
| 45 min | 2 | Stated |

- **FR-026** — **Categorisation reminders:** the app prompts the user to categorise lost blocks at each Planned Downtime and at end of day.
- **FR-027** — Any lost block still uncategorised at end of day **defaults to System Down**.

### 5.3 Scoring
- **FR-010** — A completed Work block = **1 Work point**.
- **FR-010a** — A Work block can be marked **No point**: it was worked, but the cycle's work wasn't finished, so it scores **no Work point**. Its minutes still count as run time, so Efficiency drops (FR-048), as it did in the owner's spreadsheet. The mark is optional and can be set or cleared later. A block can't be both No point and Rework, since Rework is a mark on a point that was earned: setting one clears the other. A day whose Work blocks are all marked No point has 0 Work points and is a zero-work day (FR-045a).
- **FR-018** — **Rework** marks work spent on errors or corrections.
- **FR-019** — Rework is a **manual, optional** mark on a **Work** block. Each Work block can carry at most one.
- **FR-020** — Each mark counts as **1 rework** in tallies and reports.
- **FR-021** — In the Quality calculation, each rework counts as **×0.5, half a loss**.
- **FR-022** — Points are tallied in **separate columns**: a Work block scores **1 Work point**, and a Rework mark scores **1 Rework point** in its own column.
- **FR-023** — Lost blocks score **no points**, including Change Over. All lost time is purely a **time loss**.

- **FR-049** — **Quality formula (confirmed):**

  `Quality = (Work points − Errors) / Work points`, where `Errors = 0.5 × Rework points` (FR-021)

  - _Example:_ 14 Work points, 2 Rework → (14 − 1) / 14 = **92.9%**
- **FR-050** — **OEE = Availability × Efficiency × Quality**
  - _Example:_ 91.3% × 61.9% × 92.9% = **52.5%** (calculated from unrounded values; FR-044, FR-048, FR-049 examples)

- **FR-044** — **Availability formula:**

  `Availability = (Day minutes − Planned Downtime minutes − Lost minutes) / (Day minutes − Planned Downtime minutes)`

  - _Day minutes_ = every minute from day start to finish, including early start and extension (FR-006a).
  - _Planned Downtime minutes_ = breaks and meetings (FR-032).
  - _Lost minutes_ = lost blocks × 20, with each Change Over block counting as 10 (FR-015).
  - _Example:_ 520-minute day, 60 min planned, 2 lost blocks (40 min) → (520 − 60 − 40) / (520 − 60) = 420 / 460 = **91.3%**
- **FR-045** — **Day-off rule:** a day with **nothing logged at all** (the timer never started) counts as a **day off**, whatever the reason: a weekend, a holiday, sick leave. All values show **0**, the maths is **skipped**, and the day is excluded from weekly figures (FR-052).
- **FR-045a** — **Zero-work day:** a day with time logged but **0 Work points**, such as a full day of System Down, is a **0% working day**, not a day off. **All values** (Availability, Efficiency, Quality, OEE) show **0**. The day **counts** in weekly figures: its minutes and target are added to the week's totals.
- **FR-046** — Each day has a **target**: the Work points to aim for, with a default of **20**. The target is shown beside the points (for example "13 of 20 points") and used by goals and forecasts; it is **not part of Efficiency** (FR-048).
- **FR-046a** — **Target and cycle time go together.** The target is a number of Work points, and a point is one block, so a change of cycle time usually needs a new target. Next to the target, Settings shows the **most points possible in a normal day**: the whole blocks between the default start and finish (26 at 20 minutes, 13 at 40). A target above that gets a **warning that it can't be reached in a normal day**, but it is **still saved**: the person (or, for a team, the team) decides. Changing the cycle time does not change the target by itself.
- **FR-047** — On a day with extra time, from an **early start or a late finish**, the target **rises by 1 point per extra block** (20 minutes by default). For example, starting at 08:40 and finishing at 18:20 (+60 min) gives a target of 23.
- **FR-047a** — On a **shorter** day, from a **late start or an early finish**, the target **drops by 1 point per 20 minutes missed**. For example, 09:20–17:00 (−60 min) gives a target of 17. Part-blocks don't count either way, and gains and losses net off (08:40–17:20 stays at 20).
- **FR-048** — **Efficiency** (the Performance factor) is the **work done in the time that ran**:

  **Formula (confirmed 2026-12-14):** `Efficiency = (Work points − 0.5 × Rework points) × cycle time / Run time`, where `Run time = Day minutes − Planned Downtime minutes − Lost minutes`

  - A Work point is a block worked, so the top line is minutes of work, less half a block for each Rework (as in Quality, FR-021). Rework so counts in both Efficiency and Quality, as in the owner's spreadsheet.
  - _Example:_ the FR-044 day, 14 Work points and 2 Rework: (14 − 1) × 20 / 420 = **61.9%**.
  - A week or a team pools the minutes (FR-051), so days with different cycle times weigh correctly.
  - On a day logged in blocks, every block is Work, Lost or Planned, so Efficiency is close to 100%; Rework, Change Over counted as half a block (FR-015) and a leftover part-block bring it down. Lower figures come from totals entered or imported (FR-056) where points were counted apart from time.
  - While a day is in progress, figures count up to the end of the last finished block, so Efficiency doesn't dip while the running block has no work to show yet.
  - Efficiency **can exceed 100%** only when the totals hold more work than run time, which points at wrong totals. Such a day gets an **over-capacity flag** (FR-043).

### 5.4 Planned Downtime Calendar
- **FR-030** — A **weekly calendar** sets **Planned Downtime**.
- **FR-031** — Planned Downtime types: **breaks** and **meetings**.
- **FR-032** — Planned Downtime is **removed from available time**. It's planned, so it doesn't count as a loss.
- **FR-033** — During Planned Downtime the timer **keeps running** in blocks, and those blocks are **auto-tagged** as Planned Downtime.
- **FR-034** — The weekly calendar **repeats every 7 days**.
- **FR-035** — Calendar entries are **entered by hand** in this version.
- **FR-036** — When a Planned Downtime period starts, the app **auto-switches** to Planned Downtime, ending any stop in progress.
- **FR-037** — When Planned Downtime ends, the app **returns to Work**.
- **FR-038** — Planned Downtime is **counted in whole blocks**. Any block a planned window touches is planned, and planned minutes are those blocks × the cycle time. For example, on a 09:00 start a 09:30–10:00 meeting covers the 09:20 and 09:40 blocks, so it counts as **40 minutes**. Running downtime ends at the start of the first planned block (FR-036).

### 5.5 Reporting
- **FR-040** — **Daily OEE** report: Availability, Efficiency, Quality and overall OEE for the day.
- **FR-041** — **Weekly trends** report: OEE and its factors over time.
- **FR-042** — **Loss breakdown** report: lost time by category, plus Rework counts.
- **FR-043** — **Over-capacity** report: lists every flagged day (FR-048) so it can be reviewed and corrected, for example by fixing imported totals.
- **FR-051** — **Weekly figures are pooled, not averaged.** Minutes and points from every day except days off are added together, then the formulas are applied once:
  - Weekly Availability uses the summed Day, Planned Downtime and Lost minutes.
  - Weekly Efficiency = summed Work points ÷ summed daily targets.
  - Weekly Quality uses the summed Work and Rework points.
- **FR-052** — **Days off are excluded** from weekly figures, so the week simply has one day fewer.
- **FR-053** — If **every day** in the week is a day off, all weekly values are **0**.
- **FR-054** — **Weekly OEE goal.** The user sets a weekly OEE goal in Settings (default **85%**) or turns it off. The week's pooled OEE (FR-051) is compared with it at the one decimal shown, so 79.96% reads as 80.0% and meets an 80% goal.
  - **Met** — pooled OEE is at or above the goal.
  - **On track** — not met yet, the week is still in progress (it contains today), and pooled OEE is within 5 percentage points of the goal.
  - **Behind** — not met yet, the week is in progress, and pooled OEE is more than 5 points under the goal.
  - **Not met** — the week has finished under the goal.
  - A week with no counted days has no status (FR-052, FR-053).
  - **Streak** — the number of weeks in a row that met the goal, counting back from the latest week. Weeks with no counted days are skipped: they neither count nor break the streak. The current week counts when it is Met; while it is not met it is ignored, because it isn't finished. Any finished week that is Not met ends the streak.
  - With the goal off, nothing about it is shown: no status, streak or goal line on the trend chart (FR-041). Settings files saved before this requirement load with the default goal.
- **FR-055** — **Operating range.** Each daily figure (Availability, Efficiency, Quality, OEE and Work points) has a **normal range** worked out from the person's own past days, so one day can be judged against their usual spread and not only against the goal. The method is an **XmR (individuals) chart**:
  - **Baseline days** are the latest **20 finished, worked days** before the day being judged. Days off, zero-work days (FR-045a), days left out by hand (FR-055d) and the day in progress are not baseline days. Only days with the **same cycle time** as the latest worked day count, because points at different cycle times don't compare (FR-046a).
  - **Centre** = the average of the baseline values. **Moving range** = the difference between each baseline day and the one before it, ignoring sign. **Limits** = centre ± **2.66 × the average moving range**.
  - Limits stop at **0**, and at **100%** for Availability and Quality, which can't go higher. Efficiency and OEE can pass 100% (FR-048), so their upper limit is not capped.
  - With fewer than **10** baseline days there is no range; the app says "Not enough days yet (n of 10)".
  - A day outside the limits is **unusual** (above or below). **8 baseline days in a row** on the same side of the centre is a **shift**: the normal level has moved, and the range should be read with care.
  - For example, 10 baseline days alternating 60% and 80% OEE give a centre of 70%, an average moving range of 20 points, and limits of 16.8% to 123.2%.
- **FR-055a** — **Weekly band.** The weekly pooled OEE and its factors (FR-051) get the same kind of range, from the latest **12 finished weeks** with at least one counted day. It needs at least **6** such weeks. The week in progress is never part of its own band.
- **FR-055b** — **This week's forecast.** While a week is in progress, the app projects its pooled OEE and factors at the end of the week:
  - Days already finished count as logged. Today counts with its projected finish (FR-055c). Each **weekday left** in the week (Monday to Friday after today) is assumed to be a worked day; the app doesn't know future days off.
  - Each weekday left takes the minutes and points of a baseline day (FR-055) picked at random, and the week is pooled as usual (FR-051). Doing this **1,000 times** gives the **projection** (the middle result) and a **likely range** (the 10th to 90th percentile). The random picks use a fixed seed, so the same data always gives the same forecast.
  - Shown as, for example, "Projected 58% · likely 50–66%". It needs the same 10 baseline days as FR-055.
  - It sits beside the goal status (FR-054) and does not change it.
- **FR-055c** — **Today's forecast.** While a day is in progress, the app projects its Work points at the finish time: the points so far, plus each **open block left** (whole blocks from now to the finish, less planned blocks, FR-038) times the baseline's **Work points per open block**. The likely range uses the 10th and 90th percentile of the baseline days' rates. Shown as, for example, "On pace for 15–17 of 20". Efficiency and OEE follow from the projected points.
- **FR-055d** — **Leave out of range.** Any finished day can be marked **"Leave out of range"**, for example a day of illness, travel or setup. It still counts in every score and report (FR-040 to FR-054); it is only left out of the baseline (FR-055) and the forecasts. Day files saved before this requirement load with the mark off.
  - *As built (D-67, 1.1.34):* a tile's value is judged against its range only once the day has ended, and only on a worked day: a day half done isn't comparable with whole days. Days imported from the spreadsheet (FR-056) count as baseline days like logged ones; they can't be marked to leave out. The weekly band pools weeks as reported (FR-051), so a day left out still counts in its week there. In this week's forecast, today counts only if it has been started; a weekday with nothing started yet is a weekday left only after today. Unusual days in the Week table are judged against the baseline before that week's Monday.
- **FR-055e** — **Phases.** The person can start a **new phase** from a date and give it a name, for example "Job search" or "New job", when their way of working changes. Phases follow one another; the first starts with the first saved day.
  - Baseline days (FR-055) and weekly bands (FR-055a) never cross the start of a phase: a range uses only days from the phase of the day being judged. Until a new phase has 10 days, its days are shown against the **previous phase's range**, with a note saying so, so the first weeks can already be seen to sit inside it or not.
  - A **phase comparison** lists each phase with its days counted, its centre and its **day-to-day spread** for each figure. The spread is the average moving range, shown with the range width (upper limit less lower limit). A smaller spread means more consistent days. For example: "Job search: OEE 64%, moves 23 points a day · New job: OEE 72%, moves 9 points a day".
  - A phase has its own range even at a different cycle time, but a phase comparison of Work points is shown only between phases with the same cycle time.
  - Phases are kept in `settings.json`; files saved before this requirement have one phase covering every day.
- **FR-056** — **Imported history.** Daily totals kept before the app, for example in a spreadsheet, can be **imported** from a CSV with one row per day, in the columns of the spreadsheet totals export (D-60).
  - An imported day has **totals only, no blocks**: day minutes, planned minutes, minutes lost per category (Change Over as counted minutes, FR-015), Work points, Rework points and cycle time. It is scored with the same formulas as any day (FR-044 to FR-050).
  - Its **target** is the Target column when there is one. Otherwise it is the base target in Settings, plus or minus 1 per whole cycle time the day is longer or shorter than the default day (FR-047, FR-047a). Without start and finish times this can differ by 1 from the app's own rule on a day both started late and finished late, so a Target column is preferred where the target is known.
  - A row with 0 day minutes is a **day off** (FR-045). A row with day minutes but 0 Work points is a **zero-work day** (FR-045a).
  - Imported days count in weekly figures, trends, loss breakdowns, ranges, forecasts and phases (FR-041, FR-042, FR-051 to FR-055e), and are exported like any other day. They can't be edited block by block: a day opened from the history shows its totals and says it was imported.
  - A day **logged in the app always wins** over an imported row for the same date; the imported row is kept but not used.
  - Imported rows are kept apart from day files, so the history can be removed or imported again without touching days logged in the app.

## 6. Non-Functional Requirements
_Speed, privacy, offline use, platforms._

- **NFR-001** — Desktop application written in **Rust**.
- **NFR-002** — Must register a **system-wide keyboard shortcut** (FR-011a).
- **NFR-003** — **Versioning.** The version lives in the workspace `Cargo.toml` (shown by `office-oee version`) and in the app bundle (`scripts/bundle.sh`). After each future task or change to code is completed, **raise the patch number by 0.0.1** (1.0.0 → 1.0.1 → 1.0.2) in the same commit; `scripts/bump-version.sh` does it. Code means anything that changes the built app or CLI (Rust source, dependencies, the bundle script). A change with no new code, such as docs or plans, leaves the version as it is. A minor or major release (1.1.0, 2.0.0) is decided by the owner and is never made automatically. The commit that raises the version is tagged in git with it, prefixed `v`: version 1.1.9 is tag `v1.1.9`. The saved-file format (`data_format`) has its own number and changes only when the file layout does.

## 7. Data Model (draft)
_Entities and key fields._

- **Day** — date, start time, finish time (default 09:00–17:40), early-start / extension minutes, total available time, target Work points (default 20), day-off flag, over-capacity flag, leave-out-of-range flag (FR-055d)
- **Block** — day, start time, length (20 min), category, Work points, Rework (yes/no, Work blocks only), notes, auto-tagged flag
- **Category** — fixed list. Work · Lost time (System Down, Change Over, Idle, Management, Wait) · Planned Downtime (break, meeting)
- **Stop** — start, end, duration → resulting lost blocks (FR-017)
- **Planned Downtime** — weekday, start, end, type (break / meeting); repeats weekly
- **Imported day** — date, day minutes, planned minutes, lost minutes per category, Work points, Rework points, cycle time, target, source line (FR-056)

## 8. Out of Scope (this version)
- Syncing with a work calendar (e.g. Outlook / Google). Planned Downtime is entered by hand (FR-035).
- User-defined categories (FR-024).
- Mobile app.

## 9. Open Questions
**Open**
- Q35: Should this week's forecast (FR-055b) replace the "within 5 points" rule for **On track** (FR-054)? For now it sits beside the status and changes nothing.
- Q36: Should zero-work days (FR-045a) be baseline days? For now they are left out: one would pull the centre down and widen every range, but leaving them out hides how often they happen.

**Implementation notes (engine v0.1)**
- Lost blocks from a stop are placed on the blocks the stop overlaps most; ties go to the earlier block.
- The stop shortcut is ignored during Planned Downtime and after the day ends.
- A stop still running at the finish time is closed at the finish time.
- If the computer sleeps through a planned window, the rules still apply: a running stop ends at the window start, and the app returns to Work afterwards.
- A leftover part-block at the end of a day that isn't a multiple of 20 minutes counts in day minutes but isn't a block.

**Resolved**
- Q33: Planned Downtime counts in whole 20-minute blocks, for now (FR-038).
- Q34: A shorter day drops the target by 1 per 20 minutes missed (FR-047a).
- Q32: Test data uses a 520-min day; "down time" is Planned Downtime; Change Over already halved (Appendix A).
- Q8: Lost-time categories defined; all reduce Availability (FR-009).
- Q25: Change Over counts as 10 minutes of lost time (FR-015).
- Q31: A day with time logged but 0 Work points is a 0% working day. Only a day with nothing logged is a day off (FR-045, FR-045a).
- Q20: Performance = Efficiency: work done in the time that ran; the target is what to aim for (FR-046, FR-048). Changed 2026-12-14.
- Q21: The stop shortcut is global (FR-011a, NFR-002).
- Q24: Days off are excluded; weekly figures are pooled from summed minutes and points (FR-051 to FR-053).
- Q28: Early start and late finish both raise the target (FR-047).
- Q29: Over 100% sets an over-capacity flag with its own review report (FR-048, FR-043).
- Q1: Blocks are fixed at 20 minutes (FR-002).
- Q2: No breaks between cycles (FR-003a).
- Q3: Work scores 1, Rework scores 1 in a separate column, lost time scores nothing (FR-022, FR-023).
- Q5: Default day extended to 17:40, giving 26 whole blocks (FR-004).
- Q6: Extra time adds to the day's available time (FR-006a).
- Q7: Breaks and meetings are removed from available time (FR-032).
- Q9: Reminders at Planned Downtime and end of day. Uncategorised blocks default to System Down (FR-026, FR-027).
- Q10: Calendar repeats every 7 days (FR-034).
- Q11: Timer keeps running and auto-tags Planned Downtime blocks (FR-033).
- Q12: Categories are fixed; every block can have notes (FR-024, FR-025).
- Q13 / Q17: A stop of 5 minutes or less is ignored and counts as Work (FR-014).
- Q14: A stop crossing a cycle boundary counts as 1 block (FR-016).
- Q15: Change Over scores nothing (FR-023).
- Q16: 30 min = 2 blocks, 45 min = 2 blocks (FR-017).
- Q19: A Rework block scores 1 Work and 1 Rework (FR-022).
- Q22: Planned Downtime auto-switches over any running stop (FR-036).
- Q23: After Planned Downtime, the app returns to Work (FR-037).
- Q27: Target is 20 by default, plus 1 per 20 minutes of extended time (FR-047).
- Q4 / Q18: All OEE maths defined (FR-044, FR-048, FR-049, FR-050).
- Q30: Superseded by Q31 (FR-045, FR-045a).
- Q26: Efficiency = (Work − 0.5 × Rework) × cycle ÷ run time (FR-048). Was Work points ÷ Target until 2026-12-14.

## 10. Appendix A — Worked Test Data (Week 4)
_Sample week supplied by Tristan. Results calculated with FR-044, FR-048, FR-049, FR-050 and FR-051. Intended as the first set of unit tests._

**Data notes (confirmed):**
- The "Planned" column is **Planned Downtime** (breaks and meetings). The five category columns add up to lost time.
- Category values are **counted minutes**, so Change Over is already halved (10 min each, FR-015).
- Day length is **520 min** (09:00–17:40, FR-004), and the target is **20** each day.

**Input**

| Date | Week | Day min | Planned | System Down | Change Over | Idle | Management | Wait | Points | Rework |
|---|---|---|---|---|---|---|---|---|---|---|
| Jan 20 | 4 | 520 | 150 | 0 | 20 | 0 | 80 | 0 | 14 | 0 |
| Jan 21 | 4 | 520 | 110 | 60 | 10 | 0 | 50 | 0 | 11 | 1 |
| Jan 22 | 4 | 520 | 110 | 0 | 30 | 20 | 0 | 20 | 15 | 2 |
| Jan 23 | 4 | 520 | 90 | 0 | 20 | 0 | 0 | 0 | 18 | 0 |
| Jan 24 | 4 | 520 | 90 | 0 | 30 | 40 | 20 | 0 | 16 | 0 |

**Expected output**

| Date | Lost min | Planned run time | Availability | Efficiency | Quality | OEE |
|---|---|---|---|---|---|---|
| Jan 20 | 100 | 370 | 73.0% | 103.7% | 100.0% | 75.7% |
| Jan 21 | 120 | 410 | 70.7% | 72.4% | 95.5% | 48.9% |
| Jan 22 | 70 | 410 | 82.9% | 82.4% | 93.3% | 63.7% |
| Jan 23 | 20 | 430 | 95.3% | 87.8% | 100.0% | 83.7% |
| Jan 24 | 90 | 430 | 79.1% | 94.1% | 100.0% | 74.4% |
| **Week 4 (pooled)** | **400** | **2050** | **80.5%** | **87.9%** | **98.0%** | **69.3%** |

Efficiency is work minutes (points less half the Rework, × 20) over run time, planned run time less lost minutes (FR-048). Jan 20 has 280 work minutes in 270 run minutes, so it is over capacity. Until 2026-12-14 Efficiency was points ÷ target, and the week scored 74.0% Efficiency and 58.4% OEE.

_Weekly totals: 2,600 day min, 550 planned, 400 lost, 74 points against a target of 100, 3 rework._

## 11. Changelog
- 2026-10-25 — Skeleton created
- 2026-10-25 — Timer, day window, categories, downtime shortcut, leeway and block-counting rules (FR-001 to FR-017)
- 2026-10-25 — Rework and scoring columns (FR-018 to FR-023)
- 2026-10-25 — Resolved Q2, Q5–Q7 and Q9–Q15. Day now 09:00–17:40. Added notes, reminders, System Down default, Planned Downtime rules (FR-032 to FR-035), reports (FR-040 to FR-042), Rust desktop platform and Out of Scope. Restructured sections.
- 2026-10-25 — Planned Downtime auto-switch (FR-036)
- 2026-10-25 — Return to Work after Planned Downtime (FR-037)
- 2026-10-25 — Availability formula with worked example, and holiday rule (FR-044, FR-045)
- 2026-10-25 — Efficiency daily target constant, default 20 Work points (FR-046)
- 2026-10-25 — Efficiency formula added as stated; interpretation pending (Q26)
- 2026-10-25 — Target scales with extended time; Efficiency can exceed 100% with a warning (FR-047, FR-048)
- 2026-10-25 — Efficiency formula confirmed (Work ÷ Target). Added goals and the 12–14 point baseline.
- 2026-10-25 — Quality formula confirmed; full OEE formula and worked example (FR-049, FR-050)
- 2026-10-25 — Holiday rule now triggers on 0 Work points; all values 0, maths skipped (FR-045)
- 2026-10-25 — Early start raises target too (FR-047); global shortcut (FR-011a, NFR-002); over-capacity flag and report (FR-048, FR-043); pooled weekly figures excluding holidays (FR-051 to FR-053)
- 2026-10-25 — Defined the five lost-time categories; confirmed Change Over at 10 min; split the holiday rule into unlogged days (holiday) and zero-work days (0%) (FR-009, FR-045, FR-045a)
- 2026-10-26 — Zero-work day shows all values as 0 (FR-045a). Confirmed Management covers unplanned meetings (FR-009).
- 2026-10-26 — Added Appendix A: Week 4 worked test data with expected daily and weekly results
- 2026-10-26 — Appendix A recalculated on a 520-min day; data notes confirmed
- 2026-10-26 — Engine v0.1 built and tested. Corrected FR-050 example to 59.3%. Added Q33, Q34 and implementation notes.
- 2026-10-26 — Planned Downtime counted in whole 20-minute blocks (FR-038); engine updated
- 2026-10-26 — Shorter day drops the target by 1 per 20 minutes missed (FR-047a); engine updated
- 2026-11-01 — Weekly OEE goal, status and streak (FR-054)
- 2026-11-01 — Versioning rule: patch version +0.0.1 after each completed change; the owner decides bigger releases (NFR-003)
- 2026-12-03 — Target set together with the cycle time; Settings shows the most points possible and warns, without refusing, when the target is above it (FR-046a)
- 2026-12-03 — Versioning rule: only changes to code raise the patch version; docs-only changes don't (NFR-003)
- 2026-12-03 — Versioning rule: each commit that raises the version is tagged `v<version>`, for example `v1.1.9` (NFR-003)
- 2026-12-04 — "Day off" replaces "holiday" for a day with nothing logged, whatever the reason (FR-045, FR-051 to FR-053; GLOSSARY.md). The rule itself is unchanged
- 2026-12-04 — "Lost time" and "stop" replace "downtime" for unplanned time lost; "downtime" is kept only in Planned Downtime (FR-011 to FR-016, FR-023, FR-026, FR-027, FR-036, FR-044; GLOSSARY.md). Availability's "Downtime minutes" is now "Lost minutes". Nothing is scored differently
- 2026-12-09 — Blocks are one cycle time long, not a fixed 20 minutes (FR-002, FR-003); Extend adds one cycle time and says how long (FR-006). FR-013, FR-016, FR-017, FR-033, FR-038 and FR-047 say "block" where they said 20 minutes. Nothing is scored differently
- 2026-12-14 — Operating ranges for the daily and weekly figures, this week's and today's forecasts, and a mark to leave a day out of the range, and phases to compare consistency before and after a change of work (FR-055 to FR-055e; Q35, Q36)
- 2026-12-14 — Import of daily totals from a spreadsheet, scored like any day but without blocks (FR-056)
- 2026-12-14 — Efficiency is the work done in the time that ran: (Work − 0.5 × Rework) × cycle time ÷ run time, as in the owner's spreadsheet. The target is what to aim for and no longer part of Efficiency (FR-046, FR-048, FR-050, FR-043, Appendix A; Q20, Q26)
- 2026-12-14 — No point mark on a Work block: worked, but no Work point earned, so Efficiency drops (FR-010a)
