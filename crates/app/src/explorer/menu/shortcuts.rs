// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Resolve a menu chord against the live tree, never against an editor sample.
//! Only the binding survives an asynchronous read. Every reply starts at the
//! root again, since even unrelated rows can move when an extension answers.

use std::time::{Duration, Instant};

use gpui::{App, Context, SharedString, Task, Window};

use super::{ContextMenu, MenuCommand, MenuEntry, MenuItem, bindings};
use crate::explorer::Explorer;
use crate::settings::{MenuShortcut, Settings, SettingsStore};

const WAIT: Duration = Duration::from_secs(5);

pub(super) struct Pending {
    id: String,
    binding: MenuShortcut,
    started: Instant,
    _timer: Task<()>,
}

enum Hit {
    Run(MenuCommand),
    Open(Vec<usize>),
    Fill(Vec<usize>),
    Apps,
}

impl ContextMenu {
    fn item_binding(&self, item: &MenuItem, s: &Settings) -> Option<String> {
        let Some(pin) = item.pin.as_deref() else {
            return bindings::item_id(item);
        };
        if !matches!(item.command, MenuCommand::Shell(_) | MenuCommand::ShellPart { .. }) {
            return None;
        }
        let verb = item.verb.as_deref()?;
        let live = self.live.lookup(pin, Some(verb))?;
        let pinned = format!("pin:{pin}");
        if s.menu_shortcuts.contains_key(&pinned) && s.menu_pinned.iter().any(|k| k == pin)
            && s.menu_pin_verbs.get(pin).is_some_and(|v| v.eq_ignore_ascii_case(verb))
        {
            return Some(pinned);
        }
        Some(live.to_owned())
    }

    fn row_binding(&self, row: &MenuEntry, s: &Settings) -> Option<String> {
        match row {
            MenuEntry::Item(item) => self.item_binding(item, s),
            MenuEntry::Submenu { pin: Some(pin), .. } => {
                let live = self.live.lookup(pin, None)?;
                let pinned = format!("pin:{pin}");
                if s.menu_shortcuts.contains_key(&pinned) && s.menu_pinned.contains(pin) {
                    return Some(pinned);
                }
                Some(live.to_owned())
            }
            MenuEntry::Submenu { access_name, .. } => bindings::submenu_id(*access_name, None),
            _ => None,
        }
    }

    pub(super) fn chord_label(&self, row: &MenuEntry, cx: &App) -> Option<SharedString> {
        let s = &SettingsStore::try_global(cx)?.read(cx).settings;
        if s.menu_shortcuts.is_empty() {
            return None;
        }
        let id = self.row_binding(row, s)?;
        let binding = s.menu_shortcuts.get(&id)?;
        Some(crate::commands::display(&binding.chord, cx).into())
    }

    pub(super) fn action_chord(&self, item: &MenuItem, cx: &App) -> Option<SharedString> {
        let s = &SettingsStore::try_global(cx)?.read(cx).settings;
        if s.menu_shortcuts.is_empty() {
            return None;
        }
        let binding = s.menu_shortcuts.get(&self.item_binding(item, s)?)?;
        Some(crate::commands::display(&binding.chord, cx).into())
    }

    fn collect_hits(
        &self,
        rows: &[MenuEntry],
        path: &mut Vec<usize>,
        s: &Settings,
        id: &str,
        binding: &MenuShortcut,
        hits: &mut Vec<Hit>,
    ) {
        for (ix, entry) in rows.iter().enumerate() {
            let items = match entry {
                MenuEntry::Item(item) => std::slice::from_ref(item),
                MenuEntry::Actions(items) => items.as_slice(),
                MenuEntry::Submenu { enabled: true, children, lazy, pin, .. } => {
                    path.push(ix);
                    let name = self.row_binding(entry, s);
                    if name.as_deref() == Some(id) {
                        hits.push(Hit::Open(path.clone()));
                    } else if lazy.is_some() {
                        if let Some(parent) = pin.as_deref().and_then(|p| self.live.lookup(p, None))
                            && binding.parents.iter().any(|p| p == parent)
                        {
                            hits.push(Hit::Fill(path.clone()));
                        }
                    } else {
                        let loading = matches!(children.first(), Some(MenuEntry::Item(i))
                            if !i.enabled && i.command == MenuCommand::MoreOptions);
                        if id.starts_with("app:") && name.as_deref() == Some("choose_app") && loading {
                            hits.push(Hit::Apps);
                        }
                        self.collect_hits(children, path, s, id, binding, hits);
                    }
                    path.pop();
                    continue;
                }
                _ => continue,
            };
            for item in items {
                if !item.enabled || self.item_binding(item, s).as_deref() != Some(id) {
                    continue;
                }
                // A pinned copy and its original are one real Windows command.
                if item.pin.is_some() && hits.iter().any(|h| matches!(h, Hit::Run(c) if *c == item.command)) {
                    continue;
                }
                hits.push(Hit::Run(item.command));
            }
        }
    }
}

impl Explorer {
    pub(super) fn press_menu_shortcut(
        &mut self, key: Option<&str>, window: &mut Window, cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        if menu.shortcut.as_ref().is_some_and(|p| Some(p.binding.chord.as_str()) == key) {
            return;
        }
        menu.shortcut = None;
        let Some(key) = key else { return };
        let Some(store) = SettingsStore::try_global(cx) else { return };
        let s = &store.read(cx).settings;
        let Some(id) = bindings::shortcut_id(s, key) else { return };
        let binding = s.menu_shortcuts[id].clone();
        let id = id.to_owned();
        let serial = menu.serial;
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let _ = this.update(cx, |this, _| {
                if let Some(menu) = this.context_menu.open.as_mut().filter(|m| m.serial == serial) {
                    menu.shortcut = None;
                }
            });
        });
        menu.hover_task = None;
        menu.pending = None;
        menu.forget_picked();
        menu.shortcut = Some(Pending { id, binding, started: Instant::now(), _timer: timer });
        self.resolve_menu_shortcut(window, cx);
    }

    pub(super) fn resume_menu_shortcut(&self, cx: &mut Context<Self>) {
        let Some(menu) = self.context_menu.open.as_ref().filter(|m| m.shortcut.is_some()) else {
            return;
        };
        let Some(owner) = menu.owner else { return };
        let serial = menu.serial;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |_, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if this.context_menu.open.as_ref().is_some_and(|m| m.serial == serial) {
                        this.resolve_menu_shortcut(window, cx);
                    }
                });
            });
        });
    }

    fn resolve_menu_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        let Some(pending) = menu.shortcut.take() else { return };
        let Some(menu) = self.context_menu.open.as_ref() else { return };
        let id = pending.id.as_str();
        let s = &SettingsStore::global(cx).read(cx).settings;
        if pending.started.elapsed() >= WAIT || !menu.focus.is_focused(window)
            || menu.owner != Some(window.window_handle())
            || menu.opened_in.as_deref() != self.current_path()
            || (!menu.run_by.is_outside() && menu.shell_slot.is_some() && self.menu_targets() != menu.targets)
            || s.menu_shortcuts.get(id) != Some(&pending.binding)
            || bindings::shortcut_id(s, &pending.binding.chord) != Some(id)
        {
            return;
        }
        let shell = menu.shell_slot.is_some() && (bindings::catalog::in_scope(menu, id)
            || id.strip_prefix("pin:").is_some_and(|pin| s.menu_pinned.iter().any(|p| p == pin)));
        let mut hits = Vec::new();
        menu.collect_hits(&menu.entries, &mut Vec::new(), s, id, &pending.binding, &mut hits);
        // An explicitly added program is already present, even before Windows answers.
        if hits.iter().any(|h| matches!(h, Hit::Run(MenuCommand::OpenWith(_)))) {
            hits.retain(|h| !matches!(h, Hit::Apps));
        }
        let wait_types = menu.new_list.is_some() && (id.starts_with("new:") || id == "new_shortcut")
            && super::new_types::reading(cx);
        if hits.is_empty() && shell && menu.shell_session.is_none() && menu.whole_request.is_none() {
            let Some(mut menu) = self.context_menu.open.take() else { return };
            if menu.shell_request.is_none() {
                self.request_shell_menu(&mut menu);
                if let Some(request) = menu.shell_request {
                    self.request_menu_parts(&mut menu, request, cx);
                }
            }
            if menu.shell_request.is_some() {
                menu.shortcut = Some(pending);
            }
            self.context_menu.open = Some(menu);
            cx.notify();
            return;
        }
        let Some(menu) = self.context_menu.open.as_mut() else { return };
        if wait_types {
            menu.shortcut = Some(pending);
            return;
        }
        match hits.as_slice() {
            [Hit::Run(command)] => {
                if let MenuCommand::OpenWith(ix) = command {
                    let apps = super::open_with_list(s);
                    let Some(exe) = apps.get(*ix).and_then(|app| app.exe.to_str()) else { return };
                    if bindings::catalog::app_id(exe) != id {
                        return;
                    }
                }
                self.run_menu_command(*command, window, cx);
            }
            [Hit::Open(path)] => {
                let Some((&ix, parent)) = path.split_last() else { return };
                menu.open = parent.to_vec();
                menu.highlighted = Some(ix);
                for (level, &at) in path.iter().enumerate() {
                    menu.scroll_row_into_view(level, at);
                }
                self.enter_submenu(cx);
            }
            [Hit::Fill(path)] => {
                let Some((&ix, parent)) = path.split_last() else { return };
                menu.shortcut = Some(pending);
                self.fill_lazy_at(parent, ix);
            }
            [Hit::Apps] => {
                menu.shortcut = Some(pending);
                self.request_type_apps();
            }
            // No real match, or ambiguous in this popup.
            _ => {}
        }
    }
}
