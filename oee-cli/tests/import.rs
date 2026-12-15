//! `data import totals` and `data import remove` (FR-056, D-69).

use std::path::PathBuf;

use chrono::{Local, TimeZone};
use oee_cli::{run, Env, Outcome};
use oee_core::{hm, DayRecord};
use oee_store::store::Store;
use serde_json::Value;

const HEADER: &str = "Date,Week num,Total downtime,Total shift,Planned Non-Productive,System down,Change over,Idle,Manage,Wait,Total points,Rework points,Cycle";

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oee-cli-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    /// Write a CSV beside the data folder and return its path.
    fn csv(&self, name: &str, rows: &[&str]) -> String {
        let path = self.dir.with_extension(name);
        std::fs::write(&path, format!("{HEADER}\r\n{}\r\n", rows.join("\r\n"))).unwrap();
        path.to_str().unwrap().to_string()
    }
    fn go(&self, args: &[&str]) -> Outcome {
        let mut full = vec!["office-oee", "--data-dir", self.dir.to_str().unwrap(), "--now", "2026-11-06T17:45"];
        full.extend_from_slice(args);
        run(full, &Env::default(), Local.with_ymd_and_hms(2026, 11, 6, 8, 0, 0).unwrap())
    }
    fn ok(&self, args: &[&str]) -> Value {
        let o = self.go(args);
        assert_eq!(o.exit, 0, "{args:?}: {}", o.stdout);
        serde_json::from_str::<Value>(o.stdout.trim()).unwrap()["result"].clone()
    }
    fn err(&self, args: &[&str], exit: i32, code: &str) -> Value {
        let o = self.go(args);
        assert_eq!(o.exit, exit, "{args:?}: {}", o.stdout);
        let v: Value = serde_json::from_str(o.stdout.trim()).unwrap();
        assert_eq!(v["error"]["code"], code, "{args:?}: {}", o.stdout);
        v
    }
    fn imported(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.dir.join("imported.json")).ok()?;
        serde_json::from_str(&text).ok()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        for ext in ["good", "bad", "fix"] {
            let _ = std::fs::remove_file(self.dir.with_extension(ext));
        }
    }
}

const GOOD: [&str; 3] = [
    "02/09/2024,36,50,510,140,0,20,0,0,30,13,0,20",
    "03/09/2024,36,0,510,140,0,0,0,0,0,12,0,20",
    "04/09/2024,36,0,0,0,0,0,0,0,0,0,0,0",
];

#[test]
fn dry_run_reports_and_writes_nothing() {
    let s = Sandbox::new("dry");
    let file = s.csv("good", &GOOD);
    let r = s.ok(&["--dry-run", "data", "import", "totals", &file]);
    assert_eq!((r["rows_read"].as_u64(), r["imported"].as_u64(), r["days_off"].as_u64()), (Some(3), Some(2), Some(1)));
    assert_eq!((r["first"].as_str(), r["last"].as_str()), (Some("2024-09-02"), Some("2024-09-04")));
    assert_eq!(r["saved"], false);
    assert!(s.imported().is_none());
}

#[test]
fn a_refused_row_stops_the_import_unless_skip_bad() {
    let s = Sandbox::new("refused");
    let mut rows = GOOD.to_vec();
    rows.push("Aug 18,34,40,510,100,0,40,0,0,0,13,0,20");
    let file = s.csv("bad", &rows);
    let e = s.err(&["data", "import", "totals", &file], 4, "rows_refused");
    let message = e["error"]["message"].as_str().unwrap();
    assert!(message.contains("1 of 4 rows refused") && message.contains("line 5: Date \"Aug 18\" has no year"), "{message}");
    assert!(s.imported().is_none());

    let r = s.ok(&["data", "import", "totals", &file, "--skip-bad"]);
    assert_eq!(r["imported"], 2);
    assert_eq!(r["refused"][0]["line"], 5);
    assert_eq!(s.imported().unwrap()["days"].as_object().unwrap().len(), 2);
}

#[test]
fn importing_the_same_file_twice_gives_the_same_result() {
    let s = Sandbox::new("twice");
    let file = s.csv("good", &GOOD);
    let first = s.ok(&["data", "import", "totals", &file]);
    assert_eq!((first["added"].as_u64(), first["replaced"].as_u64()), (Some(2), Some(0)));
    let saved = s.imported();
    let again = s.ok(&["data", "import", "totals", &file]);
    assert_eq!((again["added"].as_u64(), again["replaced"].as_u64()), (Some(0), Some(2)));
    assert_eq!(s.imported(), saved);
    assert_eq!(saved.unwrap()["version"], 1);
    // A corrected file turns 3 Sep into a day off.
    let fix = s.csv("fix", &["03/09/2024,36,0,0,0,0,0,0,0,0,0,0,0"]);
    assert_eq!(s.ok(&["data", "import", "totals", &fix])["removed"], 1);
    assert_eq!(s.ok(&["check"])["healthy"], true);
}

#[test]
fn a_day_logged_in_the_app_is_listed_and_remove_needs_yes() {
    let s = Sandbox::new("logged");
    let date = chrono::NaiveDate::from_ymd_opt(2024, 9, 2).unwrap();
    Store::new(&s.dir).save_day(date, &DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
    let file = s.csv("good", &GOOD);
    let r = s.ok(&["data", "import", "totals", &file]);
    assert_eq!(r["logged_in_app"], serde_json::json!(["2024-09-02"]));
    s.err(&["data", "import", "remove"], 2, "confirmation_required");
    let r = s.ok(&["--yes", "data", "import", "remove"]);
    assert_eq!((r["removed"].as_bool(), r["days"].as_u64()), (Some(true), Some(2)));
    assert!(s.imported().is_none());
    // The day logged in the app is still there.
    assert!(s.dir.join("days/2024-09-02.json").exists());
}

#[test]
fn a_missing_file_or_column_is_refused_whole() {
    let s = Sandbox::new("whole");
    s.err(&["data", "import", "totals", "/nope/missing.csv"], 3, "no_file");
    let path = s.dir.with_extension("bad");
    std::fs::write(&path, "Date,Total shift\n2024-09-02,510\n").unwrap();
    s.err(&["data", "import", "totals", path.to_str().unwrap()], 4, "bad_import_file");
}

#[test]
fn the_catalogue_describes_the_import_commands() {
    let s = Sandbox::new("catalogue");
    for n in ["data import totals", "data import remove"] {
        assert_eq!(s.go(&["schema", n]).exit, 0, "{n}");
    }
}

/// The example week (`examples/week`) as its D-60 totals export, with the
/// export's "Nov 2" dates written in full.
fn example_week_totals() -> String {
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/week");
    let o = run(
        ["office-oee", "--data-dir", example.to_str().unwrap(), "--now", "2026-11-06T17:45", "export", "csv", "--stdout", "totals", "--from", "2026-11-02", "--to", "2026-11-06"],
        &Env::default(),
        Local.with_ymd_and_hms(2026, 11, 6, 8, 0, 0).unwrap(),
    );
    assert_eq!(o.exit, 0, "{}", o.stdout);
    let v: Value = serde_json::from_str(o.stdout.trim()).unwrap();
    let csv = v["result"]["csv"].as_str().unwrap().trim_start_matches('\u{feff}').to_string();
    csv.replace("Nov 2,", "2026-11-02,")
        .replace("Nov 3,", "2026-11-03,")
        .replace("Nov 4,", "2026-11-04,")
        .replace("Nov 5,", "2026-11-05,")
        .replace("Nov 6,", "2026-11-06,")
}

#[test]
fn the_example_week_round_trips_through_its_totals_export() {
    let example = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/week");
    let report = |dir: &str, args: &[&str]| -> Value {
        let mut full = vec!["office-oee", "--data-dir", dir, "--now", "2026-11-06T17:45"];
        full.extend_from_slice(args);
        let o = run(full, &Env::default(), Local.with_ymd_and_hms(2026, 11, 6, 8, 0, 0).unwrap());
        assert_eq!(o.exit, 0, "{args:?}: {}", o.stdout);
        serde_json::from_str::<Value>(o.stdout.trim()).unwrap()["result"].clone()
    };
    let s = Sandbox::new("roundtrip");
    let path = s.dir.with_extension("good");
    std::fs::write(&path, example_week_totals()).unwrap();
    let r = s.ok(&["data", "import", "totals", path.to_str().unwrap()]);
    assert_eq!((r["imported"].as_u64(), r["days_off"].as_u64()), (Some(4), Some(1)));

    let (from, to) = (example.to_str().unwrap(), s.dir.to_str().unwrap());
    let week = ["report", "week", "--week-of", "2026-11-02"];
    let (a, b) = (report(from, &week), report(to, &week));
    assert_eq!(a["pooled"]["metrics"], b["pooled"]["metrics"]);
    assert_eq!(a["pooled"]["inputs"], b["pooled"]["inputs"]);
    assert_eq!(a["days_counted"], b["days_counted"]);
    for (x, y) in a["days"].as_array().unwrap().iter().zip(b["days"].as_array().unwrap()) {
        assert_eq!((&x["status"], &x["points"], &x["metrics"]), (&y["status"], &y["points"], &y["metrics"]), "{}", x["date"]);
    }
    assert_eq!(b["days"][0]["imported"], true);
    let losses = ["report", "losses", "--from", "2026-11-02", "--to", "2026-11-06"];
    assert_eq!(report(from, &losses), report(to, &losses));
    // One imported day on its own, and in the trend.
    let day = report(to, &["--date", "2026-11-05", "report", "day"]);
    assert_eq!(day["inputs"]["work_points"], 25);
    let trends = report(to, &["report", "trends", "--weeks", "4"]);
    assert_eq!(trends["points"][0]["metrics"], a["pooled"]["metrics"]);
    // Exported again, the totals file is the same; the days file has no start
    // or finish for imported days, and the blocks file has no rows for them.
    let export = |dir: &str, which: &str| report(dir, &["export", "csv", "--from", "2026-11-02", "--to", "2026-11-06", "--stdout", which])["csv"].clone();
    assert_eq!(export(from, "totals"), export(to, "totals"));
    assert!(export(to, "days").as_str().unwrap().contains("2026-11-05,worked,,,600,"));
    assert_eq!(export(to, "blocks").as_str().unwrap().lines().count(), 1);
}
