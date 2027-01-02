//! Clocks on items in the directory being displayed, including observed renames.
//! Rank the listing once, then check just the rows being measured or drawn against its cutoff.

mod renames;
pub(super) use renames::History;
use renames::Times;
pub(crate) use renames::remember_renames;

use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use arke_core::Entry;
use arke_core::pace::Pace;
use arke_core::service::{ListingWake, RenameWatch};
use gpui::{Context, Subscription, Task, Window};

use super::groups::ListOf;
use super::{AppEvent, Explorer};
use crate::shell::Shell;

/// Estimate how much of a listing fits in a frame, as for filtering and selection totals.
static RANK_PACE: Pace = Pace::new(4_096);

/// A system clock adjustment, received through the existing platform notification window.
pub(crate) struct ClockAdjusted;
impl gpui::Global for ClockAdjusted {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Created,
    Modified,
    Renamed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Mark {
    pub(super) kind: Kind,
    time: SystemTime,
}

impl Mark {
    fn of(
        entry: &Entry,
        now: SystemTime,
        period: Duration,
        renamed: Option<&Times>,
    ) -> Option<Self> {
        // A future time mustn't mask the other, valid one. A copy may keep an old write time.
        let created = entry.created.filter(|&time| time <= now);
        let modified = entry.modified.filter(|&time| time <= now);
        let renamed = renamed
            .and_then(|times| times.get(&entry.name))
            .copied()
            .filter(|&t| t <= now);
        let (kind, time) = if renamed > created.max(modified) {
            (Kind::Renamed, renamed?)
        } else if created >= modified {
            (Kind::Created, created?)
        } else {
            (Kind::Modified, modified?)
        };
        (now.duration_since(time).ok()? < period).then_some(Self { kind, time })
    }

    /// Newest first. Break ties by file before folder, then by the full listing name so a
    /// different sort (or an expanded folder with a namesake) doesn't move the badges.
    fn rank(self, entry: &Entry) -> (Reverse<SystemTime>, bool, &Arc<str>) {
        (Reverse(self.time), entry.is_dir_like(), &entry.name)
    }

    /// Only called for a tooltip or an accessibility client.
    pub(super) fn words(self, shell: &dyn Shell) -> String {
        let time = shell.format_time_long(self.time);
        match self.kind {
            Kind::Created => t!("recent_marks.created", time = time).into_owned(),
            Kind::Modified => t!("recent_marks.modified", time = time).into_owned(),
            Kind::Renamed => t!("recent_marks.renamed", time = time).into_owned(),
        }
    }
}

/// The last item that gets a clock. Older entries expire first, so an expiry can never
/// promote an item below the cutoff. A future timestamp becoming valid can change the order.
#[derive(Default)]
struct Cutoff {
    last: Option<(Reverse<SystemTime>, bool, Arc<str>)>,
    next: Option<SystemTime>,
}

impl Cutoff {
    fn of(
        entries: &[Entry],
        now: SystemTime,
        period: Duration,
        limit: usize,
        renamed: Option<&Times>,
    ) -> Self {
        if entries.len() <= limit {
            return Self::default();
        }
        let mut next = None;
        // The heap's root is the worst of the best N. Borrow names during the scan and
        // allocate only as qualifying items arrive, even for a very large user limit.
        let mut best = BinaryHeap::new();
        for entry in entries {
            for time in [entry.created, entry.modified].into_iter().flatten() {
                if time > now && next.is_none_or(|old| time < old) {
                    next = Some(time);
                }
            }
            let Some(mark) = Mark::of(entry, now, period, renamed) else {
                continue;
            };
            let rank = mark.rank(entry);
            if best.len() < limit {
                best.push(rank);
            } else if let Some(mut worst) = best.peek_mut()
                && rank < *worst
            {
                *worst = rank;
            }
        }
        let last = best
            .peek()
            .map(|&(time, folder, name)| (time, folder, Arc::clone(name)));
        Self { last, next }
    }

    fn includes(&self, entry: &Entry, mark: Mark) -> bool {
        self.last
            .as_ref()
            .is_none_or(|(time, folder, name)| mark.rank(entry) <= (*time, *folder, name))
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
    list: Option<ListOf>,
    cutoff: Option<Cutoff>,
    ranking: Option<Task<()>>,
    schedule: Schedule,
    renamed: Option<Arc<Times>>,
    _watch: RenameWatch,
    tree_watches: Vec<RenameWatch>,
    watched_tree: Option<u64>,
    _renames: Subscription,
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
        watch: RenameWatch,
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
            list: None,
            cutoff: None,
            ranking: None,
            schedule: Schedule::default(),
            renamed: None,
            _watch: watch,
            tree_watches: Vec::new(),
            watched_tree: None,
            _renames: cx.observe_global::<History>(Explorer::recent_renames_changed),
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

    fn rank(&mut self, entries: Arc<Vec<Entry>>, limit: usize, cx: &mut Context<Explorer>) {
        self.list = Some(ListOf::new(&entries));
        self.ranking = None;
        if entries.len() <= limit {
            self.cutoff = Some(Cutoff::default());
            return;
        }
        let (now, period) = (self.now, self.period);
        // Avoid a frame with no badges in small folders. Large folders use GPUI's existing
        // executor. Replacing the listing or dropping this frame cancels its pending task.
        let count = entries.len();
        let renamed = self.renamed.clone();
        let rank = move || {
            RANK_PACE.time(count, || {
                Cutoff::of(&entries, now, period, limit, renamed.as_deref())
            })
        };
        if RANK_PACE.fits(count) {
            #[cfg(test)]
            self.visits.set(count);
            self.cutoff = Some(rank());
            return;
        }
        self.cutoff = None;
        self.ranking = Some(cx.spawn(async move |pane, cx| {
            let cutoff = cx.background_executor().spawn(async move { rank() }).await;
            let _ = pane.update(cx, |pane, cx| {
                if pane.display.recent_options == Some((period, limit))
                    && let Some(entries) = pane.view()
                    && let Some(frame) = &mut pane.recent
                    && frame.list.as_ref().is_some_and(|list| list.is(&entries))
                {
                    frame.cutoff = Some(cutoff);
                    frame.ranking = None;
                    pane.list_flow.refit_columns();
                    cx.notify();
                }
            });
        }));
    }

    fn mark(&self, entry: &Entry) -> Option<Mark> {
        let cutoff = self.cutoff.as_ref()?;
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        let mark = Mark::of(entry, self.now, self.period, self.renamed.as_deref())?;
        cutoff.includes(entry, mark).then_some(mark)
    }

    /// A width measurement never contributes a deadline. It may be for the column just
    /// beyond the viewport, or for a scroll position that layout is still adjusting.
    pub(super) fn marked(&self, entry: &Entry) -> bool {
        self.mark(entry).is_some()
    }

    pub(super) fn draw(&self, entry: &Entry) -> Option<Mark> {
        let mark = self.mark(entry)?;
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
        let Some((period, limit)) = self.display.recent_options else {
            return;
        };
        if !window.is_visible() || !self.recent_directory() {
            self.recent = None;
            return;
        }
        let Some(entries) = self.view() else {
            self.recent = None;
            return;
        };
        let now = SystemTime::now();
        let sampled = Instant::now();
        History::expire(now, period, cx);
        let mut frame = self.recent.take().unwrap_or_else(|| {
            Box::new(Frame::new(
                now,
                sampled,
                period,
                self.dir_service.watch_renames(),
                window,
                cx,
            ))
        });
        let next = frame.cutoff.as_ref().and_then(|cutoff| cutoff.next);
        if now < frame.now || next.is_some_and(|at| at <= now) {
            frame.list = None;
            self.list_flow.refit_columns();
        }
        frame.now = now;
        frame.sampled = sampled;
        frame.schedule.earliest.set(None);
        #[cfg(test)]
        frame.visits.set(0);
        if !frame.list.as_ref().is_some_and(|list| list.is(&entries)) {
            frame.renamed = History::snapshot(self, cx);
            let tree = self.tree_expanding().then(|| self.tree_revision());
            if frame.watched_tree != tree {
                self.watch_expanded_renames(&mut frame.tree_watches);
                frame.watched_tree = tree;
            }
            frame.rank(entries, limit, cx);
        }
        self.recent = Some(frame);
        let pane = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = pane.update(cx, |pane, _| {
                if let Some(frame) = &mut pane.recent {
                    if frame.schedule.earliest.get().is_some()
                        && let Some(at) = frame.cutoff.as_ref().and_then(|c| c.next)
                    {
                        frame.schedule.include(at);
                    }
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
            frame.ranking = None;
            frame.list = None;
            self.list_flow.refit_columns();
            cx.notify();
        }
    }

    /// An operation can finish after the new listing is already on screen. Its
    /// identity alone is then insufficient to validate the ranking.
    fn recent_renames_changed(&mut self, cx: &mut Context<Self>) {
        let updated = History::snapshot(self, cx);
        let Some(frame) = &mut self.recent else {
            return;
        };
        // A deadline only removes expired records. As with creation/write
        // times, this never promotes a row below the cutoff or changes widths.
        if let (Some(old), Some(new)) = (&frame.renamed, &updated)
            && Arc::ptr_eq(old, new)
        {
            return;
        }
        let changed = |times: &Option<Arc<Times>>, other: &Option<Arc<Times>>| {
            times.as_ref().is_some_and(|times| {
                times.iter().any(|(name, &time)| {
                    other.as_ref().and_then(|other| other.get(name)) != Some(&time)
                        && frame
                            .now
                            .duration_since(time)
                            .ok()
                            .is_none_or(|age| age < frame.period)
                })
            })
        };
        if changed(&updated, &frame.renamed) || changed(&frame.renamed, &updated) {
            self.recalibrate_recent(cx);
        } else {
            frame.renamed = updated;
        }
    }

    pub(super) fn recent_visibility_changed(&mut self, cx: &mut Context<Self>) {
        if !self.pane_visible() {
            self.recent = None;
        } else if self.display.recent_options.is_some() && self.recent_directory() {
            cx.notify();
        }
    }

    /// A closed tab or a pane covered by a workspace page may still have a live entity.
    pub(crate) fn stop_recent_marks(&mut self) {
        self.recent = None;
    }

    /// Timestamp lookups on the UI thread and the one registered deadline of the last frame.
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
                Mark::of(&entry, now, period, None).map(|m| (m.kind, m.time))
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
    fn a_rename_competes_with_creation_and_writes_and_expires_at_the_same_boundary() {
        let period = Duration::from_secs(90);
        let now = UNIX_EPOCH + period * 2;
        let older = now - Duration::from_secs(1);
        let entries = [
            Entry::new("old", EntryKind::File, 1, Some(older), 0),
            Entry::new("docs", EntryKind::Dir, 0, None, 0),
            Entry::new("new", EntryKind::File, 1, None, 0).with_created(Some(older)),
        ];
        let times = Times::from([(Arc::from("docs"), now), (Arc::from("new"), now)]);
        let cutoff = Cutoff::of(&entries, now, period, 1, Some(&times));
        let mark = |entry| Mark::of(entry, now, period, Some(&times)).unwrap();
        assert_eq!(mark(&entries[1]).kind, Kind::Renamed);
        assert_eq!(mark(&entries[2]).kind, Kind::Renamed);
        assert!(!cutoff.includes(&entries[0], mark(&entries[0])));
        assert!(!cutoff.includes(&entries[1], mark(&entries[1])));
        assert!(cutoff.includes(&entries[2], mark(&entries[2])));
        assert_eq!(
            Mark::of(&entries[1], now + period, period, Some(&times)),
            None
        );
        assert_eq!(
            Mark::of(&entries[2], older, period, Some(&times))
                .unwrap()
                .kind,
            Kind::Created
        );
        let written = Entry::new("new", EntryKind::File, 1, Some(now + period), 0);
        assert_eq!(
            Mark::of(&written, now + period, period, Some(&times))
                .unwrap()
                .kind,
            Kind::Modified
        );
    }

    #[test]
    fn cutoff_shares_one_limit_and_does_not_fill_it_with_expired_items() {
        let period = Duration::from_secs(600);
        let now = UNIX_EPOCH + period * 2;
        let old = now - period;
        let soon = now + Duration::from_secs(5);
        let entries = [
            Entry::new("folder", EntryKind::Dir, 0, Some(now), 0),
            Entry::new("z", EntryKind::File, 0, Some(now), 0),
            Entry::new("a", EntryKind::File, 0, Some(old), 0).with_created(Some(now)),
            Entry::new("expired", EntryKind::File, 0, Some(old), 0),
            Entry::new("future", EntryKind::File, 0, Some(soon), 0),
            Entry::new("unknown", EntryKind::File, 0, None, 0),
        ];
        let marked = |limit, at| {
            let cutoff = Cutoff::of(&entries, at, period, limit, None);
            entries
                .iter()
                .filter_map(|entry| {
                    let mark = Mark::of(entry, at, period, None)?;
                    cutoff.includes(entry, mark).then_some(entry.name.as_ref())
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(marked(1, now), ["a"]);
        assert_eq!(marked(2, now), ["z", "a"]);
        assert_eq!(marked(3, now), ["folder", "z", "a"]);
        assert_eq!(marked(usize::MAX, now), marked(3, now));
        assert_eq!(Cutoff::of(&entries, now, period, 1, None).next, Some(soon));
        assert_eq!(marked(1, soon), ["future"]);
        assert_eq!(marked(3, now + period), ["future"]);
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
