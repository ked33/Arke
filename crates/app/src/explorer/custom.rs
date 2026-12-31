//! The user's own commands (`custom_commands.rs`) on what the list shows: which the menus offer,
//! and running one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, Context, Window};

use super::{AppEvent, Explorer, spawn_thread};
use crate::custom_commands::{
    CommandTargets, RunCustomCommand, find, is_key, not_started, problem,
};
use crate::settings::SettingsStore;

impl Explorer {
    /// The commands offered on `targets` (nothing: the folder shown), in the user's order, each
    /// with its name. None off this PC's disks, where a program has no path to open.
    pub(super) fn custom_rows(
        &self,
        targets: &[(PathBuf, bool)],
        cx: &mut App,
    ) -> Vec<(&'static str, String)> {
        let commands = &SettingsStore::global(cx).read(cx).settings.commands;
        if commands.is_empty() || !self.reaches_programs(targets) {
            return Vec::new();
        }
        let Some(context) = CommandTargets::new(targets, self.current_path()) else {
            return Vec::new();
        };
        commands
            .iter()
            .filter(|c| c.suits(targets))
            .map(|c| (c.key(), context.label(&c.name)))
            .collect()
    }

    /// Expand just the palette's copy. The shortcut registry keeps the user-written template,
    /// and opening a palette without dynamic names doesn't need to walk the selection.
    pub(crate) fn expand_custom_labels(&self, commands: &mut [crate::palette::Command]) {
        let mut dynamic = commands
            .iter_mut()
            .filter(|c| is_key(c.id) && c.label.contains(['{', '}']))
            .peekable();
        if dynamic.peek().is_none() {
            return;
        }
        let targets = self.menu_targets();
        if let Some(context) = CommandTargets::new(&targets, self.current_path()) {
            for command in dynamic {
                command.label = context.label(&command.label);
            }
        }
    }

    /// Whether programs can open `targets`, or the folder shown when there are none.
    fn reaches_programs(&self, targets: &[(PathBuf, bool)]) -> bool {
        let reached = |path: &Path| {
            !arke_core::site::off_disk(path) && !arke_core::archive_path::in_archive(path)
        };
        if targets.is_empty() {
            self.current_path().is_some_and(reached)
        } else {
            targets.iter().all(|(path, _)| reached(path))
        }
    }

    /// From the command palette or a shortcut: on what is selected.
    pub(super) fn on_run_custom(
        &mut self,
        action: &RunCustomCommand,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets = self.menu_targets();
        self.run_custom(action.0, &targets, cx);
    }

    /// Runs the command of `key` on `targets`, or on the folder shown when there are none. One
    /// that isn't for them says so.
    pub(super) fn run_custom(&self, key: &str, targets: &[(PathBuf, bool)], cx: &mut App) {
        let commands = &SettingsStore::global(cx).read(cx).settings.commands;
        let Some(command) = find(commands, key) else {
            return;
        };
        let tx = self.events_tx.clone();
        let context = CommandTargets::new(targets, self.current_path());
        let name = context
            .as_ref()
            .map_or_else(|| command.name.clone(), |c| c.label(&command.name));
        let Some(context) =
            context.filter(|_| self.reaches_programs(targets) && command.suits(targets))
        else {
            let text = t!("owncmd.not_for_this", name = name).into_owned();
            let _ = tx.send(AppEvent::Notice(Err(text)));
            return;
        };
        let failed =
            move |error: &str| t!("owncmd.failed", name = name, error = error).into_owned();
        let parsed = match command.parsed() {
            Ok(parsed) => parsed,
            Err(err) => {
                let text = failed(&problem(&err));
                let _ = tx.send(AppEvent::Notice(Err(text)));
                return;
            }
        };
        let items = context.items();
        let dir = context.dir.to_owned();
        let shell = Arc::clone(&self.services.shell);
        spawn_thread("custom-command", move || {
            if let Err(err) = parsed.run_on(&*shell, &items, &dir) {
                let text = failed(&not_started(&err));
                let _ = tx.send(AppEvent::Notice(Err(text)));
            }
        });
    }
}
