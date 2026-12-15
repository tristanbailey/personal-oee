//! The Week tab (D-34 onwards): navigation, then pooled figures and the table.

use chrono::{Duration, NaiveDate};
use eframe::egui::{self, Color32, RichText};
use oee_core::{day_result, waterfall, DayInputs, DayStatus, LostCategory, Metrics, Settings, StepKind};

use crate::theme;
use crate::tiles::{pct, week_tiles, Tile};

pub use oee_store::weekly::{day_inputs, next_week, prev_week, report, week_start, working_days};
use oee_store::weekly::{over_capacity, rework_minutes, table_days, Scored};

/// "19 Oct – 25 Oct" for the week starting on `monday`.
pub fn title(monday: NaiveDate) -> String {
    let sunday = monday + Duration::days(6);
    format!("{} – {}", monday.format("%-d %b"), sunday.format("%-d %b"))
}

/// FR-051, FR-052: how many days are pooled. Days off (nothing logged) are
/// left out.
pub fn subline(working_days: usize) -> String {
    match working_days {
        0 => "No working days this week".into(),
        1 => "Pooled from 1 working day, days off left out".into(),
        n => format!("Pooled from {n} working days, days off left out"),
    }
}

/// The status pill on a table row (D-36).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pill {
    Worked,
    OverCapacity,
    ZeroDay,
    DayOff,
}

impl Pill {
    pub fn label(self) -> &'static str {
        match self {
            Pill::Worked => "Worked",
            Pill::OverCapacity => "Over capacity",
            Pill::ZeroDay => "0% day",
            Pill::DayOff => "Day off",
        }
    }

    /// The pill for a day's result (FR-045, FR-045a, FR-048).
    pub fn of(result: &oee_core::DayResult) -> Pill {
        match result.status {
            DayStatus::DayOff => Pill::DayOff,
            DayStatus::ZeroWork => Pill::ZeroDay,
            DayStatus::Worked if result.metrics.over_capacity => Pill::OverCapacity,
            DayStatus::Worked => Pill::Worked,
        }
    }

    pub fn show(self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        let (fill, edge) = self.colours(&p);
        egui::Frame::none()
            .fill(fill)
            .stroke(egui::Stroke::new(1.0_f32, edge))
            .rounding(10.0)
            .inner_margin(egui::Margin::symmetric(8.0, 1.0))
            .show(ui, |ui| {
                ui.label(RichText::new(self.label()).small().color(p.ink));
            });
    }

    /// (fill, outline) from the prototype's status colours.
    fn colours(self, p: &theme::Palette) -> (Color32, Color32) {
        match self {
            Pill::Worked => (p.work_soft, p.work),
            Pill::OverCapacity => (p.plan_soft, p.plan),
            Pill::ZeroDay => (p.down_soft, p.down),
            Pill::DayOff => (p.surface, p.muted),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRow {
    pub date: Option<NaiveDate>,
    pub label: String,
    pub pill: Option<Pill>,
    pub availability: String,
    pub efficiency: String,
    pub quality: String,
    pub oee: String,
    /// "18/20": Work points over target.
    pub points: String,
}

fn row_values(m: &Metrics) -> [String; 4] {
    [pct(m.availability), pct(m.efficiency), pct(m.quality), pct(m.oee)]
}

/// Mon to Fri always; Sat and Sun only when they have a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    Lost,
    ChangeOver,
    Rework,
}

/// One bar in the loss breakdown (D-37).
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub label: &'static str,
    /// Shown on the right: minutes for a category, blocks for Rework.
    pub value: String,
    /// 0.0 to 1.0, scaled to the largest bar.
    pub fraction: f32,
    pub kind: BarKind,
}

/// FR-042: minutes lost per category, then the Rework block count. Category bars
/// are scaled to the largest; the Rework bar is sized by `rework_minutes` (each
/// block one cycle of its own day, `weekly::rework_minutes`) so it sits on the same scale.
pub fn loss_bars(totals: &DayInputs, rework_minutes: u32) -> Vec<Bar> {
    let largest = LostCategory::ALL
        .iter()
        .map(|c| totals.losses.get(*c))
        .max()
        .unwrap_or(0)
        .max(rework_minutes);
    let scale = |minutes: u32| {
        if largest == 0 {
            0.0
        } else {
            minutes as f32 / largest as f32
        }
    };
    let mut bars: Vec<Bar> = LostCategory::ALL
        .iter()
        .map(|c| {
            let minutes = totals.losses.get(*c);
            Bar {
                label: c.label(),
                value: format!("{minutes} min"),
                fraction: scale(minutes),
                kind: if *c == LostCategory::ChangeOver {
                    BarKind::ChangeOver
                } else {
                    BarKind::Lost
                },
            }
        })
        .collect();
    let rework = totals.rework_points;
    bars.push(Bar {
        label: "Rework",
        value: format!("{rework} block{}", if rework == 1 { "" } else { "s" }),
        fraction: scale(rework_minutes),
        kind: BarKind::Rework,
    });
    bars
}

pub fn show_loss_bars(ui: &mut egui::Ui, bars: &[Bar]) {
    ui.label(RichText::new("Where time was lost").strong());
    ui.add_space(4.0);
    for bar in bars {
        let p = theme::of(ui);
        let colour = match bar.kind {
            BarKind::Lost => p.down,
            BarKind::ChangeOver => p.change,
            BarKind::Rework => p.rework,
        };
        ui.horizontal(|ui| {
            ui.add_sized([110.0, 18.0], egui::Label::new(bar.label));
            let track = (ui.available_width() - 90.0).max(40.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(track, 14.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 4.0, p.line);
            if bar.fraction > 0.0 {
                let mut filled = rect;
                filled.set_width((track * bar.fraction).max(3.0));
                ui.painter().rect_filled(filled, 4.0, colour);
            }
            ui.monospace(&bar.value);
        });
    }
}

/// One flagged day in the review list (D-38).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewRow {
    pub date: NaiveDate,
    /// "Tue 20 Oct".
    pub label: String,
    /// "26/20".
    pub points: String,
    /// "130.0%".
    pub efficiency: String,
}

pub const NO_OVER_CAPACITY: &str = "No over-capacity days yet.";

/// FR-043: every saved day with Efficiency over 100%, newest first
/// (`weekly::over_capacity`), as the review list shows it.
pub fn over_capacity_rows<D: Scored>(
    all_days: &[(NaiveDate, D)],
    today: NaiveDate,
    now: u32,
    settings: &Settings,
) -> Vec<ReviewRow> {
    over_capacity(all_days, today, now, settings)
        .into_iter()
        .map(|d| ReviewRow {
            date: d.date,
            label: d.date.format("%a %-d %b").to_string(),
            points: format!("{}/{}", d.inputs.work_points, d.inputs.target_points),
            efficiency: pct(d.result.metrics.efficiency),
        })
        .collect()
}

/// Draw the review list. Returns the date of a Review button that was pressed.
pub fn show_review(ui: &mut egui::Ui, rows: &[ReviewRow]) -> Option<NaiveDate> {
    let mut clicked = None;
    ui.label(RichText::new("Over-capacity days to review").strong());
    ui.add_space(4.0);
    if rows.is_empty() {
        ui.label(RichText::new(NO_OVER_CAPACITY).weak());
        return None;
    }
    egui::Grid::new("over_capacity")
        .striped(true)
        .num_columns(4)
        .spacing([18.0, 6.0])
        .show(ui, |ui| {
            for h in ["Day", "Points", "Efficiency", ""] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for row in rows {
                ui.label(RichText::new(&row.label).monospace());
                ui.label(RichText::new(&row.points).monospace());
                ui.label(RichText::new(&row.efficiency).monospace());
                if ui.button("Review ›").clicked() {
                    clicked = Some(row.date);
                }
                ui.end_row();
            }
        });
    clicked
}

/// Everything the Week tab shows below the navigation.
#[derive(Debug, Clone, PartialEq)]
pub struct WeekView {
    pub working_days: usize,
    /// The week's pooled OEE, for the goal (FR-054).
    pub oee: f64,
    pub tiles: [Tile; 4],
    pub rows: Vec<TableRow>,
    pub total: TableRow,
    pub losses: Vec<Bar>,
    /// D-64: `None` when nothing was available (a week of days off).
    pub waterfall: Option<Waterfall>,
}

/// D-67: mark the finished days whose OEE is outside the normal range.
pub fn mark_unusual(view: &mut WeekView, dates: &[NaiveDate]) {
    for row in view.rows.iter_mut().filter(|r| r.date.is_some_and(|d| dates.contains(&d))) {
        row.label.push_str(" · unusual");
    }
}

impl WeekView {
    pub fn build<D: Scored>(
        days: &[(NaiveDate, Option<D>)],
        today: NaiveDate,
        now: u32,
        settings: &Settings,
    ) -> WeekView {
        let rep = report(days, today, now, settings);
        let rows = table_days(days)
            .into_iter()
            .map(|(date, record)| {
                let inputs = record
                    .as_ref()
                    .map(|r| day_inputs(r, *date == today, now, settings));
                let result = day_result(inputs.as_ref());
                let pill = Pill::of(&result);
                let [a, e, q, o] = row_values(&result.metrics);
                // FR-056: an imported day has totals only; say so beside its date.
                let imported = record.as_ref().is_some_and(|r| r.is_imported());
                TableRow {
                    date: Some(*date),
                    label: if imported {
                        format!("{} · imported", date.format("%a %-d"))
                    } else {
                        date.format("%a %-d").to_string()
                    },
                    pill: Some(pill),
                    availability: a,
                    efficiency: e,
                    quality: q,
                    oee: o,
                    points: match &inputs {
                        Some(i) => format!("{}/{}", i.work_points, i.target_points),
                        None => "–".into(),
                    },
                }
            })
            .collect();
        let [a, e, q, o] = row_values(&rep.metrics);
        WeekView {
            working_days: working_days(days),
            oee: rep.metrics.oee,
            losses: loss_bars(&rep.totals, rework_minutes(days, today, now, settings)),
            waterfall: waterfall_view(&rep.totals),
            tiles: week_tiles(&rep),
            rows,
            total: TableRow {
                date: None,
                label: "Week total".into(),
                pill: None,
                availability: a,
                efficiency: e,
                quality: q,
                oee: o,
                points: format!("{}/{}", rep.totals.work_points, rep.totals.target_points),
            },
        }
    }
}

/// How a waterfall bar is coloured (D-64).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterfallKind {
    /// Available and Worked, standing on 0.
    Total,
    Lost,
    ChangeOver,
}

/// One waterfall bar as drawn (D-64).
#[derive(Debug, Clone, PartialEq)]
pub struct WaterfallBar {
    /// Under the bar; a space becomes a line break when drawn.
    pub label: String,
    /// Above the bar: "2,300" for a total, "-40" for a loss, "0" for none.
    pub value: String,
    /// Shown on hover.
    pub tip: String,
    pub from: u32,
    pub to: u32,
    pub kind: WaterfallKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Waterfall {
    /// "Minutes, pooled. Day 2,600, less 300 planned".
    pub subline: String,
    pub bars: Vec<WaterfallBar>,
}

pub const WATERFALL_HEADING: &str = "From available to worked time";

/// 2600 → "2,600".
pub fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// D-64: the waterfall's bars and sub-line from the week's pooled totals.
/// Worked's share of Available is the week's Availability (FR-044).
pub fn waterfall_view(totals: &DayInputs) -> Option<Waterfall> {
    let steps = waterfall(totals);
    let available = steps.first()?.minutes();
    let planned = match totals.planned_minutes {
        0 => "nothing planned".to_string(),
        m => format!("less {} planned", thousands(m)),
    };
    let bars = steps
        .iter()
        .map(|step| {
            let m = step.minutes();
            match step.kind {
                StepKind::Available => WaterfallBar {
                    label: "Available".into(),
                    value: thousands(m),
                    tip: format!("Available time: {} min", thousands(m)),
                    from: step.from,
                    to: step.to,
                    kind: WaterfallKind::Total,
                },
                StepKind::Lost(c) => WaterfallBar {
                    label: c.label().into(),
                    value: if m == 0 { "0".into() } else { format!("-{}", thousands(m)) },
                    tip: format!("{}: {} min lost", c.label(), thousands(m)),
                    from: step.from,
                    to: step.to,
                    kind: if c == LostCategory::ChangeOver { WaterfallKind::ChangeOver } else { WaterfallKind::Lost },
                },
                StepKind::Worked => {
                    let share = pct(f64::from(m) / f64::from(available));
                    WaterfallBar {
                        label: format!("Worked {share}"),
                        value: thousands(m),
                        tip: format!("Worked time: {} min, {share} of available", thousands(m)),
                        from: step.from,
                        to: step.to,
                        kind: WaterfallKind::Total,
                    }
                }
            }
        })
        .collect();
    Some(Waterfall {
        subline: format!("Minutes, pooled. Day {}, {planned}", thousands(totals.day_minutes)),
        bars,
    })
}

/// Draw the waterfall at the foot of the Week tab (D-64).
pub fn show_waterfall(ui: &mut egui::Ui, w: Option<&Waterfall>) {
    use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, Sense, Shape, Stroke};
    ui.label(RichText::new(WATERFALL_HEADING).strong());
    let Some(w) = w else {
        ui.label(RichText::new(subline(0)).weak());
        return;
    };
    ui.label(RichText::new(&w.subline).small().weak());
    ui.add_space(4.0);
    let pal = theme::of(ui);
    let top = w.bars.iter().map(|b| b.from.max(b.to)).max().unwrap_or(1).max(1) as f32;
    let (value_h, label_h, height) = (16.0, 30.0, 160.0);
    let size = vec2(ui.available_width().max(240.0), value_h + height + label_h);
    let (outer, response) = ui.allocate_exact_size(size, Sense::hover());
    let plot = Rect::from_min_max(outer.left_top() + vec2(0.0, value_h), outer.right_bottom() - vec2(0.0, label_h));
    let col = plot.width() / w.bars.len() as f32;
    let bar_w = (col * 0.6).min(64.0);
    let y_of = |m: u32| plot.bottom() - m as f32 / top * plot.height();
    let painter = ui.painter();
    painter.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0_f32, pal.line));

    let hover = response
        .hover_pos()
        .filter(|p| outer.contains(*p))
        .map(|p| (((p.x - plot.left()) / col) as usize).min(w.bars.len() - 1));
    for (i, b) in w.bars.iter().enumerate() {
        let cx = plot.left() + (i as f32 + 0.5) * col;
        let hi = y_of(b.from.max(b.to));
        // A bar is never thinner than 2 points, so a small loss still shows.
        let lo = y_of(b.from.min(b.to)).max(hi + 2.0);
        let rect = Rect::from_min_max(pos2(cx - bar_w / 2.0, hi), pos2(cx + bar_w / 2.0, lo));
        let colour = match b.kind {
            // A category with no lost time is a thin grey tick at its level.
            _ if b.from == b.to => pal.muted,
            WaterfallKind::Total => pal.work,
            WaterfallKind::Lost => pal.down,
            WaterfallKind::ChangeOver => pal.change,
        };
        let colour = if hover.is_some_and(|h| h != i) { colour.gamma_multiply(0.6) } else { colour };
        painter.rect_filled(rect, 3.0, colour);
        // A dashed line carries the level on to the next bar.
        if i + 1 < w.bars.len() {
            let y = y_of(b.to);
            painter.extend(Shape::dashed_line(
                &[Pos2::new(rect.right(), y), Pos2::new(cx + col - bar_w / 2.0, y)],
                Stroke::new(1.0_f32, pal.muted),
                3.0,
                3.0,
            ));
        }
        painter.text(pos2(cx, hi - 2.0), Align2::CENTER_BOTTOM, &b.value, FontId::monospace(10.0), pal.ink);
        painter.text(
            pos2(cx, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            b.label.replace(' ', "\n"),
            FontId::proportional(10.0),
            pal.muted,
        );
    }
    if let Some(i) = hover {
        let tip = w.bars[i].tip.clone();
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(tip).monospace());
        });
    }
}

/// Draw the table. Returns the date of a row that was clicked (D-36, D-39).
pub fn show_table(ui: &mut egui::Ui, view: &WeekView) -> Option<NaiveDate> {
    let mut clicked = None;
    egui::Grid::new("week_table")
        .striped(true)
        .num_columns(7)
        .spacing([18.0, 6.0])
        .show(ui, |ui| {
            for h in ["Day", "Status", "Avail.", "Effic.", "Quality", "OEE", "Points"] {
                ui.label(RichText::new(h).small().weak());
            }
            ui.end_row();
            for row in view.rows.iter().chain(std::iter::once(&view.total)) {
                let total = row.date.is_none();
                let text = |s: &str| {
                    let t = RichText::new(s).monospace();
                    if total { t.strong() } else { t }
                };
                let label = ui
                    .add(egui::Label::new(text(&row.label)).sense(egui::Sense::click()))
                    .on_hover_cursor(if total {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::PointingHand
                    });
                if label.clicked() && row.date.is_some() {
                    clicked = row.date;
                }
                match row.pill {
                    Some(p) => p.show(ui),
                    None => {
                        ui.label("");
                    }
                }
                for v in [&row.availability, &row.efficiency, &row.quality, &row.oee, &row.points] {
                    ui.label(text(v));
                }
                ui.end_row();
            }
        });
    clicked
}

/// A button on the week row (D-72).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekNav {
    Earlier,
    Later,
    ThisWeek,
}

/// D-72: "This week" is offered only when another week is on screen.
pub fn offers_this_week(monday: NaiveDate, this_week: NaiveDate) -> bool {
    monday != this_week
}

/// The Monday a button on the week row goes to.
pub fn nav_target(nav: WeekNav, monday: NaiveDate, this_week: NaiveDate) -> NaiveDate {
    match nav {
        WeekNav::Earlier => prev_week(monday),
        WeekNav::Later => next_week(monday),
        WeekNav::ThisWeek => this_week,
    }
}

/// The ‹ week › row shared by the Week and Team tabs, with "This week" when
/// another week is shown (D-72). `this_week` is the current week's Monday.
/// Returns the week to show if a button was pressed.
pub fn week_row(ui: &mut egui::Ui, monday: NaiveDate, this_week: NaiveDate) -> Option<NaiveDate> {
    let mut nav = None;
    ui.horizontal(|ui| {
        if ui.button("‹").on_hover_text("Earlier week").clicked() {
            nav = Some(WeekNav::Earlier);
        }
        ui.heading(title(monday));
        if ui.button("›").on_hover_text("Later week").clicked() {
            nav = Some(WeekNav::Later);
        }
        if offers_this_week(monday, this_week) && ui.button("This week").on_hover_text("Home").clicked() {
            nav = Some(WeekNav::ThisWeek);
        }
    });
    nav.map(|n| nav_target(n, monday, this_week))
}

/// Draw the navigation. Returns the week to show if a button was pressed.
pub fn show_nav(ui: &mut egui::Ui, monday: NaiveDate, this_week: NaiveDate, working: usize) -> Option<NaiveDate> {
    let go = week_row(ui, monday, this_week);
    ui.label(subline(working));
    go
}

/// D-72: the Home key goes to this week on the Week and Team tabs, unless a
/// text box has the keyboard or a modifier is held.
pub fn home_key_goes(pressed: bool, modifiers: bool, typing: bool, on_week_or_team: bool) -> bool {
    pressed && !modifiers && !typing && on_week_or_team
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::DayRecord;
    use oee_core::hm;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn full_day() -> DayRecord {
        DayRecord::new(hm(9, 0), hm(17, 40), vec![])
    }

    #[test]
    fn the_report_pools_minutes_and_points_across_days() {
        let mut slow = full_day();
        slow.add_downtime(hm(10, 0), hm(10, 25));
        let days = vec![
            (d(10, 26), Some(full_day())),
            (d(10, 27), None),
            (d(10, 28), Some(slow)),
        ];
        let r = report(&days, d(11, 5), hm(12, 0), &Settings::default());
        assert_eq!(r.days_counted, 2);
        assert_eq!(r.totals.day_minutes, 1040);
        assert_eq!(r.totals.work_points, 26 + 25);
        assert_eq!(r.totals.target_points, 40);
        assert_eq!(r.totals.downtime_minutes(), 20);
    }

    #[test]
    fn a_week_of_days_off_is_all_zeros() {
        let days: Vec<(NaiveDate, Option<DayRecord>)> = vec![(d(10, 26), None), (d(10, 27), None)];
        let r = report(&days, d(10, 26), hm(12, 0), &Settings::default());
        assert_eq!(r.days_counted, 0);
        assert_eq!(r.metrics.oee, 0.0);
        let tiles = crate::tiles::week_tiles(&r);
        assert_eq!(tiles[3].value, "0.0%");
        assert_eq!(tiles[3].caption, "Week, pooled");
    }

    #[test]
    fn todays_unfinished_day_only_counts_what_has_happened() {
        let today = d(10, 29);
        let mut rec = full_day();
        rec.down_since = Some(hm(10, 5));
        let days = vec![(today, Some(rec.clone()))];
        // At 10:30 four blocks have finished (09:00 to 10:20), and a 25-minute stop
        // that is still running has taken one of them: 3 Work points, 1 lost block.
        // Day minutes run to 10:20, the end of the last finished block (FR-048).
        let r = report(&days, today, hm(10, 30), &Settings::default());
        assert_eq!(r.totals.day_minutes, 80);
        assert_eq!(r.totals.work_points, 3);
        assert_eq!(r.totals.downtime_minutes(), 20);
        // The same record on another day counts in full.
        let r = report(&days, d(11, 5), hm(10, 30), &Settings::default());
        assert_eq!(r.totals.day_minutes, 520);
        assert_eq!(r.totals.work_points, 26);
    }

    fn build(days: &[(NaiveDate, Option<DayRecord>)]) -> WeekView {
        WeekView::build(days, d(12, 31), hm(12, 0), &Settings::default())
    }

    /// A full Mon..Sun week starting 26 Oct with the given records.
    fn week(records: [Option<DayRecord>; 7]) -> Vec<(NaiveDate, Option<DayRecord>)> {
        records
            .into_iter()
            .enumerate()
            .map(|(i, r)| (d(10, 26) + Duration::days(i as i64), r))
            .collect()
    }

    #[test]
    fn mon_to_fri_always_show_and_weekends_only_with_a_record() {
        let none = [None, None, None, None, None, None, None];
        let v = build(&week(none));
        assert_eq!(v.rows.len(), 5);
        assert!(v.rows.iter().all(|r| r.pill == Some(Pill::DayOff)));
        assert_eq!(v.rows[0].label, "Mon 26");

        let v = build(&week([None, None, None, None, None, Some(full_day()), None]));
        assert_eq!(v.rows.len(), 6);
        assert_eq!(v.rows[5].label, "Sat 31");
    }

    #[test]
    fn pills_follow_the_day_status() {
        let mut zero = full_day();
        zero.add_downtime(hm(9, 0), hm(17, 40)); // every block lost
        let v = build(&week([
            Some(full_day()), // 26 of 20 points, but 100%: worked, not over capacity
            Some(zero),
            None,
            None,
            None,
            None,
            None,
        ]));
        assert_eq!(v.rows[0].pill, Some(Pill::Worked));
        assert_eq!(v.rows[1].pill, Some(Pill::ZeroDay));
        assert_eq!(v.rows[2].pill, Some(Pill::DayOff));
        assert_eq!(v.rows[0].points, "26/20");
        assert_eq!(v.rows[1].points, "0/20");
        assert_eq!(v.rows[2].points, "–");
        assert_eq!(v.rows[2].oee, "0.0%");
    }

    #[test]
    fn a_normal_day_is_worked_and_the_total_row_pools() {
        let mut ok = full_day();
        // Lose 6 blocks so 20 of 20 points remain.
        for h in [(10, 0), (11, 0)] {
            ok.add_downtime(hm(h.0, h.1), hm(h.0, h.1 + 40) + 20);
        }
        let v = build(&week([Some(ok), None, None, None, None, None, None]));
        assert_eq!(v.rows[0].pill, Some(Pill::Worked));
        assert_eq!(v.rows[0].points, v.total.points);
        assert_eq!(v.total.label, "Week total");
        assert_eq!(v.total.date, None);
        assert_eq!(v.working_days, 1);
        assert_eq!(v.tiles[3].caption, "Week, pooled");
    }

    #[test]
    fn loss_bars_are_scaled_to_the_largest_and_change_over_is_amber() {
        let mut r = full_day();
        r.add_downtime(hm(10, 0), hm(10, 25));
        r.categorise(hm(10, 0), LostCategory::Idle).unwrap();
        r.add_downtime(hm(11, 0), hm(11, 25));
        r.categorise(hm(11, 0), LostCategory::ChangeOver).unwrap();
        r.set_rework(hm(9, 0), true).unwrap();
        let v = build(&week([Some(r), None, None, None, None, None, None]));
        let by = |label| v.losses.iter().find(|b| b.label == label).unwrap();
        let idle = by("Idle");
        assert_eq!((idle.value.as_str(), idle.fraction, idle.kind), ("20 min", 1.0, BarKind::Lost));
        let co = by("Change Over");
        // A Change Over block counts as 10 minutes (FR-015): half of Idle's 20.
        assert_eq!((co.value.as_str(), co.fraction, co.kind), ("10 min", 0.5, BarKind::ChangeOver));
        assert_eq!(by("Wait").fraction, 0.0);
        let rework = by("Rework");
        assert_eq!((rework.value.as_str(), rework.fraction), ("1 block", 1.0));
        // Five categories, then Rework last.
        assert_eq!(v.losses.len(), 6);
        assert_eq!(v.losses[5].label, "Rework");
    }

    #[test]
    fn the_rework_bar_counts_each_block_at_its_own_days_cycle_time() {
        // Monday on 20-minute blocks, Tuesday on 40: one rework block each is
        // 60 minutes, against Monday's 20 minutes of Idle.
        let mut mon = full_day();
        mon.add_downtime(hm(10, 0), hm(10, 25));
        mon.categorise(hm(10, 0), LostCategory::Idle).unwrap();
        mon.set_rework(hm(9, 0), true).unwrap();
        let mut tue = full_day();
        tue.cycle_minutes = 40;
        tue.set_rework(hm(9, 0), true).unwrap();
        let v = build(&week([Some(mon), Some(tue), None, None, None, None, None]));
        let by = |label| v.losses.iter().find(|b| b.label == label).unwrap();
        assert_eq!((by("Rework").value.as_str(), by("Rework").fraction), ("2 blocks", 1.0));
        assert!((by("Idle").fraction - 20.0 / 60.0).abs() < 1e-6, "{}", by("Idle").fraction);
    }

    #[test]
    fn loss_bars_for_an_empty_week_are_all_zero() {
        let v = build(&week([None, None, None, None, None, None, None]));
        assert!(v.losses.iter().all(|b| b.fraction == 0.0));
        assert_eq!(v.losses[0].value, "0 min");
        assert_eq!(v.losses[5].value, "0 blocks");
    }

    #[test]
    fn thousands_are_comma_separated() {
        assert_eq!([thousands(0), thousands(40), thousands(999), thousands(2600), thousands(1234567)], ["0", "40", "999", "2,600", "1,234,567"]);
    }

    #[test]
    fn the_waterfall_steps_from_available_to_worked() {
        let mut totals = DayInputs { day_minutes: 2600, planned_minutes: 300, work_points: 60, target_points: 100, ..Default::default() };
        totals.losses.add(LostCategory::ChangeOver, 30);
        totals.losses.add(LostCategory::SystemDown, 40);
        let w = waterfall_view(&totals).unwrap();
        assert_eq!(w.subline, "Minutes, pooled. Day 2,600, less 300 planned");
        let shown: Vec<(&str, &str, WaterfallKind)> = w.bars.iter().map(|b| (b.label.as_str(), b.value.as_str(), b.kind)).collect();
        assert_eq!(
            shown,
            vec![
                ("Available", "2,300", WaterfallKind::Total),
                ("System Down", "-40", WaterfallKind::Lost),
                ("Change Over", "-30", WaterfallKind::ChangeOver),
                ("Idle", "0", WaterfallKind::Lost),
                ("Management", "0", WaterfallKind::Lost),
                ("Wait", "0", WaterfallKind::Lost),
                ("Worked 97.0%", "2,230", WaterfallKind::Total),
            ]
        );
        assert_eq!(w.bars[1].tip, "System Down: 40 min lost");
        assert_eq!(w.bars[3].tip, "Idle: 0 min lost");
        assert_eq!(w.bars[6].tip, "Worked time: 2,230 min, 97.0% of available");
    }

    #[test]
    fn worked_share_matches_the_weeks_availability_and_days_off_give_no_waterfall() {
        let mut slow = full_day();
        slow.add_downtime(hm(10, 0), hm(10, 25));
        let v = build(&week([Some(full_day()), Some(slow), None, None, None, None, None]));
        let w = v.waterfall.expect("a working week has a waterfall");
        assert_eq!(w.subline, "Minutes, pooled. Day 1,040, nothing planned");
        assert_eq!(w.bars.last().unwrap().label, format!("Worked {}", v.total.availability));
        assert!(build(&week([None, None, None, None, None, None, None])).waterfall.is_none());
    }

    #[test]
    fn days_of_blocks_never_reach_the_review_list() {
        // A day of blocks can't do more work than its run time (FR-048), so
        // beating the target (26/20) no longer flags it. Only imported totals
        // (FR-056) can be over capacity.
        let mut ok = full_day();
        for h in [(10, 0), (11, 0)] {
            ok.add_downtime(hm(h.0, h.1), hm(h.0 + 1, h.1)); // 3 lost blocks each
        }
        let all = vec![
            (d(10, 20), full_day()), // 26/20
            (d(10, 21), ok),         // 20/20
            (d(10, 27), full_day()),
        ];
        assert!(over_capacity_rows(&all, d(11, 5), hm(12, 0), &Settings::default()).is_empty());
    }

    #[test]
    fn nothing_flagged_gives_an_empty_list() {
        let all = vec![(d(10, 21), DayRecord::new(hm(9, 0), hm(9, 20), vec![]))];
        // 1 of 20 points is far from over capacity.
        assert!(over_capacity_rows(&all, d(11, 5), hm(12, 0), &Settings::default()).is_empty());
        assert!(over_capacity_rows::<DayRecord>(&[], d(11, 5), hm(12, 0), &Settings::default()).is_empty());
        assert_eq!(NO_OVER_CAPACITY, "No over-capacity days yet.");
    }

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(week_start(d(10, 29)), d(10, 26)); // Thursday
        assert_eq!(week_start(d(10, 26)), d(10, 26)); // Monday
        assert_eq!(week_start(d(11, 1)), d(10, 26)); // Sunday
    }

    #[test]
    fn titles_match_the_example_and_cross_months() {
        assert_eq!(title(d(10, 19)), "19 Oct – 25 Oct");
        assert_eq!(title(d(10, 26)), "26 Oct – 1 Nov");
    }

    #[test]
    fn this_week_is_offered_away_from_the_current_week_and_goes_to_its_monday() {
        let this_week = d(12, 14);
        assert!(!offers_this_week(this_week, this_week));
        assert!(offers_this_week(d(12, 7), this_week));
        assert!(offers_this_week(d(12, 21), this_week));
        assert!(offers_this_week(NaiveDate::from_ymd_opt(2024, 9, 2).unwrap(), this_week));
        for monday in [d(12, 7), d(12, 21), NaiveDate::from_ymd_opt(2024, 9, 2).unwrap()] {
            assert_eq!(nav_target(WeekNav::ThisWeek, monday, this_week), this_week);
        }
        assert_eq!(nav_target(WeekNav::Earlier, d(12, 7), this_week), d(11, 30));
        assert_eq!(nav_target(WeekNav::Later, d(12, 7), this_week), d(12, 14));
    }

    #[test]
    fn the_home_key_goes_home_only_on_the_week_and_team_tabs_when_not_typing() {
        assert!(home_key_goes(true, false, false, true));
        assert!(!home_key_goes(false, false, false, true));
        assert!(!home_key_goes(true, true, false, true), "with a modifier");
        assert!(!home_key_goes(true, false, true, true), "typing in a box");
        assert!(!home_key_goes(true, false, false, false), "on another tab");
    }

    #[test]
    fn arrows_move_by_a_week() {
        assert_eq!(prev_week(d(10, 26)), d(10, 19));
        assert_eq!(next_week(d(10, 26)), d(11, 2));
        assert_eq!(week_start(next_week(d(10, 26))), next_week(d(10, 26)));
    }

    #[test]
    fn the_subline_counts_working_days() {
        assert_eq!(subline(0), "No working days this week");
        assert_eq!(subline(1), "Pooled from 1 working day, days off left out");
        assert_eq!(subline(4), "Pooled from 4 working days, days off left out");
    }

    #[test]
    fn only_days_with_a_record_are_working_days() {
        let rec = || Some(DayRecord::new(hm(9, 0), hm(17, 40), vec![]));
        let days = vec![(d(10, 26), rec()), (d(10, 27), None), (d(10, 28), rec())];
        assert_eq!(working_days(&days), 2);
        assert_eq!(working_days::<DayRecord>(&[]), 0);
    }
}
