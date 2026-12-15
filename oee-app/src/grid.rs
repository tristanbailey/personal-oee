//! The shift log: a grid of the day's blocks, laid out by clock time (D-22,
//! D-24). Each block gets its own cell at any cycle time (D-65).

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use std::collections::BTreeSet;

use oee_core::{BlockKind, DayRecord, LostCategory, Mode, PlannedKind};

use crate::theme::{self, Palette};

/// How a cell is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fill {
    Work,
    Lost,
    ChangeOver,
    /// Lost time still waiting for a category: striped, dashed outline.
    Uncategorised,
    Planned,
    /// Hasn't happened yet: dashed outline only.
    Future,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub start: u32,
    pub end: u32,
    pub fill: Fill,
    pub label: String,
    pub rework: bool,
    pub has_note: bool,
    /// The block the clock is in right now.
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The minute of day the row starts at, shown as its label: 540 for the
    /// 09:00 row.
    pub start: u32,
    /// One slot per block the row can hold (see `per_row`); `None` where the
    /// day has no block, such as before an early start.
    pub cells: Vec<Option<Cell>>,
}

/// D-65: how many blocks one row holds for a cycle time, and whether rows
/// follow the clock. A row holds at most 6 blocks. When the cycle divides
/// the hour, a row is an hour (half an hour below 10 minutes) starting on the
/// hour: 3 cells at 20 minutes, 6 at 10, 1 at 60. Otherwise rows count from
/// the day's start and aim for two hours, within the 6: 3 cells at 40
/// minutes, 1 at 100, 6 (42 minutes) at 7.
pub fn per_row(cycle: u32) -> (u32, bool) {
    let cycle = cycle.max(1);
    if 60 % cycle == 0 {
        let in_hour = 60 / cycle;
        let n = (1..=in_hour.min(6)).rev().find(|n| in_hour % n == 0).unwrap_or(1);
        (n, true)
    } else {
        ((120 / cycle).clamp(1, 6), false)
    }
}

fn planned_label(record: &DayRecord, start: u32, kind: PlannedKind) -> String {
    record
        .planned
        .iter()
        .find(|w| w.kind == kind && w.start <= start && start < w.end && !w.label.is_empty())
        .map(|w| w.label.clone())
        .unwrap_or_else(|| {
            match kind {
                PlannedKind::Break => "Break",
                PlannedKind::Meeting => "Meeting",
            }
            .into()
        })
}

/// Lay the day's blocks out in rows of `per_row` cells. Pass the live record
/// so a running stop is included.
pub fn rows(record: &DayRecord, now: u32, mode: Mode) -> Vec<Row> {
    let cycle = record.cycle_minutes.max(1);
    let (n, clock) = per_row(cycle);
    let span = n * cycle;
    // Rows on the clock start at whole multiples of `span` from midnight;
    // the others at whole multiples from the day's start.
    let anchor = if clock { 0 } else { record.start };
    let ended = mode == Mode::Ended;
    let in_downtime = matches!(mode, Mode::Downtime { .. });
    let mut rows: Vec<Row> = Vec::new();

    for b in record.blocks() {
        let finished = ended || b.end <= now;
        let current = !ended && b.start <= now && now < b.end;
        let (fill, label) = match b.kind {
            BlockKind::Planned(k) => (Fill::Planned, planned_label(record, b.start, k)),
            _ if current && in_downtime => (Fill::Lost, "Stopped…".into()),
            BlockKind::Work { .. } if current => (Fill::Work, "In progress".into()),
            BlockKind::Work { .. } if !finished => (Fill::Future, String::new()),
            BlockKind::Work { rework, no_point } => (
                Fill::Work,
                if no_point {
                    "No point"
                } else if rework {
                    "Rework"
                } else {
                    "Work"
                }
                .into(),
            ),
            BlockKind::Lost { category: None } => (Fill::Uncategorised, "Categorise".into()),
            BlockKind::Lost {
                category: Some(LostCategory::ChangeOver),
            } => (Fill::ChangeOver, LostCategory::ChangeOver.label().into()),
            BlockKind::Lost { category: Some(c) } => (Fill::Lost, c.label().into()),
        };
        let cell = Cell {
            start: b.start,
            end: b.end,
            fill,
            label,
            rework: matches!(b.kind, BlockKind::Work { rework: true, .. }),
            has_note: b.note.is_some(),
            current,
        };
        let offset = b.start - anchor;
        let row_start = anchor + offset / span * span;
        if rows.last().map(|r| r.start) != Some(row_start) {
            rows.push(Row {
                start: row_start,
                cells: vec![None; n as usize],
            });
        }
        // Blocks are `cycle` apart, so each lands in its own slot.
        let slot = (offset % span / cycle) as usize;
        rows.last_mut().expect("row just pushed").cells[slot] = Some(cell);
    }
    rows
}

pub(crate) fn colours(fill: Fill, p: &Palette) -> (Color32, Color32) {
    // (fill, outline)
    match fill {
        Fill::Work => (p.work_soft, p.work),
        Fill::Lost | Fill::Uncategorised => (p.down_soft, p.down),
        Fill::ChangeOver => (p.change_soft, p.change),
        Fill::Planned => (p.plan_soft, p.plan),
        Fill::Future => (Color32::TRANSPARENT, p.muted),
    }
}

fn dashed_outline(ui: &egui::Ui, rect: Rect, stroke: Stroke) {
    let pts = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    ui.painter()
        .extend(Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// Draw one cell. Returns true if it was clicked (future cells can't be).
fn paint_cell(ui: &mut egui::Ui, size: Vec2, cell: &Cell, selected: bool) -> bool {
    let sense = if cell.fill == Fill::Future {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if sense == Sense::click() {
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    let pal = theme::of(ui);
    let (fill, accent) = colours(cell.fill, &pal);
    let p = ui.painter();
    p.rect_filled(rect, 6.0, fill);

    if cell.fill == Fill::Uncategorised {
        let clipped = p.with_clip_rect(rect);
        let stripe = Stroke::new(1.5_f32, accent.gamma_multiply(0.35));
        let mut x = rect.left() - rect.height();
        while x < rect.right() {
            clipped.line_segment(
                [Pos2::new(x, rect.bottom()), Pos2::new(x + rect.height(), rect.top())],
                stripe,
            );
            x += 9.0;
        }
    }

    let stroke = if pal.ink_outlines {
        Stroke::new(2.0_f32, pal.ink)
    } else {
        Stroke::new(1.0_f32, accent.gamma_multiply(0.6))
    };
    match cell.fill {
        Fill::Future | Fill::Uncategorised => dashed_outline(ui, rect, Stroke::new(1.0_f32, accent)),
        _ => {
            ui.painter().rect_stroke(rect, 6.0, stroke);
        }
    }
    if cell.current {
        ui.painter()
            .rect_stroke(rect, 6.0, Stroke::new(2.5_f32, ui.visuals().strong_text_color()));
    }

    if selected {
        ui.painter()
            .rect_stroke(rect, 6.0, Stroke::new(3.0_f32, pal.accent));
        ui.painter().text(
            rect.right_bottom() + Vec2::new(-8.0, -6.0),
            egui::Align2::RIGHT_BOTTOM,
            "✔",
            egui::FontId::proportional(14.0),
            pal.ink,
        );
    }

    let ink = if cell.fill == Fill::Future { pal.muted } else { pal.ink };
    ui.painter().text(
        rect.left_top() + Vec2::new(8.0, 6.0),
        egui::Align2::LEFT_TOP,
        format!("{:02}:{:02}", cell.start / 60, cell.start % 60),
        egui::FontId::monospace(11.0),
        ink.gamma_multiply(0.7),
    );
    ui.painter().text(
        rect.left_bottom() + Vec2::new(8.0, -6.0),
        egui::Align2::LEFT_BOTTOM,
        &cell.label,
        egui::FontId::proportional(14.0),
        ink,
    );
    // Dots: purple = Rework, grey = note.
    let mut dot_x = rect.right() - 10.0;
    if cell.rework {
        ui.painter()
            .circle_filled(Pos2::new(dot_x, rect.top() + 10.0), 4.0, pal.rework);
        dot_x -= 12.0;
    }
    if cell.has_note {
        ui.painter()
            .circle_filled(Pos2::new(dot_x, rect.top() + 10.0), 4.0, pal.muted);
    }
    response.clicked()
}

/// D-23: "09:00–17:40 · 26 blocks", plus "+ 10 min" when the day isn't a whole
/// number of blocks.
pub fn header(record: &DayRecord) -> String {
    let hhmm = |m: u32| format!("{:02}:{:02}", m / 60, m % 60);
    let n = record.slot_count();
    let mut text = format!(
        "{}–{} · {n} block{}",
        hhmm(record.start),
        hhmm(record.end),
        if n == 1 { "" } else { "s" }
    );
    let extra = (record.end - record.start) % record.cycle_minutes;
    if extra > 0 {
        text.push_str(&format!(" + {extra} min"));
    }
    text
}

/// What each colour and dot means, in display order.
pub const LEGEND: [(Fill, &str); 6] = [
    (Fill::Work, "Work"),
    (Fill::Lost, "Lost"),
    (Fill::ChangeOver, "Change Over"),
    (Fill::Planned, "Planned"),
    (Fill::Uncategorised, "Needs category"),
    (Fill::Future, "Not yet"),
];

pub fn show_legend(ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        for (fill, name) in LEGEND {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            let pal = theme::of(ui);
            let (bg, accent) = colours(fill, &pal);
            ui.painter().rect_filled(rect, 3.0, bg);
            match fill {
                Fill::Future | Fill::Uncategorised => dashed_outline(ui, rect, Stroke::new(1.0_f32, accent)),
                _ => {
                    ui.painter()
                        .rect_stroke(rect, 3.0, Stroke::new(1.0_f32, accent.gamma_multiply(0.6)));
                }
            }
            ui.label(egui::RichText::new(name).small());
            ui.add_space(6.0);
        }
        let pal = theme::of(ui);
        for (colour, name) in [(pal.rework, "Rework"), (pal.muted, "Note")] {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 4.0, colour);
            ui.label(egui::RichText::new(name).small());
            ui.add_space(6.0);
        }
    });
}

/// A click on a block. `multi` is set when Shift or Cmd was held (D-54).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clicked {
    pub start: u32,
    pub multi: bool,
}

/// Draw the grid, outlining the blocks in `selected`. Returns the block that
/// was clicked, if any.
pub fn show(ui: &mut egui::Ui, rows: &[Row], selected: &BTreeSet<u32>) -> Option<Clicked> {
    let mut clicked = None;
    let label_w = 48.0;
    let gap = ui.spacing().item_spacing.x;
    let n = rows.first().map_or(3, |r| r.cells.len()).max(1) as f32;
    let cell_w = ((ui.available_width() - label_w - gap * n) / n).max(60.0);
    let size = Vec2::new(cell_w, 46.0);
    // Up to 6 cells of at least 60 points: scroll sideways in a narrow window
    // rather than hide the last blocks of a row.
    egui::ScrollArea::horizontal().id_salt("shift_grid").show(ui, |ui| {
        for row in rows {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_w, size.y],
                    egui::Label::new(
                        egui::RichText::new(format!("{:02}:{:02}", row.start / 60, row.start % 60)).monospace(),
                    ),
                );
                for slot in &row.cells {
                    match slot {
                        Some(cell) => {
                            if paint_cell(ui, size, cell, selected.contains(&cell.start)) {
                                let multi = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                                clicked = Some(Clicked {
                                    start: cell.start,
                                    multi,
                                });
                            }
                        }
                        None => {
                            ui.allocate_exact_size(size, Sense::hover());
                        }
                    }
                }
            });
        }
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::{hm, PlannedWindow};

    fn day() -> DayRecord {
        DayRecord::new(hm(9, 0), hm(17, 40), vec![])
    }

    fn cell(rows: &[Row], h: u32, m: u32) -> &Cell {
        rows.iter()
            .flat_map(|r| r.cells.iter().flatten())
            .find(|c| c.start == hm(h, m))
            .unwrap_or_else(|| panic!("no cell at {h}:{m:02}"))
    }

    /// Each row as its label and the start of each slot's block (`None` for
    /// an empty slot), for checking a layout at a glance.
    fn layout(rows: &[Row]) -> Vec<(u32, Vec<Option<u32>>)> {
        rows.iter()
            .map(|r| (r.start, r.cells.iter().map(|c| c.as_ref().map(|c| c.start)).collect()))
            .collect()
    }

    fn day_of(cycle: u32, start: u32, end: u32) -> DayRecord {
        let mut r = DayRecord::new(start, end, vec![]);
        r.cycle_minutes = cycle;
        r
    }

    /// Every block is in the grid exactly once, in time order.
    fn assert_each_block_once(r: &DayRecord) {
        let rows = rows(r, r.start, Mode::Work);
        let starts: Vec<u32> = rows.iter().flat_map(|r| r.cells.iter().flatten()).map(|c| c.start).collect();
        let blocks: Vec<u32> = r.blocks().iter().map(|b| b.start).collect();
        assert_eq!(starts, blocks, "cycle {}", r.cycle_minutes);
    }

    #[test]
    fn rows_hold_one_hour_when_the_cycle_divides_it() {
        assert_eq!(per_row(20), (3, true));
        assert_eq!(per_row(10), (6, true));
        assert_eq!(per_row(30), (2, true));
        assert_eq!(per_row(60), (1, true));
        assert_eq!(per_row(15), (4, true));
        // Under 10 minutes a row is half an hour.
        assert_eq!(per_row(5), (6, true));
        assert_eq!(per_row(6), (5, true));
        // Otherwise about two hours from the day's start.
        assert_eq!(per_row(40), (3, false));
        assert_eq!(per_row(100), (1, false));
        assert_eq!(per_row(7), (6, false));
    }

    #[test]
    fn a_10_minute_day_gives_every_block_its_own_cell() {
        let r = day_of(10, hm(9, 0), hm(10, 30));
        assert_eq!(
            layout(&rows(&r, hm(9, 0), Mode::Work)),
            vec![
                (hm(9, 0), [0, 10, 20, 30, 40, 50].map(|m| Some(hm(9, m))).to_vec()),
                (hm(10, 0), vec![Some(hm(10, 0)), Some(hm(10, 10)), Some(hm(10, 20)), None, None, None]),
            ]
        );
    }

    #[test]
    fn a_30_minute_day_is_two_cells_an_hour() {
        let r = day_of(30, hm(8, 30), hm(10, 0));
        assert_eq!(
            layout(&rows(&r, hm(9, 0), Mode::Work)),
            vec![
                (hm(8, 0), vec![None, Some(hm(8, 30))]),
                (hm(9, 0), vec![Some(hm(9, 0)), Some(hm(9, 30))]),
            ]
        );
    }

    #[test]
    fn a_60_minute_day_is_one_cell_an_hour() {
        let r = day_of(60, hm(9, 0), hm(12, 0));
        assert_eq!(
            layout(&rows(&r, hm(9, 0), Mode::Work)),
            vec![
                (hm(9, 0), vec![Some(hm(9, 0))]),
                (hm(10, 0), vec![Some(hm(10, 0))]),
                (hm(11, 0), vec![Some(hm(11, 0))]),
            ]
        );
    }

    #[test]
    fn a_40_minute_day_counts_rows_from_its_start() {
        let r = day_of(40, hm(9, 0), hm(11, 40));
        assert_eq!(
            layout(&rows(&r, hm(9, 0), Mode::Work)),
            vec![
                (hm(9, 0), vec![Some(hm(9, 0)), Some(hm(9, 40)), Some(hm(10, 20))]),
                (hm(11, 0), vec![Some(hm(11, 0)), None, None]),
            ]
        );
    }

    #[test]
    fn every_allowed_cycle_time_shows_each_block_once() {
        for cycle in oee_core::MIN_CYCLE_MINUTES..=oee_core::MAX_CYCLE_MINUTES {
            // A start off the hour, and one that isn't a multiple of the cycle.
            for start in [hm(9, 0), hm(8, 45), hm(9, 7)] {
                assert_each_block_once(&day_of(cycle, start, start + cycle * 30));
            }
        }
    }

    #[test]
    fn header_shows_range_and_block_count() {
        assert_eq!(header(&day()), "09:00–17:40 · 26 blocks");
        let odd = DayRecord::new(hm(9, 0), hm(17, 30), vec![]);
        assert_eq!(header(&odd), "09:00–17:30 · 25 blocks + 10 min");
        let one = DayRecord::new(hm(9, 0), hm(9, 20), vec![]);
        assert_eq!(header(&one), "09:00–09:20 · 1 block");
    }

    #[test]
    fn legend_covers_every_fill() {
        for fill in [
            Fill::Work,
            Fill::Lost,
            Fill::ChangeOver,
            Fill::Uncategorised,
            Fill::Planned,
            Fill::Future,
        ] {
            assert!(LEGEND.iter().any(|(f, _)| *f == fill), "{fill:?}");
        }
    }

    #[test]
    fn a_520_minute_day_is_nine_rows_ending_at_17_20() {
        let rows = rows(&day(), hm(9, 0), Mode::Work);
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[0].start, hm(9, 0));
        assert_eq!(rows[8].start, hm(17, 0));
        let last = rows[8].cells.iter().flatten().last().unwrap();
        assert_eq!(last.start, hm(17, 20));
        let total: usize = rows.iter().map(|r| r.cells.iter().flatten().count()).sum();
        assert_eq!(total, 26);
    }

    #[test]
    fn an_early_start_leaves_the_first_slots_of_the_row_empty() {
        let r = DayRecord::new(hm(8, 40), hm(17, 40), vec![]);
        let rows = rows(&r, hm(9, 0), Mode::Work);
        assert_eq!(rows[0].start, hm(8, 0));
        assert!(rows[0].cells[0].is_none() && rows[0].cells[1].is_none());
        assert_eq!(rows[0].cells[2].as_ref().unwrap().start, hm(8, 40));
    }

    #[test]
    fn past_current_and_future_work_blocks() {
        let rows = rows(&day(), hm(10, 5), Mode::Work);
        let past = cell(&rows, 9, 20);
        assert_eq!((past.fill, past.label.as_str()), (Fill::Work, "Work"));
        let now = cell(&rows, 10, 0);
        assert!(now.current);
        assert_eq!(now.label, "In progress");
        let future = cell(&rows, 10, 20);
        assert_eq!((future.fill, future.label.as_str()), (Fill::Future, ""));
        assert!(!future.current);
    }

    #[test]
    fn lost_blocks_are_coloured_by_category() {
        let mut r = day();
        r.add_downtime(hm(9, 0), hm(9, 25));
        r.add_downtime(hm(9, 40), hm(10, 5));
        r.categorise(hm(9, 40), LostCategory::ChangeOver).unwrap();
        let rows = rows(&r, hm(11, 0), Mode::Work);
        let uncat = cell(&rows, 9, 0);
        assert_eq!(
            (uncat.fill, uncat.label.as_str()),
            (Fill::Uncategorised, "Categorise")
        );
        let co = cell(&rows, 9, 40);
        assert_eq!((co.fill, co.label.as_str()), (Fill::ChangeOver, "Change Over"));
        r.categorise(hm(9, 0), LostCategory::Wait).unwrap();
        let rows = super::rows(&r, hm(11, 0), Mode::Work);
        assert_eq!(cell(&rows, 9, 0).fill, Fill::Lost);
        assert_eq!(cell(&rows, 9, 0).label, "Wait");
    }

    #[test]
    fn planned_blocks_use_the_window_name() {
        let lunch = PlannedWindow::new(hm(12, 0), hm(13, 0), PlannedKind::Break, "Lunch");
        let r = DayRecord::new(hm(9, 0), hm(17, 40), vec![lunch]);
        let rows = rows(&r, hm(9, 0), Mode::Work);
        for m in [0, 20, 40] {
            let c = cell(&rows, 12, m);
            assert_eq!((c.fill, c.label.as_str()), (Fill::Planned, "Lunch"));
        }
    }

    #[test]
    fn the_current_block_says_downtime_during_a_stop() {
        let r = day();
        let rows = rows(&r, hm(10, 10), Mode::Downtime { since: hm(10, 5) });
        let c = cell(&rows, 10, 0);
        assert!(c.current);
        assert_eq!((c.fill, c.label.as_str()), (Fill::Lost, "Stopped…"));
    }

    #[test]
    fn rework_and_notes_are_flagged_and_ended_days_have_no_current_block() {
        let mut r = day();
        r.set_rework(hm(9, 0), true).unwrap();
        r.set_note(hm(9, 20), Some("pairing".into())).unwrap();
        let rows = rows(&r, hm(18, 0), Mode::Ended);
        let a = cell(&rows, 9, 0);
        assert!(a.rework);
        assert_eq!(a.label, "Rework");
        assert!(cell(&rows, 9, 20).has_note);
        assert!(rows.iter().flat_map(|r| r.cells.iter().flatten()).all(|c| !c.current));
        // Every block is finished on an ended day: none is dashed.
        assert!(rows
            .iter()
            .flat_map(|r| r.cells.iter().flatten())
            .all(|c| c.fill != Fill::Future));
    }
}
