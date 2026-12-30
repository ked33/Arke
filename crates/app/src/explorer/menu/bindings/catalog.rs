// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Discover rows from the real menu, including lazy submenus. Only the override id
//! goes into settings. The editor's bounded list of labels lives on the UI thread.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use sha2::{Digest, Sha256};

use super::{MenuCommand, MenuEntry, MenuKind, Row, Section};
use super::super::{ContextMenu, windows_menu::entry_pin};
use crate::menu_rows::{self, MoreId};
use crate::settings::Settings;

const MAX_ROWS: usize = 512;
const SEP: &str = " › ";

fn digest(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(text.as_bytes()).iter() {
        write!(&mut out, "{byte:02x}").expect("writing to a String");
    }
    out
}

pub(in crate::explorer::menu) fn app_id(program: &str) -> String {
    format!("app:{}", digest(&program.to_lowercase()))
}

fn scope(kind: MenuKind) -> &'static str {
    match kind {
        MenuKind::Background => "background",
        MenuKind::Side => "side",
        MenuKind::Several => "several",
        MenuKind::Folder => "folder",
        MenuKind::File | MenuKind::Search => "file",
        MenuKind::Archive => "archive",
        MenuKind::Remote => "remote",
    }
}

fn id(kind: MenuKind, path: &str, verb: Option<&str>) -> String {
    let role = verb.map_or_else(|| "open".to_owned(), |v| format!("run:{v}"));
    format!("windows:{}:{role}:{}", scope(kind), digest(path))
}

pub(in crate::explorer::menu) fn cached(kind: MenuKind, row: &menu_rows::Row) -> Option<String> {
    if row.text.contains(SEP) || row.text.contains(['\\', '…']) {
        return None;
    }
    let verb = match (&row.identity, row.submenu) {
        (_, true) => None,
        (Some(MoreId::Command(verb)), false) => Some(verb.as_str()),
        _ => return None,
    };
    Some(id(kind, &row.text, verb))
}

#[derive(Clone)]
struct WindowsRow {
    path: String,
    verb: Option<String>,
    row: Row,
}

#[derive(Default)]
struct Known {
    windows: HashMap<&'static str, Vec<WindowsRow>>,
    programs: Vec<Row>,
    types: Vec<Row>,
}

thread_local! {
    static KNOWN: RefCell<Known> = RefCell::new(Known::default());
}

fn merge<T>(known: &mut Vec<T>, mut rows: Vec<T>, key: impl Fn(&T) -> &str) {
    let current: HashSet<_> = rows.iter().map(&key).collect();
    known.retain(|old| !current.contains(key(old)));
    drop(current);
    rows.append(known);
    rows.truncate(MAX_ROWS);
    *known = rows;
}

pub(in crate::explorer::menu) fn remember_apps(entries: &[MenuEntry]) {
    let rows = entries.iter().filter_map(dynamic_row).collect();
    KNOWN.with_borrow_mut(|known| merge(&mut known.programs, rows, |r| &r.id));
}

pub(in crate::explorer::menu) fn remember_types(entries: &[MenuEntry]) {
    KNOWN.with_borrow_mut(|known| {
        known.types = entries.iter().filter_map(dynamic_row).take(MAX_ROWS).collect();
    });
}

fn dynamic_row(entry: &MenuEntry) -> Option<Row> {
    let MenuEntry::Item(item) = entry else { return None };
    Some(Row::new(item.dynamic_id.as_deref()?, &item.label, item.access))
}

pub(super) fn programs(settings: &Settings, folder: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for app in super::super::open_with_list(settings) {
        let Some(exe) = app.exe.to_str() else { continue };
        let label = if folder {
            t!("menu.open_with", name = app.name.as_str()).into_owned()
        } else {
            app.name
        };
        rows.push(Row::new(&app_id(exe), &label, None));
    }
    if !folder {
        KNOWN.with_borrow(|known| rows.extend(known.programs.iter().cloned()));
    }
    let mut seen = HashSet::new();
    rows.retain(|row| seen.insert(row.id.clone()));
    rows
}

pub(super) fn types() -> Vec<Row> {
    KNOWN.with_borrow(|known| known.types.clone())
}

/// A submenu has no executable action. Require a unique path at every level to
/// open it. To run a command also require a canonical verb. In particular, a
/// cached position, an invocation number or a translated caption cannot run it.
#[derive(Default)]
pub(in crate::explorer::menu) struct Live {
    rows: HashMap<String, WindowsRow>,
    ambiguous: HashSet<String>,
}

fn verb_of(entry: &MenuEntry) -> Option<Option<String>> {
    match entry {
        MenuEntry::Submenu { .. } => Some(None),
        MenuEntry::Item(item) if matches!(item.command, MenuCommand::Shell(_) | MenuCommand::ShellPart { .. }) => {
            match MoreId::command(item.verb.as_deref()?)? {
                MoreId::Command(verb) => Some(Some(verb)),
                MoreId::SendTo => None,
            }
        }
        _ => None,
    }
}

fn kind_of(menu: &ContextMenu) -> MenuKind {
    if menu.run_by.is_outside() {
        MenuKind::Side
    } else if menu.targets.len() > 1 {
        MenuKind::Several
    } else if let Some((_, folder)) = menu.targets.first() {
        if *folder { MenuKind::Folder } else { MenuKind::File }
    } else {
        MenuKind::Background
    }
}

pub(in crate::explorer::menu) fn in_scope(menu: &ContextMenu, key: &str) -> bool {
    key.strip_prefix("windows:").and_then(|s| s.split_once(':'))
        .is_some_and(|(name, _)| name == scope(kind_of(menu)))
}

impl Live {
    fn visit(&mut self, kind: MenuKind, entries: &[MenuEntry], parent: &str, names: &[String]) {
        let mut seen = HashSet::new();
        let mut duplicates = HashSet::new();
        for entry in entries {
            if let Some(pin) = entry_pin(entry) && !seen.insert(pin) {
                duplicates.insert(pin);
            }
        }
        for entry in entries {
            let Some(pin) = entry_pin(entry) else { continue };
            let Some(verb) = verb_of(entry) else { continue };
            if duplicates.contains(pin) {
                self.ambiguous.insert(pin.to_owned());
                continue;
            }
            let (label, access, children) = match entry {
                MenuEntry::Submenu { label, access, children, .. } => (label, *access, Some(children)),
                MenuEntry::Item(item) => (&item.label, item.access, None),
                _ => continue,
            };
            let text = label.trim();
            if !menu_rows::is_text(text) || text.contains(SEP)
                || text.contains('\\') || crate::menu_names::cut(text, names) != text
                || pin != format!("{parent}{text}")
            {
                continue;
            }
            let key = id(kind, pin, verb.as_deref());
            let mut row = Row::new(&key, label, access);
            row.parents = pin.match_indices(SEP)
                .map(|(end, _)| id(kind, &pin[..end], None))
                .collect();
            self.rows.insert(pin.to_owned(), WindowsRow {
                path: pin.to_owned(),
                verb,
                row,
            });
            if let Some(children) = children {
                self.visit(kind, children, &format!("{pin}{SEP}"), names);
            }
        }
    }

    pub(super) fn read(menu: &ContextMenu) -> Self {
        let mut live = Self::default();
        if menu.shell_session.is_none() {
            return live;
        }
        let Some(entries) = menu.shell_children() else { return live };
        let kind = kind_of(menu);
        let fallback;
        let names = if let Some(recall) = &menu.recall {
            &recall.names
        } else {
            fallback = crate::menu_names::of_items(menu.targets.iter().map(|(p, _)| p.as_path()));
            &fallback
        };
        live.visit(kind, entries, "", names);
        // Rows still awaiting their actual extension must never be treated as confirmed.
        for (ix, entry) in entries.iter().enumerate() {
            if menu.is_waiting(ix) && let Some(pin) = entry_pin(entry) {
                live.rows.remove(pin);
            }
        }
        KNOWN.with_borrow_mut(|known| {
            let rows = known.windows.entry(scope(kind)).or_default();
            if !live.ambiguous.is_empty() {
                rows.retain(|r| !live.ambiguous.iter().any(|path| {
                    r.path == *path || r.path.strip_prefix(path.as_str()).is_some_and(|s| s.starts_with(SEP))
                }));
            }
            let mut current: Vec<_> = live.rows.values().cloned().collect();
            current.sort_by(|a, b| a.path.cmp(&b.path));
            // A refresh can read an already decorated row. Preserve the native key.
            for old in rows.iter() {
                if let Ok(ix) = current.binary_search_by(|r| r.path.cmp(&old.path))
                    && current[ix].row.id == old.row.id
                {
                    current[ix].row.default = old.row.default;
                }
            }
            merge(rows, current, |r| &r.row.id);
        });
        live
    }

    pub(in crate::explorer::menu) fn lookup(&self, pin: &str, verb: Option<&str>) -> Option<&str> {
        let found = self.rows.get(pin)?;
        match (found.verb.as_deref(), verb) {
            (None, None) => Some(&found.row.id),
            (Some(expected), Some(actual)) if expected.eq_ignore_ascii_case(actual) => Some(&found.row.id),
            _ => None,
        }
    }
}

/// Fold the Windows rows into their actual level for conflict checks. Nested levels
/// are independent even when the editor shows them all on the same page.
pub(super) fn supplement(kind: MenuKind, settings: &Settings, sections: &mut Vec<Section>) {
    let mut by_parent = BTreeMap::<String, Vec<Row>>::new();
    KNOWN.with_borrow(|known| {
        let Some(rows) = known.windows.get(scope(kind)) else { return };
        for observed in rows {
            let (parent, _) = observed.path.rsplit_once(SEP).unwrap_or(("", &observed.path));
            if settings.menu_pinned.contains(&observed.path)
                || settings.menu_hidden.iter().any(|key| {
                    crate::menu_layout::item_of(key) == Some(observed.path.as_str())
                        || MoreId::parse(key).is_some_and(|(name, id)| {
                            name == observed.path && match id {
                                MoreId::Command(v) => observed.verb.as_ref() == Some(&v),
                                MoreId::SendTo => observed.verb.is_none(),
                            }
                        })
                })
            {
                continue;
            }
            let mut row = observed.row.clone();
            if let Some(verb) = &observed.verb
                && rows.iter().any(|r| r.path == observed.path && r.row.id != row.id)
            {
                row.label = format!("{} ({verb})", row.label).into();
            }
            by_parent.entry(parent.to_owned()).or_default().push(row);
        }
    });
    for (parent, mut extra) in by_parent {
        if !parent.is_empty() {
            sections.push(Section { title: parent, rows: extra, more: false });
            continue;
        }
        let level = if settings.expand_more_options {
            sections.first_mut()
        } else {
            sections.iter_mut().find(|section| section.more)
        };
        if let Some(level) = level {
            extra.retain(|row| !level.rows.iter().any(|r| r.id == row.id));
            level.rows.extend(extra);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ShellMenuEntry;

    fn command(label: &str, verb: Option<&str>) -> ShellMenuEntry {
        ShellMenuEntry::Item {
            id: 7,
            verb: verb.map(str::to_owned),
            label: label.into(),
            access: None,
            enabled: true,
            checked: false,
            default: false,
            icon: None,
        }
    }

    #[test]
    fn an_ambiguous_parent_cannot_identify_even_a_named_child() {
        let submenu = || MenuEntry::from_shell_in(ShellMenuEntry::Submenu {
            label: "Share".into(),
            access: None,
            enabled: true,
            icon: None,
            children: vec![command("People", Some("share"))],
            lazy: None,
        }, &[], None);
        let rows = [
            submenu(), submenu(),
            MenuEntry::from_shell_in(command("Print", Some("print")), &[], None),
            MenuEntry::from_shell_in(command("Print", None), &[], None),
            MenuEntry::from_shell_in(command("Use report.txt", Some("use")), &[], None),
            MenuEntry::from_shell_in(command("No verb", None), &[], None),
        ];
        let mut live = Live::default();
        live.visit(MenuKind::Several, &rows, "", &["report.txt".to_owned()]);
        assert!(live.rows.is_empty());
        live.visit(MenuKind::Several, &rows[..1], "", &[]);
        assert!(live.lookup("Share", None).is_some());
        assert!(live.lookup("Share › People", Some("SHARE")).is_some());
        assert!(live.lookup("Share › People", Some("different")).is_none());
    }
}
