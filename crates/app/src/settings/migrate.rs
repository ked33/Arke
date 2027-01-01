//! Moving the settings an older version wrote to what this one reads.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{BACKDROP_ACRYLIC, BACKDROP_KEY, Material, Settings, SidebarSection};

/// Schema version of the settings file, written in it as `version`. A file without one is version
/// 0: written by 0.11.0 or earlier, or by any version that doesn't know the key and so drops it.
/// Raising it means adding the step to [`MIGRATIONS`].
pub(super) const SETTINGS_VERSION: u32 = 5;

/// Only top-level keys can trigger migrations. A nested name or string such as the mouse
/// region "window" must never count as a session from an older version.
pub(super) type Fields = Map<String, Value>;

/// Take obsolete fields before the settings reader consumes the current ones. For fields
/// that replaced old ones only presence matters, even when a value is empty or unreadable.
pub(super) fn take_fields(keys: &mut Fields) -> Fields {
    let mut fields = Fields::new();
    for key in super::HANDLED_KEYS
        .into_iter()
        .chain(crate::session_state::OLD_KEYS)
    {
        if let Some(value) = keys.remove(key) {
            fields.insert(key.to_owned(), value);
        }
    }
    for key in [
        "single_window",
        "collapsed_sections",
        "menu_pin_seen",
        "external_copy",
        "external_preview",
    ] {
        if keys.contains_key(key) {
            fields.insert(key.to_owned(), Value::Null);
        }
    }
    fields
}

/// Each step brings a version-n file to version n + 1 using only the parsed fields above.
pub(super) const MIGRATIONS: [fn(&mut Settings, &Fields); SETTINGS_VERSION as usize] = [
    Settings::migrate_to_1,
    Settings::migrate_to_2,
    Settings::migrate_to_3,
    Settings::migrate_to_4,
    Settings::migrate_to_5,
];

/// "Open folders from other apps in a tab" before 0.7 (see [`Settings::migrate_single_window`]).
pub(super) const OLD_TAB_SWITCH: &str = "open_external_in_tab";
/// This PC collapsed, before 0.8 (see [`Settings::migrate_this_pc_collapsed`]).
pub(super) const OLD_THIS_PC_COLLAPSED: &str = "this_pc_collapsed";

/// Keys a map of custom names saved by settings version 1 or earlier again, in the form
/// [`crate::place_names::key`] saves (see [`Settings::migrate_to_2`]).
fn rekey_paths<V>(names: &mut std::collections::BTreeMap<String, V>) {
    // New keys whose entry came from an old key without `\\?\`.
    let mut plain = std::collections::HashSet::new();
    for (old, value) in std::mem::take(names) {
        // An old drive root `z:` stays `z:`, which is also the saved form.
        let new = crate::place_names::key(Path::new(&old));
        let is_plain = !old.starts_with(r"\\?\");
        if names.contains_key(&new) && (!is_plain || plain.contains(&new)) {
            continue;
        }
        if is_plain {
            plain.insert(new.clone());
        }
        names.insert(new, value);
    }
}

/// `D:\` for a drive written bare (`D:`, any letter case), which older versions took as the
/// drive's root. Windows only: elsewhere `D:` is a name like any other.
fn bare_drive_root(text: &str) -> Option<PathBuf> {
    let bytes = text.as_bytes();
    (cfg!(windows) && bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        .then(|| PathBuf::from(format!(r"{text}\")))
}

impl Settings {
    fn migrate_to_5(&mut self, old: &Fields) {
        use crate::mouse::MouseRegion;
        for (key, region) in [
            ("double_click_up", MouseRegion::List),
            ("double_click_closes_tab", MouseRegion::Tab),
        ] {
            if old.get(key).and_then(Value::as_bool) == Some(true) {
                self.enable_mouse_double(region);
            }
        }
    }

    /// Version 0 to 1: the conversions every file got when files had no version (0.11.0 and
    /// earlier), unchanged, so such a file loads as before.
    fn migrate_to_1(&mut self, fields: &Fields) {
        // The one window's tabs of before 0.7 become the last session, and the WSL paths older
        // versions remembered as network shares are left out, where the session is read now
        // (`session_state.rs`).
        self.migrate_single_window(fields);
        self.migrate_this_pc_collapsed(fields);
        self.migrate_pin_owners(fields);
        // The TeraCopy and QuickLook switches of 0.9, which ran only on Windows.
        #[cfg(windows)]
        crate::legacy_tools::migrate(self, fields);
    }

    /// Version 1 to 2: paths compare by one rule, [`arke_core::path::key`], where each feature
    /// had its own. The custom names are keyed again in the form they are now saved under
    /// ([`crate::place_names::key`]): the old key kept a `\\?\` prefix, and a hand-edited file
    /// may hold `/` or capitals. A drive root stays `z:`, the form older versions read, so a
    /// downgrade still finds the name. Two old keys of one place keep the entry of the one
    /// without `\\?\` (what a lookup found before), else the first.
    ///
    /// Lists of folders keep their paths as written, except a drive written bare (`D:`): the old
    /// rules took it as the drive's root, the new one as the current folder on the drive, so it
    /// becomes `D:\`.
    fn migrate_to_2(&mut self, _fields: &Fields) {
        rekey_paths(&mut self.place_names);
        rekey_paths(&mut self.favorite_names);
        let lists = [
            &mut self.pinned,
            &mut self.search_skipped_drives,
            &mut self.search_excluded,
        ]
        .into_iter()
        .chain(self.favorites.as_mut())
        .chain(self.quick_access_seen.as_mut());
        for path in lists.flatten() {
            if let Some(root) = path.to_str().and_then(bare_drive_root) {
                *path = root;
            }
        }
    }

    /// Version 2 to 3: the order of Arke's own entries (`menu_order`) becomes the layout of the
    /// whole menu (`menu_layout`, #1431), which draws the menus as before: the same order, and
    /// the lines where Settings' preview of a folder's menu had them. `menu_order` stays as it
    /// was, for the versions that read it. "Compress" turned off took "Extract here" with it, which
    /// is an entry of its own now, and stays off.
    fn migrate_to_3(&mut self, _fields: &Fields) {
        if self.menu_layout.is_empty() {
            self.menu_layout = crate::menu_layout::from_old_order(&self.menu_order);
        }
        let off = |key: &str| self.menu_hidden.iter().any(|k| k == key);
        if off("archive") && !off("extract") {
            self.menu_hidden.push("extract".to_owned());
        }
    }

    /// Version 3 to 4: thumbnails on network locations are on by default (#1606), and a file
    /// written while they were off, by choice or not, has them switched on once. After this the
    /// file is of version 4, so turning them off stays; an older version reads the same switch and
    /// keeps the number, so it doesn't switch them on again when the file comes back to this one.
    fn migrate_to_4(&mut self, _fields: &Fields) {
        self.network_thumbnails = true;
    }

    /// "Open folders from other apps in a tab" (`open_external_in_tab`, before 0.7) became single
    /// window mode: a file that has only the old switch keeps its choice. The old key is read here
    /// rather than as an alias, which would fail the whole file (and so fall back to the defaults)
    /// when both keys are in it.
    fn migrate_single_window(&mut self, map: &Fields) {
        if !map.contains_key("single_window")
            && let Some(old) = map.get(OLD_TAB_SWITCH).and_then(Value::as_bool)
        {
            self.single_window = old;
        }
    }

    /// `backdrop: "acrylic"` wins over `material` (written as `mica` for 0.10's sake). Read for
    /// every version's file, not as a migration: it is how Acrylic is stored.
    pub(super) fn read_backdrop(&mut self, map: &Fields) {
        if map.get(BACKDROP_KEY).and_then(Value::as_str) == Some(BACKDROP_ACRYLIC) {
            self.material = Material::Acrylic;
        }
    }

    /// Before 0.14.2 folders opened in Arke with "Keep running" off too, when a file had the two
    /// that way; since then they need it. Such a file has it on, so they still open after the
    /// update (#2542). Told by the file rather than by its version, which 0.14.2 didn't raise: in
    /// one of its own the two are as the user left them.
    pub(super) fn keep_folders_opening(&mut self, fields: &Fields) {
        if self.open_folders_in_arke
            && crate::session_state::OLD_KEYS
                .iter()
                .any(|key| fields.contains_key(*key))
        {
            self.keep_running = true;
        }
    }

    /// Before 0.8 only This PC could collapse (`this_pc_collapsed`): a file that has only the old
    /// switch keeps This PC collapsed. Read here like [`Self::migrate_single_window`]; the key is
    /// dropped on the next save.
    fn migrate_this_pc_collapsed(&mut self, map: &Fields) {
        if !map.contains_key("collapsed_sections")
            && map.get(OLD_THIS_PC_COLLAPSED).and_then(Value::as_bool) == Some(true)
            && !self.is_collapsed(SidebarSection::ThisPc)
        {
            self.collapsed_sections.push(SidebarSection::ThisPc);
        }
    }

    /// Before 0.8.0-rc.2 a pinned command in a cascading menu made in the registry was learned to
    /// have no source of its own (`-`, left to the whole Windows menu) and waited for it on every
    /// menu (#278). A file written before then (no `menu_pin_seen` yet) learns those again: an
    /// empty owner is learned anew at the next menu.
    fn migrate_pin_owners(&mut self, fields: &Fields) {
        if fields.contains_key("menu_pin_seen") {
            return;
        }
        for owner in self.menu_pin_owners.values_mut() {
            if owner == "-" {
                owner.clear();
            }
        }
    }
}
