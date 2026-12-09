//! The andon panel: stack light, status word and toggle (D-15 to D-18).

use eframe::egui::{self, Color32, Sense, Stroke, Vec2};

use crate::theme;
use oee_core::{Mode, PlannedKind, StopSummary, Tracker};

fn hhmm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// D-16: the big status word.
pub fn status_word(tracker: Option<&Tracker>) -> &'static str {
    match tracker.map(|t| t.mode()) {
        None => "NOT STARTED",
        Some(Mode::Work) => "WORK",
        Some(Mode::Downtime { .. }) => "DOWNTIME",
        Some(Mode::Planned { kind, .. }) => match kind {
            PlannedKind::Break => "BREAK",
            PlannedKind::Meeting => "MEETING",
        },
        Some(Mode::Ended) => "DAY ENDED",
    }
}

/// D-16: the line under the status word, which changes with the mode.
pub fn sub_line(tracker: Option<&Tracker>, now: u32) -> String {
    let Some(t) = tracker else {
        return "Set a start time to begin the day".into();
    };
    match t.mode() {
        Mode::Work => {
            let into = now.saturating_sub(t.record.start);
            let total = t.record.slot_count().max(1);
            let cycle = t.record.cycle_minutes;
            let block = (into / cycle + 1).min(total);
            let left = cycle - into % cycle;
            format!("Block {block} of {total} · {left} min left")
        }
        Mode::Downtime { since } => {
            let mins = now.saturating_sub(since);
            let mut line = format!("Since {} · {mins} min", hhmm(since));
            // FR-014: a stop of 5 minutes or less is ignored.
            if mins <= 5 {
                line.push_str(" · under 5 min is ignored");
            }
            line
        }
        Mode::Planned { kind, until } => {
            let name = t
                .record
                .planned
                .iter()
                .find(|w| w.end == until && w.start <= now && !w.label.is_empty())
                .map(|w| w.label.as_str())
                .unwrap_or(match kind {
                    PlannedKind::Break => "Break",
                    PlannedKind::Meeting => "Meeting",
                });
            format!("{name} · until {}, then back to Work", hhmm(until))
        }
        Mode::Ended => format!("Finished at {}", hhmm(t.record.end)),
    }
}

/// Which lamps are lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lamps {
    pub red: bool,
    pub amber: bool,
    pub green: bool,
}

impl Lamps {
    const OFF: Lamps = Lamps {
        red: false,
        amber: false,
        green: false,
    };
}

/// D-15: red = Downtime, amber = Planned, green = Work. All off when the day
/// hasn't started (`None`) or has ended.
pub fn lamps(mode: Option<Mode>) -> Lamps {
    match mode {
        Some(Mode::Work) => Lamps {
            green: true,
            ..Lamps::OFF
        },
        Some(Mode::Downtime { .. }) => Lamps {
            red: true,
            ..Lamps::OFF
        },
        Some(Mode::Planned { .. }) => Lamps {
            amber: true,
            ..Lamps::OFF
        },
        Some(Mode::Ended) | None => Lamps::OFF,
    }
}

/// D-18: the message shown after a stop ends.
pub fn stop_message(stop: StopSummary) -> String {
    let m = stop.minutes;
    match stop.lost_blocks {
        0 => format!("{m} min stop ignored. It counts as Work."),
        1 => format!("{m} min stop logged as 1 lost block. Categorise it later."),
        n => format!("{m} min stop logged as {n} lost blocks. Categorise them later."),
    }
}

/// What pressing the big button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    /// FR-011: Work → Downtime, Downtime → Work.
    ToggleDowntime,
    /// FR-006: push the finish time out by one block.
    Extend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Red,
    Green,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToggleButton {
    pub label: String,
    pub tone: Tone,
    /// `None` means the button is shown but disabled.
    pub action: Option<ToggleAction>,
}

/// D-65: the minutes Extend would add to the day (`Tracker::extended_end`):
/// one cycle time, more when the day ends part-way through a block, and 0
/// once it ends at midnight.
pub fn extend_minutes(t: &Tracker) -> u32 {
    t.extended_end() - t.record.end
}

/// D-65: the Extend button's words, e.g. "Extend 30 min" on a 30-minute day.
pub fn extend_label(minutes: u32) -> String {
    if minutes == 0 {
        "The day ends at midnight".into()
    } else {
        format!("Extend {minutes} min")
    }
}

/// D-17: the full-width button for each mode. `extend_minutes` is what
/// Extend would add (see `extend_minutes`); at 0 the button is disabled.
pub fn toggle_button(mode: Mode, extend_minutes: u32) -> ToggleButton {
    match mode {
        Mode::Work => ToggleButton {
            label: "Stop work".into(),
            tone: Tone::Red,
            action: Some(ToggleAction::ToggleDowntime),
        },
        Mode::Downtime { .. } => ToggleButton {
            label: "Back to work".into(),
            tone: Tone::Green,
            action: Some(ToggleAction::ToggleDowntime),
        },
        Mode::Planned { .. } => ToggleButton {
            label: "Planned downtime".into(),
            tone: Tone::Neutral,
            action: None,
        },
        Mode::Ended => ToggleButton {
            label: extend_label(extend_minutes),
            tone: Tone::Neutral,
            action: (extend_minutes > 0).then_some(ToggleAction::Extend),
        },
    }
}

/// Draw the big button across the full width. Returns the action if pressed.
pub fn big_toggle(ui: &mut egui::Ui, spec: ToggleButton) -> Option<ToggleAction> {
    let p = theme::of(ui);
    let (fill, text_colour) = match spec.tone {
        Tone::Red => (p.down, p.on_fill),
        Tone::Green => (p.work, p.on_fill),
        Tone::Neutral => (p.line, p.muted),
    };
    let text = egui::RichText::new(spec.label)
        .size(22.0)
        .strong()
        .color(text_colour);
    let button = egui::Button::new(text)
        .fill(fill)
        .min_size(Vec2::new(ui.available_width(), 52.0));
    let clicked = ui.add_enabled(spec.action.is_some(), button).clicked();
    spec.action.filter(|_| clicked)
}

/// Draw the three lamps stacked vertically: red, amber, green.
pub fn stack_light(ui: &mut egui::Ui, lit: Lamps) {
    let radius = 14.0;
    let gap = 8.0;
    let size = Vec2::new(radius * 2.0 + 16.0, (radius * 2.0 + gap) * 3.0 + 8.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 10.0, Color32::from_gray(30));
    let lamps = [
        // The lamps sit in a dark housing, so they use the bright dark-mode colours.
        (lit.red, theme::DARK.down),
        (lit.amber, theme::DARK.change),
        (lit.green, theme::DARK.work),
    ];
    for (i, (on, colour)) in lamps.into_iter().enumerate() {
        let centre = egui::pos2(
            rect.center().x,
            rect.top() + 4.0 + radius + i as f32 * (radius * 2.0 + gap),
        );
        let fill = if on { colour } else { colour.gamma_multiply(0.18) };
        p.circle(centre, radius, fill, Stroke::new(1.0_f32, Color32::from_gray(60)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::{hm, PlannedWindow, Settings};

    fn tracker() -> Tracker {
        Tracker::start_day(hm(9, 0), vec![], Settings::default())
    }

    #[test]
    fn work_line_counts_blocks_and_minutes_left() {
        let t = tracker();
        // Block 7 starts at 11:00. At 11:08 there are 12 minutes left.
        assert_eq!(
            sub_line(Some(&t), hm(11, 8)),
            "Block 7 of 26 · 12 min left"
        );
        assert_eq!(sub_line(Some(&t), hm(9, 0)), "Block 1 of 26 · 20 min left");
        assert_eq!(status_word(Some(&t)), "WORK");
    }

    #[test]
    fn downtime_line_shows_start_and_minutes() {
        let mut t = tracker();
        t.toggle_downtime(hm(10, 5));
        assert_eq!(status_word(Some(&t)), "DOWNTIME");
        assert_eq!(sub_line(Some(&t), hm(10, 12)), "Since 10:05 · 7 min");
        assert_eq!(
            sub_line(Some(&t), hm(10, 8)),
            "Since 10:05 · 3 min · under 5 min is ignored"
        );
    }

    #[test]
    fn planned_line_names_the_window() {
        let lunch = PlannedWindow::new(hm(12, 0), hm(13, 0), PlannedKind::Break, "Lunch");
        let mut t = Tracker::start_day(hm(9, 0), vec![lunch], Settings::default());
        t.tick(hm(12, 10));
        assert_eq!(status_word(Some(&t)), "BREAK");
        assert_eq!(
            sub_line(Some(&t), hm(12, 10)),
            "Lunch · until 13:00, then back to Work"
        );
        let standup = PlannedWindow::new(hm(14, 0), hm(14, 20), PlannedKind::Meeting, "");
        let mut t = Tracker::start_day(hm(9, 0), vec![standup], Settings::default());
        t.tick(hm(14, 5));
        assert_eq!(status_word(Some(&t)), "MEETING");
        assert!(sub_line(Some(&t), hm(14, 5)).starts_with("Meeting · until 14:20"));
    }

    #[test]
    fn stop_messages() {
        let msg = |minutes, lost_blocks| {
            stop_message(StopSummary {
                minutes,
                lost_blocks,
            })
        };
        assert_eq!(msg(3, 0), "3 min stop ignored. It counts as Work.");
        assert_eq!(
            msg(25, 1),
            "25 min stop logged as 1 lost block. Categorise it later."
        );
        assert_eq!(
            msg(45, 2),
            "45 min stop logged as 2 lost blocks. Categorise them later."
        );
    }

    #[test]
    fn toggle_button_matches_each_mode() {
        let b = toggle_button(Mode::Work, 20);
        assert_eq!(
            (b.label.as_str(), b.tone, b.action),
            (
                "Stop work",
                Tone::Red,
                Some(ToggleAction::ToggleDowntime)
            )
        );
        let b = toggle_button(Mode::Downtime { since: 600 }, 20);
        assert_eq!(
            (b.label.as_str(), b.tone, b.action),
            (
                "Back to work",
                Tone::Green,
                Some(ToggleAction::ToggleDowntime)
            )
        );
        let b = toggle_button(
            Mode::Planned {
                kind: PlannedKind::Break,
                until: 780,
            },
            20,
        );
        assert_eq!((b.label.as_str(), b.action), ("Planned downtime", None));
        let b = toggle_button(Mode::Ended, 20);
        assert_eq!(
            (b.label.as_str(), b.action),
            ("Extend 20 min", Some(ToggleAction::Extend))
        );
        // D-65: Extend says how much it adds, and can't pass midnight.
        assert_eq!(toggle_button(Mode::Ended, 40).label, "Extend 40 min");
        let b = toggle_button(Mode::Ended, 0);
        assert_eq!((b.label.as_str(), b.action), ("The day ends at midnight", None));
    }

    #[test]
    fn not_started_and_ended_words() {
        assert_eq!(status_word(None), "NOT STARTED");
        let mut t = tracker();
        t.tick(hm(18, 0));
        assert_eq!(status_word(Some(&t)), "DAY ENDED");
        assert_eq!(sub_line(Some(&t), hm(18, 0)), "Finished at 17:40");
    }

    fn count(l: Lamps) -> usize {
        [l.red, l.amber, l.green].into_iter().filter(|x| *x).count()
    }

    #[test]
    fn each_running_mode_lights_exactly_one_lamp() {
        let work = lamps(Some(Mode::Work));
        let down = lamps(Some(Mode::Downtime { since: 600 }));
        let plan = lamps(Some(Mode::Planned {
            kind: PlannedKind::Break,
            until: 780,
        }));
        assert!(work.green && count(work) == 1);
        assert!(down.red && count(down) == 1);
        assert!(plan.amber && count(plan) == 1);
    }

    #[test]
    fn not_started_and_ended_light_nothing() {
        assert_eq!(count(lamps(None)), 0);
        assert_eq!(count(lamps(Some(Mode::Ended))), 0);
    }
}
