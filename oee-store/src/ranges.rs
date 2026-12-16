//! Operating ranges and forecasts from the saved days (FR-055 to FR-055d,
//! D-67): which days are baseline days, and each figure's range and forecast.
//! Shared by the app and the CLI (ADR 0001); the maths is `oee_core::range`.

use chrono::{Datelike, NaiveDate, Weekday};
use oee_core::range::{
    forecast_today, forecast_week, project_today, work_rate, xmr, Figure, Forecast, Range, WeekForecast, BASELINE_DAYS, BASELINE_WEEKS,
    FORECAST_SEED, MIN_BASELINE_DAYS, MIN_BASELINE_WEEKS,
};
use oee_core::week::week_report;
use oee_core::{DayInputs, DayRecord, Metrics, Settings};

use crate::weekly::{day_inputs, live, week_start, Scored};

/// FR-055: the days a range is worked out from, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Baseline {
    pub days: Vec<(NaiveDate, DayInputs)>,
    /// The latest worked day's cycle time; only days at it count (FR-046a).
    pub cycle_minutes: Option<u32>,
}

impl Baseline {
    pub fn enough(&self) -> bool {
        self.days.len() >= MIN_BASELINE_DAYS
    }

    /// FR-055: each figure's range, `None` with fewer than 10 days.
    pub fn range(&self, figure: Figure) -> Option<Range> {
        let values: Vec<f64> = self.days.iter().map(|(_, d)| figure.of(d)).collect();
        xmr(&values, figure.cap(), MIN_BASELINE_DAYS)
    }

    /// FR-055c: each baseline day's Work points per open block.
    pub fn rates(&self) -> Vec<f64> {
        let cycle = self.cycle_minutes.unwrap_or(oee_core::BLOCK_MINUTES);
        self.days.iter().filter_map(|(_, d)| work_rate(d, cycle)).collect()
    }
}

/// FR-055: the latest 20 finished, worked days before `before` (the day being
/// judged), at the latest worked day's cycle time. Days off, zero-work days
/// (FR-045a, Q36), days marked to leave out (FR-055d) and today are not
/// baseline days. Imported days count like logged ones.
pub fn baseline_days<D: Scored>(all: &[(NaiveDate, D)], before: NaiveDate, today: NaiveDate, settings: &Settings) -> Baseline {
    let eligible: Vec<(NaiveDate, u32, DayInputs)> = all
        .iter()
        .filter(|(date, d)| *date < before && *date != today && !d.left_out_of_range())
        .map(|(date, d)| (*date, d.cycle_minutes(), day_inputs(d, false, 0, settings)))
        .filter(|(_, _, i)| i.work_points > 0)
        .collect();
    let Some(cycle) = eligible.iter().max_by_key(|(date, _, _)| *date).map(|(_, c, _)| *c) else {
        return Baseline { days: Vec::new(), cycle_minutes: None };
    };
    let mut days: Vec<(NaiveDate, DayInputs)> = eligible.into_iter().filter(|(_, c, _)| *c == cycle).map(|(d, _, i)| (d, i)).collect();
    days.sort_by_key(|(d, _)| *d);
    let skip = days.len().saturating_sub(BASELINE_DAYS);
    Baseline { days: days.split_off(skip), cycle_minutes: Some(cycle) }
}

/// FR-055a: the latest 12 finished weeks before the week of `date` with at
/// least one counted day, as pooled totals, oldest first. Weeks are pooled as
/// reported (FR-051), so days marked to leave out still count in them.
pub fn baseline_weeks<D: Scored>(all: &[(NaiveDate, D)], date: NaiveDate, settings: &Settings) -> Vec<(NaiveDate, DayInputs)> {
    let this_week = week_start(date);
    let mut weeks: std::collections::BTreeMap<NaiveDate, Vec<DayInputs>> = Default::default();
    for (d, day) in all.iter().filter(|(d, _)| week_start(*d) < this_week) {
        weeks.entry(week_start(*d)).or_default().push(day_inputs(day, false, 0, settings));
    }
    let mut out: Vec<(NaiveDate, DayInputs)> = weeks
        .into_iter()
        .map(|(monday, days)| (monday, week_report(days.iter().map(Some))))
        .filter(|(_, r)| r.days_counted > 0)
        .map(|(monday, r)| (monday, r.totals))
        .collect();
    let skip = out.len().saturating_sub(BASELINE_WEEKS);
    out.split_off(skip)
}

/// FR-055a: the weekly band for one figure, `None` under 6 weeks.
pub fn week_band(weeks: &[(NaiveDate, DayInputs)], figure: Figure) -> Option<Range> {
    let values: Vec<f64> = weeks.iter().map(|(_, w)| figure.of(w)).collect();
    xmr(&values, figure.cap(), MIN_BASELINE_WEEKS)
}

/// FR-055c: today's projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TodayForecast {
    /// Work points at the finish time.
    pub points: Forecast,
    pub points_so_far: u32,
    pub open_blocks_left: u32,
    pub target_points: u32,
    /// The day's totals at its projected finish (the middle projection).
    pub projected: DayInputs,
    /// Efficiency and OEE follow from the projected points.
    pub metrics: Metrics,
}

/// FR-055c: today's Work points at its finish time, from the points so far
/// and the open blocks left. `None` without enough baseline days.
pub fn today_forecast(record: &DayRecord, now: u32, baseline: &Baseline, settings: &Settings) -> Option<TodayForecast> {
    let day = live(record, now);
    let so_far = day.inputs_until(settings, now);
    let cycle = day.cycle_minutes.max(1);
    // The same clipping as `inputs_until`: the block still running is left.
    let boundary = if now < day.end { day.start + now.saturating_sub(day.start) / cycle * cycle } else { day.end };
    let minutes_left = day.end.saturating_sub(boundary);
    let planned_left: u32 = day.planned.iter().map(|w| w.end.min(day.end).saturating_sub(w.start.max(boundary))).sum();
    let open_blocks_left = minutes_left.saturating_sub(planned_left) / cycle;
    let points = forecast_today(so_far.work_points, open_blocks_left, &baseline.rates())?;
    let extra = (points.projection - f64::from(so_far.work_points)).round().max(0.0) as u32;
    let projected = project_today(&so_far, minutes_left, planned_left, extra, cycle);
    Some(TodayForecast {
        points,
        points_so_far: so_far.work_points,
        open_blocks_left,
        target_points: so_far.target_points,
        metrics: Metrics::from_inputs(&projected),
        projected,
    })
}

/// FR-055b: weekdays after `today` up to Friday.
pub fn weekdays_left(today: NaiveDate) -> usize {
    match today.weekday() {
        Weekday::Sat | Weekday::Sun => 0,
        d => 4 - d.num_days_from_monday() as usize,
    }
}

/// FR-055b: this week's projected pooled figures. Finished days count as
/// logged, today at its projected finish, and each weekday left as a
/// baseline day picked at random. `None` without enough baseline days.
pub fn this_week_forecast<D: Scored>(
    week: &[(NaiveDate, Option<D>)],
    today_record: Option<&DayRecord>,
    today: NaiveDate,
    now: u32,
    baseline: &Baseline,
    settings: &Settings,
) -> Option<WeekForecast> {
    if !baseline.enough() {
        return None;
    }
    let mut logged: Vec<DayInputs> = week
        .iter()
        .filter(|(date, _)| *date < today)
        .filter_map(|(_, d)| d.as_ref().map(|d| day_inputs(d, false, 0, settings)))
        .collect();
    if let Some(r) = today_record {
        let projected = today_forecast(r, now, baseline, settings).map(|t| t.projected);
        logged.push(projected.unwrap_or_else(|| r.inputs_until(settings, now)));
    }
    let inputs: Vec<DayInputs> = baseline.days.iter().map(|(_, d)| *d).collect();
    forecast_week(&logged, &inputs, weekdays_left(today), FORECAST_SEED)
}

/// FR-055: "Not enough days yet (4 of 10)".
pub fn not_enough_text(days: usize) -> String {
    format!("Not enough days yet ({days} of {MIN_BASELINE_DAYS})")
}

/// A figure's value as shown: a whole percent, or a count for Work points.
pub fn figure_text(figure: Figure, value: f64) -> String {
    match figure {
        Figure::WorkPoints => format!("{}", value.round()),
        _ => format!("{}%", (value * 100.0).round()),
    }
}

/// FR-055: "Normal 40–100%" (or "Normal 12–19" for Work points).
pub fn normal_text(figure: Figure, range: &Range) -> String {
    match figure {
        Figure::WorkPoints => format!("Normal {}–{}", range.lower.round(), range.upper.round()),
        _ => format!("Normal {}–{}%", (range.lower * 100.0).round(), (range.upper * 100.0).round()),
    }
}

/// FR-055c: "On pace for 15–17 of 20", or "On pace for 16 of 20" when the
/// likely range is one number.
pub fn pace_text(f: &TodayForecast) -> String {
    let (low, high) = (f.points.low.round(), f.points.high.round());
    if low == high {
        format!("On pace for {low} of {}", f.target_points)
    } else {
        format!("On pace for {low}–{high} of {}", f.target_points)
    }
}

/// FR-055b: "Projected 58% · likely 50–66%".
pub fn projected_text(f: &Forecast) -> String {
    let p = |x: f64| (x * 100.0).round();
    format!("Projected {}% · likely {}–{}%", p(f.projection), p(f.low), p(f.high))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::hm;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    /// A day of 09:00–17:00 with `lost` blocks of downtime and the rest Work.
    fn worked(cycle: u32, lost: u32) -> DayRecord {
        let mut r = DayRecord::with_cycle(hm(9, 0), hm(17, 0), vec![], cycle);
        if lost > 0 {
            r.add_downtime(hm(9, 0), hm(9, 0) + lost * cycle);
        }
        r
    }

    fn zero_work() -> DayRecord {
        let mut r = DayRecord::new(hm(9, 0), hm(17, 0), vec![]);
        r.add_downtime(hm(9, 0), hm(17, 0));
        r
    }

    /// Weekdays from Mon 2 Nov 2026 on, one per entry.
    fn weekdays(n: usize) -> Vec<NaiveDate> {
        let mut out = Vec::new();
        let mut date = d(11, 2);
        while out.len() < n {
            if date.weekday().num_days_from_monday() < 5 {
                out.push(date);
            }
            date = date.succ_opt().unwrap();
        }
        out
    }

    #[test]
    fn baseline_days_leave_out_days_off_zero_work_marked_today_and_other_cycle_times() {
        let dates = weekdays(16);
        let mut all: Vec<(NaiveDate, DayRecord)> = dates.iter().map(|date| (*date, worked(20, 1))).collect();
        all[1].1 = zero_work();
        all[2].1.leave_out_of_range = true;
        all[3].1 = worked(30, 1);
        all.remove(4); // a day off: nothing saved
        let today = *dates.last().unwrap();
        let b = baseline_days(&all, today, today, &Settings::default());
        let got: Vec<NaiveDate> = b.days.iter().map(|(date, _)| *date).collect();
        let want: Vec<NaiveDate> = dates[..15].iter().enumerate().filter(|(i, _)| ![1, 2, 3, 4].contains(i)).map(|(_, d)| *d).collect();
        assert_eq!(got, want);
        assert_eq!(b.cycle_minutes, Some(20));
        assert!(b.enough());
        // Judging an earlier day uses only the days before it.
        let early = baseline_days(&all, dates[8], today, &Settings::default());
        assert_eq!(early.days.len(), 4);
        assert!(!early.enough());
    }

    #[test]
    fn the_latest_cycle_time_decides_and_only_the_latest_twenty_count() {
        let dates = weekdays(30);
        let mut all: Vec<(NaiveDate, DayRecord)> = dates.iter().map(|date| (*date, worked(20, 0))).collect();
        all.last_mut().unwrap().1 = worked(30, 0);
        let after = dates.last().unwrap().succ_opt().unwrap();
        let b = baseline_days(&all, after, after, &Settings::default());
        assert_eq!((b.days.len(), b.cycle_minutes), (1, Some(30)));
        all.last_mut().unwrap().1 = worked(20, 0);
        let b = baseline_days(&all, after, after, &Settings::default());
        assert_eq!(b.days.len(), BASELINE_DAYS);
        assert_eq!(b.days[0].0, dates[10], "the oldest 10 are dropped");
    }

    #[test]
    fn the_wording_matches_the_prd() {
        assert_eq!(not_enough_text(4), "Not enough days yet (4 of 10)");
        let r = Range { centre: 0.7, average_moving_range: 0.2, lower: 0.4, upper: 1.0, count: 10 };
        assert_eq!(normal_text(Figure::Oee, &r), "Normal 40–100%");
        let p = Range { centre: 15.0, average_moving_range: 1.0, lower: 12.2, upper: 18.6, count: 10 };
        assert_eq!(normal_text(Figure::WorkPoints, &p), "Normal 12–19");
        assert_eq!(projected_text(&Forecast { projection: 0.58, low: 0.501, high: 0.664 }), "Projected 58% · likely 50–66%");
        let mut t = TodayForecast {
            points: Forecast { projection: 16.0, low: 15.2, high: 16.8 },
            points_so_far: 6,
            open_blocks_left: 12,
            target_points: 20,
            projected: DayInputs::default(),
            metrics: Metrics::ZERO,
        };
        assert_eq!(pace_text(&t), "On pace for 15–17 of 20");
        t.points = Forecast { projection: 16.0, low: 16.0, high: 16.0 };
        assert_eq!(pace_text(&t), "On pace for 16 of 20");
    }

    #[test]
    fn weekdays_left_count_to_friday() {
        // Mon 2 Nov 2026 to Sun 8 Nov.
        let left: Vec<usize> = (2..=8).map(|day| weekdays_left(d(11, day))).collect();
        assert_eq!(left, vec![4, 3, 2, 1, 0, 0, 0]);
    }

    #[test]
    fn todays_forecast_counts_open_blocks_left_after_planned_time() {
        let dates = weekdays(12);
        let all: Vec<(NaiveDate, DayRecord)> = dates.iter().map(|date| (*date, worked(20, 3))).collect();
        let today = dates.last().unwrap().succ_opt().unwrap();
        let b = baseline_days(&all, today, today, &Settings::default());
        let lunch = oee_core::PlannedWindow::new(hm(12, 0), hm(13, 0), oee_core::PlannedKind::Break, "Lunch");
        let record = DayRecord::new(hm(9, 0), hm(17, 0), vec![lunch]);
        // 11:10: six blocks done; 17:00 − 11:00 = 6 h left, less the hour of lunch = 15 blocks.
        let f = today_forecast(&record, hm(11, 10), &b, &Settings::default()).unwrap();
        assert_eq!((f.points_so_far, f.open_blocks_left), (6, 15));
        // Every baseline day had 21 Work of 24 open blocks.
        let rate = 21.0 / 24.0;
        assert!((f.points.projection - (6.0 + 15.0 * rate)).abs() < 1e-9, "{f:?}");
        assert_eq!(f.projected.day_minutes, 480);
        assert_eq!(f.projected.planned_minutes, 60);
        // At the finish, the forecast is what was logged.
        let end = today_forecast(&record, hm(17, 0), &b, &Settings::default()).unwrap();
        assert_eq!((end.points.low, end.points.projection, end.points.high), (21.0, 21.0, 21.0));
    }

    #[test]
    fn the_weekly_band_uses_finished_weeks_only_and_needs_six() {
        let dates = weekdays(40); // eight weeks
        let all: Vec<(NaiveDate, DayRecord)> = dates.iter().map(|date| (*date, worked(20, 2))).collect();
        let last = *dates.last().unwrap();
        let weeks = baseline_weeks(&all, last, &Settings::default());
        assert_eq!(weeks.len(), 7, "the week in progress isn't in its own band");
        assert!(week_band(&weeks, Figure::Oee).is_some());
        assert!(week_band(&weeks[..5], Figure::Oee).is_none());
    }
}
