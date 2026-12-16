//! Operating ranges and forecasts (FR-055 to FR-055c, D-67).
//!
//! A normal range for each figure, from the person's own past days, worked
//! out as an XmR (individuals) chart; and forecasts for today and this week.
//! Which days are baseline days is decided in `oee-store`; this module only
//! does the maths, with no I/O and no randomness that changes between runs.

use crate::metrics::{DayInputs, Metrics};

/// FR-055: the latest 20 finished, worked days are the baseline.
pub const BASELINE_DAYS: usize = 20;
/// FR-055: fewer than 10 baseline days give no range.
pub const MIN_BASELINE_DAYS: usize = 10;
/// FR-055a: the latest 12 finished weeks are the weekly baseline.
pub const BASELINE_WEEKS: usize = 12;
/// FR-055a: the weekly band needs at least 6 weeks.
pub const MIN_BASELINE_WEEKS: usize = 6;
/// FR-055: limits are the centre ± 2.66 × the average moving range.
pub const XMR_FACTOR: f64 = 2.66;
/// FR-055: this many baseline days in a row on one side of the centre is a shift.
pub const SHIFT_RUN: usize = 8;
/// FR-055b: random weeks drawn for this week's forecast.
pub const FORECAST_TRIALS: usize = 1_000;
/// The seed the app and the CLI use, so the same data gives the same forecast.
pub const FORECAST_SEED: u64 = 0x0EE0_2026;

/// A figure that has a range (FR-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Figure {
    Availability,
    Efficiency,
    Quality,
    Oee,
    WorkPoints,
}

impl Figure {
    pub const ALL: [Figure; 5] = [Figure::Availability, Figure::Efficiency, Figure::Quality, Figure::Oee, Figure::WorkPoints];

    /// The name used in JSON and CSV.
    pub fn key(self) -> &'static str {
        match self {
            Figure::Availability => "availability",
            Figure::Efficiency => "efficiency",
            Figure::Quality => "quality",
            Figure::Oee => "oee",
            Figure::WorkPoints => "work_points",
        }
    }

    /// FR-055: Availability and Quality can't pass 100%, so their upper
    /// limit stops there. Efficiency and OEE can (FR-048); points have no cap.
    pub fn cap(self) -> Option<f64> {
        match self {
            Figure::Availability | Figure::Quality => Some(1.0),
            Figure::Efficiency | Figure::Oee | Figure::WorkPoints => None,
        }
    }

    /// The figure for one day's (or week's) totals: a fraction for the four
    /// OEE values, a count for Work points.
    pub fn of(self, inputs: &DayInputs) -> f64 {
        let m = Metrics::from_inputs(inputs);
        self.of_metrics(&m, inputs.work_points)
    }

    pub fn of_metrics(self, m: &Metrics, work_points: u32) -> f64 {
        match self {
            Figure::Availability => m.availability,
            Figure::Efficiency => m.efficiency,
            Figure::Quality => m.quality,
            Figure::Oee => m.oee,
            Figure::WorkPoints => f64::from(work_points),
        }
    }
}

/// An XmR range (FR-055).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// The average of the baseline values.
    pub centre: f64,
    /// The average difference between one baseline value and the one before.
    pub average_moving_range: f64,
    /// Never below 0.
    pub lower: f64,
    /// Never above the figure's cap, if it has one.
    pub upper: f64,
    /// How many baseline values it was worked out from.
    pub count: usize,
}

/// Where a value sits against a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Inside,
    /// Unusual: above the upper limit.
    Above,
    /// Unusual: below the lower limit.
    Below,
}

impl Place {
    pub fn key(self) -> &'static str {
        match self {
            Place::Inside => "inside",
            Place::Above => "above",
            Place::Below => "below",
        }
    }
}

impl Range {
    pub fn place(&self, value: f64) -> Place {
        if value > self.upper {
            Place::Above
        } else if value < self.lower {
            Place::Below
        } else {
            Place::Inside
        }
    }
}

/// FR-055: the XmR range of `values` (oldest first), with the upper limit
/// stopped at `cap` and the lower at 0. `None` with fewer than `min` values.
pub fn xmr(values: &[f64], cap: Option<f64>, min: usize) -> Option<Range> {
    if values.len() < min.max(2) {
        return None;
    }
    let n = values.len() as f64;
    let centre = values.iter().sum::<f64>() / n;
    let moving: Vec<f64> = values.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let average_moving_range = moving.iter().sum::<f64>() / moving.len() as f64;
    let spread = XMR_FACTOR * average_moving_range;
    let upper = centre + spread;
    Some(Range {
        centre,
        average_moving_range,
        lower: (centre - spread).max(0.0),
        upper: cap.map_or(upper, |c| upper.min(c)),
        count: values.len(),
    })
}

/// Which side of the centre a shift is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

impl Side {
    pub fn key(self) -> &'static str {
        match self {
            Side::Above => "above",
            Side::Below => "below",
        }
    }
}

/// What a series of values says against its range (FR-055).
#[derive(Debug, Clone, PartialEq)]
pub struct Signals {
    /// Each value's place, in the order given.
    pub places: Vec<Place>,
    /// A run of `SHIFT_RUN` or more values on one side of the centre: the
    /// normal level has moved. The latest such run, if any.
    pub shift: Option<Side>,
}

/// Each value's place, and any shift: `SHIFT_RUN` in a row on one side of the
/// centre (a value on the centre breaks the run).
pub fn signals(values: &[f64], range: &Range) -> Signals {
    let places = values.iter().map(|v| range.place(*v)).collect();
    let mut shift = None;
    let mut run: Option<(Side, usize)> = None;
    for v in values {
        let side = if *v > range.centre {
            Some(Side::Above)
        } else if *v < range.centre {
            Some(Side::Below)
        } else {
            None
        };
        run = match (side, run) {
            (Some(s), Some((r, n))) if s == r => Some((s, n + 1)),
            (Some(s), _) => Some((s, 1)),
            (None, _) => None,
        };
        if let Some((s, n)) = run {
            if n >= SHIFT_RUN {
                shift = Some(s);
            }
        }
    }
    Signals { places, shift }
}

/// A projection and its likely range (the 10th to 90th percentile).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forecast {
    pub projection: f64,
    pub low: f64,
    pub high: f64,
}

/// FR-055b: this week's projected pooled figures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeekForecast {
    pub availability: Forecast,
    pub efficiency: Forecast,
    pub quality: Forecast,
    pub oee: Forecast,
    /// Weekdays after today that were filled with baseline days.
    pub weekdays_left: usize,
}

/// FR-055b: the days already logged this week (with today at its projected
/// finish), plus `weekdays_left` baseline days picked at random, pooled as
/// a week (FR-051), `FORECAST_TRIALS` times. `None` with fewer than
/// `MIN_BASELINE_DAYS` baseline days.
pub fn forecast_week(logged: &[DayInputs], baseline: &[DayInputs], weekdays_left: usize, seed: u64) -> Option<WeekForecast> {
    if baseline.len() < MIN_BASELINE_DAYS {
        return None;
    }
    let mut known = DayInputs::default();
    for d in logged {
        known += *d;
    }
    let mut rng = SplitMix64(seed);
    let mut results: [Vec<f64>; 4] = Default::default();
    for _ in 0..FORECAST_TRIALS {
        let mut week = known;
        for _ in 0..weekdays_left {
            week += baseline[rng.below(baseline.len())];
        }
        let m = Metrics::from_inputs(&week);
        for (i, v) in [m.availability, m.efficiency, m.quality, m.oee].into_iter().enumerate() {
            results[i].push(v);
        }
    }
    let [a, e, q, o] = results.map(|mut r| spread(&mut r));
    Some(WeekForecast {
        availability: a,
        efficiency: e,
        quality: q,
        oee: o,
        weekdays_left,
    })
}

/// FR-055c: Work points per open block on one baseline day: its points over
/// the whole blocks it had outside Planned Downtime. `None` for a day with no
/// open blocks.
pub fn work_rate(inputs: &DayInputs, cycle_minutes: u32) -> Option<f64> {
    let open = inputs.day_minutes.saturating_sub(inputs.planned_minutes) / cycle_minutes.max(1);
    (open > 0).then(|| f64::from(inputs.work_points) / f64::from(open))
}

/// FR-055c: today's Work points at the finish time: the points so far plus
/// each open block left at the baseline's rate (the middle rate for the
/// projection, the 10th and 90th percentile for the likely range). `None`
/// with fewer than `MIN_BASELINE_DAYS` rates.
pub fn forecast_today(points_so_far: u32, open_blocks_left: u32, baseline_rates: &[f64]) -> Option<Forecast> {
    if baseline_rates.len() < MIN_BASELINE_DAYS {
        return None;
    }
    let mut rates = baseline_rates.to_vec();
    let r = spread(&mut rates);
    let at = |rate: f64| f64::from(points_so_far) + f64::from(open_blocks_left) * rate;
    Some(Forecast {
        projection: at(r.projection),
        low: at(r.low),
        high: at(r.high),
    })
}

/// FR-055b: today's totals at its projected finish, for this week's
/// forecast: the totals so far, plus the minutes left to the finish, the
/// Planned Downtime in them, and `extra_points` more Work blocks.
pub fn project_today(so_far: &DayInputs, minutes_left: u32, planned_left: u32, extra_points: u32, cycle_minutes: u32) -> DayInputs {
    let mut d = *so_far;
    d.day_minutes += minutes_left;
    d.planned_minutes += planned_left;
    d.work_points += extra_points;
    d.work_minutes += extra_points * cycle_minutes;
    d
}

/// The middle value and the 10th and 90th percentiles (nearest rank).
fn spread(values: &mut [f64]) -> Forecast {
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f64| values[((values.len() - 1) as f64 * p).round() as usize];
    Forecast {
        projection: at(0.5),
        low: at(0.1),
        high: at(0.9),
    }
}

/// A small fixed-seed random number generator (SplitMix64), so forecasts are
/// the same every run without the `rand` crate.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n − 1`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
