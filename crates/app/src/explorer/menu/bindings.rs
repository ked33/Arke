// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-row access keys. A layout entry may move several rows together, each with its own key.
//! Command accelerators (the right column) never participate in this lookup.

use std::collections::BTreeMap;

use super::access::{derive_access, writes_key_after};
use super::{MenuCommand, MenuEntry, MenuItem, command_id};
use crate::menu_entries::command_def;
use crate::shell::Access;

pub(crate) type Overrides = BTreeMap<String, String>;

/// A single printable alphanumeric character. Keep letters whose uppercase expands intact.
pub(crate) fn letter(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() || !c.is_alphanumeric() {
        return None;
    }
    let mut upper = c.to_uppercase();
    let first = upper.next()?;
    Some(
        if upper.next().is_none() && first.to_lowercase().eq(c.to_lowercase()) {
            first
        } else {
            c
        },
    )
}

pub(super) fn item_id(item: &MenuItem) -> Option<String> {
    if let Some(pin) = &item.pin {
        return Some(format!("pin:{pin}"));
    }
    let command = item.command;
    let name = match command {
        MenuCommand::Custom(key) | MenuCommand::Side(_, Some(key)) => key,
        MenuCommand::Undo => "undo",
        MenuCommand::TogglePin => match item.access_name {
            Some("fav_file_add" | "fav_file_remove") => "fav_file_add",
            _ => "fav_add",
        },
        _ => item
            .access_name
            .or(command_def(command).access)
            .or_else(|| command_id(command))
            .or(command_def(command).entry)?,
    };
    Some(name.to_owned())
}

pub(super) fn submenu_id(name: Option<&str>, pin: Option<&str>) -> Option<String> {
    pin.map(|key| format!("pin:{key}"))
        .or_else(|| name.map(str::to_owned))
}

/// An explicitly assigned letter wins over defaults and dynamically arriving Shell rows.
/// Keep default/default ties under the menu's existing rules. A stale duplicate override
/// (e.g. two groups merged) must never execute both commands.
pub(super) struct Level<'a> {
    keys: &'a Overrides,
    after: bool,
    taken: Vec<Access>,
}

impl<'a> Level<'a> {
    pub(super) fn new(keys: &'a Overrides) -> Self {
        Self {
            keys,
            after: writes_key_after(&rust_i18n::locale()),
            taken: Vec::new(),
        }
    }

    pub(super) fn apply(
        &mut self,
        id: Option<&str>,
        label: &str,
        skip: Option<&str>,
        access: &mut Option<Access>,
        explicit: bool,
    ) {
        let value = id.and_then(|id| self.keys.get(id));
        if explicit {
            let Some(value) = value else { return };
            if value.is_empty() {
                *access = None;
            } else if let Some(key) = letter(value) {
                if self.taken.iter().any(|other| other.matches(key)) {
                    *access = None;
                } else {
                    let mut assigned = derive_access(key, label, skip, self.after);
                    if assigned.at.is_none() {
                        assigned.key = key;
                    }
                    self.taken.push(assigned);
                    *access = Some(assigned);
                }
            }
        } else if value.is_none_or(|v| !v.is_empty() && letter(v).is_none())
            && access.is_some_and(|a| self.taken.iter().any(|other| other.matches(a.key)))
        {
            *access = None;
        }
    }

    fn item(&mut self, item: &mut MenuItem, explicit: bool) {
        let id = item_id(item);
        self.apply(
            id.as_deref(),
            &item.label,
            item.access_skip.as_deref(),
            &mut item.access,
            explicit,
        );
    }
}

/// Resolve the actual level after filtering and folding. A Shell submenu owns its children.
pub(super) fn apply(entries: &mut [MenuEntry], keys: &Overrides) {
    if keys.is_empty() {
        return;
    }
    let mut level = Level::new(keys);
    for explicit in [true, false] {
        for entry in &mut *entries {
            match entry {
                MenuEntry::Item(item) => level.item(item, explicit),
                MenuEntry::Actions(items) => {
                    for item in items {
                        level.item(item, explicit);
                    }
                }
                MenuEntry::Submenu {
                    label,
                    access,
                    access_name,
                    pin,
                    children,
                    shell,
                    ..
                } => {
                    let id = submenu_id(*access_name, pin.as_deref());
                    level.apply(id.as_deref(), label, None, access, explicit);
                    if explicit && !*shell {
                        apply(children, keys);
                    }
                }
                MenuEntry::Separator => {}
            }
        }
    }
}

use gpui::SharedString;

use super::{MenuKind, Shown, own_access, sample};
use crate::settings::Settings;

#[derive(Clone)]
pub(crate) struct Row {
    pub(crate) id: String,
    pub(crate) label: SharedString,
    pub(crate) default: Option<char>,
    pub(crate) shortcut: Option<&'static str>,
}

impl Row {
    fn new(id: &str, label: &str, access: Option<Access>) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned().into(),
            default: access.and_then(|a| letter(&a.key.to_string())),
            shortcut: None,
        }
    }

    fn named(id: &str, label: &str) -> Self {
        Self::new(id, label, own_access(id, label, None))
    }

    pub(crate) fn current(&self, keys: &Overrides) -> Option<char> {
        match keys.get(&self.id) {
            Some(v) if v.is_empty() => None,
            Some(v) => letter(v).or(self.default),
            None => self.default,
        }
    }
}

pub(crate) struct Section {
    pub(crate) title: String,
    pub(crate) rows: Vec<Row>,
}

/// Built-in children are not draggable. Show them separately, under their own parent.
fn children(id: &str, kind: MenuKind) -> Vec<Row> {
    use super::super::sortopts::{column_label, folder_orders};
    use crate::prefs::SORT_COLUMNS;
    use MenuCommand as C;

    let command = |cmd, label: &str| {
        let mut row = Row::new(
            command_id(cmd).expect("registered menu command"),
            label,
            None,
        );
        row.shortcut = command_id(cmd);
        row
    };
    match id {
        "new" if kind == MenuKind::Folder => vec![
            Row::named("new_file_in", &t!("menu.new_file_in")),
            Row::named("new_folder_in", &t!("menu.new_folder_in")),
        ],
        "new" => vec![
            Row::named("new_sub_folder", &t!("menu.new_sub_folder")),
            Row::named("new_shortcut", &t!("menu.new_shortcut")),
            Row::named("new_text", &t!("menu.new_text_file")),
        ],
        "choose_app" => vec![Row::named("choose_other", &t!("menu.choose_another_app"))],
        "view" => vec![
            Row::named("view_details", &t!("menu.view_details")),
            Row::named("view_list", &t!("view.list")),
            Row::named("view_icons", &t!("view.icons")),
            Row::named("view_columns", &t!("settings.view_columns")),
            Row::named("view_photos", &t!("view.photos")),
        ],
        "sort_by" => {
            let mut rows: Vec<_> = SORT_COLUMNS
                .into_iter()
                .map(|col| command(C::SortBy(col), &column_label(col)))
                .collect();
            rows.push(Row::named("asc", &t!("settings.ascending")));
            rows.push(Row::named("desc", &t!("settings.descending")));
            rows.extend(
                folder_orders()
                    .into_iter()
                    .map(|(value, label)| command(C::FolderOrder(value), &label)),
            );
            rows.push(Row::new("group_by", &t!("menu.group_by"), None));
            rows
        }
        "group_by" => {
            let mut rows = vec![
                command(C::GroupOff, &t!("menu.group_none")),
                command(C::GroupBy(None), &t!("menu.group_same_as_sort")),
            ];
            rows.extend(
                SORT_COLUMNS
                    .into_iter()
                    .map(|col| command(C::GroupBy(Some(col)), &column_label(col))),
            );
            rows.push(command(C::FoldersOwnGroup, &t!("menu.folders_own_group")));
            rows
        }
        _ => Vec::new(),
    }
}

fn collect(kind: MenuKind, title: String, shown: &[Shown], sections: &mut Vec<Section>) {
    let mut rows = Vec::new();
    let mut nested = Vec::new();
    for entry in shown {
        match entry {
            Shown::Icons(buttons) => {
                for button in buttons {
                    if let Some(id) = &button.access_id {
                        rows.push(Row::new(id, &button.label, button.access));
                    }
                }
            }
            Shown::Row(row) => {
                let Some(id) = &row.access_id else { continue };
                let mut key = Row::new(id, &row.label, row.access);
                key.shortcut = row.key_of;
                rows.push(key);
                if id == "undo" {
                    rows.push(Row::named("redo_op", &t!("cmd.redo")));
                }
                if let Some(inside) = &row.inside {
                    collect(kind, row.label.to_string(), &inside.rows, &mut nested);
                }
                if row.submenu {
                    let submenu = children(id, kind);
                    if !submenu.is_empty() {
                        nested.push(Section {
                            title: row.label.to_string(),
                            rows: submenu,
                        });
                    }
                    if id == "sort_by" {
                        nested.push(Section {
                            title: t!("menu.group_by").into_owned(),
                            rows: children("group_by", kind),
                        });
                    }
                }
            }
            Shown::Line(_) => {}
        }
    }
    if !rows.is_empty() {
        sections.push(Section { title, rows });
    }
    sections.extend(nested);
}

pub(crate) fn sections(kind: MenuKind, settings: &Settings) -> Vec<Section> {
    let mut sections = Vec::new();
    let shown = sample::defaults(kind, settings);
    collect(kind, kind.sentence().into_owned(), &shown, &mut sections);
    sections
}

/// A whole edit, including any displaced keys, goes through the editor's single undo snapshot.
#[derive(Clone)]
pub(crate) struct Change {
    pub(crate) row: Row,
    /// None restores the language default. An empty string disables the key.
    pub(crate) value: Option<String>,
    pub(crate) taken: BTreeMap<String, SharedString>,
    pub(crate) swap: Option<char>,
}

impl Change {
    pub(crate) fn new(settings: &Settings, row: Row, value: Option<String>) -> Self {
        let mut change = Self {
            row,
            value,
            taken: BTreeMap::new(),
            swap: None,
        };
        let Some(key) = change.key() else {
            return change;
        };
        let levels: Vec<_> = MenuKind::ALL
            .into_iter()
            .flat_map(|kind| sections(kind, settings))
            .collect();
        let holders = |id: &str, key: char| {
            levels
                .iter()
                .filter(|level| level.rows.iter().any(|r| r.id == id))
                .flat_map(|level| level.rows.iter())
                .filter(|r| {
                    r.id != id
                        && r.current(&settings.menu_access_keys)
                            .is_some_and(|c| c.to_lowercase().eq(key.to_lowercase()))
                })
                .map(|r| (r.id.clone(), r.label.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        change.taken = holders(&change.row.id, key);
        if change.taken.len() == 1
            && let Some(other) = change.taken.keys().next()
            && let Some(old) = change.row.current(&settings.menu_access_keys)
            && old != key
            && holders(other, old).keys().all(|id| id == &change.row.id)
        {
            change.swap = Some(old);
        }
        change
    }

    pub(crate) fn key(&self) -> Option<char> {
        self.value.as_deref().map_or(self.row.default, letter)
    }

    pub(crate) fn save(&self, keys: &mut Overrides, swap: bool) {
        for id in self.taken.keys() {
            let value = if swap { self.swap } else { None };
            keys.insert(id.clone(), value.map(|c| c.to_string()).unwrap_or_default());
        }
        match &self.value {
            Some(text) => {
                keys.insert(self.row.id.clone(), text.clone());
            }
            None => {
                keys.remove(&self.row.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::access::{AccessHit, access_hit};
    use super::super::{action, item};

    #[test]
    fn explicit_keys_win_over_defaults_and_can_be_cleared() {
        let mut rows = [
            MenuEntry::Actions(vec![action("Copy", MenuCommand::Copy, true)]),
            item("Rename", Some("F2"), MenuCommand::Rename),
            item("Delete", None, MenuCommand::Delete),
        ];
        let MenuEntry::Item(rename) = &mut rows[1] else { unreachable!() };
        rename.access = Some(Access { key: 'r', at: Some(0) });
        let MenuEntry::Item(delete) = &mut rows[2] else { unreachable!() };
        delete.access = Some(Access { key: 'D', at: Some(0) });
        let keys = Overrides::from([
            ("copy".into(), "R".into()),
            ("delete".into(), String::new()),
        ]);
        apply(&mut rows, &keys);
        assert_eq!(access_hit(&rows, None, 'r'), AccessHit::Run(MenuCommand::Copy));
        assert_eq!(access_hit(&rows, None, 'd'), AccessHit::Nothing);
        assert!(matches!(&rows[1], MenuEntry::Item(i) if i.shortcut == Some("F2")));
    }

    #[test]
    fn conflicting_keys_can_be_swapped_or_reassigned() {
        let mut settings = Settings::default();
        settings.menu_access_keys = Overrides::from([
            ("cut".into(), "8".into()),
            ("copy".into(), "9".into()),
        ]);
        let cut = sections(MenuKind::File, &settings).into_iter()
            .flat_map(|section| section.rows)
            .find(|row| row.id == "cut").unwrap();
        let change = Change::new(&settings, cut, Some("9".into()));
        assert_eq!(change.taken.len(), 1);
        assert_eq!(change.swap, Some('8'));
        let mut keys = settings.menu_access_keys.clone();
        change.save(&mut keys, true);
        assert_eq!(keys["cut"], "9");
        assert_eq!(keys["copy"], "8");
        change.save(&mut keys, false);
        assert_eq!(keys["copy"], "");
    }
}
