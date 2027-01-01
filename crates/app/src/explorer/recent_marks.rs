//! Clocks on items in the directory being displayed. The listing already has both times.
//! Keep only the frame's time and the first expiry among the rows drawn, never a list of files.

use std::cell::Cell;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arke_core::Entry;
use arke_core::service::ListingWake;
use gpui::{Context, Subscription, Window};

use super::{AppEvent, Explorer};
use crate::shell::Shell;

/// A system clock adjustment, received through the existing platform notification window.
pub(crate) struct ClockAdjusted;
impl gpui::Global for ClockAdjusted {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Created,
    Modified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Mark {
    pub(super) kind: Kind,
    time: SystemTime,
}

impl Mark {
    fn of(entry: &Entry, now: SystemTime, period: Duration) -> Option<Self> {
        // A future time mustn't mask the other, valid one. A copy may keep an old write time.
        let created = entry.created.filter(|&time| time <= now);
        let modified = entry.modified.filter(|&time| time <= now);
        let (kind, time) = if created >= modified {
            (Kind::Created, created?)
        } else {
            (Kind::Modified, modified?)
        };
        (now.duration_since(time).ok()? < period).then_some(Self { kind, time })
    }

    /// Only called for a tooltip or an accessibility client.
    pub(super) fn words(self, shell: &dyn Shell) -> String {
        let time = shell.format_time_long(self.time);
        match self.kind {
            Kind::Created => t!("recent_marks.created", time = time).into_owned(),
            Kind::Modified => t!("recent_marks.modified", time = time).into_owned(),
        }
    }
}

/// Round up in wall time, so the same expiry has the same key on every frame.
fn ceiling(time: SystemTime) -> Option<SystemTime> {
    let nanos = match time.duration_since(UNIX_EPOCH) {
        Ok(since) => (1_000_000_000 - since.subsec_nanos()) % 1_000_000_000,
        Err(before) => before.duration().subsec_nanos(),
    };
    time.checked_add(Duration::from_nanos(nanos.into()))
}

struct Pending {
    at: SystemTime,
    due: Instant,
    wake: ListingWake,
}

#[derive(Default)]
struct Schedule {
    earliest: Cell<Option<SystemTime>>,
    pending: Option<Pending>,
}

pub(super) struct Frame {
    now: SystemTime,
    sampled: Instant,
    period: Duration,
    schedule: Schedule,
    _clock: Subscription,
    _resume: Subscription,
    _closed: Subscription,
    #[cfg(test)]
    visits: Cell<usize>,
}

impl Frame {
    fn new(
        now: SystemTime,
        sampled: Instant,
        period: Duration,
        window: &Window,
        cx: &mut Context<Explorer>,
    ) -> Self {
        let pane = cx.weak_entity();
        let owner = window.window_handle().window_id();
        let on_close = pane.clone();
        Self {
            now,
            sampled,
            period,
            schedule: Schedule::default(),
            _clock: cx.observe_global::<ClockAdjusted>(Explorer::recalibrate_recent),
            _resume: cx.on_system_wake(move |cx| {
                let _ = pane.update(cx, Explorer::recalibrate_recent);
            }),
            _closed: cx.on_window_closed(move |cx, id| {
                if id == owner {
                    let _ = on_close.update(cx, |pane, _| pane.stop_recent_marks());
                }
            }),
            #[cfg(test)]
            visits: Cell::new(0),
        }
    }

    /// A width measurement never contributes a deadline. It may be for the column just
    /// beyond the viewport, or for a scroll position that layout is still adjusting.
    pub(super) fn marked(&self, entry: &Entry) -> bool {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        Mark::of(entry, self.now, self.period).is_some()
    }

    pub(super) fn draw(&self, entry: &Entry) -> Option<Mark> {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        let mark = Mark::of(entry, self.now, self.period)?;
        if let Some(at) = mark.time.checked_add(self.period) {
            self.schedule.include(at);
        }
        Some(mark)
    }
}

impl Schedule {
    fn include(&self, at: SystemTime) {
        if self.earliest.get().is_none_or(|old| at < old) {
            self.earliest.set(Some(at));
        }
    }

    fn elapsed(&mut self, id: u64) -> bool {
        self.pending.take_if(|p| p.wake.matches(id)).is_some()
    }

    fn finish(&mut self, now: SystemTime, sampled: Instant, events: &flume::Sender<AppEvent>) {
        let Some(at) = self.earliest.get().and_then(ceiling) else {
            self.pending = None;
            return;
        };
        let delay = at.duration_since(now).unwrap_or_default();
        let Some(due) = sampled.checked_add(delay) else {
            self.pending = None;
            return;
        };
        // Ordinary redraws leave the wait alone. A jump of the wall clock relative to
        // monotonic time also corrects it on platforms without a clock-change notice.
        if let Some(old) = &self.pending
            && old.at == at
            && old.due.max(due).duration_since(old.due.min(due)) < Duration::from_secs(1)
        {
            return;
        }
        self.pending = None;
        let tx = events.clone();
        self.pending = ListingWake::at(due, move |id| {
            let _ = tx.send(AppEvent::RecentElapsed(id));
        })
        .map(|wake| Pending { at, due, wake });
    }
}

impl Explorer {
    fn recent_directory(&self) -> bool {
        self.pane_visible()
            && self.page.is_none()
            && !self.search.mode
            && self.current_path().is_some()
            && self
                .pending
                .as_ref()
                .is_none_or(|p| p.kind == arke_core::NavKind::Refresh)
    }

    pub(super) fn begin_recent_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(period) = self.display.recent_period else {
            return;
        };
        if !window.is_visible() || !self.recent_directory() {
            self.recent = None;
            return;
        }
        let now = SystemTime::now();
        let sampled = Instant::now();
        let frame = self
            .recent
            .get_or_insert_with(|| Box::new(Frame::new(now, sampled, period, window, cx)));
        frame.now = now;
        frame.sampled = sampled;
        frame.schedule.earliest.set(None);
        #[cfg(test)]
        frame.visits.set(0);
        let pane = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = pane.update(cx, |pane, _| {
                if let Some(frame) = &mut pane.recent {
                    frame
                        .schedule
                        .finish(frame.now, frame.sampled, &pane.events_tx);
                }
            });
        });
    }

    /// A uniform list asks for its first item to measure it before asking for the visible
    /// range. Only the last pass counts, including all groups and runs within that pass.
    pub(super) fn recent_list_pass(&self) {
        if let Some(frame) = &self.recent {
            frame.schedule.earliest.set(None);
        }
    }

    pub(super) fn recent_elapsed(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(frame) = &mut self.recent
            && frame.schedule.elapsed(id)
        {
            cx.notify();
        }
    }

    pub(super) fn recalibrate_recent(&mut self, cx: &mut Context<Self>) {
        if let Some(frame) = &mut self.recent {
            frame.schedule.pending = None;
            cx.notify();
        }
    }

    pub(super) fn recent_visibility_changed(&mut self, cx: &mut Context<Self>) {
        if !self.pane_visible() {
            self.recent = None;
        } else if self.display.recent_period.is_some() && self.recent_directory() {
            cx.notify();
        }
    }

    /// A closed tab or a pane covered by a workspace page may still have a live entity.
    pub(crate) fn stop_recent_marks(&mut self) {
        self.recent = None;
    }

    /// Number of timestamp comparisons and the one registered deadline of this pane's last frame.
    #[cfg(test)]
    pub(crate) fn recent_activity(&self) -> Option<(usize, Option<SystemTime>)> {
        let frame = self.recent.as_ref()?;
        Some((
            frame.visits.get(),
            frame.schedule.pending.as_ref().map(|p| p.at),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::EntryKind;

    #[test]
    fn only_valid_creation_and_write_times_count() {
        let period = Duration::from_secs(1_200);
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let old = now - period;
        let fresh = old + Duration::from_millis(1);
        let future = now + Duration::from_secs(1);
        for kind in [
            EntryKind::File,
            EntryKind::Dir,
            EntryKind::Link { is_dir: false },
        ] {
            let mark = |created, modified| {
                let entry = Entry::new("item", kind, 0, modified, 0)
                    .with_created(created)
                    .with_changed(Some(now));
                Mark::of(&entry, now, period).map(|m| (m.kind, m.time))
            };
            assert_eq!(mark(None, None), None);
            assert_eq!(mark(None, Some(old)), None);
            assert_eq!(mark(Some(old), Some(future)), None);
            assert_eq!(mark(Some(future), Some(future)), None);
            assert_eq!(mark(Some(now), Some(now)), Some((Kind::Created, now)));
            assert_eq!(mark(Some(now), Some(old)), Some((Kind::Created, now)));
            assert_eq!(
                mark(Some(future), Some(fresh)),
                Some((Kind::Modified, fresh))
            );
            assert_eq!(
                mark(Some(fresh), Some(future)),
                Some((Kind::Created, fresh))
            );
            assert_eq!(mark(Some(fresh), Some(now)), Some((Kind::Modified, now)));
            assert_eq!(mark(None, Some(fresh)), Some((Kind::Modified, fresh)));
        }
    }

    #[test]
    fn one_wait_for_the_first_expiry_survives_redraws_and_ignores_old_messages() {
        let mut schedule = Schedule::default();
        let (events, rx) = flume::unbounded();
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let sampled = Instant::now();
        assert_eq!(ceiling(now), Some(now));
        assert_eq!(
            ceiling(UNIX_EPOCH - Duration::from_millis(5)),
            Some(UNIX_EPOCH)
        );
        let second = Duration::from_secs(1);
        // An event already enqueued when the list scrolls may arrive after the replacement.
        schedule.include(now);
        schedule.finish(now, sampled, &events);
        let next_id = || match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            AppEvent::RecentElapsed(id) => id,
            _ => panic!("unexpected event"),
        };
        let stale = next_id();
        schedule.earliest.set(None);
        schedule.include(now + Duration::from_secs(80));
        schedule.include(now + Duration::from_millis(60_001));
        schedule.include(now + Duration::from_secs(70));
        schedule.finish(now, sampled, &events);
        assert!(!schedule.elapsed(stale));
        let at = now + Duration::from_secs(61);
        assert_eq!(schedule.pending.as_ref().unwrap().at, at);
        let due = sampled + Duration::from_secs(61);
        schedule.finish(now, sampled + Duration::from_millis(1), &events);
        assert_eq!(schedule.pending.as_ref().unwrap().due, due);
        // Clock jumped back, then forward. The original wait is replaced both times.
        schedule.finish(now - second * 5, sampled, &events);
        assert_eq!(schedule.pending.as_ref().unwrap().due, due + second * 5);
        schedule.finish(at, sampled, &events);
        let id = next_id();
        assert!(schedule.elapsed(id));
        assert!(!schedule.elapsed(id));
        schedule.finish(now, sampled, &events);
        schedule.earliest.set(None);
        schedule.finish(now, sampled, &events);
        assert!(schedule.pending.is_none());
    }
}
