//! Keyboard and pointer routing. Rows never resolve through the pane's selection.

use std::path::PathBuf;
use std::sync::Arc;

use arke_core::Entry;
use gpui::{Context, ScrollStrategy, Window};

use super::{Browser, Contents, Entries, Explorer, Screen, popup};
use crate::explorer::ExplorerEvent;
use crate::explorer::menu::SUBMENU_DELAY;

#[derive(Clone)]
pub(super) struct Hit {
    pub serial: u64,
    pub level: u64,
    pub entries: Entries,
    pub index: usize,
    pub path: PathBuf,
}

impl Hit {
    fn resolve(&self, view: &Explorer) -> Option<(usize, Entry)> {
        let menu = view.context_menu.open.as_ref().filter(|m| m.serial == self.serial)?;
        let (depth, level) = menu.browse.levels.iter().enumerate()
            .find(|(_, l)| l.id == self.level && !l.retired)?;
        if !Arc::ptr_eq(level.entries()?, &self.entries) { return None }
        let (path, entry) = level.item(self.index)?;
        (path == self.path).then_some((depth, entry))
    }
}

impl Browser {
    fn moved(&mut self, position: Screen) -> bool {
        self.pointer = Some(position);
        if self.resting.is_some_and(|(x, y)| position.0.abs_diff(x) <= 2 && position.1.abs_diff(y) <= 2) {
            return false;
        }
        self.resting = None;
        true
    }

    fn approaching(&self, depth: usize, point: Screen) -> bool {
        let Some(origin) = self.pointer else { return false };
        let Some(panel) = self.levels.get(depth).and_then(|l| l.popup.as_ref()) else { return false };
        let Some(bounds) = panel.drawn_on_screen() else { return false };
        toward(origin, point, bounds, panel.opens_left())
    }
}

/// Keep a diagonal path from a row to either corner of the child's near edge.
fn toward(from: Screen, to: Screen, rect: popup::ScreenRect, left: bool) -> bool {
    let edge = if left { rect.right } else { rect.left };
    let dx = f64::from(to.0 - from.0);
    let span = f64::from(edge - from.0);
    if dx * span <= 0. || dx.abs() > span.abs() { return false }
    let y = f64::from(from.1) + f64::from(to.1 - from.1) * span / dx;
    y >= f64::from(rect.top - 6) && y <= f64::from(rect.bottom + 6)
}

impl Explorer {
    pub(in crate::explorer::menu) fn over_trigger(
        &mut self, serial: u64, depth: usize, screen: Screen, cx: &mut Context<Self>,
    ) {
        if self.context_menu.open.as_ref().is_none_or(|m| m.serial != serial)
            || !self.pointer_has_moved(screen)
        {
            return;
        }
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        if !menu.browse.moved(screen) { return }
        menu.browse.crossing = None;
        if menu.browse.active() {
            menu.hover_task = None;
            menu.browse.hover = None;
            return;
        }
        let key = (0, depth);
        if menu.browse.hover == Some(key) { return }
        menu.browse.hover = Some(key);
        menu.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SUBMENU_DELAY).await;
            let _ = this.update(cx, |view, cx| {
                if view.context_menu.open.as_ref().is_some_and(|m| m.serial == serial && m.browse.hover == Some(key)) {
                    view.expand_folder(depth, false, cx);
                }
            });
        }));
    }

    pub(in crate::explorer::menu) fn leave_browse_row(&mut self, serial: u64, id: u64, ix: usize) {
        if let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.serial == serial)
            && menu.browse.hover == Some((id, ix))
        {
            menu.hover_task = None;
            menu.browse.hover = None;
        }
    }

    /// Allow extra time to reach a panel diagonally, but still switch if the pointer stops.
    pub(in crate::explorer::menu) fn cross_trigger(
        &mut self,
        serial: u64,
        level: usize,
        ix: usize,
        submenu: bool,
        screen: Screen,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.serial == serial) else { return };
        let mut delay = SUBMENU_DELAY;
        if menu.browse.active() {
            if menu.browse.approaching(0, screen) {
                delay *= 2;
            }
            if !menu.browse.moved(screen) || menu.browse.crossing == Some((level, ix)) { return }
            menu.browse.crossing = Some((level, ix));
        }
        if self.pointer_has_moved(screen) {
            self.hover_row(level, ix, submenu, delay, cx);
        }
    }

    pub(super) fn hover_folder_item(&mut self, hit: &Hit, screen: Screen, cx: &mut Context<Self>) {
        let Some((depth, entry)) = hit.resolve(self) else { return };
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        let key = (hit.level, hit.index);
        let browser = &mut menu.browse;
        let approaching = browser.approaching(depth + 1, screen);
        if !browser.moved(screen) { return }
        browser.crossing = None;
        if browser.hover == Some(key) { return }
        menu.hover_task = None;
        browser.hover = None;
        if browser.levels.get(depth + 1).is_some_and(|l| l.from == Some(hit.index)) {
            return;
        }
        browser.hover = Some(key);
        if browser.levels.len() == depth + 1 {
            browser.levels[depth].selected = Some(hit.index);
            cx.notify();
            if !entry.is_dir_like() { return }
        }
        let hit = hit.clone();
        let delay = if approaching { SUBMENU_DELAY * 2 } else { SUBMENU_DELAY };
        menu.hover_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |view, cx| {
                if view.context_menu.open.as_ref().is_some_and(|m| m.browse.hover == Some(key)) {
                    view.descend(&hit, false, cx);
                }
            });
        }));
    }

    fn descend(&mut self, hit: &Hit, keyboard: bool, cx: &mut Context<Self>) {
        let Some((depth, entry)) = hit.resolve(self) else { return };
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        menu.hover_task = None;
        menu.browse.truncate(depth + 1);
        menu.browse.levels[depth].selected = Some(hit.index);
        if entry.is_dir_like() {
            self.push_folder(hit.path.clone(), Some(hit.index), entry.is_link(), keyboard, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn folder_press(
        &mut self, hit: &Hit, middle: Option<bool>, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let Some((_, entry)) = hit.resolve(self) else { return };
        let folder = entry.is_dir_like();
        if folder && middle == Some(false) {
            if let Some(menu) = self.context_menu.open.as_mut() {
                menu.hover_task = None;
                menu.browse.reset_pointer();
            }
            cx.emit(ExplorerEvent::OpenInNewTab { path: hit.path.clone(), activate: false });
            return;
        }
        self.release_shell_menu();
        if let Some(menu) = self.context_menu.open.take() {
            self.give_back_keys(&menu, window, cx);
        }
        if !folder {
            self.open_file_elsewhere(hit.path.clone(), cx);
        } else if let Some(activate) = middle {
            cx.emit(ExplorerEvent::OpenInNewTab { path: hit.path.clone(), activate });
        } else {
            self.navigate(hit.path.clone(), arke_core::NavKind::New, cx);
        }
        cx.notify();
    }

    pub(super) fn folder_context(
        &mut self, hit: &Hit, at: Screen, extended: bool, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let Some((depth, entry)) = hit.resolve(self) else { return };
        self.show_child_menu(hit.path.clone(), entry, depth, at, extended, window, cx);
    }

    pub(super) fn retry_folder(&mut self, serial: u64, id: u64, cx: &mut Context<Self>) {
        let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.serial == serial) else { return };
        let Some(level) = menu.browse.levels.last().filter(|l| l.id == id && matches!(l.state, Contents::Failed(_))) else { return };
        let (path, from) = (level.path.clone(), level.from);
        menu.browse.levels.pop();
        let link = menu.browse.levels.last().and_then(|l| l.entries()?.get(from?)).is_some_and(Entry::is_link);
        self.push_folder(path, from, link, true, cx);
    }

    pub(in crate::explorer::menu) fn folder_back(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.browse.active()) else { return false };
        menu.hover_task = None;
        menu.browse.truncate(menu.browse.levels.len() - 1);
        if !menu.browse.active() && let Some((row, button)) = menu.expand_at(menu.open.len()) {
            menu.action = button.unwrap_or(0);
            menu.highlight_by_key(row);
        }
        menu.group.refresh(cx);
        cx.notify();
        true
    }

    pub(in crate::explorer::menu) fn folder_move(&mut self, forward: bool, edge: bool, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.browse.active()) else { return false };
        menu.hover_task = None;
        menu.browse.reset_pointer();
        let Some(level) = menu.browse.levels.last_mut() else { return false };
        let count = level.entries().map_or(0, |entries| entries.len());
        if count != 0 {
            let selected = match (edge, forward, level.selected) {
                (true, true, _) | (false, false, None) => count - 1,
                (true, false, _) | (false, true, None) => 0,
                (_, true, Some(ix)) => (ix + 1) % count,
                (_, false, Some(ix)) => (ix + count - 1) % count,
            };
            level.selected = Some(selected);
            level.scroll.scroll_to_item(selected, ScrollStrategy::Nearest);
            menu.group.refresh(cx);
            cx.notify();
        }
        true
    }

    pub(in crate::explorer::menu) fn folder_enter(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.context_menu.open.as_ref() else { return false };
        let Some(level) = menu.browse.levels.last() else { return false };
        if matches!(level.state, Contents::Failed(_)) {
            self.retry_folder(menu.serial, level.id, cx);
            return true;
        }
        let Some(index) = level.selected else {
            return self.folder_move(true, false, cx);
        };
        let Some((path, entry)) = level.item(index) else { return true };
        let Some(entries) = level.entries() else { return true };
        let hit = Hit { serial: menu.serial, level: level.id, entries: Arc::clone(entries), index, path };
        if let Some(window) = window {
            self.folder_press(&hit, None, window, cx);
        } else if entry.is_dir_like() {
            self.descend(&hit, true, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_travel_protects_either_opening_direction() {
        let panel = popup::ScreenRect::new(300, 60, 220, 340);
        assert!(toward((100, 200), (160, 240), panel, false));
        assert!(toward((720, 200), (680, 185), panel, true));
        assert!(!toward((100, 200), (115, 280), panel, false));
        assert!(!toward((720, 200), (760, 185), panel, true));
    }
}
