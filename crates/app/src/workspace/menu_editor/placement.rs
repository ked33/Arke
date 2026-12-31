//! Editing the ordered local part of More options. Shell rows have their own pin and
//! identity rules and are never persisted as Arke commands.

use super::{
    DraggedRow, KeyMove, MenuKind, MenuOwner, Moved, Settings, Shown, groups, menu_layout,
    menu_sample,
};
use crate::explorer::{more_line_id, more_line_index};

fn index(order: &[String], owner: &MenuOwner) -> Option<usize> {
    match owner {
        MenuOwner::Entry(key) => order.iter().position(|k| k == *key),
        MenuOwner::Line(id) => {
            more_line_index(*id).filter(|&at| order.get(at).is_some_and(|k| k == menu_layout::LINE))
        }
        _ => None,
    }
}

pub(super) fn remove(s: &mut Settings, owner: &MenuOwner) -> bool {
    let Some(at) = index(&s.menu_more_items, owner) else {
        return false;
    };
    s.menu_more_items.remove(at);
    tidy(&mut s.menu_more_items);
    true
}

fn tidy(order: &mut Vec<String>) {
    let mut line = true;
    order.retain(|key| {
        let was_line = std::mem::replace(&mut line, key == menu_layout::LINE);
        !line || !was_line
    });
    if line {
        order.pop();
    }
}

pub(super) fn home(key: &'static str) -> &'static str {
    key.split_once('/').map_or(key, |(entry, _)| entry)
}

pub(super) fn target(row: &DraggedRow) -> MenuOwner {
    row.more_key
        .map_or_else(|| row.owner.clone(), MenuOwner::Entry)
}

pub(super) fn first_key(shown: &[Shown], owner: &MenuOwner) -> MenuOwner {
    shown
        .iter()
        .find_map(|row| match row {
            Shown::Icons(buttons) => buttons
                .iter()
                .find(|b| &b.owner == owner)
                .and_then(|b| b.more_key)
                .map(MenuOwner::Entry),
            Shown::Row(row) if row.owner.as_ref() == Some(owner) => {
                row.more_key.map(MenuOwner::Entry)
            }
            _ => None,
        })
        .unwrap_or_else(|| owner.clone())
}

pub(super) fn put(s: &mut Settings, owner: &MenuOwner, at: Option<usize>) -> Option<MenuOwner> {
    // The hidden tray has one row for an entire layout entry. Restore all of its
    // commands, but store them separately so each can be moved back on its own.
    if let MenuOwner::Entry(key) = owner
        && !key.contains('/')
        && s.menu_hidden.iter().any(|hidden| hidden == *key)
        && *key != groups::MORE
    {
        let mut members = Vec::new();
        let defaults = Settings::default();
        for kind in MenuKind::ALL {
            for row in menu_sample(kind, &defaults) {
                if let Shown::Row(row) = row
                    && let Some(id) = row.more_key
                    && id != *key
                    && home(id) == *key
                    && !members.contains(&id)
                {
                    members.push(id);
                }
            }
        }
        if let Some(&first) = members.first() {
            let at = at.unwrap_or(s.menu_more_items.len());
            for id in members.into_iter().rev() {
                put(s, &MenuOwner::Entry(id), Some(at));
            }
            return Some(MenuOwner::Entry(first));
        }
    }
    let order = &mut s.menu_more_items;
    let mut to = at.unwrap_or(order.len()).min(order.len());
    let from = index(order, owner);
    let key = match owner {
        MenuOwner::Entry(key) if *key != groups::MORE => *key,
        MenuOwner::Line(_) if from.is_some() => menu_layout::LINE,
        _ => return None,
    };
    if let Some(from) = from {
        if to > from {
            to -= 1;
        }
        order.remove(from);
    }
    if key == menu_layout::LINE && !can_separate(order, to) {
        order.insert(from?, key.to_owned());
        return None;
    }
    order.insert(to, key.to_owned());
    if key == menu_layout::LINE {
        return Some(MenuOwner::Line(more_line_id(to)));
    }
    tidy(order);
    s.menu_hidden.retain(|k| k != home(key) && k != key);
    Some(owner.clone())
}

fn can_separate(order: &[String], at: usize) -> bool {
    at > 0
        && at < order.len()
        && order[at - 1] != menu_layout::LINE
        && order[at] != menu_layout::LINE
}

pub(super) fn add_line(s: &mut Settings, owner: &MenuOwner) -> bool {
    let order = &mut s.menu_more_items;
    let Some(at) = index(order, owner).map(|i| i + 1) else {
        return false;
    };
    if !can_separate(order, at) {
        return false;
    }
    order.insert(at, menu_layout::LINE.to_owned());
    true
}

pub(super) fn drop_at(s: &mut Settings, kind: MenuKind, dragged: &DraggedRow, at: usize) {
    let shown = menu_sample(kind, s);
    let rows = groups::rows_at(&shown, Some(groups::MORE));
    let before = rows
        .iter()
        .skip(at)
        .filter_map(|row| super::owner_of(row))
        .find_map(|owner| index(&s.menu_more_items, &owner));
    put(s, &target(dragged), before);
}

pub(super) fn move_by_key(
    s: &mut Settings,
    shown: &[Shown],
    owner: &MenuOwner,
    to: KeyMove,
) -> Option<Moved> {
    let mut owners = groups::owners_at(shown, Some(groups::MORE));
    owners.retain(|row| index(&s.menu_more_items, row).is_some());
    let count = owners.len();
    let from = owners.iter().position(|row| row == owner)?;
    let place = crate::key_reorder::target(from, count, to)?;
    let at = index(&s.menu_more_items, &owners[place])? + usize::from(place > from);
    let owner = put(s, owner, Some(at))?;
    Some(Moved {
        place,
        count,
        before: 0,
        owner,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_undo_button_and_redo_are_moved_separately() {
        let mut s = Settings::default();
        s.menu_layout.push("icon:undo".into());
        let kind = MenuKind::Background;
        let undo = first_key(&menu_sample(kind, &s), &MenuOwner::Entry("undo"));
        assert_eq!(undo, MenuOwner::Entry("undo/undo"));
        put(&mut s, &undo, None).unwrap();
        let shown = menu_sample(kind, &s);
        assert!(
            shown
                .iter()
                .any(|r| matches!(r, Shown::Row(row) if row.more_key == Some("undo/redo")))
        );
        assert_eq!(
            groups::owners_at(&shown, Some(groups::MORE)),
            [undo.clone()]
        );
        assert!(remove(&mut s, &undo));
        assert!(s.menu_more_items.is_empty());
        assert!(
            super::super::icon_owners(&menu_sample(kind, &s)).contains(&MenuOwner::Entry("undo"))
        );
    }

    #[test]
    fn a_hidden_pair_can_be_restored_to_more_and_split() {
        let mut s = Settings::default();
        s.menu_hidden.push("cloud".into());
        put(&mut s, &MenuOwner::Entry("cloud"), None).unwrap();
        assert_eq!(s.menu_more_items, ["cloud/keep", "cloud/free"]);
        assert!(s.menu_hidden.is_empty());
        assert!(remove(&mut s, &MenuOwner::Entry("cloud/keep")));
        assert_eq!(s.menu_more_items, ["cloud/free"]);
    }

    #[test]
    fn ordering_and_separators_ignore_the_windows_tail_and_absent_rows() {
        let mut s = Settings::default();
        let copy = MenuOwner::Entry("copy");
        let props = MenuOwner::Entry("properties");
        assert!(put(&mut s, &MenuOwner::Entry(groups::MORE), None).is_none());
        put(&mut s, &copy, None).unwrap();
        put(&mut s, &MenuOwner::Entry("paste"), None).unwrap();
        put(&mut s, &props, None).unwrap();
        let shown = menu_sample(MenuKind::File, &s);
        move_by_key(&mut s, &shown, &props, KeyMove::First).unwrap();
        assert_eq!(s.menu_more_items, ["properties", "copy", "paste"]);
        assert!(add_line(&mut s, &props));
        assert!(!add_line(&mut s, &props));
        let shown = menu_sample(MenuKind::File, &s);
        let rows = groups::owners_at(&shown, Some(groups::MORE));
        assert!(rows.starts_with(&[props, MenuOwner::Line(more_line_id(1)), copy]));
        assert!(remove(&mut s, &rows[1]));
        assert_eq!(s.menu_more_items, ["properties", "copy", "paste"]);
        assert!(s.menu_layout.is_empty());
    }
}
