# Personal OEE

A personal work tracker that scores a working day in 20-minute blocks using Overall Equipment Effectiveness. This glossary holds the terms the persona and the product both rely on.

## Language

**Flow**:
A working pattern in which the planned number of Work points is delivered consistently from day to day and week to week, with few interruptions. Output that is predictable and slowly improving is in flow; output that is spiky compared with the person's good weeks is not. It is not a run of consecutive Work blocks.
_Avoid_: Focus, deep work, streak

### The day

**Working day**:
The time from a day's start to its finish, 09:00–17:40 by default, including any early start or extension.
_Avoid_: Shift, session

**Block**:
One fixed slice of the working day, one cycle time long, that is either Work, Lost time or Planned downtime. Blocks run back to back with no gaps.
_Avoid_: Cycle, Pomodoro, slot

**Cycle time**:
The length of one block, 20 minutes by default. Each day keeps the cycle time it was started with.
_Avoid_: Block size, interval

**Early start**:
Time worked before the default start, added to the day's available time and target.

**Extension**:
Time added after the default finish, added to the day's available time and target.
_Avoid_: Overtime

**End of day**:
The moment the person finishes the day; any lost block still uncategorised then becomes System Down.
_Avoid_: Finalise, close

**Day off**:
A day with nothing logged at all, for any reason: a weekend, a holiday, sick leave. It shows zeros and is left out of weekly and team figures.
_Avoid_: Holiday, empty day

**Zero-work day**:
A day with time logged but no Work points. It scores 0% and still counts in weekly and team figures.

### Blocks and losses

**Work block**:
A block spent on planned work; it earns one Work point.

**Lost time**:
Unplanned time in which work didn't happen, recorded in whole blocks and given one of the five lost-time categories. It reduces Availability.
_Avoid_: Downtime (keep that word for Planned downtime), unplanned downtime, waste

**Lost-time category**:
One of five fixed reasons for lost time: System Down, Change Over, Idle, Management or Wait.
_Avoid_: Tag, reason code

**System Down**:
Lost time when the computer or system can't be used or work isn't possible; also what uncategorised lost time becomes at end of day.

**Change Over**:
Lost time from switching between tasks. It shows as a full block but counts as half a block of loss.
_Avoid_: Context switch

**Idle**:
Lost time spent on a non-work task or an unscheduled break.

**Management**:
Lost time spent managing others or in an unplanned meeting about work rather than doing it.

**Wait**:
Lost time spent waiting for other people or a dependency.

**Planned downtime**:
Breaks and meetings set in the weekly calendar. Its blocks are taken out of available time and aren't a loss.
_Avoid_: Scheduled time, time off

**Leeway**:
The allowance under which a short stop doesn't count as lost time: 5 minutes on a 20-minute block, a quarter of a block in general.
_Avoid_: Grace period

**Rework**:
A mark on a Work block for work spent on errors or corrections. It counts as half a loss against Efficiency and against Quality.
_Avoid_: Error block, defect

**No point**:
A mark on a Work block that was worked but didn't finish its cycle's work. It scores no Work point; its time still counts as run time, so Efficiency drops. A block can't be both No point and Rework.
_Avoid_: Wasted block, slow block

### Scoring

**Work point**:
The score for one Work block.
_Avoid_: Point (alone, when Rework points are also in play), credit

**Target**:
The Work points a person aims for in a day, 20 by default. It rises or falls by one point for each whole block the day is longer or shorter than the default.
_Avoid_: Quota, goal (that is the weekly OEE goal)

**Most points possible**:
The whole blocks between the default start and finish at the current cycle time: the highest target a normal day can reach.
_Avoid_: Max points, capacity

**Availability**:
The share of planned working time not lost.

**Efficiency**:
The work done in the time that ran: Work points less half the Rework, as minutes, over the run time (day less planned and lost time). It goes above 100% only when the totals are wrong. The target is what to aim for and isn't part of it.
_Avoid_: Performance, productivity

**Quality**:
The share of Work points not lost to rework.

**OEE**:
Availability × Efficiency × Quality for a day, a week or a team.
_Avoid_: Score, productivity

**Over-capacity**:
A day whose Efficiency is above 100%: more work than its run time, which only wrong totals can give. Flagged so it can be checked and corrected.
_Avoid_: Overachieving

**Pooled**:
Figures made by adding up the minutes and points of every counted day and applying the formulas once, never by averaging percentages.
_Avoid_: Averaged, aggregated

**Weekly OEE goal**:
The pooled weekly OEE the person aims for, 85% by default, which a week has Met, is On track for, is Behind on or has Not met.
_Avoid_: Target (that is daily Work points)

**Streak**:
The number of weeks in a row that met the weekly OEE goal.
_Avoid_: Run, flow

### Teams

**Team**:
A group of people who pool their days into shared figures, all on one cycle time and target. Figures are never pooled across teams.
_Avoid_: Group, squad, workspace

**Member**:
A person in a team. Everyone in the team sees every member's figures.
_Avoid_: User, participant

**Former member**:
Someone who has left a team; their days up to their last day stay in its figures.
_Avoid_: Ex-member, inactive member

**Membership**:
A person's time in one team, from the day it starts to their last day in it. A person is in at most one team on any day.

**Move**:
Changing from one team to another. It starts today if today hasn't been started, otherwise tomorrow, and days before it stay with the old team.
_Avoid_: Transfer, switch team

**Waiting move**:
A move or join that hasn't started yet and can still be cancelled.
_Avoid_: Pending move, scheduled move

**Team day summary**:
The totals of one member's day, shared with their team: minutes, losses, points and target, never the blocks themselves.
_Avoid_: Team copy, snapshot, upload

**Publish**:
To send a day's summary to its team, which happens whenever the day is saved inside the edit window.
_Avoid_: Sync, upload, submit

**Revision**:
How many times a member's summary for a day has changed; the highest one counts.
_Avoid_: Version (that is the app or the rules)

**Edit window**:
How many days back a member's changes still reach the team, 14 by default and set per team.
_Avoid_: Lock period, grace period

**Locked**:
A day older than the team's edit window: it can still be changed on the person's computer, but the team keeps the summary it has.
_Avoid_: Frozen, closed

**Withdrawn**:
A summary taken back out of the team because its day was deleted inside the edit window.
_Avoid_: Retracted, unpublished

**Member-day**:
One member's day that counts (not a day off), the unit team figures count ("pooled from 9 member-days of 3 members").
_Avoid_: Person-day, man-day

**Team figures**:
A team's OEE and factors, pooled from its members' summaries for a day or a week.
_Avoid_: Team average, team score

**Rules version**:
The version of the scoring rules a summary was made with; a week that mixes versions is shown as mixed.
_Avoid_: Scoring version, algorithm version

**Shared folder**:
The synced folder (Dropbox first) that holds a team's settings and its members' summaries. Access to the folder is what makes someone part of the team.
_Avoid_: Team drive, workspace

**Lead**:
Not a role. Whoever takes the team's figures to management simply reads the Team tab or the team report like any member.
_Avoid_: Manager, admin, owner
