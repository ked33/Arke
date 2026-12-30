// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Per-row access keys. A layout entry may move several rows together, each with its own key.
//! Command accelerators (the right column) never participate in this lookup.

pub(super) mod catalog;
mod shortcuts;
pub(crate) use shortcuts::{chord, shortcut_id};

use std::collections::BTreeMap;

use super::access::{derive_access, writes_key_after};
use super::{MenuCommand, MenuEntry, MenuItem, command_id};
use crate::menu_entries::command_def;
use crate::shell::Access;

pub(crate) type Overrides = BTreeMap<String, String>;

pub(crate) const TEMPORARY_KEY: &str = "f2";

pub(crate) fn temporary_access(c: char, label: &str) -> Access {
    let mut access = derive_access(c, label, None, writes_key_after(&rust_i18n::locale()));
    if access.at.is_none() {
        access.key = c;
    }
    access
}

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
    if let Some(id) = &item.dynamic_id {
        return Some(id.clone());
    }
    let command = item.command;
    let name = match command {
        MenuCommand::OpenWith(_) | MenuCommand::OpenWithType(_) | MenuCommand::NewOfType(_)
        | MenuCommand::MoreOptions | MenuCommand::Recalled(_) => return None,
        MenuCommand::ToggleTag(tag) => return Some(format!("tag:{}", tag.0)),
        MenuCommand::ToggleColumn(col) => return Some(format!("column:{}", col.key())),
        MenuCommand::MakeTag => "tag:make",
        MenuCommand::Redo => "redo_op",
        MenuCommand::ToggleSearchNetwork => "search_network",
        MenuCommand::Custom(key) => key,
        MenuCommand::Side(_, Some(key)) => item.access_name.unwrap_or(key),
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

    fn item(&mut self, item: &mut MenuItem, explicit: bool, live: &catalog::Live) {
        let mut id = item_id(item);
        if let (Some(pin), Some(verb)) = (&item.pin, &item.verb)
            && !id.as_ref().is_some_and(|id| self.keys.contains_key(id))
        {
            id = live.lookup(pin, Some(verb)).map(str::to_owned);
        }
        self.apply(
            id.as_deref(),
            &item.label,
            item.access_skip.as_deref(),
            &mut item.access,
            explicit,
        );
    }
}

pub(crate) fn apply_named(
    names: &[(Option<&str>, &str)],
    access: &mut [Option<Access>],
    keys: &Overrides,
) {
    let mut level = Level::new(keys);
    for explicit in [true, false] {
        for ((id, label), access) in names.iter().zip(access.iter_mut()) {
            level.apply(*id, label, None, access, explicit);
        }
    }
}

/// An extension can supply neither a persistent verb nor a reliable owner. F2 then
/// edits the live row only. A refreshed command must still be highlighted and match
/// the one that started recording. Nothing here leaves this ContextMenu.
#[derive(Default)]
pub(super) struct Temporary {
    pub(super) pending: Option<MenuCommand>,
    values: Vec<(MenuCommand, Option<char>)>,
}

impl Temporary {
    pub(super) fn recording(&self, command: Option<MenuCommand>) -> bool {
        self.pending.is_some() && self.pending == command
    }

    fn apply(&self, entries: &mut [MenuEntry]) {
        if self.values.is_empty() {
            return;
        }
        for entry in entries {
            match entry {
                MenuEntry::Item(item) => {
                    if let Some((_, key)) = self.values.iter().find(|(cmd, _)| *cmd == item.command) {
                        item.access = key.map(|c| temporary_access(c, &item.label));
                    }
                }
                MenuEntry::Submenu { children, .. } => self.apply(children),
                _ => {}
            }
        }
    }
}

impl super::ContextMenu {
    pub(super) fn record_temporary(&mut self, stroke: &gpui::Keystroke) -> bool {
        if stroke.is_modifier_key() {
            return false;
        }
        let rows = self.level(self.open.len());
        let selected = self.highlighted.and_then(|ix| rows.get(ix)).and_then(|row| {
            let MenuEntry::Item(item) = row else { return None };
            (item.enabled && matches!(item.command,
                MenuCommand::Shell(_) | MenuCommand::ShellPart { .. } | MenuCommand::Side(_, None)
            )).then_some(item.command)
        });
        if let Some(pending) = self.temporary.pending {
            let key = letter(stroke.key_char.as_deref().unwrap_or(&stroke.key));
            let clear = matches!(stroke.key.as_str(), "delete" | "backspace");
            let conflict = key.is_some_and(|c| rows.iter().any(|row| match row {
                MenuEntry::Item(item) => item.command != pending && item.access.is_some_and(|a| a.matches(c)),
                MenuEntry::Submenu { access, .. } => access.is_some_and(|a| a.matches(c)),
                MenuEntry::Actions(buttons) => buttons.iter().any(|i| i.access.is_some_and(|a| a.matches(c))),
                MenuEntry::Separator => false,
            }));
            if conflict && selected == Some(pending) && !stroke.modifiers.modified() {
                return true;
            }
            self.temporary.pending = None;
            if selected == Some(pending) && (key.is_some() || clear) && !stroke.modifiers.modified() {
                self.temporary.values.retain(|(cmd, _)| *cmd != pending);
                self.temporary.values.push((pending, key));
                self.temporary.apply(&mut self.entries);
            }
            return true;
        }
        if stroke.key == TEMPORARY_KEY && !stroke.modifiers.modified() && selected.is_some() {
            self.temporary.pending = selected;
            self.cues.pressed();
            return true;
        }
        false
    }
}

pub(super) fn refresh(menu: &mut super::ContextMenu) {
    let live = catalog::Live::read(menu);
    apply_level(&mut menu.entries, &menu.access_keys, &live);
    menu.live = live;
    menu.temporary.apply(&mut menu.entries);
}

/// Resolve the actual level after filtering and folding.
pub(super) fn apply(entries: &mut [MenuEntry], keys: &Overrides) {
    apply_level(entries, keys, &catalog::Live::default());
}

fn apply_level(entries: &mut [MenuEntry], keys: &Overrides, live: &catalog::Live) {
    if keys.is_empty() {
        return;
    }
    let mut level = Level::new(keys);
    for explicit in [true, false] {
        for entry in &mut *entries {
            match entry {
                MenuEntry::Item(item) => level.item(item, explicit, live),
                MenuEntry::Actions(items) => {
                    for item in items {
                        level.item(item, explicit, live);
                    }
                }
                MenuEntry::Submenu {
                    label,
                    access,
                    access_name,
                    pin,
                    children,
                    ..
                } => {
                    let mut id = submenu_id(*access_name, pin.as_deref());
                    if let Some(pin) = pin
                        && !id.as_ref().is_some_and(|id| keys.contains_key(id))
                    {
                        id = live.lookup(pin, None).map(str::to_owned);
                    }
                    level.apply(id.as_deref(), label, None, access, explicit);
                    if explicit {
                        apply_level(children, keys, live);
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
    parents: Vec<String>,
}

impl Row {
    fn new(id: &str, label: &str, access: Option<Access>) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned().into(),
            default: access.and_then(|a| letter(&a.key.to_string())),
            shortcut: None,
            parents: Vec::new(),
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
    more: bool,
}

/// Built-in children are not draggable. Show them separately, under their own parent.
fn children(id: &str, kind: MenuKind, settings: &Settings) -> Vec<Row> {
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
        "new" => {
            let mut rows = vec![
                Row::named("new_sub_folder", &t!("menu.new_sub_folder")),
                Row::named("new_shortcut", &t!("menu.new_shortcut")),
                Row::named("new_text", &t!("menu.new_text_file")),
            ];
            rows.extend(catalog::types());
            rows
        }
        "choose_app" => {
            let mut rows = catalog::programs(settings, false);
            rows.push(Row::named("choose_other", &t!("menu.choose_another_app")));
            rows
        }
        "tags" => settings.tags.iter().map(|tag| {
            Row::new(&format!("tag:{}", tag.id.0), &tag.name, None)
        }).collect(),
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

fn collect(
    kind: MenuKind,
    title: String,
    more: bool,
    shown: &[Shown],
    sections: &mut Vec<Section>,
    settings: &Settings,
) {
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
                // A single draggable block can represent several distinct sidebar actions.
                if kind == MenuKind::Side {
                    match id.as_str() {
                        "move_place" => {
                            rows.push(Row::named("move_list", &t!("sidebar.move_to_list")));
                            rows.push(Row::named("move_tiles", &t!("sidebar.move_to_tiles")));
                            continue;
                        }
                        "rename_place" => {
                            rows.push(Row::named("rename", &t!("menu.rename")));
                            rows.push(Row::named("change_icon", &t!("sidebar.change_icon")));
                            rows.push(Row::named("reset_icon", &t!("sidebar.reset_icon")));
                            continue;
                        }
                        "search_network" => {
                            rows.push(Row::new(id, &row.label, own_access("search_net", &row.label, None)));
                            continue;
                        }
                        _ => {}
                    }
                }
                let mut key = Row::new(id, &row.label, row.access);
                key.shortcut = row.key_of;
                rows.push(key);
                if id == "undo" {
                    rows.push(Row::named("redo_op", &t!("cmd.redo")));
                }
                if let Some(inside) = &row.inside {
                    collect(kind, row.label.to_string(), id == "more", &inside.rows, &mut nested, settings);
                }
                if row.submenu {
                    let submenu = children(id, kind, settings);
                    if !submenu.is_empty() {
                        nested.push(Section {
                            title: row.label.to_string(),
                            rows: submenu,
                            more: false,
                        });
                    }
                    if id == "sort_by" {
                        nested.push(Section {
                            title: t!("menu.group_by").into_owned(),
                            rows: children("group_by", kind, settings),
                            more: false,
                        });
                    }
                }
            }
            Shown::Line(_) => {}
        }
    }
    if more || !rows.is_empty() {
        sections.push(Section { title, rows, more });
    }
    sections.extend(nested);
}

pub(crate) fn sections(kind: MenuKind, settings: &Settings) -> Vec<Section> {
    let mut sections = Vec::new();
    let shown = sample::defaults(kind, settings);
    collect(kind, kind.sentence().into_owned(), false, &shown, &mut sections, settings);
    if kind == MenuKind::Folder && let Some(main) = sections.first_mut() {
        main.rows.extend(catalog::programs(settings, true));
    }
    if !matches!(kind, MenuKind::Side) && let Some(main) = sections.first_mut() {
        // Toolbar commands folded into the context menu in narrow panes.
        main.rows.push(Row::named("sync", &t!("compare.sync_tip")));
        main.rows.push(Row::named("compare", &t!("compare.compare_tip")));
        if !main.rows.iter().any(|r| r.id == "new_folder") {
            main.rows.push(Row::named("new_folder", &t!("ctx.new_folder")));
        }
    }
    catalog::supplement(kind, settings, &mut sections);
    additional(kind, &mut sections);
    sections
}

/// Secondary menus share the file list's key handling but do not belong to its drag layout.
fn additional(kind: MenuKind, sections: &mut Vec<Section>) {
    use crate::prefs::Col;
    let named = |pairs: &[(&str, &str)]| -> Vec<Row> {
        pairs.iter().map(|(id, label)| Row::named(id, &t!(*label))).collect()
    };
    let mut add = |title: &str, rows: Vec<Row>| {
        sections.push(Section { title: t!(title).into_owned(), rows, more: false });
    };
    if kind == MenuKind::Background {
        add("cmd.focus_path_bar", named(&[
            ("copy_address", "menu.copy_address"), ("copy_as_path", "menu.copy_as_path"),
            ("edit_address", "menu.edit_address"), ("clear_history", "menu.clear_history"),
        ]));
        let mut columns = named(&[("fit_col", "menu.fit_column"), ("fit_cols", "menu.fit_columns")]);
        columns.extend(Col::MOVABLE.into_iter().map(|col| {
            Row::new(&format!("column:{}", col.key()), &col.label(), None)
        }));
        columns.push(Row::named("reset_cols", &t!("menu.reset_column_order")));
        add("settings.columns", columns);
        add("menu.group_by", vec![
            Row::new("collapse_all_groups", &t!("menu.collapse_all_groups"), None),
            Row::new("expand_all_groups", &t!("menu.expand_all_groups"), None),
            Row::new("group_by", &t!("menu.group_by"), None),
        ]);
        add("settings.preview", named(&[("copy", "menu.copy"), ("select_all", "menu.select_all")]));
        add("settings.drag_default", vec![
            Row::named("drop_move", &t!("dnd.menu_move", dest = "…")),
            Row::named("drop_copy", &t!("dnd.menu_copy", dest = "…")),
            Row::named("drop_shortcut", &t!("dnd.menu_shortcut")),
            Row::named("drop_recycle", &t!("op.recycle")),
            Row::named("drop_delete", &t!("recycle.purge")),
            Row::named("drop_cancel", &t!("dnd.menu_cancel")),
        ]);
        add("tag.list", named(&[("tags_on", "tag.turn_on"), ("tags_off", "tag.turn_off")]));
    }
    if kind == MenuKind::Side {
        add("sidebar.move_to_group", vec![
            Row::new("new_group", &t!("sidebar.new_group"), None),
            Row::new("delete_group", &t!("sidebar.delete_group"), None),
        ]);
        add("sidebar.tabs", vec![
            Row::new("new_tab", &t!("sidebar.new_tab"), None),
            Row::new("more_ws", &t!("workspaces.more"), None),
            Row::new("command_palette", &t!("cmd.command_palette"), None),
            Row::new("tabs_to_side", &t!("sidebar.tabs_to_side"), None),
            Row::named("save_ws", &t!("workspaces.save_tabs")),
        ]);
        add("sidebar.favorites", named(&[
            ("open", "menu.open"), ("file_location", "menu.open_file_location"),
            ("fav_file_add", "sidebar.add_favorite"), ("copy_item", "menu.copy"),
            ("cut", "menu.cut"), ("copy", "menu.copy"), ("rename", "menu.rename"),
            ("delete", "menu.delete"), ("copy_path", "menu.copy_path"),
            ("more", "menu.more_options"), ("props", "menu.properties"),
        ]));
        add("recycle.title", named(&[
            ("open_tab", "menu.open_in_new_tab"), ("empty_bin", "recycle.empty_bin"),
            ("restore_all", "recycle.restore_all"),
        ]));
        add("recycle.title", named(&[
            ("restore", "recycle.restore"), ("open_from", "recycle.open_from"),
            ("recycle_cut", "menu.cut"), ("copy_file_name", "cmd.copy_file_name"),
            ("copy_file_name_without_extension", "cmd.copy_file_name_without_extension"),
            ("purge", "recycle.purge"),
        ]));
        add("settings.page_tabs_windows", named(&[
            ("pin_tab", "sidebar.pin_tab"), ("rename_tab", "menu.rename"),
            ("dup_tab", "sidebar.duplicate_tab"), ("close_tab", "sidebar.close_tab"),
            ("close_others", "sidebar.close_other_tabs"), ("close_left", "sidebar.close_tabs_left"),
            ("close_right", "sidebar.close_tabs_right"), ("close_dups", "sidebar.close_duplicate_tabs"),
            ("close_all", "sidebar.close_all_tabs"), ("reopen_tab", "sidebar.reopen_closed_tab"),
            ("tab_side", "sidebar.tab_side"), ("tab_beside", "sidebar.tab_beside"),
            ("tab_copy_side", "sidebar.tab_copy_side"), ("unsplit", "sidebar.unsplit"),
            ("close_side", "sidebar.close_side"), ("save_ws", "workspaces.save_tabs"),
            ("fav_add", "sidebar.add_favorite"), ("new_window", "menu.open_new_window"),
            ("copy_path", "menu.copy_path"), ("props", "menu.properties"),
        ]));
        add("settings.layout", named(&[
            ("reopen_tab", "sidebar.reopen_closed_tab"),
            ("win_min", "window.minimize"), ("win_max", "window.maximize"),
            ("win_restore", "window.restore"), ("win_close", "window.close"),
            ("settings", "settings.menu"),
        ]));
    }
}

/// A whole edit, including any displaced keys, goes through the editor's single undo snapshot.
#[derive(Clone)]
pub(crate) struct Change {
    pub(crate) row: Row,
    /// None restores the language default. An empty string disables the key.
    pub(crate) value: Option<String>,
    pub(crate) taken: BTreeMap<String, SharedString>,
    pub(crate) swap: Option<char>,
    pub(crate) combo: bool,
    pub(crate) swap_chord: Option<String>,
}

impl Change {
    pub(crate) fn new(settings: &Settings, row: Row, value: Option<String>) -> Self {
        let mut change = Self {
            row,
            value,
            taken: BTreeMap::new(),
            swap: None,
            combo: false,
            swap_chord: None,
        };
        // Reset removes just this override. Native ties are legal, and Level already
        // gives any explicit override on a neighbouring row priority over a default.
        if change.value.is_none() {
            return change;
        }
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

    #[test]
    fn resetting_an_access_key_never_displaces_another_override() {
        let mut settings = Settings::default();
        settings.menu_access_keys = Overrides::from([
            ("cut".into(), "8".into()),
            ("copy".into(), "9".into()),
        ]);
        let mut copy = Row::named("copy", "Copy");
        copy.default = Some('8');
        let reset = Change::new(&settings, copy, None);
        assert!(reset.taken.is_empty());
        reset.save(&mut settings.menu_access_keys, false);
        assert_eq!(settings.menu_access_keys, Overrides::from([("cut".into(), "8".into())]));
    }

    #[test]
    fn tag_and_column_access_keys_follow_identity_instead_of_position() {
        use arke_core::tags::{Tag, TagId};
        use crate::prefs::Col;
        let tag = TagId(42);
        let col = Col::MOVABLE[0];
        let column_id = format!("column:{}", col.key());
        let settings = Settings {
            tags_on: true,
            tags: vec![Tag { id: tag, name: "Reviewed".into(), color: Default::default() }],
            menu_access_keys: Overrides::from([
                ("tag:42".into(), "7".into()),
                (column_id.clone(), "8".into()),
            ]),
            ..Settings::default()
        };
        for (kind, name) in [(MenuKind::File, "tag:42"), (MenuKind::Background, column_id.as_str())] {
            assert!(sections(kind, &settings).iter().flat_map(|s| &s.rows).any(|r| r.id == name));
        }
        let mut rows = [
            item("Column", None, MenuCommand::ToggleColumn(col)),
            item("Renamed", None, MenuCommand::ToggleTag(tag)),
        ];
        apply(&mut rows, &settings.menu_access_keys);
        assert_eq!(access_hit(&rows, None, '7'), AccessHit::Run(MenuCommand::ToggleTag(tag)));
        assert_eq!(access_hit(&rows, None, '8'), AccessHit::Run(MenuCommand::ToggleColumn(col)));
    }
}
