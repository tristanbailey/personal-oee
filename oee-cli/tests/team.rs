//! `team …` commands (docs/TEAM_PLAN.md, T-03), with two people's data
//! folders sharing one team folder.

use std::path::PathBuf;

use chrono::{Local, TimeZone};
use oee_cli::{run, Env, Outcome};
use serde_json::Value;

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("oee-cli-team-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Self { root }
    }
    fn shared(&self, team: &str) -> String {
        self.root.join("Dropbox").join(team).to_str().unwrap().to_string()
    }
    /// Run as `who` (their own data folder) at `when` ("2027-01-04T08:00").
    fn go(&self, who: &str, when: &str, args: &[&str]) -> Outcome {
        let data = self.root.join(who);
        let mut full = vec!["office-oee", "--data-dir", data.to_str().unwrap(), "--now", when];
        full.extend_from_slice(args);
        run(full, &Env::default(), Local.with_ymd_and_hms(2027, 1, 4, 8, 0, 0).unwrap())
    }
    fn ok(&self, who: &str, when: &str, args: &[&str]) -> Value {
        let o = self.go(who, when, args);
        assert_eq!(o.exit, 0, "{args:?}: {}", o.stdout);
        serde_json::from_str(o.stdout.trim()).unwrap()
    }
    fn err(&self, who: &str, when: &str, args: &[&str], exit: i32, code: &str) -> Value {
        let o = self.go(who, when, args);
        assert_eq!(o.exit, exit, "{args:?}: {}", o.stdout);
        let v: Value = serde_json::from_str(o.stdout.trim()).unwrap();
        assert_eq!(v["error"]["code"], code, "{args:?}: {}", o.stdout);
        v
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const MON: &str = "2027-01-04T08:00";

#[test]
fn create_then_join_shares_one_team_and_join_adopts_its_cycle_time_and_target() {
    let s = Sandbox::new("join");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["settings", "set", "--cycle", "40", "--target", "10"]);
    let v = s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    let r = &v["result"];
    assert_eq!((r["membership"]["team"].as_str(), r["from"].as_str(), r["created"].as_bool()), (Some("team-a"), Some("2027-01-04"), Some(true)));
    assert!(r["membership"]["member"].as_str().unwrap().starts_with("ana-"));

    // Ben's own settings are the defaults; joining takes the team's.
    let v = s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    assert_eq!(v["result"]["settings"]["cycle_minutes"], 40);
    assert_eq!(v["result"]["settings"]["target"], 10);
    assert_eq!(v["result"]["today_counts"], true);
    let mine = &s.ok("ben", MON, &["settings", "get"])["result"];
    assert_eq!((mine["cycle_minutes"].as_u64(), mine["target"].as_u64(), mine["max_points"].as_u64()), (Some(40), Some(10), Some(13)));

    for who in ["ana", "ben"] {
        let st = &s.ok(who, MON, &["team", "status"])["result"];
        assert_eq!(st["team"]["name"], "Team A");
        assert_eq!(st["team"]["setting"]["cycle_minutes"], 40);
        assert_eq!(st["team"]["setting"]["max_points"], 13);
        assert_eq!(st["team"]["edit_window_days"], 14);
        let names: Vec<&str> = st["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"Ana") && names.contains(&"Ben"));
        assert_eq!(st["members"].as_array().unwrap().iter().filter(|m| m["you"] == true).count(), 1);
    }
    s.err("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"], 4, "cant_join");
    s.err("ben", MON, &["team", "create", "--folder", &a, "--name", "Again", "--as", "Ben"], 4, "team_exists");
}

#[test]
fn leaving_or_joining_with_a_move_waiting_is_refused() {
    let s = Sandbox::new("leave-pending");
    let (a, b, c) = (s.shared("team-a"), s.shared("team-b"), s.shared("team-c"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Ben"]);
    s.ok("cai", MON, &["team", "create", "--folder", &c, "--name", "Team C", "--as", "Cai"]);
    s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    s.ok("ana", "2027-01-04T15:00", &["team", "join", "--folder", &b, "--as", "Ana"]);
    let teams_before = std::fs::read_to_string(s.root.join("ana/teams.json")).unwrap();

    let v = s.err("ana", "2027-01-04T15:10", &["team", "leave"], 4, "move_pending");
    assert!(v["error"]["message"].as_str().unwrap().contains("Team B"));
    s.err("ana", "2027-01-04T15:10", &["team", "join", "--folder", &c, "--as", "Ana"], 4, "move_pending");
    assert_eq!(std::fs::read_to_string(s.root.join("ana/teams.json")).unwrap(), teams_before);
    // Team B's folder doesn't show Ana as having left.
    let st = s.ok("ben", "2027-01-04T15:10", &["team", "status"]);
    assert!(st["result"]["members"].as_array().unwrap().iter().all(|m| m["left"].is_null()), "{}", st["result"]["members"]);

    // Cancel the move, then leave Team A.
    s.ok("ana", "2027-01-04T15:20", &["team", "cancel-move"]);
    let v = s.ok("ana", "2027-01-04T15:30", &["team", "leave"]);
    assert_eq!((v["result"]["team_name"].as_str(), v["result"]["last_day"].as_str()), (Some("Team A"), Some("2027-01-04")));
}

#[test]
fn joining_after_starting_the_day_counts_from_tomorrow() {
    let s = Sandbox::new("started");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", "2027-01-04T09:00", &["day", "start"]);
    let v = s.ok("ben", "2027-01-04T15:00", &["team", "join", "--folder", &a, "--as", "Ben"]);
    assert_eq!((v["result"]["from"].as_str(), v["result"]["today_counts"].as_bool()), (Some("2027-01-05"), Some(false)));
    let st = &s.ok("ben", "2027-01-04T15:00", &["team", "status"])["result"];
    assert_eq!(st["member_of"], Value::Null);
    assert_eq!(st["pending_move"]["team"], "team-a");
    // Cancelled before midnight: Ben never joined.
    s.ok("ben", "2027-01-04T16:00", &["team", "cancel-move"]);
    assert_eq!(s.ok("ben", "2027-01-04T16:00", &["team", "status"])["result"]["member_of"], Value::Null);
    let names: Vec<String> = s.ok("ana", MON, &["team", "status"])["result"]["members"]
        .as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["Ana"]);
    s.err("ben", "2027-01-04T16:00", &["team", "cancel-move"], 3, "no_pending_move");
}

#[test]
fn cancelling_a_join_made_after_leaving_does_not_rejoin_the_old_team() {
    // T-09: Ben leaves Team A after starting his day, joins Team B (from
    // tomorrow), then cancels. He is in no team, and Team A still has him leaving.
    let s = Sandbox::new("leave-join-cancel");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("eli", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Eli"]);
    s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    s.ok("ben", "2027-01-06T09:00", &["day", "start"]);
    s.ok("ben", "2027-01-06T12:00", &["team", "leave"]);
    let v = s.ok("ben", "2027-01-06T13:00", &["team", "join", "--folder", &b, "--as", "Ben"]);
    assert_eq!(v["result"]["moved_from"], Value::Null);
    let v = s.ok("ben", "2027-01-06T14:00", &["team", "cancel-move"]);
    assert_eq!(v["result"]["staying_in"], Value::Null);

    let st = &s.ok("ben", "2027-01-07T08:00", &["team", "status"])["result"];
    assert_eq!((&st["member_of"], &st["pending_move"]), (&Value::Null, &Value::Null));
    let st = &s.ok("ana", "2027-01-07T08:00", &["team", "status"])["result"];
    let ben = st["members"].as_array().unwrap().iter().find(|m| m["name"] == "Ben").unwrap();
    assert_eq!((ben["left"].as_str(), ben["former"].as_bool()), (Some("2027-01-06"), Some(true)));
}

#[test]
fn cancelling_a_move_puts_back_your_own_or_the_staying_teams_cycle_time_and_target() {
    // T-12. Team A uses 40-minute blocks and a target of 10; Ben's own settings are 26 and 15.
    let s = Sandbox::new("cancel-settings");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["settings", "set", "--cycle", "40", "--target", "10"]);
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["settings", "set", "--cycle", "26", "--target", "15"]);
    let mine = |when: &str| {
        let r = s.ok("ben", when, &["settings", "get"])["result"].clone();
        (r["cycle_minutes"].as_u64().unwrap(), r["target"].as_u64().unwrap())
    };

    // A first join, after starting the day: waits for tomorrow, but takes Team A's settings now.
    s.ok("ben", "2027-01-04T09:00", &["day", "start"]);
    s.ok("ben", "2027-01-04T10:00", &["team", "join", "--folder", &a, "--as", "Ben"]);
    assert_eq!(mine("2027-01-04T10:00"), (40, 10));
    // Cancelled: no team stays, so Ben's own settings come back. A dry run says so and changes nothing.
    let v = s.ok("ben", "2027-01-04T11:00", &["--dry-run", "team", "cancel-move"]);
    assert_eq!((v["result"]["settings"]["cycle_minutes"].as_u64(), v["result"]["settings"]["target"].as_u64()), (Some(26), Some(15)));
    assert_eq!(mine("2027-01-04T11:00"), (40, 10));
    s.ok("ben", "2027-01-04T11:00", &["team", "cancel-move"]);
    assert_eq!(mine("2027-01-04T11:00"), (26, 15));

    // In Team B (20-minute blocks, target 18), a move to Team A cancelled: Team B's settings come back.
    s.ok("eli", MON, &["settings", "set", "--cycle", "20", "--target", "18"]);
    s.ok("eli", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Eli"]);
    s.ok("ben", "2027-01-05T08:00", &["team", "join", "--folder", &b, "--as", "Ben"]);
    s.ok("ben", "2027-01-05T09:00", &["day", "start"]);
    s.ok("ben", "2027-01-05T10:00", &["team", "join", "--folder", &a, "--as", "Ben"]);
    assert_eq!(mine("2027-01-05T10:00"), (40, 10));
    s.ok("ben", "2027-01-05T11:00", &["team", "cancel-move"]);
    assert_eq!(mine("2027-01-05T11:00"), (20, 18));
}

#[test]
fn a_day_started_before_the_team_folder_syncs_uses_the_team_settings_last_read() {
    // T-13. Team A moves to 40-minute blocks from Tuesday; on Tuesday morning Ben's
    // copy of the folder isn't there yet.
    let s = Sandbox::new("kept-settings");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    s.ok("ana", "2027-01-04T08:30", &["team", "set", "--cycle", "40", "--target", "10"]);
    let v = s.ok("ben", "2027-01-04T09:00", &["day", "start"]);
    assert!(v["notices"].as_array().unwrap().iter().all(|n| !n["code"].as_str().unwrap_or("").starts_with("team_settings")));

    let away = s.root.join("Dropbox-away");
    std::fs::rename(s.root.join("Dropbox"), &away).unwrap();
    let v = s.ok("ben", "2027-01-05T09:00", &["day", "start"]);
    let notice = v["notices"].as_array().unwrap().iter().find(|n| n["code"] == "team_settings_kept").cloned();
    assert!(notice.is_some(), "{}", v["notices"]);
    let day: Value = serde_json::from_slice(&std::fs::read(s.root.join("ben/days/2027-01-05.json")).unwrap()).unwrap();
    assert_eq!(day["cycle_minutes"], 40);

    // Back, the day publishes to the team.
    std::fs::rename(&away, s.root.join("Dropbox")).unwrap();
    let blocks = s.ok("ben", "2027-01-05T10:00", &["block", "list"]);
    let first = blocks["result"]["blocks"][0]["start"].as_str().unwrap().to_string();
    let v = s.ok("ben", "2027-01-05T10:00", &["block", "note", "--block", &first, "--note", "synced"]);
    let team = v["notices"].as_array().unwrap().iter().find(|n| n["type"] == "team").cloned().unwrap();
    assert_eq!(team["code"], "published", "{team}");
}

#[test]
fn leaving_sets_the_last_day_and_keeps_the_member_listed_as_former() {
    let s = Sandbox::new("leave");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    s.ok("ben", "2027-01-06T09:00", &["day", "start"]);
    let v = s.ok("ben", "2027-01-06T12:00", &["team", "leave"]);
    assert_eq!((v["result"]["last_day"].as_str(), v["result"]["today_counts"].as_bool()), (Some("2027-01-06"), Some(true)));
    let st = &s.ok("ana", "2027-01-08T08:00", &["team", "status"])["result"];
    let ben = st["members"].as_array().unwrap().iter().find(|m| m["name"] == "Ben").unwrap();
    assert_eq!((ben["left"].as_str(), ben["former"].as_bool()), (Some("2027-01-06"), Some(true)));
    // Ben's own history still says which team those days belonged to.
    let st = &s.ok("ben", "2027-01-08T08:00", &["--date", "2027-01-05", "team", "status"])["result"];
    assert_eq!(st["member_of"]["team"], "team-a");
    s.err("ben", "2027-01-08T08:00", &["team", "leave"], 4, "not_in_a_team");
}

#[test]
fn moving_team_ends_the_old_membership_and_marks_the_old_team() {
    let s = Sandbox::new("move");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("eli", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Eli"]);
    let v = s.ok("ana", "2027-01-11T08:00", &["team", "join", "--folder", &b, "--as", "Ana"]);
    assert_eq!(v["result"]["moved_from"]["last_day"], "2027-01-10");
    let in_a = &s.ok("eli", "2027-01-11T08:00", &["--date", "2027-01-11", "team", "status"])["result"];
    assert_eq!(in_a["team"]["id"], "team-b");
    // Team A sees Ana as a former member; her two ids are different.
    let st = &s.ok("ana", "2027-01-11T08:00", &["--date", "2027-01-05", "team", "status"])["result"];
    assert_eq!(st["team"]["id"], "team-a");
    let old = st["members"].as_array().unwrap().iter().find(|m| m["name"] == "Ana").unwrap();
    assert_eq!(old["former"], true);
    let now = &s.ok("ana", "2027-01-11T08:00", &["team", "status"])["result"];
    assert_eq!(now["team"]["id"], "team-b");
    assert_ne!(now["member_of"]["member"], st["member_of"]["member"]);
}

#[test]
fn team_set_changes_cycle_and_target_from_tomorrow_and_warns_but_saves_an_unreachable_target() {
    let s = Sandbox::new("set");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    let v = s.ok("ana", MON, &["team", "set", "--cycle", "40"]);
    let r = &v["result"];
    assert_eq!((r["setting"]["from"].as_str(), r["setting"]["cycle_minutes"].as_u64(), r["setting"]["target"].as_u64()), (Some("2027-01-05"), Some(40), Some(20)));
    assert_eq!(r["setting"]["reachable"], false);
    assert_eq!(v["notices"][0]["code"], "target_unreachable");
    let st = &s.ok("ana", MON, &["team", "status"])["result"];
    assert_eq!(st["team"]["setting"]["cycle_minutes"], 20);
    assert_eq!(st["team"]["pending_setting"]["cycle_minutes"], 40);

    let v = s.ok("ana", MON, &["team", "set", "--target", "10", "--edit-window", "28"]);
    assert_eq!((v["result"]["setting"]["target"].as_u64(), v["result"]["setting"]["cycle_minutes"].as_u64()), (Some(10), Some(40)));
    assert_eq!(v["notices"].as_array().unwrap().len(), 0);
    assert_eq!(v["result"]["edit_window_days"], 28);

    s.err("ana", MON, &["team", "set", "--cycle", "30"], 4, "bad_setting");
    s.err("ana", MON, &["team", "set", "--edit-window", "0"], 4, "bad_setting");
    s.err("ana", MON, &["team", "set"], 2, "nothing_to_set");
    s.err("ben", MON, &["team", "set", "--target", "5"], 4, "not_in_a_team");
}

#[test]
fn join_needs_a_team_in_the_folder_and_dry_run_changes_nothing() {
    let s = Sandbox::new("dry");
    let a = s.shared("team-a");
    s.err("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"], 3, "no_team");
    let v = s.ok("ana", MON, &["--dry-run", "team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    assert_eq!(v["result"]["saved"], false);
    assert!(!PathBuf::from(&a).join("team.json").exists());
    assert_eq!(s.ok("ana", MON, &["team", "status"])["result"]["team"], Value::Null);
}

#[test]
fn settings_set_warns_about_an_unreachable_target_but_saves_it() {
    let s = Sandbox::new("settings-warn");
    let v = s.ok("ana", MON, &["settings", "set", "--target", "30"]);
    assert_eq!(v["result"]["saved"], true);
    assert_eq!(v["result"]["max_points"], 26);
    assert_eq!(v["notices"][0]["code"], "target_unreachable");
    let v = s.ok("ana", MON, &["settings", "set", "--target", "26"]);
    assert_eq!(v["notices"].as_array().unwrap().len(), 0);
}

fn team_day(s: &Sandbox, team: &str, who_prefix: &str, date: &str) -> Option<Value> {
    let members = s.root.join("Dropbox").join(team).join("members");
    let dir = std::fs::read_dir(&members).ok()?.flatten().find(|e| e.file_name().to_string_lossy().starts_with(who_prefix))?;
    let text = std::fs::read_to_string(dir.path().join("days").join(format!("{date}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

fn team_notice(v: &Value) -> Value {
    v["notices"].as_array().unwrap().iter().find(|n| n["type"] == "team").cloned().unwrap_or(Value::Null)
}

#[test]
fn saving_a_day_publishes_it_and_editing_yesterday_raises_the_revision() {
    let s = Sandbox::new("publish");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    let v = s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    assert_eq!(team_notice(&v)["code"], "published");
    s.ok("ana", "2027-01-04T10:00", &["day", "toggle"]);
    s.ok("ana", "2027-01-04T10:40", &["day", "toggle"]);
    let first = team_day(&s, "team-a", "ana-", "2027-01-04").unwrap();
    assert!(first["revision"].as_u64().unwrap() >= 2);
    assert!(first.get("notes").is_none());

    // The next day, yesterday is corrected: the team copy changes.
    let before = first["revision"].as_u64().unwrap();
    let v = s.ok("ana", "2027-01-05T09:00", &["--date", "2027-01-04", "block", "categorise", "--blocks", "10:00..10:20", "--category", "idle"]);
    assert_eq!(team_notice(&v)["code"], "published");
    let after = team_day(&s, "team-a", "ana-", "2027-01-04").unwrap();
    assert_eq!(after["revision"].as_u64().unwrap(), before + 1);
    assert_eq!(after["inputs"]["losses"]["idle"], 40);
    assert_eq!(after["inputs"]["losses"]["system_down"], 0);
}

#[test]
fn editing_a_day_outside_the_edit_window_says_the_team_copy_is_locked() {
    let s = Sandbox::new("locked");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ana", "2027-01-04T17:40", &["--date", "2027-01-04", "day", "start", "--at", "09:00"]);
    let before = team_day(&s, "team-a", "ana-", "2027-01-04").unwrap();
    let v = s.ok("ana", "2027-01-25T09:00", &["--date", "2027-01-04", "block", "rework", "--blocks", "09:00"]);
    let n = team_notice(&v);
    assert_eq!(n["code"], "locked");
    assert!(n["message"].as_str().unwrap().contains("locked"), "{n}");
    assert_eq!(team_day(&s, "team-a", "ana-", "2027-01-04").unwrap(), before);
}

#[test]
fn a_day_started_after_a_team_change_uses_the_new_cycle_time_and_target() {
    let s = Sandbox::new("start-settings");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    s.ok("ana", MON, &["team", "set", "--cycle", "40", "--target", "10"]);
    // Ben's own settings still say 20 minutes; his next day follows the team.
    let v = s.ok("ben", "2027-01-05T09:00", &["day", "start"]);
    assert_eq!(team_notice(&v)["code"], "published");
    let d = team_day(&s, "team-a", "ben-", "2027-01-05").unwrap();
    assert_eq!(d["cycle_minutes"], 40);
    let v = s.ok("ben", "2027-01-05T17:40", &["report", "day"]);
    assert_eq!(v["result"]["inputs"]["target_points"], 10);
}

#[test]
fn deleting_a_day_takes_it_out_of_the_team() {
    let s = Sandbox::new("delete");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    assert!(team_day(&s, "team-a", "ana-", "2027-01-04").is_some());
    let v = s.ok("ana", "2027-01-04T09:05", &["day", "delete", "--yes"]);
    assert_eq!(team_notice(&v)["code"], "withdrawn");
    assert!(team_day(&s, "team-a", "ana-", "2027-01-04").is_none());
}

#[test]
fn a_day_with_no_team_publishes_nothing_and_says_nothing() {
    let s = Sandbox::new("solo");
    let v = s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    assert_eq!(team_notice(&v), Value::Null);
}

#[test]
fn team_report_pools_the_members_days_and_lists_each_member() {
    let s = Sandbox::new("report");
    let a = s.shared("team-a");
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "join", "--folder", &a, "--as", "Ben"]);
    // Ana works Mon and Tue with a stop; Ben works Mon only.
    for (who, date) in [("ana", "2027-01-04"), ("ana", "2027-01-05"), ("ben", "2027-01-04")] {
        s.ok(who, &format!("{date}T17:40"), &["--date", date, "day", "start", "--at", "09:00"]);
    }
    s.ok("ana", "2027-01-05T17:40", &["--date", "2027-01-05", "block", "set-type", "--block", "10:00", "--type", "lost"]);

    let v = s.ok("ben", "2027-01-08T12:00", &["team", "report", "--week-of", "2027-01-05", "--csv"]);
    let r = &v["result"];
    assert_eq!((r["period"]["from"].as_str(), r["period"]["to"].as_str()), (Some("2027-01-04"), Some("2027-01-10")));
    assert_eq!((r["pooled"]["member_days"].as_u64(), r["pooled"]["members"].as_u64()), (Some(3), Some(2)));
    // Pooled = each member's own days added up.
    let mut work = 0;
    let mut target = 0;
    for (who, date) in [("ana", "2027-01-04"), ("ana", "2027-01-05"), ("ben", "2027-01-04")] {
        let d = &s.ok(who, "2027-01-08T12:00", &["--date", date, "report", "day"])["result"]["inputs"];
        work += d["work_points"].as_u64().unwrap();
        target += d["target_points"].as_u64().unwrap();
    }
    assert_eq!(r["pooled"]["inputs"]["work_points"].as_u64(), Some(work));
    assert_eq!(r["pooled"]["inputs"]["target_points"].as_u64(), Some(target));
    let names: Vec<&str> = r["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 2);
    assert_eq!(r["days"].as_array().unwrap().len(), 2);
    assert_eq!((r["mixed_rules"].as_bool(), r["skipped"].as_array().unwrap().len()), (Some(false), 0));
    let csv = r["csv"].as_str().unwrap();
    assert_eq!(csv.lines().count(), 4);
    assert!(csv.lines().last().unwrap().starts_with("Team A (pooled),3,"));

    // One day, and another person reading the same folder.
    let v = s.ok("ana", "2027-01-08T12:00", &["--date", "2027-01-05", "team", "report", "--day"]);
    assert_eq!(v["result"]["pooled"]["member_days"], 1);
    let v = s.ok("zed", "2027-01-08T12:00", &["team", "report", "--week-of", "2027-01-04", "--folder", &a]);
    assert_eq!(v["result"]["pooled"]["member_days"], 3);
    s.err("zed", "2027-01-08T12:00", &["team", "report"], 3, "no_team");
    s.err("zed", "2027-01-08T12:00", &["team", "report", "--day", "--week-of", "2027-01-04", "--folder", &a], 2, "conflicting_flags");
}

/// The team recorded on a person's own day file.
fn recorded_team(s: &Sandbox, who: &str, date: &str) -> Value {
    let text = std::fs::read_to_string(s.root.join(who).join("days").join(format!("{date}.json"))).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["team"].clone()
}

#[test]
fn moving_team_at_15_00_after_starting_keeps_today_and_earlier_with_the_old_team() {
    let s = Sandbox::new("move-late");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Ben"]);
    s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    assert_eq!(recorded_team(&s, "ana", "2027-01-04"), "team-a");

    let v = s.ok("ana", "2027-01-04T15:00", &["team", "join", "--folder", &b, "--as", "Ana"]);
    assert_eq!((v["result"]["from"].as_str(), v["result"]["today_counts"].as_bool()), (Some("2027-01-05"), Some(false)));
    // Today still counts for Team A, and edits to it still reach Team A.
    let v = s.ok("ana", "2027-01-04T15:10", &["block", "set-type", "--block", "10:00", "--type", "lost"]);
    assert_eq!(team_notice(&v)["code"], "published");
    assert!(team_day(&s, "team-a", "ana-", "2027-01-04").is_some());
    assert!(team_day(&s, "team-b", "ana-", "2027-01-04").is_none());

    // Tomorrow's day records and publishes to Team B.
    let v = s.ok("ana", "2027-01-05T09:00", &["day", "start"]);
    assert_eq!(recorded_team(&s, "ana", "2027-01-05"), "team-b");
    assert_eq!(team_notice(&v)["code"], "published");
    assert!(team_day(&s, "team-b", "ana-", "2027-01-05").is_some());

    // T-Q12: editing yesterday afterwards republishes it to Team A, its team,
    // and never to Team B.
    let before = team_day(&s, "team-a", "ana-", "2027-01-04").unwrap();
    let v = s.ok("ana", "2027-01-05T10:00", &["--date", "2027-01-04", "block", "set-type", "--block", "11:00", "--type", "lost"]);
    assert_eq!(team_notice(&v)["code"], "published");
    let after = team_day(&s, "team-a", "ana-", "2027-01-04").unwrap();
    assert_eq!(after["revision"].as_u64(), before["revision"].as_u64().map(|r| r + 1));
    assert!(team_day(&s, "team-b", "ana-", "2027-01-04").is_none());
}

#[test]
fn moving_team_at_08_00_before_starting_makes_today_count_for_the_new_team() {
    let s = Sandbox::new("move-early");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Ben"]);
    s.ok("ana", "2027-01-04T09:00", &["day", "start"]);

    let v = s.ok("ana", "2027-01-05T08:00", &["team", "join", "--folder", &b, "--as", "Ana"]);
    assert_eq!((v["result"]["from"].as_str(), v["result"]["today_counts"].as_bool()), (Some("2027-01-05"), Some(true)));
    s.ok("ana", "2027-01-05T09:00", &["day", "start"]);
    assert_eq!(recorded_team(&s, "ana", "2027-01-05"), "team-b");
    assert!(team_day(&s, "team-b", "ana-", "2027-01-05").is_some());

    // Yesterday is still Team A's (T-Q12); Team B never gets it.
    let v = s.ok("ana", "2027-01-05T10:00", &["--date", "2027-01-04", "block", "set-type", "--block", "11:00", "--type", "lost"]);
    assert_eq!(team_notice(&v)["code"], "published");
    assert!(team_day(&s, "team-b", "ana-", "2027-01-04").is_none());
    // Leaving Team B from tomorrow: today stays Team B's, tomorrow is no team's.
    s.ok("ana", "2027-01-05T11:00", &["team", "leave"]);
    let v = s.ok("ana", "2027-01-05T11:10", &["block", "set-type", "--block", "10:00", "--type", "lost"]);
    assert_eq!(team_notice(&v)["code"], "published");
    let v = s.ok("ana", "2027-01-06T09:00", &["day", "start"]);
    assert_eq!(team_notice(&v), serde_json::Value::Null);
    assert!(team_day(&s, "team-b", "ana-", "2027-01-06").is_none());
}

#[test]
fn a_started_day_stays_with_the_team_it_was_started_in() {
    let s = Sandbox::new("recorded");
    let (a, b) = (s.shared("team-a"), s.shared("team-b"));
    s.ok("ana", MON, &["team", "create", "--folder", &a, "--name", "Team A", "--as", "Ana"]);
    s.ok("ben", MON, &["team", "create", "--folder", &b, "--name", "Team B", "--as", "Ben"]);
    // Ana moves to Team B before starting, so today is Team B's.
    s.ok("ana", "2027-01-04T08:30", &["team", "join", "--folder", &b, "--as", "Ana"]);
    s.ok("ana", "2027-01-04T09:00", &["day", "start"]);
    assert_eq!(recorded_team(&s, "ana", "2027-01-04"), "team-b");
    // Leaving Team B and rejoining A can't make today Team A's: it's started.
    let v = s.ok("ana", "2027-01-04T09:10", &["team", "join", "--folder", &a, "--as", "Ana"]);
    assert_eq!(v["result"]["from"], "2027-01-05");
    let v = s.ok("ana", "2027-01-04T09:20", &["block", "set-type", "--block", "09:00", "--type", "lost"]);
    assert_eq!(team_notice(&v)["code"], "published");
    assert!(team_day(&s, "team-a", "ana-", "2027-01-04").is_none());
}
