//! T-18: publishing to the team folder happens on a background thread, so a
//! slow folder (Dropbox or iCloud downloading a file) never holds up the
//! window. The app hands over jobs and picks up results once a frame.
//!
//! There is one worker thread, so jobs run one at a time in the order given
//! and the outbox is never written twice at once by the app. Jobs that pile up
//! while the folder is slow are merged: of several waiting to publish the same
//! date, only the last runs.

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};

use chrono::NaiveDate;
use oee_core::Settings;
use oee_store::publish::{self, Published, Publisher};
use oee_store::store::Store;

/// Work for the publishing thread.
#[derive(Debug, Clone)]
pub enum Job {
    /// Publish one day (T-04). Its result comes back.
    Day { date: NaiveDate, today: NaiveDate, now: u32, local: Settings },
    /// Once per run: put right recent days left part-published (T-15).
    Recent { today: NaiveDate, now: u32, local: Settings },
    /// Once a minute: recent days under new scoring rules (T-07), then the outbox.
    Minute { today: NaiveDate, now: u32, local: Settings },
    /// Tests: answered once every job before it has run.
    #[cfg(test)]
    Flush(Sender<()>),
}

/// What publishing a day came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub date: NaiveDate,
    pub published: Published,
    /// Published by the once-a-minute or catch-up work (the outbox, a rules
    /// republish, recent days), not by a save the person made.
    pub background: bool,
}

/// Which publishing results are worth a message, so one isn't repeated on
/// every save, but comes back once publishing has worked again (T-19).
#[derive(Debug, Default)]
pub struct TeamNotices {
    /// The last message shown: its date, whether it was about reaching the
    /// folder, and its text.
    last: Option<(NaiveDate, bool, String)>,
}

impl TeamNotices {
    /// The message to show for `done`, if any.
    ///
    /// Locked, wrong-cycle and couldn't-reach results are said once, not again
    /// while they repeat. A result that reached the team (published, already
    /// there, withdrawn) forgets a couldn't-reach message for any date, since
    /// the folder is back, and any message for its own date, so the same
    /// problem later is said again. A success for another date leaves a locked
    /// or wrong-cycle message alone: today's minute publish doesn't make an
    /// old locked day say so again every minute.
    ///
    /// Background results clear messages the same way, so a day the outbox
    /// publishes once the folder is back lets the same problem be said again
    /// later. A background problem is never said: it is about a day the person
    /// didn't just save, and the outbox keeps retrying it.
    pub fn note(&mut self, done: &Done) -> Option<String> {
        match &done.published {
            Published::Locked { .. } | Published::WrongCycle { .. } | Published::Queued { .. } if done.background => None,
            Published::Locked { .. } | Published::WrongCycle { .. } | Published::Queued { .. } => {
                let text = done.published.message(done.date);
                if self.last.as_ref().is_some_and(|(_, _, t)| *t == text) {
                    return None;
                }
                let queued = matches!(done.published, Published::Queued { .. });
                self.last = Some((done.date, queued, text.clone()));
                Some(text)
            }
            Published::Published { .. } | Published::Unchanged { .. } | Published::Withdrawn { .. } => {
                if self.last.as_ref().is_some_and(|(date, queued, _)| *queued || *date == done.date) {
                    self.last = None;
                }
                None
            }
            Published::NoTeam | Published::NoDay => None,
        }
    }
}

/// Runs one job. The real one publishes through `oee_store::publish`; tests
/// swap in a slow one.
pub type Runner = Box<dyn FnMut(&Job) -> Vec<Done> + Send>;

pub struct PublishWorker {
    jobs: Option<Sender<Job>>,
    done: Option<Receiver<Done>>,
}

impl PublishWorker {
    /// A worker publishing from `store`, or one that does nothing without a store.
    pub fn new(store: Option<&Store>, who: Publisher) -> Self {
        match store {
            Some(s) => {
                let store = Store::new(s.root());
                Self::with_runner(Box::new(move |job| run(&store, &who, job)))
            }
            None => Self { jobs: None, done: None },
        }
    }

    pub fn with_runner(mut runner: Runner) -> Self {
        let (jobs_tx, jobs_rx) = channel::<Job>();
        let (done_tx, done_rx) = channel();
        std::thread::Builder::new()
            .name("publish".into())
            .spawn(move || {
                while let Ok(first) = jobs_rx.recv() {
                    // Everything waiting, so repeats can be merged.
                    let mut batch = vec![first];
                    loop {
                        match jobs_rx.try_recv() {
                            Ok(j) => batch.push(j),
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => break,
                        }
                    }
                    for (i, job) in batch.iter().enumerate() {
                        if superseded(job, &batch[i + 1..]) {
                            continue;
                        }
                        #[cfg(test)]
                        if let Job::Flush(ack) = job {
                            let _ = ack.send(());
                            continue;
                        }
                        for d in runner(job) {
                            if done_tx.send(d).is_err() {
                                return;
                            }
                        }
                    }
                }
            })
            .expect("start the publishing thread");
        Self { jobs: Some(jobs_tx), done: Some(done_rx) }
    }

    /// Hand a job to the thread. Never waits.
    pub fn send(&self, job: Job) {
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }

    /// Results ready so far. Never waits.
    pub fn take(&self) -> Vec<Done> {
        self.done.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default()
    }

    /// Wait until every job sent so far has run (tests only).
    #[cfg(test)]
    pub fn wait(&self) {
        let (tx, rx) = channel();
        self.send(Job::Flush(tx));
        if self.jobs.is_some() {
            let _ = rx.recv();
        }
    }
}

/// A job made pointless by one waiting after it: a later publish of the same
/// day, or a later run of the same once-a-minute or catch-up work.
fn superseded(job: &Job, later: &[Job]) -> bool {
    later.iter().any(|l| match (job, l) {
        (Job::Day { date: a, .. }, Job::Day { date: b, .. }) => a == b,
        (Job::Minute { .. }, Job::Minute { .. }) | (Job::Recent { .. }, Job::Recent { .. }) => true,
        _ => false,
    })
}

fn run(store: &Store, who: &Publisher, job: &Job) -> Vec<Done> {
    let background = |results: Vec<(NaiveDate, Published)>| {
        results.into_iter().map(|(date, published)| Done { date, published, background: true }).collect::<Vec<_>>()
    };
    match *job {
        Job::Day { date, today, now, local } => {
            vec![Done { date, published: publish::publish_day(store, date, today, now, local, who), background: false }]
        }
        Job::Recent { today, now, local } => background(publish::publish_recent(store, today, now, local, who)),
        Job::Minute { today, now, local } => {
            // Every result comes back, so a day the outbox publishes clears a
            // couldn't-reach message (T-19).
            let mut done = background(publish::republish_for_rules(store, today, now, local, who));
            done.extend(background(publish::flush_outbox(store, today, now, local, who)));
            done
        }
        #[cfg(test)]
        Job::Flush(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    fn day(d: u32, now: u32) -> Job {
        Job::Day { date: date(d), today: date(11), now, local: Settings::default() }
    }

    #[test]
    fn sending_never_waits_for_a_slow_folder_and_jobs_run_one_at_a_time_merged() {
        // A folder that hangs until released.
        let (release_tx, release_rx) = channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let ran = Arc::new(Mutex::new(Vec::new()));
        let busy = Arc::new(Mutex::new(0_u32));
        let (r, log, b) = (release_rx.clone(), ran.clone(), busy.clone());
        let w = PublishWorker::with_runner(Box::new(move |job| {
            *b.lock().unwrap() += 1;
            assert_eq!(*b.lock().unwrap(), 1, "two jobs at once");
            let _ = r.lock().unwrap().recv();
            let Job::Day { date, now, .. } = *job else { unreachable!() };
            log.lock().unwrap().push((date, now));
            *b.lock().unwrap() -= 1;
            vec![Done { date, published: Published::NoTeam, background: false }]
        }));

        // The first job hangs; four more pile up behind it, all sent at once.
        let started = std::time::Instant::now();
        w.send(day(10, 600));
        std::thread::sleep(std::time::Duration::from_millis(20));
        for j in [day(11, 601), day(10, 602), day(11, 603), day(11, 604)] {
            w.send(j);
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(1), "sending waited");
        assert!(w.take().is_empty(), "nothing done while the folder hangs");

        for _ in 0..5 {
            let _ = release_tx.send(());
        }
        w.wait();
        // The 10th once more (its latest), and the 11th once (its latest).
        assert_eq!(*ran.lock().unwrap(), vec![(date(10), 600), (date(10), 602), (date(11), 604)]);
        let done: Vec<NaiveDate> = w.take().into_iter().map(|d| d.date).collect();
        assert_eq!(done, vec![date(10), date(10), date(11)]);
    }

    fn done(d: u32, published: Published) -> Done {
        Done { date: date(d), published, background: false }
    }

    fn background(d: u32, published: Published) -> Done {
        Done { date: date(d), published, background: true }
    }

    #[test]
    fn the_outbox_publishing_a_day_lets_the_folder_message_be_said_again() {
        // Saturday, nothing started: only Friday (the 8th) is ever published.
        let mut n = TeamNotices::default();
        assert!(n.note(&done(8, queued())).is_some(), "editing Friday offline is said");
        // The outbox retries in the background while the folder is still away: quiet.
        assert_eq!(n.note(&background(8, queued())), None);
        // The folder is back and the outbox publishes Friday.
        assert_eq!(n.note(&background(8, published())), None);
        // It drops out again and Friday is edited again: said again.
        assert!(n.note(&done(8, queued())).is_some());
        // A background problem for a day nobody touched is never said.
        assert_eq!(n.note(&background(2, locked())), None);
    }

    fn queued() -> Published {
        Published::Queued { team_name: "Team A".into(), reason: "not there".into() }
    }

    fn published() -> Published {
        Published::Published { team_name: "Team A".into(), revision: 3 }
    }

    fn locked() -> Published {
        Published::Locked { team_name: "Team A".into(), age_days: 20, window_days: 14 }
    }

    #[test]
    fn a_folder_message_comes_back_after_publishing_worked_again() {
        let mut n = TeamNotices::default();
        // Morning: the folder drops out. Said once, not on every save.
        assert!(n.note(&done(11, queued())).is_some_and(|m| m.starts_with("Couldn't reach Team A's folder")));
        assert_eq!(n.note(&done(11, queued())), None);
        // It's back.
        assert_eq!(n.note(&done(11, published())), None);
        assert_eq!(n.note(&done(11, Published::Unchanged { team_name: "Team A".into(), revision: 3 })), None);
        // Afternoon: it drops out again, and that is said again.
        assert!(n.note(&done(11, queued())).is_some());
        // Any date reaching the team means the folder is back.
        assert_eq!(n.note(&done(10, published())), None);
        assert!(n.note(&done(11, queued())).is_some());
    }

    #[test]
    fn a_locked_day_is_said_once_while_edited_and_again_after_its_own_success() {
        let mut n = TeamNotices::default();
        assert!(n.note(&done(1, locked())).is_some());
        // Today's minute publish in between doesn't make it repeat.
        assert_eq!(n.note(&done(11, published())), None);
        assert_eq!(n.note(&done(1, locked())), None);
        // Nothing to say about days with no team or nothing saved.
        assert_eq!(n.note(&done(2, Published::NoTeam)), None);
        assert_eq!(n.note(&done(2, Published::NoDay)), None);
        // The day itself reached the team (say the window was widened): a
        // later lock is new news.
        assert_eq!(n.note(&done(1, published())), None);
        assert!(n.note(&done(1, locked())).is_some());
    }

    #[test]
    fn without_a_data_folder_nothing_runs() {
        let w = PublishWorker::new(None, Publisher::new("test"));
        w.send(day(10, 600));
        w.wait();
        assert!(w.take().is_empty());
    }
}
