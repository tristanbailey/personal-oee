//! Saving a day, and keeping its team up to date (docs/TEAM_PLAN.md, T-30).
//!
//! Every change to a saved day goes through [`Days`]: [`Days::save`] or
//! [`Days::delete`] writes the file, then [`Days::publish`] tells the team. The
//! app runs `publish` on its publishing thread (T-18); the command-line tool
//! runs it straight after the write. [`Days::catch_up`] is the work owed when
//! no day has just changed: a rules republish (T-07), the outbox, and once a
//! run the days left part-published (T-15).
//!
//! The order is fixed here, not by the callers:
//!
//! 1. never write over a day file that can't be read (D-62);
//! 2. write the day, or delete it;
//! 3. publish it, or withdraw its summary if it was deleted (T-04);
//! 4. republish recent days if the scoring rules went up (T-07);
//! 5. try the outbox again.

use std::fmt;
use std::io;

use chrono::NaiveDate;
use oee_core::{DayRecord, Settings};

use crate::clock::Now;
use crate::publish::{self, Published, Publisher};
use crate::store::Store;

/// The person's saved days, and who publishes them.
#[derive(Debug, Clone)]
pub struct Days {
    store: Store,
    who: Publisher,
}

/// Why a day wasn't saved.
#[derive(Debug)]
pub enum SaveError {
    /// The file already there can't be read (damaged, or saved by a newer
    /// version), so it is left as it is (D-62).
    Unreadable(io::Error),
    /// The file couldn't be written.
    Write(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Unreadable(e) => write!(f, "the saved day can't be read, so it wasn't saved over: {e}"),
            SaveError::Write(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SaveError {}

/// What publishing one date came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub date: NaiveDate,
    pub published: Published,
    /// Published by catch-up work (the outbox, a rules republish, recent
    /// days), not because this date was just saved or asked for.
    pub background: bool,
}

impl Days {
    pub fn new(store: Store, who: Publisher) -> Self {
        Self { store, who }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Write `record` as the day for `date`. Never writes over a file that
    /// can't be read. Doesn't publish: call [`Days::publish`] next.
    pub fn save(&self, date: NaiveDate, record: &DayRecord) -> Result<(), SaveError> {
        self.store.load_day(date).map_err(SaveError::Unreadable)?;
        self.store.save_day(date, record).map_err(SaveError::Write)
    }

    /// Remove the day for `date`. Returns false if there was none. Doesn't
    /// withdraw it from the team: call [`Days::publish`] next.
    pub fn delete(&self, date: NaiveDate) -> io::Result<bool> {
        self.store.delete_day(date)
    }

    /// Bring the team's summary of `date` up to date with its file: publish
    /// it, or take it out if the day was deleted. Then anything else owed:
    /// recent days under new scoring rules and the outbox. The first result is
    /// always `date`'s own; the rest are marked `background`.
    ///
    /// `local` is the person's own settings. Never fails: a team folder that
    /// can't be reached puts the date in the outbox.
    pub fn publish(&self, date: NaiveDate, now: Now, local: Settings) -> Vec<Done> {
        let own = publish::publish_day(&self.store, date, now.date, now.minutes, local, &self.who);
        let mut done = vec![Done { date, published: own, background: false }];
        done.extend(self.owed(now, local, Some(date)));
        done
    }

    /// The work owed with no day just changed: recent days under new scoring
    /// rules (once per rules version) and the outbox. With `first_run`, also
    /// every recent day before today with its whole-day totals, for days left
    /// part-published when the app quit or the Mac slept (T-15).
    pub fn catch_up(&self, now: Now, local: Settings, first_run: bool) -> Vec<Done> {
        let mut done = Vec::new();
        if first_run {
            done.extend(background(publish::publish_recent(&self.store, now.date, now.minutes, local, &self.who)));
        }
        done.extend(self.owed(now, local, None));
        done
    }

    /// Rules republish, then the outbox, leaving out `just_tried`: it was
    /// published a moment ago, so trying it again now can't go differently.
    fn owed(&self, now: Now, local: Settings, just_tried: Option<NaiveDate>) -> Vec<Done> {
        let mut done = background(publish::republish_for_rules(&self.store, now.date, now.minutes, local, &self.who));
        done.extend(background(publish::flush_outbox(&self.store, now.date, now.minutes, local, &self.who, just_tried)));
        done
    }
}

fn background(results: Vec<(NaiveDate, Published)>) -> Vec<Done> {
    results.into_iter().map(|(date, published)| Done { date, published, background: true }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publish::tests::{date, setup, summary_in_team, who, worked_day};
    use oee_core::hm;

    fn days(s: &crate::publish::tests::Setup) -> Days {
        Days::new(Store::new(s.store.root()), who())
    }

    fn at(d: u32, minutes: u32) -> Now {
        Now { date: date(d), minutes }
    }

    #[test]
    fn a_saved_day_is_published_to_its_team() {
        let s = setup("days-save");
        let days = days(&s);
        days.save(date(5), &worked_day()).unwrap();
        let done = days.publish(date(5), at(6, hm(9, 0)), Settings::default());
        assert_eq!(done[0], Done { date: date(5), published: Published::Published { team_name: "Team A".into(), revision: 1 }, background: false });
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 24);
    }

    #[test]
    fn todays_totals_are_taken_at_the_minute_given() {
        let s = setup("days-today");
        let days = days(&s);
        days.save(date(5), &DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        days.publish(date(5), at(5, hm(10, 0)), Settings::default());
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 3);
    }

    #[test]
    fn a_file_that_cant_be_read_is_never_saved_over() {
        let s = setup("days-unreadable");
        let days = days(&s);
        let file = s.store.root().join("days").join(format!("{}.json", date(5)));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "not json").unwrap();
        let err = days.save(date(5), &worked_day()).unwrap_err();
        assert!(matches!(err, SaveError::Unreadable(_)), "{err:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    }

    #[test]
    fn a_deleted_day_is_taken_out_of_the_team() {
        let s = setup("days-delete");
        let days = days(&s);
        days.save(date(5), &worked_day()).unwrap();
        days.publish(date(5), at(6, hm(9, 0)), Settings::default());
        assert!(days.delete(date(5)).unwrap());
        let done = days.publish(date(5), at(6, hm(9, 0)), Settings::default());
        assert_eq!(done[0].published, Published::Withdrawn { team_name: "Team A".into() });
        assert_eq!(summary_in_team(&s, 5), None);
        assert!(!days.delete(date(5)).unwrap());
    }

    #[test]
    fn publishing_a_day_also_sends_what_waits_in_the_outbox() {
        let s = setup("days-outbox");
        let days = days(&s);
        // Any republish for new rules out of the way first.
        days.catch_up(at(6, hm(8, 0)), Settings::default(), false);
        // The team folder is away while the 5th is saved: it waits in the outbox.
        let away = s.shared.with_extension("away");
        std::fs::rename(&s.shared, &away).unwrap();
        days.save(date(5), &worked_day()).unwrap();
        let done = days.publish(date(5), at(6, hm(9, 0)), Settings::default());
        assert_eq!(done[0].published.code(), "queued");
        assert_eq!(done.len(), 1, "the date just tried isn't tried again at once: {done:?}");
        assert_eq!(publish::queued(&s.store), vec![date(5)]);

        // Back again: saving the 6th publishes it and sends the 5th as well.
        std::fs::rename(&away, &s.shared).unwrap();
        days.save(date(6), &worked_day()).unwrap();
        let done = days.publish(date(6), at(6, hm(9, 0)), Settings::default());
        assert_eq!(done[0].date, date(6));
        assert!(done[1..].iter().any(|d| d.date == date(5) && d.background && d.published.code() == "published"), "{done:?}");
        assert!(publish::queued(&s.store).is_empty());
    }

    #[test]
    fn catch_up_on_the_first_run_puts_right_a_day_left_part_published() {
        let s = setup("days-catch-up");
        let days = days(&s);
        days.save(date(5), &DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        // Published at 10:00 on the day, then the app quit.
        days.publish(date(5), at(5, hm(10, 0)), Settings::default());
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 3);

        assert!(days.catch_up(at(6, hm(8, 0)), Settings::default(), false).iter().all(|d| d.date != date(5)));
        let done = days.catch_up(at(6, hm(8, 0)), Settings::default(), true);
        assert!(done.iter().any(|d| d.date == date(5) && d.background), "{done:?}");
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 26);
    }
}
