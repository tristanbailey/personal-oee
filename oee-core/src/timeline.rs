//! A day's blocks (20 minutes by default, set per day by its cycle time).
//!
//! A [`DayRecord`] stores only the facts: the day window, the planned windows,
//! the downtime stops, and the user's edits (categories, rework, notes). The
//! blocks are rebuilt from those facts every time, so changing the end time or
//! recategorising never leaves stale state behind.

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;
use std::fmt;

use crate::calendar::PlannedWindow;
use crate::category::{LossMinutes, LostCategory, PlannedKind};
use crate::metrics::DayInputs;
use crate::rules::{default_cycle, deserialize_cycle, lost_blocks_in, Settings, BLOCK_MINUTES};

/// A downtime stop, from shortcut-on to shortcut-off (FR-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DowntimeEvent {
    pub start: u32,
    pub end: u32,
}

/// What the user has changed on a block, keyed by the block's start minute.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct BlockEdit {
    /// Overrides what the block would otherwise be, for back-filling a day.
    #[serde(default)]
    force: Option<BlockType>,
    category: Option<LostCategory>,
    rework: bool,
    /// FR-010a: a Work block worked but without its point. Left out of files
    /// when false, so days saved before it existed read the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_point: bool,
    note: Option<String>,
}

/// What the user can turn any block into after the fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockType {
    Work,
    Lost,
    Planned(PlannedKind),
}

/// One change applied to several blocks at once (see [`DayRecord::apply_bulk`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkChange {
    /// Turn blocks into Work, Lost time or Planned.
    Type(BlockType),
    /// Categorise lost blocks only.
    Category(LostCategory),
    /// Mark or unmark Work blocks only.
    Rework(bool),
    /// Mark or unmark Work blocks as No point only (FR-010a).
    NoPoint(bool),
}

/// How many of the chosen blocks took a bulk change, and how many couldn't.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BulkOutcome {
    pub applied: u32,
    pub skipped: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// FR-008, FR-019, FR-010a: Work, optionally marked as Rework, or as
    /// No point (worked, but its point wasn't earned). Never both.
    Work { rework: bool, no_point: bool },
    /// FR-012: lost time. `None` until categorised.
    Lost { category: Option<LostCategory> },
    /// FR-033: auto-tagged Planned Downtime.
    Planned(PlannedKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub start: u32,
    pub end: u32,
    pub kind: BlockKind,
    /// FR-025.
    pub note: Option<String>,
}

impl Block {
    /// The category used in the maths. FR-027: uncategorised counts as System Down.
    pub fn effective_category(&self) -> Option<LostCategory> {
        match self.kind {
            BlockKind::Lost { category } => Some(category.unwrap_or(LostCategory::SystemDown)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    /// No block starts at that minute.
    NoSuchBlock,
    /// Categories only apply to lost-time blocks.
    NotLostTime,
    /// Rework only applies to Work blocks (FR-019).
    NotWork,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoSuchBlock => "no block starts at that time",
            Self::NotLostTime => "only lost-time blocks can be categorised",
            Self::NotWork => "only Work blocks can be marked as Rework",
        })
    }
}

impl std::error::Error for EditError {}

/// Why a day's start couldn't be moved later (see [`DayRecord::trim_start_to`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimError {
    /// The new start must be later than the day's current start.
    NotLater,
    /// The new start must sit on the day's 20-minute grid.
    OffGrid,
    /// The day keeps at least one block, so the new start must be before the finish.
    NoBlocksLeft,
}

impl fmt::Display for TrimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotLater => "the new start must be later than the day's start",
            Self::OffGrid => "the new start must fall on the day's 20-minute blocks",
            Self::NoBlocksLeft => "the new start must leave at least one block before the finish",
        })
    }
}

impl std::error::Error for TrimError {}

/// Everything recorded for one working day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayRecord {
    pub start: u32,
    pub end: u32,
    pub planned: Vec<PlannedWindow>,
    pub downtime: Vec<DowntimeEvent>,
    /// FR-027: set once the user has finished the day.
    #[serde(default)]
    pub finalised: bool,
    /// Start of a stop that is still running, so a restart can pick it up.
    /// Kept in step with the mode by the tracker.
    #[serde(default)]
    pub down_since: Option<u32>,
    /// D-61: minutes in one block, copied from the settings when the day was
    /// started. Days saved before it existed are 20.
    #[serde(default = "default_cycle", deserialize_with = "deserialize_cycle")]
    pub cycle_minutes: u32,
    /// The settings this day was started with. Its target is scored against
    /// these, so changing the settings later doesn't rewrite past days. Days
    /// saved without it use whatever settings are passed in.
    #[serde(default)]
    pub scored_with: Option<Settings>,
    /// T-08: the team this day counts for, set when it was started. Days
    /// with none fall back to the person's team for the date (days saved
    /// before T-08); a day recorded for one team is never published to another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<crate::team::TeamId>,
    /// FR-055d: left out of the operating range and the forecasts (a day of
    /// illness, travel or setup). It still counts in every score and report.
    /// Days saved before it existed load with it off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leave_out_of_range: bool,
    edits: BTreeMap<u32, BlockEdit>,
}

impl DayRecord {
    /// Planned windows are snapped outwards to the day's 20-minute grid, so a
    /// 09:30–10:00 meeting on a 09:00 start becomes 09:20–10:00 (40 min).
    pub fn new(start: u32, end: u32, planned: Vec<PlannedWindow>) -> Self {
        Self::with_cycle(start, end, planned, BLOCK_MINUTES)
    }

    /// Like [`DayRecord::new`], with the day's own cycle time (D-61).
    pub fn with_cycle(start: u32, end: u32, planned: Vec<PlannedWindow>, cycle: u32) -> Self {
        assert!(end > start, "day must end after it starts");
        assert!(cycle > 0, "cycle time must be positive");
        let mut planned: Vec<_> = planned.into_iter().map(|w| snap(w, start, cycle)).collect();
        planned.sort_by_key(|w| w.start);
        Self {
            start,
            end,
            planned,
            downtime: Vec::new(),
            finalised: false,
            down_since: None,
            cycle_minutes: cycle,
            scored_with: None,
            team: None,
            leave_out_of_range: false,
            edits: BTreeMap::new(),
        }
    }

    pub fn add_downtime(&mut self, start: u32, end: u32) {
        if end > start {
            self.downtime.push(DowntimeEvent { start, end });
        }
    }

    /// Remove every block before `new_start` by making the day start there.
    /// Edits on those blocks go, stops are clipped to the new start, and planned
    /// windows that ended before it are dropped. The day's target shrinks with it.
    pub fn trim_start_to(&mut self, new_start: u32) -> Result<(), TrimError> {
        if new_start <= self.start {
            return Err(TrimError::NotLater);
        }
        if (new_start - self.start) % self.cycle_minutes != 0 {
            return Err(TrimError::OffGrid);
        }
        if new_start >= self.end {
            return Err(TrimError::NoBlocksLeft);
        }
        self.start = new_start;
        self.edits.retain(|&s, _| s >= new_start);
        self.downtime.retain(|d| d.end > new_start);
        for d in &mut self.downtime {
            d.start = d.start.max(new_start);
        }
        self.planned.retain(|w| w.end > new_start);
        for w in &mut self.planned {
            w.start = w.start.max(new_start);
        }
        Ok(())
    }

    /// Number of whole blocks of the day's cycle time in the day.
    pub fn slot_count(&self) -> u32 {
        (self.end - self.start) / self.cycle_minutes
    }

    /// FR-032: planned minutes inside the day, overlaps merged.
    pub fn planned_minutes(&self) -> u32 {
        self.planned_minutes_until(self.end)
    }

    /// Planned minutes that have happened by `until`. A block the user has
    /// turned into Work or Lost no longer counts as planned, and one turned
    /// into Planned always does.
    fn planned_minutes_until(&self, until: u32) -> u32 {
        let end = self.end.min(until);
        let mut total = self.planned_in(self.start, end);
        for (&s, edit) in &self.edits {
            let Some(force) = edit.force else { continue };
            let e = (s + self.cycle_minutes).min(end);
            total -= self.planned_in(s, e);
            if matches!(force, BlockType::Planned(_)) && s >= self.start && e > s {
                total += e - s;
            }
        }
        total
    }

    /// Planned minutes within `from..to`, overlaps merged.
    fn planned_in(&self, from: u32, to: u32) -> u32 {
        let mut total = 0;
        let mut covered_to = from;
        for w in &self.planned {
            let s = w.start.max(covered_to).max(from);
            let e = w.end.min(to);
            if e > s {
                total += e - s;
                covered_to = e;
            }
        }
        total
    }

    /// The part of a stop that counts: inside the day, and never inside Planned
    /// Downtime. FR-036: a planned window starting mid-stop ends the stop there.
    fn effective(&self, ev: DowntimeEvent) -> Option<(u32, u32)> {
        let mut s = ev.start.max(self.start);
        let mut e = ev.end.min(self.end);
        for w in &self.planned {
            if w.contains(s) {
                s = w.end;
            }
            if w.start > s && w.start < e {
                e = w.start;
            }
        }
        (e > s).then_some((s, e))
    }

    /// All blocks for the whole day.
    pub fn blocks(&self) -> Vec<Block> {
        self.blocks_until(self.end)
    }

    /// Blocks that have finished by `until`.
    pub fn blocks_until(&self, until: u32) -> Vec<Block> {
        let n = self.slot_count() as usize;
        let slot = |i: usize| {
            let s = self.start + i as u32 * self.cycle_minutes;
            (s, s + self.cycle_minutes)
        };

        // 1. Planned Downtime. Windows are already on the grid (see `new`), so a
        //    slot is either fully planned or not planned at all.
        let mut kinds: Vec<Option<BlockKind>> = (0..n)
            .map(|i| {
                let (s, e) = slot(i);
                let best = self
                    .planned
                    .iter()
                    .map(|w| (overlap(s, e, w.start, w.end), w.kind))
                    .max_by_key(|(o, _)| *o)?;
                let planned: u32 = self
                    .planned
                    .iter()
                    .map(|w| overlap(s, e, w.start, w.end))
                    .sum();
                (planned > 0).then_some(BlockKind::Planned(best.1))
            })
            .collect();

        // 2. Lost blocks: each stop takes `lost_blocks(duration)` slots, choosing
        //    the free slots it overlaps most (FR-016, FR-017).
        for ev in &self.downtime {
            let Some((s, e)) = self.effective(*ev) else {
                continue;
            };
            let needed = lost_blocks_in(e - s, self.cycle_minutes) as usize;
            if needed == 0 {
                continue;
            }
            let mut candidates: Vec<(u32, u32, usize)> = (0..n)
                .filter(|&i| kinds[i].is_none())
                .map(|i| {
                    let (bs, be) = slot(i);
                    let o = overlap(bs, be, s, e);
                    let distance = if o > 0 {
                        0
                    } else {
                        bs.abs_diff(s).min(be.abs_diff(e))
                    };
                    (o, distance, i)
                })
                .collect();
            candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            for &(_, _, i) in candidates.iter().take(needed) {
                kinds[i] = Some(BlockKind::Lost { category: None });
            }
        }

        // 3. Everything else is Work. Apply edits.
        (0..n)
            .map(|i| {
                let (s, e) = slot(i);
                let edit = self.edits.get(&s);
                let kind = match (edit.and_then(|x| x.force), kinds[i]) {
                    (Some(BlockType::Work), _) => BlockKind::Work {
                        rework: edit.is_some_and(|x| x.rework),
                        no_point: edit.is_some_and(|x| x.no_point),
                    },
                    (Some(BlockType::Lost), _) => BlockKind::Lost {
                        category: edit.and_then(|x| x.category),
                    },
                    (Some(BlockType::Planned(k)), _) => BlockKind::Planned(k),
                    (None, None) => BlockKind::Work {
                        rework: edit.is_some_and(|x| x.rework),
                        no_point: edit.is_some_and(|x| x.no_point),
                    },
                    (None, Some(BlockKind::Lost { .. })) => BlockKind::Lost {
                        category: edit.and_then(|x| x.category),
                    },
                    (None, Some(k)) => k,
                };
                Block {
                    start: s,
                    end: e,
                    kind,
                    note: edit.and_then(|x| x.note.clone()),
                }
            })
            .filter(|b| b.end <= until)
            .collect()
    }

    fn block_at(&self, start: u32) -> Result<Block, EditError> {
        self.blocks()
            .into_iter()
            .find(|b| b.start == start)
            .ok_or(EditError::NoSuchBlock)
    }

    /// Turn a block into Work or Lost time, or `None` to go back to what the
    /// day's events and calendar make it. For back-filling or correcting a day.
    pub fn set_type(&mut self, block_start: u32, ty: Option<BlockType>) -> Result<(), EditError> {
        self.block_at(block_start)?;
        // Choosing what the block already is without edits needs no override.
        let mut unedited = self.clone();
        unedited.edits.clear();
        let auto = unedited.block_at(block_start)?.kind;
        let same = match (ty, auto) {
            (Some(BlockType::Work), BlockKind::Work { .. }) => true,
            (Some(BlockType::Lost), BlockKind::Lost { .. }) => true,
            (Some(BlockType::Planned(a)), BlockKind::Planned(b)) => a == b,
            _ => false,
        };
        self.edits.entry(block_start).or_default().force = if same { None } else { ty };
        Ok(())
    }

    /// Set the category of a lost block (FR-012).
    pub fn categorise(
        &mut self,
        block_start: u32,
        category: LostCategory,
    ) -> Result<(), EditError> {
        match self.block_at(block_start)?.kind {
            BlockKind::Lost { .. } => {
                self.edits.entry(block_start).or_default().category = Some(category);
                Ok(())
            }
            _ => Err(EditError::NotLostTime),
        }
    }

    /// Mark or unmark a Work block as Rework (FR-019). Marking it clears
    /// No point, since Rework is a mark on a point that was earned.
    pub fn set_rework(&mut self, block_start: u32, rework: bool) -> Result<(), EditError> {
        match self.block_at(block_start)?.kind {
            BlockKind::Work { .. } => {
                let edit = self.edits.entry(block_start).or_default();
                edit.rework = rework;
                if rework {
                    edit.no_point = false;
                }
                Ok(())
            }
            _ => Err(EditError::NotWork),
        }
    }

    /// Mark or unmark a Work block as No point (FR-010a): worked, but its
    /// cycle's work wasn't finished, so it earns no Work point while its
    /// minutes still count as run time. Marking it clears Rework.
    pub fn set_no_point(&mut self, block_start: u32, no_point: bool) -> Result<(), EditError> {
        match self.block_at(block_start)?.kind {
            BlockKind::Work { .. } => {
                let edit = self.edits.entry(block_start).or_default();
                edit.no_point = no_point;
                if no_point {
                    edit.rework = false;
                }
                Ok(())
            }
            _ => Err(EditError::NotWork),
        }
    }

    /// Set or clear a block's note (FR-025).
    pub fn set_note(&mut self, block_start: u32, note: Option<String>) -> Result<(), EditError> {
        self.block_at(block_start)?;
        self.edits.entry(block_start).or_default().note = note.filter(|n| !n.trim().is_empty());
        Ok(())
    }

    /// Apply one change to many blocks, each as one edit. A block that can't
    /// take the change (a category on Work, Rework on lost time, an unknown
    /// start) is skipped and counted; the rest are still changed.
    pub fn apply_bulk(&mut self, block_starts: &[u32], change: BulkChange) -> BulkOutcome {
        let mut outcome = BulkOutcome::default();
        let starts: std::collections::BTreeSet<u32> = block_starts.iter().copied().collect();
        for s in starts {
            let done = match change {
                BulkChange::Type(t) => self.set_type(s, Some(t)),
                BulkChange::Category(c) => self.categorise(s, c),
                BulkChange::Rework(r) => self.set_rework(s, r),
                BulkChange::NoPoint(on) => self.set_no_point(s, on),
            };
            match done {
                Ok(()) => outcome.applied += 1,
                Err(_) => outcome.skipped += 1,
            }
        }
        outcome
    }

    /// Start minutes of lost blocks still waiting for a category (FR-026).
    pub fn uncategorised(&self) -> Vec<u32> {
        self.blocks()
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Lost { category: None }))
            .map(|b| b.start)
            .collect()
    }

    /// FR-027: at end of day, anything still uncategorised becomes System Down.
    pub fn finalise(&mut self) {
        for start in self.uncategorised() {
            self.edits.entry(start).or_default().category = Some(LostCategory::SystemDown);
        }
        self.finalised = true;
    }

    /// Totals for the OEE maths.
    pub fn inputs(&self, settings: &Settings) -> DayInputs {
        self.inputs_until(settings, self.end)
    }

    /// Totals for a day still in progress (FR-044, FR-048): day minutes, planned
    /// minutes and blocks are clipped to the end of the last block finished by
    /// `until`. Time in the block still running isn't counted yet, so the live
    /// figures move once per block and Efficiency doesn't dip while that block
    /// has no work to show. The target stays the full day's target.
    pub fn inputs_until(&self, settings: &Settings, until: u32) -> DayInputs {
        let until = if until < self.end {
            let done = until.saturating_sub(self.start) / self.cycle_minutes;
            self.start + done * self.cycle_minutes
        } else {
            until
        };
        let mut settings = *self.scored_with.as_ref().unwrap_or(settings);
        // The day's own cycle time decides its target, whatever the setting is now.
        settings.cycle_minutes = self.cycle_minutes;
        let mut losses = LossMinutes::default();
        let mut work_points = 0;
        let mut rework_points = 0;
        for b in self.blocks_until(until) {
            match b.kind {
                // FR-010a: a No point block is run time without a point.
                BlockKind::Work { no_point: true, .. } => {}
                BlockKind::Work { rework, .. } => {
                    work_points += 1;
                    rework_points += u32::from(rework);
                }
                BlockKind::Lost { .. } => {
                    let c = b.effective_category().expect("lost block");
                    losses.add(c, c.downtime_minutes(self.cycle_minutes));
                }
                BlockKind::Planned(_) => {}
            }
        }
        DayInputs {
            day_minutes: self.end.min(until).saturating_sub(self.start),
            planned_minutes: self.planned_minutes_until(until),
            losses,
            work_points,
            rework_points,
            target_points: settings.target_points(self.start, self.end),
            work_minutes: work_points * self.cycle_minutes,
            rework_minutes: rework_points * self.cycle_minutes,
        }
    }
}

/// Snap a planned window outwards to whole 20-minute blocks from `day_start`
/// (FR-038), the way a day counts it.
pub fn snap(mut w: PlannedWindow, day_start: u32, cycle: u32) -> PlannedWindow {
    let down = |t: u32| {
        if t <= day_start {
            t
        } else {
            day_start + (t - day_start) / cycle * cycle
        }
    };
    let up = |t: u32| {
        if t <= day_start {
            t
        } else {
            day_start + (t - day_start).div_ceil(cycle) * cycle
        }
    };
    w.start = down(w.start);
    w.end = up(w.end);
    w
}

fn overlap(a_start: u32, a_end: u32, b_start: u32, b_end: u32) -> u32 {
    a_end.min(b_end).saturating_sub(a_start.max(b_start))
}
