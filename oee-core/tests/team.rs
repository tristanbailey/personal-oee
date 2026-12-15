//! Team pooling (docs/TEAM_PLAN.md, T-01).

use oee_core::{week_report, DayInputs, LossMinutes, MemberId, SkipReason, TeamAggregate, TeamDay, TeamId};

fn pct(x: f64) -> f64 {
    (x * 1000.0).round() / 10.0
}

#[allow(clippy::too_many_arguments)]
fn inputs(planned: u32, sd: u32, co: u32, idle: u32, mg: u32, wait: u32, points: u32, rework: u32) -> DayInputs {
    DayInputs {
        day_minutes: 520,
        planned_minutes: planned,
        losses: LossMinutes::new(sd, co, idle, mg, wait),
        work_points: points,
        rework_points: rework,
        target_points: 20,
        ..Default::default()
    }
    .with_cycle(20)
}

/// PRD Appendix A, Week 4.
fn week4() -> [DayInputs; 5] {
    [
        inputs(150, 0, 20, 0, 80, 0, 14, 0),
        inputs(110, 60, 10, 0, 50, 0, 11, 1),
        inputs(110, 0, 30, 20, 0, 20, 15, 2),
        inputs(90, 0, 20, 0, 0, 0, 18, 0),
        inputs(90, 0, 30, 40, 20, 0, 16, 0),
    ]
}

fn team(s: &str) -> TeamId {
    TeamId::new(s).unwrap()
}

fn member(s: &str) -> MemberId {
    MemberId::new(s).unwrap()
}

fn day(t: &str, m: &str, date: u32, inputs: DayInputs) -> TeamDay<u32> {
    TeamDay {
        team: team(t),
        member: member(m),
        date,
        revision: 1,
        cycle_minutes: 20,
        rules_version: 1,
        inputs,
    }
}

fn twenty(_: u32) -> u32 {
    20
}

#[test]
fn three_members_pool_to_the_same_figures_as_summing_by_hand() {
    // Appendix A's five days shared out between three members on two dates.
    let w = week4();
    let days = vec![
        day("a", "ana", 1, w[0]),
        day("a", "ben", 1, w[1]),
        day("a", "cai", 1, w[2]),
        day("a", "ana", 2, w[3]),
        day("a", "ben", 2, w[4]),
    ];
    let agg = TeamAggregate::new(&team("a"), &days, twenty).unwrap();
    let t = agg.pooled(|_| true);
    assert_eq!((t.member_days, t.members), (5, 3));
    assert_eq!(t.inputs.day_minutes, 2600);
    assert_eq!(t.inputs.planned_minutes, 550);
    assert_eq!(t.inputs.downtime_minutes(), 400);
    assert_eq!((t.inputs.work_points, t.inputs.target_points, t.inputs.rework_points), (74, 100, 3));
    let m = t.metrics;
    assert_eq!((pct(m.availability), pct(m.efficiency), pct(m.quality), pct(m.oee)), (80.5, 87.9, 98.0, 69.3));
    // The same as pooling the five days as one person's week.
    assert_eq!(m, week_report(w.iter().map(Some)).metrics);
}

#[test]
fn a_day_from_another_team_is_refused_and_nothing_is_pooled() {
    let w = week4();
    let days = vec![day("a", "ana", 1, w[0]), day("b", "eli", 1, w[1])];
    let e = TeamAggregate::new(&team("a"), &days, twenty).unwrap_err();
    assert_eq!((e.expected, e.found), (team("a"), team("b")));
}

#[test]
fn a_day_with_the_wrong_cycle_time_is_skipped_and_listed() {
    let w = week4();
    let mut old_app = day("a", "cai", 2, w[2]);
    old_app.cycle_minutes = 20;
    let mut on_time = day("a", "ana", 2, w[3]);
    on_time.cycle_minutes = 40;
    let days = vec![day("a", "ana", 1, w[0]), on_time, old_app];
    // The team moved to 40-minute blocks on date 2.
    let agg = TeamAggregate::new(&team("a"), &days, |d| if d >= 2 { 40 } else { 20 }).unwrap();
    assert_eq!(agg.included().len(), 2);
    assert_eq!(agg.skipped().len(), 1);
    assert_eq!(agg.skipped()[0].day.member, member("cai"));
    assert_eq!(agg.skipped()[0].reason, SkipReason::WrongCycle { day: 20, team: 40 });
    assert_eq!(agg.pooled(|_| true).member_days, 2);
}

#[test]
fn the_highest_revision_of_a_day_wins() {
    let w = week4();
    let mut corrected = day("a", "ana", 1, w[1]);
    corrected.revision = 3;
    let mut middle = day("a", "ana", 1, w[2]);
    middle.revision = 2;
    let days = vec![day("a", "ana", 1, w[0]), corrected, middle];
    let agg = TeamAggregate::new(&team("a"), &days, twenty).unwrap();
    assert_eq!(agg.included().len(), 1);
    assert_eq!(agg.included()[0].revision, 3);
    assert_eq!(agg.pooled(|_| true).inputs, w[1]);
}

#[test]
fn a_zero_work_day_counts_and_pulls_the_team_down() {
    let w = week4();
    let zero = DayInputs { work_points: 0, rework_points: 0, work_minutes: 0, rework_minutes: 0, ..w[0] };
    let days = vec![day("a", "ana", 1, w[0]), day("a", "ben", 1, zero)];
    let agg = TeamAggregate::new(&team("a"), &days, twenty).unwrap();
    let t = agg.pooled(|_| true);
    assert_eq!(t.member_days, 2);
    assert_eq!(t.inputs.target_points, 40);
    // 280 work minutes over both days' run time, 270 + 270 (FR-048).
    assert_eq!(pct(t.metrics.efficiency), 51.9);
}

#[test]
fn no_days_gives_zeros() {
    let agg = TeamAggregate::<u32>::new(&team("a"), &[], twenty).unwrap();
    let t = agg.pooled(|_| true);
    assert_eq!((t.member_days, t.members, t.metrics.oee), (0, 0, 0.0));
}

#[test]
fn figures_group_by_member_by_day_and_by_week() {
    let w = week4();
    let days = vec![
        day("a", "ana", 1, w[0]),
        day("a", "ben", 1, w[1]),
        day("a", "ana", 2, w[2]),
        day("a", "ana", 8, w[3]),
        day("a", "ben", 9, w[4]),
    ];
    let agg = TeamAggregate::new(&team("a"), &days, twenty).unwrap();

    let first_week = |d: u32| d < 8;
    let members = agg.by_member(first_week);
    assert_eq!(members.len(), 2);
    assert_eq!((members[0].0.as_str(), members[0].1.member_days), ("ana", 2));
    assert_eq!((members[1].0.as_str(), members[1].1.member_days), ("ben", 1));

    let per_day = agg.grouped(|d| d);
    assert_eq!(per_day.iter().map(|(d, t)| (*d, t.member_days)).collect::<Vec<_>>(), vec![(1, 2), (2, 1), (8, 1), (9, 1)]);

    let per_week = agg.grouped(|d| (d - 1) / 7);
    assert_eq!(per_week.len(), 2);
    assert_eq!((per_week[0].1.member_days, per_week[0].1.members), (3, 2));
    assert_eq!(per_week[1].1.inputs, {
        let mut i = w[3];
        i += w[4];
        i
    });
}

#[test]
fn mixed_rules_versions_are_reported() {
    let w = week4();
    let mut newer = day("a", "ben", 2, w[1]);
    newer.rules_version = 2;
    let days = vec![day("a", "ana", 1, w[0]), newer];
    let agg = TeamAggregate::new(&team("a"), &days, twenty).unwrap();
    assert_eq!(agg.rules_versions(|_| true).into_iter().collect::<Vec<_>>(), vec![1, 2]);
    assert_eq!(agg.rules_versions(|d| d == 1).len(), 1);
}

#[test]
fn ids_are_safe_folder_names() {
    for good in ["a", "team-a", "a1b2", "x".repeat(40).as_str()] {
        assert!(TeamId::new(good).is_ok(), "{good}");
    }
    for bad in ["", "Team", "a b", "../x", "-a", "a/b", "é", "x".repeat(41).as_str()] {
        assert!(TeamId::new(bad).is_err(), "{bad}");
        assert!(MemberId::new(bad).is_err(), "{bad}");
    }
    let json = serde_json::to_string(&team("team-a")).unwrap();
    assert_eq!(json, "\"team-a\"");
    assert!(serde_json::from_str::<TeamId>("\"../etc\"").is_err());
}
