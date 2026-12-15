//! D-67: operating ranges and forecasts (FR-055 to FR-055c).

use oee_core::range::*;
use oee_core::{DayInputs, LossMinutes, Metrics};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn alternating(n: usize) -> Vec<f64> {
    (0..n).map(|i| if i % 2 == 0 { 0.6 } else { 0.8 }).collect()
}

#[test]
fn ten_values_alternating_60_and_80_give_the_prd_example() {
    let r = xmr(&alternating(10), Figure::Oee.cap(), MIN_BASELINE_DAYS).unwrap();
    assert!(close(r.centre, 0.70), "{r:?}");
    assert!(close(r.average_moving_range, 0.20), "{r:?}");
    assert!(close(r.lower, 0.168), "{r:?}");
    assert!(close(r.upper, 1.232), "{r:?}");
    assert_eq!(r.count, 10);
}

#[test]
fn availability_and_quality_stop_at_100_and_every_limit_stops_at_0() {
    let v = alternating(10);
    for f in [Figure::Availability, Figure::Quality] {
        assert!(close(xmr(&v, f.cap(), MIN_BASELINE_DAYS).unwrap().upper, 1.0), "{f:?}");
    }
    for f in [Figure::Efficiency, Figure::Oee] {
        assert!(close(xmr(&v, f.cap(), MIN_BASELINE_DAYS).unwrap().upper, 1.232), "{f:?}");
    }
    // A wide spread around a low centre would go below 0.
    let wide: Vec<f64> = (0..10).map(|i| if i % 2 == 0 { 0.0 } else { 0.5 }).collect();
    for f in Figure::ALL {
        assert_eq!(xmr(&wide, f.cap(), MIN_BASELINE_DAYS).unwrap().lower, 0.0, "{f:?}");
    }
}

#[test]
fn nine_values_give_no_range_and_the_weekly_band_needs_six() {
    assert_eq!(xmr(&alternating(9), None, MIN_BASELINE_DAYS), None);
    assert_eq!(xmr(&alternating(5), None, MIN_BASELINE_WEEKS), None);
    assert!(xmr(&alternating(6), None, MIN_BASELINE_WEEKS).is_some());
}

#[test]
fn a_value_outside_the_limits_is_unusual() {
    let r = xmr(&alternating(10), Figure::Oee.cap(), MIN_BASELINE_DAYS).unwrap();
    let s = signals(&[0.1, 0.7, 1.3], &r);
    assert_eq!(s.places, vec![Place::Below, Place::Inside, Place::Above]);
    assert_eq!(s.shift, None);
}

#[test]
fn eight_in_a_row_above_the_centre_is_a_shift_and_seven_is_not() {
    let mut v = alternating(10);
    let r = xmr(&v, None, MIN_BASELINE_DAYS).unwrap();
    // The series ends on 0.8, above the centre: one below starts afresh.
    v.push(0.6);
    v.extend([0.75; 7]);
    assert_eq!(signals(&v, &r).shift, None);
    v.push(0.75);
    assert_eq!(signals(&v, &r).shift, Some(Side::Above));
    // A value on the centre breaks the run.
    let below: Vec<f64> = [0.65; 4].into_iter().chain([0.7]).chain([0.65; 4]).collect();
    assert_eq!(signals(&below, &r).shift, None);
    assert_eq!(signals(&[0.65; 8], &r).shift, Some(Side::Below));
}

fn day(points: u32, rework: u32, lost: u32) -> DayInputs {
    DayInputs {
        day_minutes: 480,
        planned_minutes: 60,
        losses: LossMinutes::new(0, 0, lost, 0, 0),
        work_points: points,
        rework_points: rework,
        target_points: 20,
        ..Default::default()
    }
    .with_cycle(20)
}

#[test]
fn a_week_of_identical_baseline_days_forecasts_that_day_exactly() {
    let d = day(15, 1, 40);
    let f = forecast_week(&[], &vec![d; 10], 5, FORECAST_SEED).unwrap();
    let m = Metrics::from_inputs(&d);
    for (got, want) in [(f.availability, m.availability), (f.efficiency, m.efficiency), (f.quality, m.quality), (f.oee, m.oee)] {
        assert!(close(got.projection, want) && close(got.low, want) && close(got.high, want), "{got:?} vs {want}");
    }
    assert_eq!(f.weekdays_left, 5);
}

#[test]
fn the_same_seed_gives_the_same_forecast_and_the_range_holds_the_projection() {
    let baseline: Vec<DayInputs> = (0..12).map(|i| day(8 + i, i % 3, 20 * (i % 4))).collect();
    let logged = [day(14, 0, 20), day(10, 2, 60)];
    let a = forecast_week(&logged, &baseline, 3, FORECAST_SEED).unwrap();
    assert_eq!(a, forecast_week(&logged, &baseline, 3, FORECAST_SEED).unwrap());
    assert!(a.oee.low <= a.oee.projection && a.oee.projection <= a.oee.high, "{a:?}");
    assert!(a.oee.low < a.oee.high, "baseline days differ, so the range has width: {a:?}");
    assert!(forecast_week(&logged, &baseline[..9], 3, FORECAST_SEED).is_none());
}

#[test]
fn with_no_weekdays_left_the_forecast_is_the_week_as_logged() {
    let logged = [day(14, 0, 20), day(10, 2, 60)];
    let baseline: Vec<DayInputs> = (0..10).map(|i| day(5 + i, 0, 0)).collect();
    let f = forecast_week(&logged, &baseline, 0, FORECAST_SEED).unwrap();
    let mut week = DayInputs::default();
    week += logged[0];
    week += logged[1];
    let m = Metrics::from_inputs(&week);
    assert!(close(f.oee.projection, m.oee) && close(f.oee.low, m.oee) && close(f.oee.high, m.oee));
}

#[test]
fn todays_forecast_at_the_finish_time_is_the_points_logged() {
    let rates: Vec<f64> = (0..10).map(|i| 0.5 + f64::from(i) * 0.05).collect();
    let f = forecast_today(12, 0, &rates).unwrap();
    assert_eq!((f.projection, f.low, f.high), (12.0, 12.0, 12.0));
    let f = forecast_today(6, 10, &rates).unwrap();
    assert!(f.low < f.projection && f.projection < f.high, "{f:?}");
    assert!(close(f.low, 6.0 + 10.0 * 0.55) && close(f.high, 6.0 + 10.0 * 0.90), "{f:?}");
    assert_eq!(forecast_today(6, 10, &rates[..9]), None);
}

#[test]
fn a_days_rate_is_its_points_per_open_block() {
    // 480 minutes less 60 planned = 21 open blocks of 20 minutes.
    assert!(close(work_rate(&day(14, 0, 0), 20).unwrap(), 14.0 / 21.0));
    let none = DayInputs { day_minutes: 60, planned_minutes: 60, ..Default::default() };
    assert_eq!(work_rate(&none, 20), None);
}

#[test]
fn today_projected_to_its_finish_adds_the_time_left_and_the_extra_points() {
    let so_far = day(6, 0, 20);
    let p = project_today(&so_far, 240, 30, 9, 20);
    assert_eq!((p.day_minutes, p.planned_minutes, p.work_points, p.work_minutes), (720, 90, 15, 300));
    assert_eq!(p.downtime_minutes(), 20);
}
