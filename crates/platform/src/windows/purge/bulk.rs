//! Independent top-level files. One pool per active group, never nested inside a tree walk.
use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use parking_lot::{Condvar, Mutex};

use super::{PARALLEL_MIN, Patience, account, native, remove_writable, stopped, walk, workers};
use crate::types::OpProgress;

// Share the helper budget across simultaneous tasks. The caller can always make progress,
// even if all other tasks are paused. No locks are held while waiting for the filesystem.
static HELPERS: AtomicUsize = AtomicUsize::new(0);

pub(super) struct Slot(bool);
impl Drop for Slot {
    fn drop(&mut self) {
        if self.0 {
            HELPERS.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

pub(super) fn helper(progress: &OpProgress) -> Option<Slot> {
    if !progress.optimize_delete.load(Ordering::Relaxed) {
        return Some(Slot(false));
    }
    HELPERS
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < workers() - 1).then_some(n + 1)
        })
        .ok()
        .map(|_| Slot(true))
}

/// A missing result belongs to the ordinary walker, or was never started after cancellation.
pub(super) type Results =
    std::collections::BTreeMap<usize, io::Result<Option<crate::types::ItemFailure>>>;

pub(super) fn run<'a>(
    paths: impl ExactSizeIterator<Item = &'a Path>,
    progress: &OpProgress,
    patience: &Patience,
    pace: &walk::Pace,
    bin: bool,
) -> Results {
    let mut done = Results::new();
    if !progress.optimize_delete.load(Ordering::Relaxed) || paths.len() < PARALLEL_MIN {
        return done;
    }
    let began = Instant::now();
    let mut parents = HashMap::new();
    let mut groups: Vec<(&Path, Vec<(usize, &Path)>)> = Vec::new();
    for (ix, path) in paths.enumerate() {
        if ix % PARALLEL_MIN == 0 && stopped(progress) {
            return done;
        }
        let Some(parent) = path.parent() else {
            continue;
        };
        let index = *parents.entry(parent).or_insert_with(|| {
            groups.push((parent, Vec::new()));
            groups.len() - 1
        });
        groups[index].1.push((ix, path));
    }
    for (dir, group) in groups {
        if stopped(progress) {
            break;
        }
        if group.len() < PARALLEL_MIN {
            continue;
        }
        let Some(parent) = native::Parent::open(&arke_core::path::verbatim(dir)) else {
            continue;
        };
        let mut files = Vec::with_capacity(group.len());
        for (ix, path) in group {
            if stopped(progress) {
                break;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            let full = arke_core::path::verbatim(path);
            let Ok(meta) = fs::symlink_metadata(&full) else {
                continue;
            };
            if meta.is_file() && native::plain(meta.file_attributes()) {
                files.push((ix, name, full, meta.permissions().readonly()));
            }
        }
        if files.len() < PARALLEL_MIN || stopped(progress) {
            continue;
        }
        let next = Mutex::new(0usize);
        let ready = Condvar::new();
        let results = Mutex::new(Vec::with_capacity(files.len()));
        // Wake the parked workers even if the caller unwinds before the last chunk.
        struct Wake<'a>(&'a Mutex<usize>, &'a Condvar);
        impl Drop for Wake<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    *self.0.lock() = usize::MAX;
                    self.1.notify_all();
                }
            }
        }
        let work = |worker: usize| {
            let _wake = Wake(&next, &ready);
            let _background = walk::Background::begin();
            let mut scratch = Vec::new();
            loop {
                let start = {
                    let mut cursor = next.lock();
                    while *cursor < files.len() && worker >= pace.limit() {
                        ready.wait(&mut cursor);
                    }
                    if *cursor >= files.len() {
                        return;
                    }
                    let start = *cursor;
                    *cursor += walk::CHUNK;
                    start
                };
                let mut chunk = Vec::with_capacity(walk::CHUNK);
                for (ix, name, full, readonly) in files.iter().skip(start).take(walk::CHUNK) {
                    if stopped(progress) {
                        *next.lock() = files.len();
                        break;
                    }
                    let begin = Instant::now();
                    let result = patience.run(|| {
                        parent.remove(name, &mut scratch, progress, || {
                            remove_writable(full, *readonly, |p| fs::remove_file(p))
                        })
                    });
                    if result.is_ok() {
                        pace.sample(begin.elapsed());
                    }
                    let outcome = match account(result, progress) {
                        Some(e) => Err(e),
                        None if bin => Ok(super::finish_record(full, patience)),
                        None => Ok(None),
                    };
                    chunk.push((*ix, outcome));
                }
                results.lock().extend(chunk);
                // Synchronize with the check under the cursor lock before waking helpers.
                let _guard = next.lock();
                ready.notify_all();
            }
        };
        std::thread::scope(|scope| {
            for worker in 1..workers() {
                let Some(slot) = helper(progress) else { break };
                let run = &work;
                scope.spawn(move || {
                    let _slot = slot;
                    run(worker);
                });
            }
            work(0);
        });
        done.extend(results.into_inner());
    }
    progress
        .batch_micros
        .fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    done
}
