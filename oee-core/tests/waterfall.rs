//! D-64: the waterfall from available time to worked time.

use oee_core::*;

fn inputs(day: u32, planned: u32, losses: &[(LostCategory, u32)]) -> DayInputs {
    let mut i = DayInputs { day_minutes: day, planned_minutes: planned, work_points: 10, target_points: 20, ..Default::default() };
    for (c, m) in losses {
        i.losses.add(*c, *m);
    }
    i
}

#[test]
fn steps_fall_from_available_to_worked_in_the_fixed_order() {
    // Wait before System Down in the input: the order still follows FR-009.
    let i = inputs(2600, 300, &[(LostCategory::Wait, 60), (LostCategory::SystemDown, 40), (LostCategory::ChangeOver, 30)]);
    let steps = waterfall(&i);
    let kinds: Vec<StepKind> = steps.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        vec![
            StepKind::Available,
            StepKind::Lost(LostCategory::SystemDown),
            StepKind::Lost(LostCategory::ChangeOver),
            StepKind::Lost(LostCategory::Idle),
            StepKind::Lost(LostCategory::Management),
            StepKind::Lost(LostCategory::Wait),
            StepKind::Worked,
        ],
        "every category has a step, even with no minutes"
    );
    assert_eq!((steps[0].from, steps[0].to), (0, 2300));
    assert_eq!((steps[1].from, steps[1].to), (2300, 2260));
    assert_eq!((steps[2].from, steps[2].to), (2260, 2230));
    assert_eq!((steps[3].from, steps[3].to), (2230, 2230), "Idle: 0, at the level");
    assert_eq!((steps[4].from, steps[4].to), (2230, 2230), "Management: 0");
    assert_eq!((steps[5].from, steps[5].to), (2230, 2170));
    assert_eq!((steps[6].from, steps[6].to), (0, 2170));
    let lost: u32 = steps[1..6].iter().map(Step::minutes).sum();
    assert_eq!(steps[0].minutes() - lost, steps[6].minutes());
    let share = f64::from(steps[6].minutes()) / f64::from(steps[0].minutes());
    assert!((share - Metrics::from_inputs(&i).availability).abs() < 1e-9);
}

#[test]
fn a_week_with_no_lost_time_shows_every_category_at_zero() {
    let steps = waterfall(&inputs(2600, 300, &[]));
    assert_eq!(steps.len(), 2 + LostCategory::ALL.len());
    assert!(steps[1..6].iter().all(|s| s.minutes() == 0 && s.from == 2300));
    assert_eq!(steps[0].minutes(), steps[6].minutes());
}

#[test]
fn a_week_of_days_off_has_no_steps() {
    let none = week_report(std::iter::empty::<Option<&DayInputs>>());
    assert!(waterfall(&none.totals).is_empty());
    assert!(waterfall(&inputs(300, 300, &[])).is_empty(), "all planned leaves nothing available");
}

#[test]
fn lost_time_never_falls_below_zero() {
    let steps = waterfall(&inputs(100, 0, &[(LostCategory::Idle, 80), (LostCategory::Wait, 60)]));
    assert_eq!(steps.last().unwrap().minutes(), 0);
    assert_eq!(steps[3].minutes(), 80, "Idle");
    assert_eq!(steps[5].minutes(), 20, "Wait is cut to what was left");
}
