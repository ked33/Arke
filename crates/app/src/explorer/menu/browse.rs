//! The directory chain opened from a single folder's context menu.
//!
//! One immutable snapshot per level. A row belongs to exactly one (menu, level, snapshot).
//! Changing the directory or retrying allocates a fresh level, even for the same path.

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use arke_core::{DirService, Entry, IoEvent, ListOptions};
use gpui::{Bounds, Context, Pixels, Task, UniformListScrollHandle};

use super::{ContextMenu, MenuCommand, MenuEntry};
use crate::explorer::{Explorer, spawn_thread};
use crate::popup;

mod input;
mod panel;
mod target;

pub(in crate::explorer) use target::Rename;

type Entries = Arc<Vec<Entry>>;
type Screen = (i32, i32);

const CACHE_DIRS: usize = 8;
const CACHE_ITEMS: usize = 20_000;
const TIMEOUT: Duration = Duration::from_secs(15);

/// Kept by the pane across menu closes. Cancelling a UI task can't interrupt a blocked
/// network read. Its slot is returned by the last worker holding the service sink.
pub(super) struct Slots {
    give: flume::Sender<()>,
    take: flume::Receiver<()>,
}

impl Default for Slots {
    fn default() -> Self {
        let (give, take) = flume::bounded(2);
        for _ in 0..2 {
            let _ = give.try_send(());
        }
        Self { give, take }
    }
}

struct Permit(flume::Sender<()>);

impl Drop for Permit {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

#[derive(Default)]
pub(super) struct Browser {
    levels: Vec<Level>,
    recent: VecDeque<(PathBuf, Entries)>,
    next: u64,
    options: Option<ListOptions>,
    opening: bool,
    mounted_on: std::rc::Weak<popup::PopupState>,
    pub(super) trigger: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(super) pointer: Option<Screen>,
    pub(super) crossing: Option<(usize, usize)>,
    resting: Option<Screen>,
    pub(super) hover: Option<(u64, usize)>,
}

struct Level {
    id: u64,
    path: PathBuf,
    from: Option<usize>,
    state: Contents,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    last_offset: Rc<Cell<Pixels>>,
    drag: crate::scrollbar::ScrollbarDrag,
    anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
    popup: Option<Rc<popup::PopupState>>,
    retired: bool,
}

enum Contents {
    Reading { _read: Task<()>, _timeout: Task<()> },
    Ready(Entries),
    Failed(String),
}

impl Level {
    fn entries(&self) -> Option<&Entries> {
        match &self.state {
            Contents::Ready(entries) => Some(entries),
            _ => None,
        }
    }

    fn item(&self, index: usize) -> Option<(PathBuf, Entry)> {
        let entry = self.entries()?.get(index)?;
        // A malformed listing must never turn a child command into one on another folder.
        let name = Path::new(&*entry.name);
        if name.file_name()? != name.as_os_str() {
            return None;
        }
        let path = arke_core::site::canonical(self.path.join(name));
        Some((path, entry.clone()))
    }
}

impl Browser {
    pub(super) fn active(&self) -> bool {
        !self.levels.is_empty()
    }

    pub(super) fn opens_left(&self) -> bool {
        self.levels.first().and_then(|l| l.popup.as_ref()).is_some_and(|p| p.opens_left())
    }

    pub(super) fn reset_pointer(&mut self) {
        self.resting = self.pointer;
        self.hover = None;
        self.crossing = None;
    }

    fn truncate(&mut self, depth: usize) {
        self.reset_pointer();
        while self.levels.len() > depth {
            let Some(level) = self.levels.pop() else { break };
            if let Contents::Ready(entries) = level.state
                && entries.len() <= CACHE_ITEMS
            {
                self.recent.retain(|(p, _)| *p != level.path);
                self.recent.push_back((level.path, entries));
                while self.recent.len() > CACHE_DIRS
                    || self.recent.iter().map(|(_, e)| e.len()).sum::<usize>() > CACHE_ITEMS
                {
                    self.recent.pop_front();
                }
            }
        }
        // Older windows can be retired on the way down. Recreate them only on return,
        // with the same snapshot, highlight, scroll offset and logical parent anchor.
        if let Some(last) = self.levels.last_mut()
            && last.retired
        {
            last.retired = false;
            last.popup = None;
        }
    }
}

impl ContextMenu {
    fn with_serial_mut(&mut self, serial: u64) -> Option<&mut Self> {
        if self.serial == serial {
            Some(self)
        } else {
            self.parent_menu.as_deref_mut().filter(|m| m.serial == serial)
        }
    }

    /// Refind the actual command. Shell replies may have inserted rows before it.
    pub(super) fn expand_at(&self, depth: usize) -> Option<(usize, Option<usize>)> {
        self.level(depth).iter().enumerate().find_map(|(row, entry)| match entry {
            MenuEntry::Item(item) if item.command == MenuCommand::ExpandFolder => Some((row, None)),
            MenuEntry::Actions(items) => items.iter()
                .position(|item| item.command == MenuCommand::ExpandFolder)
                .map(|button| (row, Some(button))),
            _ => None,
        })
    }

    pub(super) fn stop_browsing(&mut self) {
        self.hover_task = None;
        self.browse.truncate(0);
    }
}

impl Explorer {
    pub(in crate::explorer::menu) fn expand_folder(
        &mut self,
        depth: usize,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        let [(path, true)] = menu.targets.as_slice() else { return };
        let path = path.clone();
        let depth = if menu.expand_at(depth).is_some() {
            depth
        } else if keyboard && menu.find_expand() {
            menu.open.len()
        } else {
            return;
        };
        let Some((row, button)) = menu.expand_at(depth) else { return };
        menu.open.truncate(depth);
        if keyboard {
            for (level, &ix) in menu.open.iter().enumerate() {
                menu.scroll_row_into_view(level, ix);
            }
            menu.highlight_by_key(row);
        } else {
            menu.highlighted = Some(row);
        }
        menu.action = button.unwrap_or(0);
        menu.keyboard = keyboard;
        menu.hover_task = None;
        menu.shortcut = None;
        menu.pending = None;
        menu.forget_picked();
        if !menu.browse.active() {
            self.push_folder(path, None, false, keyboard, cx);
        } else {
            cx.notify();
        }
    }

    fn push_folder(
        &mut self,
        path: PathBuf,
        from: Option<usize>,
        link: bool,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        let opts = ListOptions { watch: false, ..self.tree_list_options() };
        let snapshot = self.model.iter().chain(self.expanded_listings().map(|(_, m)| m))
            .find(|m| m.path == path && m.complete && m.sorted_by == opts.sort)
            .map(|m| Arc::clone(&m.entries));
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        let serial = menu.serial;
        menu.hover_task = None;
        let browser = &mut menu.browse;
        browser.reset_pointer();
        if browser.options != Some(opts) {
            browser.options = Some(opts);
            browser.recent.clear();
        }
        browser.next += 1;
        let id = browser.next;
        let cached = browser.recent.iter().position(|(p, _)| *p == path)
            .and_then(|at| browser.recent.remove(at)).map(|(_, entries)| entries);
        let ancestors = link.then(|| browser.levels.iter().map(|l| l.path.clone()).collect::<Vec<_>>());
        let snapshot = snapshot.or(cached);
        let state = if let Some(entries) = snapshot.filter(|_| !link) {
            Contents::Ready(entries)
        } else {
            let fs = Arc::clone(&self.services.fs);
            let probe = self.services.shell.net_probe();
            let slots = &self.context_menu.browse_slots;
            let (give, take) = (slots.give.clone(), slots.take.clone());
            let folder = path.clone();
            let read = cx.spawn(async move |this, cx| {
                if take.recv_async().await.is_err() { return }
                let mut permit = Permit(give);
                if let Some(ancestors) = ancestors {
                    let (send, checked) = flume::bounded(1);
                    let (fs, path) = (Arc::clone(&fs), folder.clone());
                    spawn_thread("menu-link", move || {
                        let cycle = repeats(&*fs, &path, &ancestors);
                        let _ = send.send((cycle, permit));
                    });
                    let Ok((cycle, returned)) = checked.recv_async().await else { return };
                    if cycle {
                        let _ = this.update(cx, |view, cx| {
                            view.folder_answer(serial, id, Err(t!("menu.folder_cycle").into_owned()), keyboard, cx);
                        });
                        return;
                    }
                    permit = returned;
                }
                let (send, events) = flume::bounded(1);
                let mut service = DirService::new(fs, Arc::new(move |event| {
                    let _held = &permit;
                    if !matches!(event, IoEvent::Listing { complete: false, .. } | IoEvent::Listing { cached: true, .. }) {
                        let _ = send.try_send(event);
                    }
                }));
                if let Some(probe) = probe {
                    service = service.with_probe(probe);
                }
                let request = service.navigate(folder.clone(), opts);
                let result = match events.recv_async().await {
                    Ok(IoEvent::Listing { path, generation, entries, sorted_by, .. })
                        if path == folder && generation == request && sorted_by == opts.sort => Ok(entries),
                    Ok(IoEvent::ListFailed { error, .. }) => Err(error),
                    _ => Err(t!("menu.folder_unavailable").into_owned()),
                };
                drop(service);
                let _ = this.update(cx, |view, cx| view.folder_answer(serial, id, result, keyboard, cx));
            });
            let timeout = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TIMEOUT).await;
                let _ = this.update(cx, |view, cx| {
                    view.folder_answer(serial, id, Err(t!("menu.folder_timeout").into_owned()), keyboard, cx);
                });
            });
            Contents::Reading { _read: read, _timeout: timeout }
        };
        let selected = (keyboard && matches!(&state, Contents::Ready(e) if !e.is_empty())).then_some(0);
        browser.levels.push(Level {
            id, path, from, state, selected,
            scroll: UniformListScrollHandle::new(),
            last_offset: Rc::default(),
            drag: Rc::default(),
            anchor: Rc::default(),
            popup: None,
            retired: false,
        });
        cx.notify();
    }

    fn folder_answer(
        &mut self,
        serial: u64,
        id: u64,
        result: Result<Entries, String>,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = self.context_menu.open.as_mut() else { return };
        // A right click on an ancestor can freeze the chain while its last read is pending.
        let Some(menu) = active.with_serial_mut(serial) else { return };
        let Some(level) = menu.browse.levels.last_mut().filter(|l| {
            l.id == id && matches!(l.state, Contents::Reading { .. })
        }) else { return };
        level.selected = (keyboard && result.as_ref().is_ok_and(|entries| !entries.is_empty())).then_some(0);
        level.state = match result {
            Ok(entries) => Contents::Ready(entries),
            Err(error) => Contents::Failed(error),
        };
        menu.browse.reset_pointer();
        menu.group.refresh(cx);
        cx.notify();
    }
}

/// Only on a worker, and only when crossing a link. Resolve junctions through ancestors
/// too. Device and archive paths must never be passed to the native file system.
fn repeats(fs: &dyn arke_core::Fs, path: &Path, ancestors: &[PathBuf]) -> bool {
    let real = |p: &Path| {
        if !arke_core::site::off_disk(p)
            && let Ok(resolved) = std::fs::canonicalize(p)
        {
            return arke_core::path::key(&arke_core::link::strip_verbatim(&resolved));
        }
        arke_core::path::key(p)
    };
    let target = fs.read_link(path).unwrap_or_else(|_| path.to_path_buf());
    let key = real(&target);
    ancestors.iter().any(|p| real(p) == key)
}
