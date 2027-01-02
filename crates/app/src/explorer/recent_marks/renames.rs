//! Session-only rename times. Keep the exact leaf spelling so a case-only rename
//! doesn't put a clock on the old row before the listing catches up.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gpui::App;

use super::Explorer;
use crate::settings::SettingsStore;

// Bound both short-name bursts and unusually long network paths. The queue owns
// only shared strings. Stale queue entries cannot evict a newer use of a name.
const MAX_NAMES: usize = 4096;
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub(super) type Times = HashMap<Arc<str>, SystemTime>;

struct Recorded {
    dir: Arc<str>,
    name: Arc<str>,
    time: SystemTime,
}

#[derive(Default)]
pub(in crate::explorer) struct History {
    folders: HashMap<Arc<str>, Arc<Times>>,
    order: VecDeque<Recorded>,
    bytes: usize,
}

impl gpui::Global for History {}

impl History {
    fn remove(&mut self, dir: &str, name: &str, expected: Option<SystemTime>) {
        let Some(times) = self.folders.get_mut(dir) else {
            return;
        };
        let Some(&time) = times.get(name) else { return };
        if expected.is_some_and(|old| old != time) {
            return;
        }
        Arc::make_mut(times).remove(name);
        if times.is_empty() {
            self.folders.remove(dir);
        }
    }

    fn due(&self, now: SystemTime, period: Duration) -> bool {
        self.order.front().is_some_and(|first| {
            now.duration_since(first.time)
                .is_ok_and(|age| age >= period)
        })
    }

    fn trim(&mut self, now: SystemTime, period: Duration) {
        while self.order.len() > MAX_NAMES || self.bytes > MAX_BYTES || self.due(now, period) {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            self.bytes -= old.dir.len() + old.name.len();
            self.remove(&old.dir, &old.name, Some(old.time));
        }
    }

    fn record(&mut self, pairs: &[(PathBuf, PathBuf)], now: SystemTime, period: Duration) {
        // A clock adjustment mustn't allow future observations to hide earlier ones.
        if self.order.back().is_some_and(|last| last.time > now) {
            *self = Self::default();
        }
        self.trim(now, period);
        let mut last_dir: Option<(&Path, Arc<str>)> = None;
        for (from, to) in pairs {
            let (Some(parent), Some(new), Some(old)) =
                (to.parent(), to.file_name(), from.file_name())
            else {
                continue;
            };
            if new == old || from.parent() != Some(parent) {
                continue;
            }
            let (Some(new), Some(old)) = (new.to_str(), old.to_str()) else {
                continue;
            };
            let dir = match &last_dir {
                Some((path, key)) if *path == parent => Arc::clone(key),
                _ => {
                    let key: Arc<str> = arke_core::path::key(parent).into();
                    last_dir = Some((parent, Arc::clone(&key)));
                    key
                }
            };
            // A batch can give a name to one item that another item gave up.
            // Keep every destination of this operation, even in a swap.
            if pairs.len() == 1
                || self.folders.get(&dir).and_then(|times| times.get(old)) != Some(&now)
            {
                self.remove(&dir, old, None);
            }
            let times = self.folders.entry(Arc::clone(&dir)).or_default();
            // Another pane, the OS and the operation result can all report one rename.
            if times.contains_key(new) {
                continue;
            }
            let name: Arc<str> = new.into();
            Arc::make_mut(times).insert(Arc::clone(&name), now);
            self.bytes += dir.len() + name.len();
            self.order.push_back(Recorded {
                dir,
                name,
                time: now,
            });
            self.trim(now, period);
        }
    }

    pub(super) fn expire(now: SystemTime, period: Duration, cx: &mut App) {
        if cx.try_global::<Self>().is_some_and(|h| h.due(now, period)) {
            cx.global_mut::<Self>().trim(now, period);
        }
    }

    pub(in crate::explorer) fn forget(dir: &Path, removed: &[Arc<str>], cx: &mut App) {
        if removed.is_empty() {
            return;
        }
        let Some(history) = cx.try_global::<Self>().filter(|h| !h.folders.is_empty()) else {
            return;
        };
        let key = arke_core::path::key(dir);
        if history
            .folders
            .get(key.as_str())
            .is_some_and(|times| removed.iter().any(|n| times.contains_key(n)))
        {
            let history = cx.global_mut::<Self>();
            for name in removed {
                history.remove(&key, name, None);
            }
        }
    }

    /// Reuse the directory's immutable snapshot. Only expanded folders with
    /// actual renames need relative names, never full paths per listing entry.
    pub(super) fn snapshot(view: &Explorer, cx: &App) -> Option<Arc<Times>> {
        let history = cx.try_global::<Self>().filter(|h| !h.folders.is_empty())?;
        let get = |dir: &Path| history.folders.get(arke_core::path::key(dir).as_str());
        let mut result = get(view.current_path()?).cloned();
        if view.tree_expanding() {
            for (rel, model) in view.expanded_listings() {
                let Some(times) = get(&model.path) else {
                    continue;
                };
                let joined = Arc::make_mut(result.get_or_insert_with(Arc::default));
                for (name, &time) in times.iter() {
                    joined.insert(arke_core::tree::join(Some(rel), name), time);
                }
            }
        }
        result
    }
}

/// Called only for confirmed successful operations or paired watcher records.
pub(crate) fn remember_renames(pairs: &[(PathBuf, PathBuf)], cx: &mut App) {
    let Some((period, _)) =
        SettingsStore::try_global(cx).and_then(|store| store.read(cx).settings.recent_options())
    else {
        return;
    };
    if !pairs.is_empty() {
        cx.default_global::<History>()
            .record(pairs, SystemTime::now(), period);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(from: &str, to: &str) -> (PathBuf, PathBuf) {
        (Path::new("folder").join(from), Path::new("folder").join(to))
    }

    #[test]
    fn duplicate_reports_do_not_extend_the_clock_and_undo_gets_its_own_time() {
        let mut h = History::default();
        let period = Duration::from_secs(60);
        let start = SystemTime::UNIX_EPOCH + period;
        let later = start + Duration::from_secs(5);
        let key = arke_core::path::key(Path::new("folder"));
        let pairs = [pair("x", "X"), pair("docs", "notes"), pair("same", "same")];
        h.record(&pairs, start, period);
        h.record(&pairs, later, period);
        assert_eq!(h.order.len(), 2);
        assert_eq!(h.folders[key.as_str()]["X"], start);
        assert_eq!(h.folders[key.as_str()]["notes"], start);
        h.record(&[pair("X", "x")], later, period);
        assert!(!h.folders[key.as_str()].contains_key("X"));
        h.trim(start + period, period);
        assert_eq!(h.folders[key.as_str()].len(), 1);
        assert_eq!(h.folders[key.as_str()]["x"], later);
        h.trim(later + period, period);
        assert!(h.folders.is_empty() && h.order.is_empty());
        assert_eq!(h.bytes, 0);
    }

    #[test]
    fn shared_batch_times_keep_both_destinations_of_a_swap() {
        let mut h = History::default();
        let key = arke_core::path::key(Path::new("folder"));
        h.record(
            &[pair("a", "b"), pair("b", "a")],
            SystemTime::UNIX_EPOCH,
            Duration::from_secs(60),
        );
        assert_eq!(h.folders[key.as_str()].len(), 2);
    }

    #[test]
    fn old_queue_entries_do_not_remove_a_reused_name_and_history_is_bounded() {
        let mut h = History::default();
        let period = Duration::from_secs(120);
        let start = SystemTime::UNIX_EPOCH;
        let later = start + Duration::from_secs(1);
        let key = arke_core::path::key(Path::new("folder"));
        h.record(&[pair("a", "b")], start, period);
        h.remove(&key, "b", None);
        h.record(&[pair("c", "b")], later, period);
        h.trim(start + period, period);
        assert_eq!(h.folders[key.as_str()]["b"], later);
        for ix in 0..=MAX_NAMES {
            h.record(&[pair("old", &ix.to_string())], start + period, period);
        }
        assert_eq!(h.order.len(), MAX_NAMES);
        assert_eq!(h.folders[key.as_str()].len(), MAX_NAMES);
        assert!(!h.folders[key.as_str()].contains_key("0"));
        assert!(h.bytes <= MAX_BYTES);
    }
}
