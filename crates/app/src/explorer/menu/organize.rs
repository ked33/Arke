//! Arke rows in More options. Keep the original layout (including icon slots) intact.
//! The editor and live menus split the same, already filtered entries. Shell reads only
//! replace the tail after these rows, never their commands, icons or open children.

use super::build::{command_entry, hide_entries, more_options};
use super::{KEYED, MenuCommand, MenuEntry, MenuItem};
use crate::menu_layout::LINE;
use crate::settings::Settings;

// Separator focus handles share one namespace with the main layout.
pub(crate) const fn line_id(at: usize) -> usize {
    usize::MAX - at
}

pub(crate) const fn line_index(id: usize) -> Option<usize> {
    if id > usize::MAX / 2 {
        Some(usize::MAX - id)
    } else {
        None
    }
}

// Some layout tokens own several independent rows. The suffix is stable across locales,
// target kinds and label changes. Single rows use their original key, including cmd: and group:.
pub(super) fn item_key(item: &MenuItem) -> Option<&'static str> {
    use MenuCommand as C;
    Some(match item.command {
        C::Side(_, Some("rename_place")) => match item.access_name {
            Some("change_icon") => "rename_place/change_icon",
            Some("reset_icon") => "rename_place/reset_icon",
            _ => "rename_place/rename",
        },
        C::KeepOnDevice => "cloud/keep",
        C::FreeUpSpace => "cloud/free",
        C::Undo => "undo/undo",
        C::Redo => "undo/redo",
        C::Refresh => "view/refresh",
        // In an archive background the same "Extract to …" row extracts the whole archive.
        C::ExtractToFolder | C::ExtractAll => "extract/to",
        C::ExtractHere => "extract/here",
        C::CopyToPeer => "panes/copy",
        C::MoveToPeer => "panes/move",
        C::ExtractToPeer => "panes/extract",
        C::CompressToPeer => "panes/compress",
        C::GoToLinkTarget => "target/link",
        C::OpenFileLocation => "target/location",
        C::OpenHitLocation => "target/hit",
        C::OpenHitLocationInNewTab => "target/hit_tab",
        _ => command_entry(item.command)?,
    })
}

pub(super) fn key(row: &MenuEntry) -> Option<&'static str> {
    match row {
        MenuEntry::Item(item) => item_key(item),
        MenuEntry::Submenu {
            key: Some("view"),
            access_name,
            ..
        } => Some(match access_name {
            Some("sort_by") => "view/sort",
            _ => "view/view",
        }),
        MenuEntry::Submenu {
            key: Some("more_options"),
            ..
        } => None,
        MenuEntry::Submenu {
            shell: false, key, ..
        } => *key,
        _ => None,
    }
}

/// Return the original indices as well, so separators can be moved even when some
/// entries are absent from this particular menu. Unknown or repeated ids do nothing.
pub(super) fn take(entries: &mut Vec<MenuEntry>, settings: &Settings) -> Vec<(usize, MenuEntry)> {
    let order = &settings.menu_more_items;
    if order.is_empty() || settings.menu_hidden.iter().any(|k| k == "more_options") {
        return Vec::new();
    }
    let position = |id: &str| order.iter().position(|k| k == id);
    let mut taken = Vec::new();
    let mut kept = Vec::with_capacity(entries.len());
    for mut row in std::mem::take(entries) {
        // Items moved out of a user group keep their old slot there for Alt+Left.
        if row.own_submenu().is_some()
            && let MenuEntry::Submenu { children, .. } = &mut row
            && !children.is_empty()
        {
            children.retain_mut(|child| {
                if let Some(at) = key(child).and_then(position) {
                    taken.push((at, std::mem::replace(child, MenuEntry::Separator)));
                    false
                } else {
                    true
                }
            });
            *children = hide_entries(std::mem::take(children), &[]);
            if children.is_empty() {
                continue;
            }
        }
        if let MenuEntry::Actions(items) = row {
            let mut buttons = Vec::new();
            for mut item in items {
                if let Some(at) = item_key(&item).and_then(position) {
                    item.shortcut = KEYED;
                    taken.push((at, MenuEntry::Item(item)));
                } else {
                    buttons.push(item);
                }
            }
            if !buttons.is_empty() {
                kept.push(MenuEntry::Actions(buttons));
            }
        } else if let Some(at) = key(&row).and_then(position) {
            taken.push((at, row));
        } else {
            kept.push(row);
        }
    }
    *entries = hide_entries(kept, &[]);
    taken.sort_by_key(|(at, _)| *at);
    let mut rows = Vec::with_capacity(taken.len());
    let mut start = 0usize;
    for (at, row) in taken {
        if !rows.is_empty()
            && start < at
            && let Some(line) = order[start..at].iter().rposition(|k| k == LINE)
        {
            rows.push((start + line, MenuEntry::Separator));
        }
        rows.push((at, row));
        start = at + 1;
    }
    rows
}

pub(super) fn place(
    entries: &mut Vec<MenuEntry>,
    settings: &Settings,
    extended: bool,
    cx: &gpui::App,
) {
    if extended
        || settings.menu_more_items.is_empty()
        || settings.menu_hidden.iter().any(|k| k == "more_options")
    {
        return;
    }
    // A moved group containing only pins has no Arke rows to anchor it. Reserve its
    // position while the providers answer and enable it when a pin is present.
    if settings
        .menu_more_items
        .iter()
        .any(|k| crate::menu_layout::is_submenu_key(k))
        && entries
            .iter()
            .any(|e| matches!(e, MenuEntry::Submenu { shell: true, .. }))
        && let Some(plan) = crate::menu_layout::plan(
            &settings.menu_layout,
            &crate::custom_commands::keys(&settings.commands),
            &settings.menu_pinned,
        )
    {
        for group in plan.submenus() {
            if settings.menu_more_items.iter().any(|k| k == group.key)
                && !settings.menu_hidden.iter().any(|k| k == group.key)
                && !entries
                    .iter()
                    .any(|row| row.own_submenu() == Some(group.key))
                && plan
                    .pins()
                    .iter()
                    .any(|(_, p)| plan.submenu_at(*p) == Some(group))
            {
                let mut row = super::submenus::folded(group, Vec::new());
                if let MenuEntry::Submenu { enabled, .. } = &mut row {
                    *enabled = false;
                }
                entries.push(row);
            }
        }
    }
    let rows = take(entries, settings);
    if rows.is_empty() {
        return;
    }
    let slot = entries
        .iter()
        .position(|e| matches!(e, MenuEntry::Submenu { shell: true, .. }));
    let combined = slot.is_some() && !settings.expand_more_options;
    let mut more = more_options();
    if let MenuEntry::Submenu {
        key,
        children,
        shell,
        ..
    } = &mut more
    {
        *key = Some("more_options");
        *shell = combined;
        *children = rows.into_iter().map(|(_, row)| row).collect();
        super::show_keys(children, cx);
    }
    match slot {
        Some(at) if combined => entries[at] = more,
        Some(at) => entries.insert(at, more),
        None => {
            // Archives and remote targets have no Shell menu. Never request one for them.
            let at = super::render::footer_start(entries);
            if at > 0 {
                entries.insert(at, MenuEntry::Separator);
            }
            entries.insert(at + usize::from(at > 0), more);
            if at == 0 && matches!(entries.get(1), Some(MenuEntry::Actions(_))) {
                entries.insert(1, MenuEntry::Separator);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sample::MenuKind;
    use super::*;

    #[test]
    fn each_sample_can_move_every_command_without_duplicates_or_orphan_lines() {
        for kind in MenuKind::ALL {
            let mut entries = kind.built();
            let mut s = Settings::default();
            for entry in &entries {
                match entry {
                    MenuEntry::Actions(items) => s
                        .menu_more_items
                        .extend(items.iter().map(|i| item_key(i).unwrap().to_owned())),
                    MenuEntry::Separator | MenuEntry::Submenu { shell: true, .. } => {}
                    row => s.menu_more_items.push(key(row).unwrap().to_owned()),
                }
            }
            let expected = s.menu_more_items.clone();
            s.menu_more_items.extend([
                "copy".into(),
                "more_options".into(),
                "unknown".into(),
                "-".into(),
            ]);
            let moved = take(&mut entries, &s);
            let actual: Vec<_> = moved
                .iter()
                .map(|(_, row)| key(row).unwrap().to_owned())
                .collect();
            assert_eq!(actual, expected, "{kind:?}");
            assert!(
                entries
                    .iter()
                    .all(|e| matches!(e, MenuEntry::Submenu { shell: true, .. }))
            );
        }
    }

    #[test]
    fn moving_free_leaves_keep_and_merges_adjacent_separators() {
        let mut entries = MenuKind::File.built();
        let s = Settings {
            menu_more_items: vec![
                "cloud/free".into(),
                "-".into(),
                "missing".into(),
                "-".into(),
                "copy".into(),
            ],
            ..Settings::default()
        };
        let rows = take(&mut entries, &s);
        assert_eq!(rows.len(), 3);
        assert_eq!(key(&rows[0].1), Some("cloud/free"));
        assert!(matches!(rows[1].1, MenuEntry::Separator));
        assert_eq!(key(&rows[2].1), Some("copy"));
        assert!(entries.iter().any(|row| key(row) == Some("cloud/keep")));
        assert!(!entries.iter().any(|row| key(row) == Some("cloud/free")));
    }

    #[test]
    fn moving_a_group_preserves_child_commands_and_their_order() {
        let mut s = Settings {
            menu_layout: ["group:1:Tools", "shelf", "-", "copy_path", "/group"]
                .map(str::to_owned)
                .to_vec(),
            menu_more_items: vec!["group:1".into()],
            ..Settings::default()
        };
        let plan = crate::menu_layout::plan(&s.menu_layout, &[], &[]).unwrap();
        let mut entries = crate::menu_layout::arrange(
            MenuKind::File.built(),
            &plan,
            super::super::build::order_slot,
            || MenuEntry::Separator,
            super::super::submenus::folded,
        );
        let moved = take(&mut entries, &s);
        assert_eq!(moved.len(), 1);
        let group = &moved[0].1;
        assert_eq!(group.own_submenu(), Some("group:1"));
        let MenuEntry::Submenu { children, .. } = group else {
            unreachable!()
        };
        assert_eq!(
            children.iter().map(key).collect::<Vec<_>>(),
            [Some("shelf"), None, Some("copy_path")]
        );
        assert!(entries.iter().all(|row| row.own_submenu().is_none()));
        s.menu_hidden.push("more_options".into());
        let mut original = vec![group.clone()];
        assert!(take(&mut original, &s).is_empty());
        assert_eq!(original[0].own_submenu(), Some("group:1"));
    }
}
