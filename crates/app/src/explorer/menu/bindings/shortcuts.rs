// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Explicit bindings for a popup, independent of the application's keymap.

use gpui::Keystroke;

use super::{Change, MenuKind, Row, sections};
use crate::commands;
use crate::settings::{MenuShortcut, Settings};

/// The same admission rules for recording and playback. Leave typing with
/// AltGr and the system's window management keys to the platform.
pub(crate) fn chord(key: &Keystroke) -> Option<String> {
    let m = key.modifiers;
    if !(m.control || m.alt) || m.platform || m.function || !commands::assignable(key)
        || key.key == "escape"
        || (m.alt && matches!(key.key.as_str(), "space" | "f4" | "tab"))
        || (m.control && m.alt && key.key_char.is_some())
    {
        return None;
    }
    commands::chord_of(key)
}

/// Reject duplicate entries in imported settings as well. Never consult the
/// application's shortcut holders. Registered global keys belong to the OS.
pub(crate) fn shortcut_id<'a>(settings: &'a Settings, chord: &str) -> Option<&'a str> {
    let mut ids = settings.menu_shortcuts.iter()
        .filter(|(_, binding)| binding.chord == chord);
    let (id, _) = ids.next()?;
    ids.next().is_none().then_some(id)
}

impl Change {
    pub(crate) fn for_key(settings: &Settings, row: Row, value: Option<String>, combo: bool) -> Self {
        if !combo {
            return Self::new(settings, row, value);
        }
        let mut change = Self::new(settings, row, None);
        change.combo = true;
        change.value = value.filter(|s| !s.is_empty());
        let Some(key) = &change.value else { return change };
        // Commands can be shared, moved across levels and pinned. Include even
        // hidden or not-yet-discovered bindings so a later load cannot steal a key.
        for (id, binding) in &settings.menu_shortcuts {
            if id != &change.row.id && &binding.chord == key {
                change.taken.insert(id.clone(), id.clone().into());
            }
        }
        if change.taken.is_empty() {
            return change;
        }
        for row in MenuKind::ALL.into_iter()
            .flat_map(|kind| sections(kind, settings))
            .flat_map(|section| section.rows)
        {
            if let Some(label) = change.taken.get_mut(&row.id) {
                *label = row.label;
            }
        }
        if change.taken.len() == 1
            && let Some(old) = settings.menu_shortcuts.get(&change.row.id)
            && shortcut_id(settings, &old.chord) == Some(change.row.id.as_str())
        {
            change.swap_chord = Some(old.chord.clone());
        }
        change
    }

    pub(crate) fn save_into(&self, settings: &mut Settings, swap: bool) {
        if !self.combo {
            return self.save(&mut settings.menu_access_keys, swap);
        }
        let keys = &mut settings.menu_shortcuts;
        for id in self.taken.keys() {
            if swap && let Some(old) = &self.swap_chord && let Some(other) = keys.get_mut(id) {
                other.chord.clone_from(old);
            } else {
                keys.remove(id);
            }
        }
        if let Some(chord) = &self.value {
            keys.insert(self.row.id.clone(), MenuShortcut {
                chord: chord.clone(),
                parents: self.row.parents.clone(),
            });
        } else {
            keys.remove(&self.row.id);
        }
    }
}
