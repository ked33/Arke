//! A child owns a real single-target menu. Its parent stays drawn, with no active
//! listeners or Windows menu session. Cancelling returns to the same directory snapshots.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use arke_core::Entry;
use gpui::{
    AnyElement, AnyWindowHandle, Context, Entity, Focusable, MouseDownEvent, Subscription,
    Window, div, prelude::*,
};

use super::{ContextMenu, Explorer, MenuCommand, MenuEntry, Screen, popup};
use crate::text_input::{RenameEnd, TextInput, rename_box};
use crate::theme;

pub(in crate::explorer) struct Rename {
    input: Entity<TextInput>,
    error: Option<String>,
    _subscriptions: [Subscription; 2],
}

impl ContextMenu {
    pub(in crate::explorer::menu) fn window_routed(&self) -> bool {
        self.parent_menu.as_deref().unwrap_or(self).run_by.is_outside()
    }

    /// Find the configured location again after the pinned Shell rows are rebuilt.
    pub(in crate::explorer::menu) fn find_expand(&mut self) -> bool {
        let old = std::mem::take(&mut self.open);
        if self.find_expand_in_level() {
            return true;
        }
        self.open = old;
        false
    }

    fn find_expand_in_level(&mut self) -> bool {
        if let Some((row, button)) = self.expand_at(self.open.len()) {
            self.highlighted = Some(row);
            self.action = button.unwrap_or(0);
            return true;
        }
        let depth = self.open.len();
        for ix in 0..self.level(depth).len() {
            if matches!(self.level(depth)[ix], MenuEntry::Submenu { .. }) {
                self.open.push(ix);
                if self.find_expand_in_level() { return true }
                self.open.pop();
            }
        }
        false
    }
}

impl Explorer {
    pub(super) fn show_child_menu(
        &mut self, path: PathBuf, entry: Entry, depth: usize, at: Screen, extended: bool,
        window: &mut Window, cx: &mut Context<Self>,
    ) {
        self.release_shell_menu();
        let Some(mut parent) = self.context_menu.open.take() else { return };
        parent.watch.clear();
        parent.hover_task = None;
        parent.shortcut = None;
        parent.pending = None;
        parent.forget_picked();
        parent.browse.reset_pointer();
        let position = popup::from_screen(window, at);
        let mut menu = self.menu_for_targets(position, extended, vec![(path, entry.is_dir_like())],
            Some(&entry), Instant::now(), cx);
        menu.group = parent.group.clone();
        menu.back = parent.back.clone();
        menu.child_level = depth;
        menu.parent_menu = Some(Box::new(parent));
        window.focus(&menu.focus, cx);
        self.show_menu(menu, window, cx);
        if let Some(menu) = &mut self.context_menu.open {
            menu.at = at;
            menu.group.refresh(cx);
        }
    }

    pub(in crate::explorer::menu) fn resume_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.context_menu.open.as_ref().is_none_or(|m| m.parent_menu.is_none()) { return false }
        self.release_shell_menu();
        let Some(mut parent) = self.context_menu.open.take().and_then(|m| m.parent_menu) else { return false };
        // The Windows host invalidates all older sessions. Start with Arke's original
        // rows to avoid retaining even a single stale shell command or pin.
        if let Some(entries) = parent.before_shell.take() {
            let mut fresh = ContextMenu::new(parent.position, entries, parent.focus.clone(), parent.targets.clone(), None);
            fresh.extended = parent.extended;
            fresh.run_by = parent.run_by.clone();
            fresh.covers = std::mem::take(&mut parent.covers);
            fresh.back = parent.back.take();
            fresh.tags = std::mem::take(&mut parent.tags);
            fresh.cues = parent.cues;
            fresh.keyboard = parent.keyboard;
            fresh.pointer_moved = true;
            fresh.serial = parent.serial;
            self.add_windows_menu(&mut fresh, cx);
            fresh.popups = std::mem::take(&mut parent.popups);
            fresh.group = parent.group.clone();
            fresh.geometry = parent.geometry.clone();
            fresh.scrolls = std::mem::take(&mut parent.scrolls);
            if fresh.find_expand() {
                fresh.browse = std::mem::take(&mut parent.browse);
            }
            *parent = fresh;
        }
        window.focus(&parent.focus, cx);
        parent.group.refresh(cx);
        self.show_menu(*parent, window, cx);
        self.ensure_shell_menu();
        true
    }

    pub(in crate::explorer::menu) fn resume_layer(
        owner: Option<AnyWindowHandle>, serial: u64, cx: &Context<Self>,
    ) -> AnyElement {
        div().id("frozen-menu").absolute().top_0().left_0().size_full().occlude()
            .on_any_mouse_down(popup::listener_in(owner, cx, move |view, _: &MouseDownEvent, window, cx| {
                if view.context_menu.open.as_ref().and_then(|m| m.parent_menu.as_deref()).is_some_and(|p| p.serial == serial) {
                    view.resume_folder(window, cx);
                }
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    /// These commands normally read the active pane, its selection or its working directory.
    /// Only the explicit child target and its immutable parent listing are valid here.
    pub(in crate::explorer::menu) fn run_child_command(
        &mut self, menu: &ContextMenu, command: MenuCommand, window: &mut Window, cx: &mut Context<Self>,
    ) -> bool {
        use MenuCommand as C;
        let Some(parent) = menu.parent_menu.as_deref() else { return false };
        let [(path, folder)] = menu.targets.as_slice() else { return true };
        let Some(level) = parent.browse.levels.get(menu.child_level) else { return true };
        let dir = &level.path;
        match command {
            // Folders use the regular Open command and its tab reuse policy. Files here
            // are outside the pane's listing and have no view order to pass to the shell.
            C::Open if !*folder => self.open_file_elsewhere(path.clone(), cx),
            C::Copy => self.put_paths_on_clipboard(vec![path.clone()], cx),
            C::Cut => self.cut_folder(path.clone(), cx),
            C::Rename => self.rename_child(path.clone(), window, cx),
            C::Delete | C::DeleteForever => {
                self.delete_dropped(vec![path.clone()], command == C::Delete, window, cx);
            }
            C::CopyToPeer | C::MoveToPeer => {
                if let Some(dest) = self.pane.peer.clone() {
                    self.transfer_paths(vec![path.clone()], dest, command == C::MoveToPeer, cx);
                }
            }
            C::MoveToNewFolder => {
                if let Some(entries) = level.entries() {
                    let entries = Arc::clone(entries);
                    let (dir, path) = (dir.clone(), path.clone());
                    let existing = cx.background_executor().spawn(async move {
                        entries.iter().map(|e| e.name.to_lowercase()).collect()
                    });
                    cx.spawn(async move |this, cx| {
                        let names = existing.await;
                        let _ = this.update(cx, |view, cx| {
                            view.move_paths_into_new_folder(dir, vec![path], names, cx);
                        });
                    }).detach();
                }
            }
            C::Compress => self.compress_beside(&menu.targets, dir, cx),
            C::ExtractHere | C::ExtractToFolder => {
                self.extract_beside(path.clone(), command == C::ExtractHere, dir.clone(), cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn rename_child(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = arke_core::path::leaf_name(&path) else { return };
        let (input, subscriptions) = rename_box(
            |cx| TextInput::new("", cx), name, window, cx,
            move |view, end, window, cx| {
                let Some(mut edit) = view.context_menu.child_rename.take() else { return };
                if matches!(end, RenameEnd::Enter) {
                    let text = edit.input.read(cx).committed_text();
                    if let Err(problem) = view.rename_folder(&path, &text, cx) {
                        edit.error = Some(problem.to_string());
                        view.context_menu.child_rename = Some(edit);
                        cx.notify();
                        return;
                    }
                }
                if !matches!(end, RenameEnd::Blur) {
                    window.focus(&view.list_focus, cx);
                }
                cx.notify();
            },
        );
        let focus = input.read(cx).focus_handle(cx);
        self.context_menu.child_rename = Some(Rename { input, error: None, _subscriptions: subscriptions });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::explorer) fn render_child_rename(&self) -> Option<AnyElement> {
        let edit = self.context_menu.child_rename.as_ref()?;
        let focus = edit.input.clone();
        Some(div().id("folder-child-rename").absolute().top_0().left_0().size_full()
            .occlude().flex().items_center().justify_center()
            .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                focus.update(cx, |_, cx| cx.emit(crate::text_input::InputEvent::Cancel));
            })
            .child(div().occlude().w(theme::scaled_px(360.)).p(theme::dialog_pad())
                .bg(theme::overlay()).shadow(theme::elev_menu()).rounded(theme::r_12())
                .flex().flex_col().gap(theme::dialog_gap())
                .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                .child(t!("menu.rename").into_owned())
                .child(edit.input.clone())
                .children(edit.error.clone().map(|error| div().text_color(theme::danger()).child(error))))
            .into_any_element())
    }
}
