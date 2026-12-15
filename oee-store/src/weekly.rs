//! Weekly figures built from saved days (FR-051 to FR-053, FR-043): shared by
//! the Week tab and the command-line tool so both give the same numbers.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use oee_core::export::{ExportDay, ImportedTotals};
use oee_core::{
    day_result, goal_streak, over_capacity_days, week_report, weekly_series, DayInputs, DayRecord, DayResult,
    Settings, WeekPoint, WeekReport,
};

use crate::imported::ImportedDay;

/// A saved day the weekly figures can score: a day logged in the app, or a
/// day imported from a spreadsheet (FR-056), which has totals but no blocks.
pub trait Scored {
    /// The day's totals. Today's unfinished day counts only what has happened
    /// by `now`; other days count in full.
    fn day_inputs(&self, is_today: bool, now: u32, settings: &Settings) -> DayInputs;
    fn cycle_minutes(&self) -> u32;
    /// The day as an export row for `date`.
    fn to_export(&self, date: NaiveDate, is_today: bool, now: u32) -> ExportDay;
    /// True for a day imported from a spreadsheet.
    fn is_imported(&self) -> bool {
        false
    }
    /// FR-055d: marked to leave out of the operating range and forecasts.
    fn left_out_of_range(&self) -> bool {
        false
    }
}

impl Scored for DayRecord {
    fn day_inputs(&self, is_today: bool, now: u32, settings: &Settings) -> DayInputs {
        if !is_today {
            return self.inputs(settings);
        }
        live(self, now).inputs_until(settings, now)
    }
    fn cycle_minutes(&self) -> u32 {
        self.cycle_minutes
    }
    fn left_out_of_range(&self) -> bool {
        self.leave_out_of_range
    }
    fn to_export(&self, date: NaiveDate, is_today: bool, now: u32) -> ExportDay {
        let (record, until) = if is_today { (live(self, now), now) } else { (self.clone(), self.end) };
        ExportDay { date: date.to_string(), record: Some(record), until, imported: None }
    }
}

impl Scored for ImportedDay {
    fn day_inputs(&self, _is_today: bool, _now: u32, _settings: &Settings) -> DayInputs {
        self.inputs()
    }
    fn cycle_minutes(&self) -> u32 {
        self.cycle_minutes
    }
    fn to_export(&self, date: NaiveDate, _is_today: bool, _now: u32) -> ExportDay {
        ExportDay {
            date: date.to_string(),
            record: None,
            until: 0,
            imported: Some(ImportedTotals { inputs: self.inputs(), cycle_minutes: self.cycle_minutes }),
        }
    }
    fn is_imported(&self) -> bool {
        true
    }
}

/// A day logged in the app, or an imported one. A day logged in the app
/// always wins over an imported row for the same date (FR-056).
#[derive(Debug, Clone, PartialEq)]
pub enum SavedDay {
    Logged(DayRecord),
    Imported(ImportedDay),
}

impl SavedDay {
    /// The day's record, if it was logged in the app.
    pub fn record(&self) -> Option<&DayRecord> {
        match self {
            SavedDay::Logged(r) => Some(r),
            SavedDay::Imported(_) => None,
        }
    }
}

impl Scored for SavedDay {
    fn day_inputs(&self, is_today: bool, now: u32, settings: &Settings) -> DayInputs {
        match self {
            SavedDay::Logged(r) => r.day_inputs(is_today, now, settings),
            SavedDay::Imported(i) => i.day_inputs(is_today, now, settings),
        }
    }
    fn cycle_minutes(&self) -> u32 {
        match self {
            SavedDay::Logged(r) => r.cycle_minutes,
            SavedDay::Imported(i) => i.cycle_minutes,
        }
    }
    fn to_export(&self, date: NaiveDate, is_today: bool, now: u32) -> ExportDay {
        match self {
            SavedDay::Logged(r) => r.to_export(date, is_today, now),
            SavedDay::Imported(i) => i.to_export(date, is_today, now),
        }
    }
    fn is_imported(&self) -> bool {
        matches!(self, SavedDay::Imported(_))
    }
    fn left_out_of_range(&self) -> bool {
        matches!(self, SavedDay::Logged(r) if r.leave_out_of_range)
    }
}

/// Today's record with a stop still running counted up to `now`.
pub(crate) fn live(record: &DayRecord, now: u32) -> DayRecord {
    let mut live = record.clone();
    if let Some(since) = live.down_since {
        live.add_downtime(since, now);
    }
    live
}

/// The Monday of the week containing `date`.
pub fn week_start(date: NaiveDate) -> NaiveDate {
    date - Duration::days(i64::from(date.weekday().num_days_from_monday()))
}

pub fn prev_week(monday: NaiveDate) -> NaiveDate {
    monday - Duration::days(7)
}

pub fn next_week(monday: NaiveDate) -> NaiveDate {
    monday + Duration::days(7)
}

/// A day with a saved record is a working day.
pub fn working_days<D>(days: &[(NaiveDate, Option<D>)]) -> usize {
    days.iter().filter(|(_, r)| r.is_some()).count()
}

/// One day's totals. Today's unfinished day counts only what has happened by
/// `now`, including a stop that is still running; other days count in full.
pub fn day_inputs<D: Scored>(day: &D, is_today: bool, now: u32, settings: &Settings) -> DayInputs {
    day.day_inputs(is_today, now, settings)
}

/// FR-051 to FR-053: the pooled report for the week's saved days.
pub fn report<D: Scored>(
    days: &[(NaiveDate, Option<D>)],
    today: NaiveDate,
    now: u32,
    settings: &Settings,
) -> WeekReport {
    let inputs: Vec<Option<DayInputs>> = days
        .iter()
        .map(|(date, r)| r.as_ref().map(|r| day_inputs(r, *date == today, now, settings)))
        .collect();
    week_report(inputs.iter().map(|i| i.as_ref()))
}

/// Every working week from `first` (a Monday) up to today, oldest first.
pub fn series_from<D: Scored>(
    all_days: &[(NaiveDate, D)],
    first: NaiveDate,
    today: NaiveDate,
    now: u32,
    settings: &Settings,
) -> Vec<WeekPoint<NaiveDate>> {
    weekly_series(
        all_days
            .iter()
            .filter(|(date, _)| week_start(*date) >= first && *date <= today)
            .map(|(date, r)| (week_start(*date), Some(day_inputs(r, *date == today, now, settings)))),
    )
}

/// The days a week's table shows: Monday to Friday always, Saturday and
/// Sunday only when something was logged.
pub fn table_days<D>(days: &[(NaiveDate, Option<D>)]) -> Vec<&(NaiveDate, Option<D>)> {
    days.iter()
        .filter(|(date, r)| r.is_some() || !matches!(date.weekday(), Weekday::Sat | Weekday::Sun))
        .collect()
}

/// Rework in minutes: each day's rework blocks times that day's own cycle time.
pub fn rework_minutes<D: Scored>(
    days: &[(NaiveDate, Option<D>)],
    today: NaiveDate,
    now: u32,
    settings: &Settings,
) -> u32 {
    days.iter()
        .filter_map(|(date, r)| r.as_ref().map(|r| day_inputs(r, *date == today, now, settings).rework_points * r.cycle_minutes()))
        .sum()
}

/// FR-054: the Streak, the weeks in a row up to this one that met the weekly
/// OEE goal of `goal_percent`. Looks back over every saved week.
pub fn streak<D: Scored>(
    all_days: &[(NaiveDate, D)],
    today: NaiveDate,
    now: u32,
    settings: &Settings,
    goal_percent: u32,
) -> u32 {
    let every = series_from(all_days, NaiveDate::MIN, today, now, settings);
    goal_streak(&every, goal_percent, week_start(today))
}

/// The Monday of the oldest week in a chart of `weeks` weeks ending at `current_monday`.
pub fn first_monday(current_monday: NaiveDate, weeks: u32) -> NaiveDate {
    current_monday - Duration::days(7 * i64::from(weeks.saturating_sub(1)))
}

/// A saved day scored for review.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredDay {
    pub date: NaiveDate,
    pub inputs: DayInputs,
    pub result: DayResult,
}

/// FR-043: every saved day with Efficiency over 100%, newest first.
pub fn over_capacity<D: Scored>(
    all_days: &[(NaiveDate, D)],
    today: NaiveDate,
    now: u32,
    settings: &Settings,
) -> Vec<ScoredDay> {
    let scored: Vec<ScoredDay> = all_days
        .iter()
        .map(|(date, r)| {
            let inputs = day_inputs(r, *date == today, now, settings);
            ScoredDay { date: *date, inputs, result: day_result(Some(&inputs)) }
        })
        .collect();
    let pairs: Vec<(usize, DayResult)> = scored.iter().enumerate().map(|(i, d)| (i, d.result)).collect();
    let mut rows: Vec<ScoredDay> = over_capacity_days(&pairs)
        .into_iter()
        .map(|&i| scored[i].clone())
        .collect();
    rows.sort_by(|a, b| b.date.cmp(&a.date));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::hm;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, day).unwrap()
    }

    fn rec() -> DayRecord {
        DayRecord::new(hm(9, 0), hm(17, 40), vec![])
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_start(d(29)), d(26));
        assert_eq!(week_start(d(26)), d(26));
        assert_eq!(week_start(NaiveDate::from_ymd_opt(2026, 11, 1).unwrap()), d(26));
        assert_eq!(prev_week(d(26)), d(19));
        assert_eq!(next_week(d(26)), NaiveDate::from_ymd_opt(2026, 11, 2).unwrap());
    }

    #[test]
    fn a_week_pools_only_saved_days() {
        let days = vec![(d(26), Some(rec())), (d(27), None), (d(28), Some(rec()))];
        assert_eq!(working_days(&days), 2);
        let r = report(&days, d(30), hm(12, 0), &Settings::default());
        assert_eq!(r.days_counted, 2);
        assert_eq!(r.totals.target_points, 40);
    }

    #[test]
    fn today_counts_only_up_to_now() {
        let settings = Settings::default();
        let r = rec();
        let live = day_inputs(&r, true, hm(10, 0), &settings);
        let full = day_inputs(&r, false, hm(10, 0), &settings);
        assert_eq!(live.work_points, 3);
        assert_eq!(full.work_points, 26);
    }

    #[test]
    fn the_first_monday_of_a_chart() {
        assert_eq!(first_monday(d(26), 1), d(26));
        assert_eq!(first_monday(d(26), 4), NaiveDate::from_ymd_opt(2026, 10, 5).unwrap());
    }

    #[test]
    fn one_point_per_working_week() {
        let all = vec![(d(19), rec()), (d(20), rec()), (d(26), rec())];
        let s = series_from(&all, d(19), d(30), hm(12, 0), &Settings::default());
        assert_eq!(s.iter().map(|p| (p.week, p.days_counted)).collect::<Vec<_>>(), vec![(d(19), 2), (d(26), 1)]);
        let s = series_from(&all, d(26), d(30), hm(12, 0), &Settings::default());
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn the_table_shows_weekdays_always_and_the_weekend_only_when_logged() {
        // Mon 26 Oct to Sun 1 Nov, with only Wednesday and Sunday logged.
        let week: Vec<(NaiveDate, Option<DayRecord>)> = (0..7)
            .map(|i| {
                let date = d(26) + Duration::days(i);
                (date, [2, 6].contains(&i).then(rec))
            })
            .collect();
        let shown: Vec<NaiveDate> = table_days(&week).into_iter().map(|(date, _)| *date).collect();
        let sunday = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        assert_eq!(shown, vec![d(26), d(27), d(28), d(29), d(30), sunday]);
    }

    #[test]
    fn rework_minutes_use_each_days_own_cycle_time() {
        let mut twenty = rec();
        twenty.set_rework(hm(9, 0), true).unwrap();
        let mut forty = rec();
        forty.cycle_minutes = 40;
        forty.set_rework(hm(9, 0), true).unwrap();
        let days = vec![(d(26), Some(twenty)), (d(27), Some(forty)), (d(28), None)];
        assert_eq!(rework_minutes(&days, d(30), hm(12, 0), &Settings::default()), 60);
    }

    #[test]
    fn the_streak_counts_met_weeks_back_from_this_one() {
        // Six hours lost: well under an 85% goal.
        let mut poor = rec();
        poor.add_downtime(hm(9, 0), hm(15, 0));
        let all = vec![(d(5), rec()), (d(12), poor), (d(19), rec()), (d(20), rec())];
        let settings = Settings::default();
        // The week of the 19th met it; the 12th broke the run.
        assert_eq!(streak(&all, d(21), hm(12, 0), &settings, 85), 1);
        // This week (the 26th) not met yet is unfinished, so it doesn't break the run.
        let mut with_this_week = all.clone();
        with_this_week.push((d(26), poor_day()));
        assert_eq!(streak(&with_this_week, d(27), hm(12, 0), &settings, 85), 1);
        assert_eq!(streak::<DayRecord>(&[], d(27), hm(12, 0), &settings, 85), 0);
    }

    fn poor_day() -> DayRecord {
        let mut r = rec();
        r.add_downtime(hm(9, 0), hm(15, 0));
        r
    }

    #[test]
    fn a_day_of_blocks_is_never_over_capacity() {
        // 08:00–20:00 is 36 Work blocks against a target of 30, but the work
        // fits its run time exactly: 100%, not flagged (FR-048). Only imported
        // totals (FR-056) can do more work than their run time.
        let long = DayRecord::new(hm(8, 0), hm(20, 0), vec![]);
        let mut slow = rec();
        slow.add_downtime(hm(9, 0), hm(15, 0));
        let all = vec![(d(20), long.clone()), (d(21), slow), (d(22), long)];
        assert!(over_capacity(&all, d(30), hm(12, 0), &Settings::default()).is_empty());
    }
}
