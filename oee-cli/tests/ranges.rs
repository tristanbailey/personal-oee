//! `report ranges`, `report forecast` and `day leave-out` (FR-055 to FR-055d, D-67).

use std::path::PathBuf;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use oee_cli::{run, Env, Outcome};
use oee_core::range::Figure;
use oee_core::{hm, DayRecord, Settings};
use oee_store::ranges::{baseline_days, this_week_forecast, today_forecast};
use oee_store::store::Store;
use serde_json::Value;

/// Fri 6 Nov 2026, 11:10: the day is running.
const NOW: &str = "2026-11-06T11:10";

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oee-cli-ranges-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    fn go_in(dir: &str, args: &[&str]) -> Outcome {
        let mut full = vec!["office-oee", "--data-dir", dir, "--now", NOW];
        full.extend_from_slice(args);
        run(full, &Env::default(), Local.with_ymd_and_hms(2026, 11, 6, 8, 0, 0).unwrap())
    }
    fn go(&self, args: &[&str]) -> Outcome {
        Self::go_in(self.dir.to_str().unwrap(), args)
    }
    fn ok(&self, args: &[&str]) -> Value {
        let o = self.go(args);
        assert_eq!(o.exit, 0, "{args:?}: {}", o.stdout);
        serde_json::from_str::<Value>(o.stdout.trim()).unwrap()["result"].clone()
    }
    fn store(&self) -> Store {
        Store::new(&self.dir)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

/// 09:00–17:00 with `lost` blocks of downtime from 09:00, the rest Work.
fn worked(lost: u32) -> DayRecord {
    let mut r = DayRecord::new(hm(9, 0), hm(17, 0), vec![]);
    if lost > 0 {
        r.add_downtime(hm(9, 0), hm(9, 0) + lost * 20);
    }
    r.finalised = true;
    r
}

/// The 16 weekdays from Thu 15 Oct to Thu 5 Nov 2026 with 0 to 4 lost blocks, and today
/// started at 09:00 with nothing lost.
fn fifteen_days(s: &Sandbox) -> Vec<(NaiveDate, DayRecord)> {
    let mut out = Vec::new();
    let mut date = d(10, 15);
    let mut i = 0;
    while date < d(11, 6) {
        if date.weekday().num_days_from_monday() < 5 {
            let r = worked(i % 5);
            s.store().save_day(date, &r).unwrap();
            out.push((date, r));
            i += 1;
        }
        date = date.succ_opt().unwrap();
    }
    let today = DayRecord::new(hm(9, 0), hm(17, 0), vec![]);
    s.store().save_day(d(11, 6), &today).unwrap();
    out
}

fn close(v: &Value, x: f64) -> bool {
    (v.as_f64().unwrap() - x).abs() < 1e-6
}

#[test]
fn the_example_week_has_too_few_days() {
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/week");
    for cmd in [["report", "ranges"], ["report", "forecast"]] {
        let mut args = vec!["--date", "2026-11-06"];
        args.extend(cmd);
        let o = Sandbox::go_in(example.to_str().unwrap(), &args);
        assert_eq!(o.exit, 4, "{}", o.stdout);
        let v: Value = serde_json::from_str(o.stdout.trim()).unwrap();
        assert_eq!(v["error"]["code"], "not_enough_days");
        assert!(v["error"]["message"].as_str().unwrap().starts_with("Not enough days yet (3 of 10)"), "{}", v["error"]["message"]);
    }
}

#[test]
fn report_ranges_matches_the_engine() {
    let s = Sandbox::new("ranges");
    let days = fifteen_days(&s);
    let core = Settings::default();
    let r = s.ok(&["--date", "2026-11-05", "report", "ranges"]);
    let b = baseline_days(&days, d(11, 5), d(11, 6), &core);
    assert_eq!(r["baseline"]["days"], b.days.len());
    assert_eq!(r["baseline"]["days"], 15);
    assert_eq!(r["status"], "worked");
    for f in r["figures"].as_array().unwrap() {
        let figure = Figure::ALL.into_iter().find(|x| x.key() == f["figure"]).unwrap();
        let want = b.range(figure).unwrap();
        assert!(close(&f["centre"], want.centre) && close(&f["lower"], want.lower) && close(&f["upper"], want.upper), "{f}");
        let value = figure.of(&days.last().unwrap().1.inputs(&core));
        assert!(close(&f["value"], value), "{f}");
        assert_eq!(f["place"], want.place(value).key());
    }
    assert_eq!(r["figures"].as_array().unwrap().len(), 5);
    assert_eq!(r["week"]["weeks"], 3);
    assert_eq!(r["week"]["band"], Value::Null, "under 6 weeks");
}

#[test]
fn report_forecast_matches_the_engine() {
    let s = Sandbox::new("forecast");
    let days = fifteen_days(&s);
    let core = Settings::default();
    let f = s.ok(&["report", "forecast"]);
    let b = baseline_days(&days, d(11, 6), d(11, 6), &core);
    let today = s.store().load_day(d(11, 6)).unwrap().unwrap();
    let t = today_forecast(&today, hm(11, 10), &b, &core).unwrap();
    assert!(close(&f["today"]["points"]["projection"], t.points.projection), "{}", f["today"]);
    assert_eq!(f["today"]["points_so_far"], 6);
    assert_eq!(f["today"]["open_blocks_left"], 18);
    assert!(f["today"]["display"].as_str().unwrap().starts_with("On pace for "), "{}", f["today"]);
    let week = s.store().load_week_saved(d(11, 2));
    let w = this_week_forecast(&week, Some(&today), d(11, 6), hm(11, 10), &b, &core).unwrap();
    assert!(close(&f["week"]["oee"]["projection"], w.oee.projection), "{}", f["week"]);
    assert_eq!(f["week"]["weekdays_left"], 0, "Friday");
    assert!(f["week"]["display"].as_str().unwrap().starts_with("Projected "));
    // The same data gives the same forecast.
    assert_eq!(s.ok(&["report", "forecast"]), f);
}

#[test]
fn a_day_left_out_leaves_the_baseline_and_comes_back() {
    let s = Sandbox::new("leave-out");
    fifteen_days(&s);
    let count = |s: &Sandbox| s.ok(&["--date", "2026-11-05", "report", "ranges"])["baseline"]["days"].as_u64().unwrap();
    assert_eq!(count(&s), 15);
    let v = s.ok(&["--date", "2026-11-04", "day", "leave-out", "on"]);
    assert_eq!((v["leave_out_of_range"].as_bool(), v["changed"].as_bool(), v["saved"].as_bool()), (Some(true), Some(true), Some(true)));
    assert_eq!(count(&s), 14);
    // Still counted in its week.
    let week = s.ok(&["--date", "2026-11-04", "report", "week"]);
    assert_eq!(week["days_counted"], 5);
    // Marking it again changes nothing; off puts it back.
    assert_eq!(s.ok(&["--date", "2026-11-04", "day", "leave-out", "on"])["changed"], false);
    s.ok(&["--date", "2026-11-04", "day", "leave-out", "off"]);
    assert_eq!(count(&s), 15);
    // Today's running day can't be marked.
    let o = s.go(&["day", "leave-out", "on"]);
    assert_eq!(o.exit, 4, "{}", o.stdout);
    assert!(o.stdout.contains("day_not_finished"));
}
