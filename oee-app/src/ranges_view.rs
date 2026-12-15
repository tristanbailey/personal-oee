//! Operating ranges and forecasts in the app (D-67, FR-055 to FR-055c): the
//! line under each Today tile, "On pace for…" while the day runs, the week's
//! projection, unusual days in the Week table and the weekly band on the
//! trend chart. The numbers come from `oee_store::ranges`, shared with the CLI.

use chrono::NaiveDate;
use oee_core::range::{Figure, Place};
use oee_core::{DayInputs, DayRecord, Settings};
use oee_store::ranges::{
    baseline_days, baseline_weeks, normal_text, not_enough_text, pace_text, projected_text, this_week_forecast, today_forecast, week_band, Baseline,
};
use oee_store::weekly::{day_inputs, week_start, Scored};

use crate::tiles::Tile;

/// The tiles' figures, in their order.
const TILE_FIGURES: [Figure; 4] = [Figure::Availability, Figure::Efficiency, Figure::Quality, Figure::Oee];

/// What goes under one tile: its normal range, and whether the day's value
/// is outside it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TileRange {
    pub text: Option<String>,
    pub unusual: bool,
}

/// FR-055: under each tile, "Normal 40–100%". The value is judged only once
/// the day has ended (a day half done isn't comparable with whole days), and
/// only on a worked day. With too few days, the OEE tile says "Not enough
/// days yet (n of 10)" and the others say nothing.
pub fn tile_ranges(baseline: &Baseline, inputs: &DayInputs, ended: bool) -> [TileRange; 4] {
    if !baseline.enough() {
        let mut out: [TileRange; 4] = Default::default();
        out[3].text = Some(not_enough_text(baseline.days.len()));
        return out;
    }
    TILE_FIGURES.map(|f| match baseline.range(f) {
        Some(r) => TileRange {
            text: Some(normal_text(f, &r)),
            unusual: ended && inputs.work_points > 0 && r.place(f.of(inputs)) != Place::Inside,
        },
        None => TileRange::default(),
    })
}

/// The tiles with their range lines.
pub fn with_ranges(tiles: [Tile; 4], ranges: [TileRange; 4]) -> [Tile; 4] {
    let mut tiles = tiles;
    for (t, r) in tiles.iter_mut().zip(ranges) {
        t.range = r.text;
        t.unusual = r.unusual;
    }
    tiles
}

/// FR-055c: "On pace for 15–17 of 20" while the day runs.
pub fn pace(record: &DayRecord, now: u32, ended: bool, baseline: &Baseline, settings: &Settings) -> Option<String> {
    if ended {
        return None;
    }
    today_forecast(record, now, baseline, settings).map(|f| pace_text(&f))
}

/// FR-055b: "Projected 58% · likely 50–66%" for the current week only.
pub fn projection<D: Scored>(
    week: &[(NaiveDate, Option<D>)],
    monday: NaiveDate,
    today_record: Option<&DayRecord>,
    today: NaiveDate,
    now: u32,
    baseline: &Baseline,
    settings: &Settings,
) -> Option<String> {
    if monday != week_start(today) {
        return None;
    }
    this_week_forecast(week, today_record, today, now, baseline, settings).map(|f| projected_text(&f.oee))
}

/// FR-055: the finished, worked days of a week whose OEE is outside the
/// range of the days before that week.
pub fn unusual_days<D: Scored>(week: &[(NaiveDate, Option<D>)], all: &[(NaiveDate, D)], today: NaiveDate, settings: &Settings) -> Vec<NaiveDate> {
    let Some(monday) = week.first().map(|(d, _)| week_start(*d)) else { return Vec::new() };
    let baseline = baseline_days(all, monday, today, settings);
    let Some(range) = baseline.range(Figure::Oee) else { return Vec::new() };
    week.iter()
        .filter(|(date, _)| *date < today)
        .filter_map(|(date, d)| d.as_ref().map(|d| (*date, day_inputs(d, false, 0, settings))))
        .filter(|(_, i)| i.work_points > 0 && range.place(Figure::Oee.of(i)) != Place::Inside)
        .map(|(date, _)| date)
        .collect()
}

/// FR-055a: the weekly OEE band (lower, upper) for the trend chart, from the
/// finished weeks before this one. `None` under 6 weeks.
pub fn oee_band<D: Scored>(all: &[(NaiveDate, D)], today: NaiveDate, settings: &Settings) -> Option<(f64, f64)> {
    week_band(&baseline_weeks(all, today, settings), Figure::Oee).map(|r| (r.lower, r.upper))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;
    use oee_core::hm;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn worked(lost: u32) -> DayRecord {
        let mut r = DayRecord::new(hm(9, 0), hm(17, 0), vec![]);
        if lost > 0 {
            r.add_downtime(hm(9, 0), hm(9, 0) + lost * 20);
        }
        r
    }

    /// Weekdays from Mon 5 Oct 2026 to Fri 30 Oct, 0 to 2 lost blocks each.
    fn october() -> Vec<(NaiveDate, DayRecord)> {
        let mut out = Vec::new();
        let mut date = d(10, 5);
        let mut i = 0;
        while date <= d(10, 30) {
            if date.weekday().num_days_from_monday() < 5 {
                out.push((date, worked(i % 3)));
                i += 1;
            }
            date = date.succ_opt().unwrap();
        }
        out
    }

    #[test]
    fn with_too_few_days_only_the_oee_tile_says_so() {
        let all: Vec<(NaiveDate, DayRecord)> = october().into_iter().take(4).collect();
        let b = baseline_days(&all, d(11, 2), d(11, 2), &Settings::default());
        let r = tile_ranges(&b, &DayInputs::default(), true);
        assert_eq!(r[3].text.as_deref(), Some("Not enough days yet (4 of 10)"));
        assert!(r[..3].iter().all(|t| t.text.is_none() && !t.unusual));
    }

    #[test]
    fn every_tile_gets_its_range_and_an_ended_day_outside_it_is_unusual() {
        let all = october();
        let b = baseline_days(&all, d(11, 2), d(11, 2), &Settings::default());
        let usual = worked(1).inputs(&Settings::default());
        let r = tile_ranges(&b, &usual, true);
        assert!(r.iter().all(|t| t.text.as_deref().is_some_and(|s| s.starts_with("Normal "))), "{r:?}");
        assert!(r.iter().all(|t| !t.unusual), "{r:?}");
        // Half the day lost: Availability and OEE well below normal.
        let bad = worked(12).inputs(&Settings::default());
        let r = tile_ranges(&b, &bad, true);
        assert!(r[0].unusual && r[3].unusual, "{r:?}");
        // Not judged while the day runs.
        assert!(tile_ranges(&b, &bad, false).iter().all(|t| !t.unusual));
    }

    #[test]
    fn pace_shows_only_while_the_day_runs_and_projection_only_for_this_week() {
        let all = october();
        let s = Settings::default();
        let b = baseline_days(&all, d(11, 2), d(11, 2), &s);
        let today = DayRecord::new(hm(9, 0), hm(17, 0), vec![]);
        assert!(pace(&today, hm(11, 10), false, &b, &s).is_some_and(|t| t.starts_with("On pace for ")));
        assert_eq!(pace(&today, hm(11, 10), true, &b, &s), None);
        let week: Vec<(NaiveDate, Option<DayRecord>)> = vec![(d(11, 2), Some(today.clone()))];
        let this = projection(&week, d(11, 2), Some(&today), d(11, 2), hm(11, 10), &b, &s);
        assert!(this.is_some_and(|t| t.starts_with("Projected ")));
        assert_eq!(projection(&week, d(10, 26), Some(&today), d(11, 2), hm(11, 10), &b, &s), None);
    }

    #[test]
    fn a_bad_day_is_marked_unusual_against_the_weeks_before() {
        let mut all = october();
        let week: Vec<(NaiveDate, Option<DayRecord>)> = vec![(d(11, 2), Some(worked(1))), (d(11, 3), Some(worked(12))), (d(11, 4), None)];
        all.extend(week.iter().filter_map(|(date, r)| r.clone().map(|r| (*date, r))));
        assert_eq!(unusual_days(&week, &all, d(11, 4), &Settings::default()), vec![d(11, 3)]);
    }

    #[test]
    fn the_weekly_band_needs_six_finished_weeks() {
        let all = october(); // four weeks
        assert_eq!(oee_band(&all, d(11, 2), &Settings::default()), None);
    }
}
