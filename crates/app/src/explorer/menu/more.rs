//! Hide only verified top-level Shell rows. The source, including the children of
//! hidden submenus, stays available to pins, lazy filling and the next menu.

use super::windows_menu::{entry_pin, no_others};
use super::{ContextMenu, MenuEntry};
use crate::menu_rows::MoreId;
use crate::shell::ShellMenuEntry;

#[derive(Default)]
pub(super) struct Filter {
    /// Fixed prefix of the visible submenu. Windows indices always refer to source.
    pub(super) local: usize,
    rules: Vec<(String, MoreId)>,
    hidden: Vec<usize>,
    pub(super) send_to_pending: bool,
    pub(super) send_to: Option<String>,
    unique_lazy: Vec<String>,
    ambiguous: bool,
    warned: bool,
}

impl Filter {
    /// Keep the evidence before twin submenus are merged and lazy rows filled.
    /// The dedicated Send To list can arrive either before or after the whole menu.
    pub(super) fn note_lazy(&mut self, rows: &[ShellMenuEntry]) {
        let mut counts = std::collections::HashMap::new();
        for row in rows {
            if let ShellMenuEntry::Submenu { label, .. } = row {
                *counts.entry(label.trim().to_lowercase()).or_insert(0usize) += 1;
            }
        }
        self.unique_lazy = rows.iter().filter_map(|row| {
            let ShellMenuEntry::Submenu { label, lazy: Some(_), .. } = row else {
                return None;
            };
            (counts.get(&label.trim().to_lowercase()) == Some(&1)).then(|| label.clone())
        }).collect();
    }

    pub(super) fn unique_lazy(&self, label: &str) -> bool {
        self.unique_lazy.iter().any(|l| l == label)
    }

    pub(super) fn load(&mut self, hidden: &[String]) {
        self.rules = hidden.iter().filter_map(|key| {
            let (name, id) = MoreId::parse(key)?;
            Some((name.to_owned(), id))
        }).collect();
    }

    pub(super) fn active(&self) -> bool {
        self.local != 0 || !self.rules.is_empty()
    }

    pub(super) fn hides(&self, ix: usize) -> bool {
        self.hidden.contains(&ix)
    }

    pub(super) fn take_warning(&mut self) -> bool {
        self.ambiguous && !std::mem::replace(&mut self.warned, true)
    }

    fn update(&mut self, rows: &[MenuEntry], recall: Option<&super::recall::Recall>) {
        self.hidden.clear();
        self.ambiguous = false;
        for (name, id) in &self.rules {
            let mut found = None;
            let mut uncertain = false;
            for (ix, row) in rows.iter().enumerate() {
                if entry_pin(row) != Some(name.as_str()) {
                    continue;
                }
                // A waiting row has only its last verified identity. Always recheck
                // the live command when it arrives, even in the same slot.
                let matches = if let Some(cached) = recall.and_then(|r| r.waiting_identity(ix)) {
                    cached == Some(id)
                } else {
                    match (row, id) {
                        (MenuEntry::Item(item), MoreId::Command(verb)) => {
                            let Some(actual) = &item.verb else {
                                uncertain = true;
                                continue;
                            };
                            item.label.trim() == name && actual.eq_ignore_ascii_case(verb)
                        }
                        (MenuEntry::Submenu { .. }, MoreId::SendTo) => {
                            let confirmed = self.send_to.as_ref() == Some(name);
                            uncertain |= !confirmed && !self.send_to_pending;
                            confirmed
                        }
                        _ => false,
                    }
                };
                if matches && found.replace(ix).is_some() {
                    uncertain = true;
                }
            }
            if uncertain {
                self.ambiguous = true;
            } else if let Some(ix) = found {
                self.hidden.push(ix);
            }
        }
    }
}

impl ContextMenu {
    pub(super) fn separate_source(&self) -> bool {
        self.expanded || self.more.active()
    }

    pub(super) fn filter_more(&mut self) {
        if !self.more.active() {
            return;
        }
        self.more.update(&self.source, self.recall.as_ref());
        if self.expanded || self.source.is_empty() && self.whole_request.is_none() {
            return;
        }
        let Some(slot) = self.shell_slot else { return };
        let mut visible = Vec::new();
        let mut line = false;
        for (ix, row) in self.source.iter().enumerate() {
            if self.more.hides(ix) {
                continue;
            }
            if matches!(row, MenuEntry::Separator) {
                line = !visible.is_empty();
                continue;
            }
            if line {
                visible.push(MenuEntry::Separator);
                line = false;
            }
            visible.push(row.clone());
        }
        if visible.is_empty() || self.pin_hint && visible.len() == 1 && entry_pin(&visible[0]).is_none() {
            visible = vec![no_others()];
        }
        let Some(MenuEntry::Submenu { children, .. }) = self.entries.get_mut(slot) else {
            return;
        };
        let local = self.more.local.min(children.len());
        if local > 0 && visible.len() == 1 && super::windows_menu::is_no_others(&visible[0]) {
            visible.clear();
        }
        // Keep local rows in place, including any type apps, tags or New types that
        // arrived since opening. Only replace the separator and the Shell portion.
        let before = if local == 0 {
            std::mem::take(children)
        } else {
            children.split_off(local)
        };
        if local > 0 && !visible.is_empty() {
            children.push(MenuEntry::Separator);
        }
        children.extend(visible);
        if self.open.first() != Some(&slot) {
            return;
        }
        // As handlers arrive, keep the keyboard and any open submenu on the
        // same row. Never transfer a selection to a different command by index.
        let follow = |ix: usize| {
            if ix < local {
                return Some(ix);
            }
            let was = before.get(ix - local)?;
            let key = entry_pin(was)?;
            let same = |row: &MenuEntry| {
                entry_pin(row) == Some(key) && match (was, row) {
                    (MenuEntry::Submenu { .. }, MenuEntry::Submenu { .. }) => true,
                    (MenuEntry::Item(a), MenuEntry::Item(b)) => a.verb.is_none() || a.verb == b.verb,
                    _ => false,
                }
            };
            let mut matches = children.iter().enumerate().filter(|(_, row)| same(row));
            let (at, _) = matches.next()?;
            matches.next().is_none().then_some(at)
        };
        let moved = (local..(local + before.len()).max(children.len())).find(|&ix| {
            before.get(ix - local).and_then(entry_pin) != children.get(ix).and_then(entry_pin)
        });
        if let Some(ix) = self.open.get_mut(1) {
            if let Some(at) = follow(*ix) {
                *ix = at;
            } else {
                self.open.truncate(1);
                self.highlighted = None;
            }
        } else {
            self.highlighted = self.highlighted.and_then(follow);
        }
        if let Some(from) = moved {
            self.note_moved(1, from);
        }
    }
}
