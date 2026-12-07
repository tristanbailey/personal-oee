//! Weekly figures and report helpers.

use crate::category::LostCategory;
use crate::metrics::{DayInputs, DayResult, Metrics};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeekReport {
    /// Days that counted (days off excluded).
    pub days_counted: usize,
    /// Pooled minutes and points; `totals.losses` is the weekly loss breakdown.
    pub totals: DayInputs,
    pub metrics: Metrics,
}

/// Weekly report from each day of the week (`None` = nothing logged).
///
/// - FR-051: minutes and points are summed, then the formulas applied once.
/// - FR-052: days off are left out.
/// - FR-053: a week of only days off is all zeros.
pub fn week_report<'a, I>(days: I) -> WeekReport
where
    I: IntoIterator<Item = Option<&'a DayInputs>>,
{
    let mut totals = DayInputs::default();
    let mut days_counted = 0;
    for day in days.into_iter().flatten() {
        totals += *day;
        days_counted += 1;
    }
    let metrics = if days_counted == 0 {
        Metrics::ZERO
    } else {
        Metrics::from_inputs(&totals)
    };
    WeekReport {
        days_counted,
        totals,
        metrics,
    }
}

/// FR-043: the days flagged as over capacity, for review and correction.
pub fn over_capacity_days<T>(days: &[(T, DayResult)]) -> Vec<&T> {
    days.iter()
        .filter(|(_, r)| r.metrics.over_capacity)
        .map(|(key, _)| key)
        .collect()
}

/// What a bar in the waterfall stands for (D-64).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    /// Day minutes less Planned Downtime (FR-032, FR-044).
    Available,
    /// Minutes lost to one category, Change Over already halved (FR-015).
    Lost(LostCategory),
    /// Available less every lost minute.
    Worked,
}

/// One bar of the waterfall: it spans `from` to `to` minutes. The first and
/// last bars stand on 0; a lost step falls from the level before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub kind: StepKind,
    pub from: u32,
    pub to: u32,
}

impl Step {
    pub fn minutes(&self) -> u32 {
        self.from.abs_diff(self.to)
    }
}

/// D-64: the waterfall from available time to worked time for pooled totals.
///
/// Available, then one falling step for every lost-time category, in the
/// fixed order of FR-009, then Worked. A category with no minutes still has a
/// step, of 0, so weeks always show the same bars. Worked ÷ Available is the
/// Availability of FR-044. No available time (a week of days off) gives no
/// steps. Rework costs Quality, not time, so it has no step.
pub fn waterfall(totals: &DayInputs) -> Vec<Step> {
    let available = totals.day_minutes.saturating_sub(totals.planned_minutes);
    if available == 0 {
        return Vec::new();
    }
    let mut steps = vec![Step { kind: StepKind::Available, from: 0, to: available }];
    let mut level = available;
    for c in LostCategory::ALL {
        let minutes = totals.losses.get(c).min(level);
        steps.push(Step { kind: StepKind::Lost(c), from: level, to: level - minutes });
        level -= minutes;
    }
    steps.push(Step { kind: StepKind::Worked, from: 0, to: level });
    steps
}
